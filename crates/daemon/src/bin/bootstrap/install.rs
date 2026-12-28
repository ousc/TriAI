//! A reader can observe either no store or a complete native
//! catalog and policy. No first-open import file is needed.
use rustix::fs::{RenameFlags, renameat_with};
#[cfg(target_os = "macos")]
use rustix::fs::{AtFlags, Mode, OFlags, getpath, mkdirat, openat, statat};
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStringExt;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use triai_analysis::workspace::initial::Initial;
use triai_core::{session::Target, workspace::Snapshot};
use triai_daemon::{selection_binding, service::Policy};
use triai_store::{archive::Archive, catalog::{Catalog, commit::Native}};

#[cfg(target_os = "linux")]
mod model;

// An installed model stays in the signed/approved resource tree. It does
// not acquire a per-store copy or a location from a repository selection.
fn installed_model(policy: &super::policy::PreparedPolicy) -> Result<(), &'static str> {
    const ERR: &str = "STORE_MODEL";
    let Some(pin) = option_env!("TRIAI_INSTALLED_MODEL_SHA256") else { return Ok(()) };
    if policy.model.is_some() || std::env::var_os("TRIAI_LOCAL_MODEL_SHA256").is_some() {
        return Err(ERR);
    }
    let exe = std::env::current_exe().map_err(|_| ERR)?;
    #[cfg(target_os = "macos")]
    let resources = {
        if !exe.ends_with("triAI.app/Contents/MacOS/triai-bootstrap") { return Err(ERR); }
        exe.ancestors().nth(2).ok_or(ERR)?.join("Resources")
    };
    #[cfg(target_os = "linux")]
    let resources = {
        if !exe.ends_with("bin/triai-bootstrap") { return Err(ERR); }
        exe.ancestors().nth(2).ok_or(ERR)?.join("lib/triAI")
    };
    let root = resources.join("staged/assets/model");
    if root.canonicalize().map_err(|_| ERR)? != root { return Err(ERR); }
    let mut bytes = Vec::new();
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join("installation.json")).map_err(|_| ERR)?;
    let meta = file.metadata().map_err(|_| ERR)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o022 != 0 || meta.len() > 1 << 20 {
        return Err(ERR);
    }
    file.take((1 << 20) + 1).read_to_end(&mut bytes).map_err(|_| ERR)?;
    let model = triai_search::embedding::preflight(&root, &bytes, pin).map_err(|_| ERR)?;
    if model.launcher.file != Path::new("triai-embed-worker") { return Err(ERR); }
    Ok(())
}

fn private_dir(path: &Path) -> Result<File, &'static str> {
    let file = OpenOptions::new().read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path).map_err(|_| "STORE_PARENT")?;
    check_private(file)
}

fn check_private(file: File) -> Result<File, &'static str> {
    let meta = file.metadata().map_err(|_| "STORE_PARENT")?;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
        return Err("STORE_PARENT");
    }
    Ok(file)
}

fn same(file: &File, path: &Path) -> bool {
    let identity = |m: fs::Metadata| (m.dev(), m.ino());
    file.metadata().is_ok_and(|meta| {
        private_dir(path).and_then(|dir| dir.metadata().map_err(|_| "STORE_PARENT"))
            .is_ok_and(|other| identity(meta) == identity(other))
    })
}

struct Stage {
    path: PathBuf,
    handle: File,
    #[cfg(target_os = "macos")]
    parent: File,
    committed: bool,
}

#[cfg(target_os = "macos")]
fn handle_path(dir: &File) -> Result<PathBuf, &'static str> {
    // Darwin has no /proc/self/fd directory traversal. Only the path-based
    // database APIs need this spelling; creation and rename use directory fds.
    let bytes = getpath(dir).map_err(|_| "STORE_CHANGED")?.into_bytes();
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    if !path.is_absolute() || !same(dir, &path) { return Err("STORE_CHANGED"); }
    Ok(path)
}

#[cfg(target_os = "macos")]
fn stage_dir(dir: &File, name: &str) -> Result<Stage, &'static str> {
    let parent = dir.try_clone().map_err(|_| "STORE_STAGE")?;
    let path = handle_path(dir)?.join(name);
    mkdirat(dir, name, Mode::from_raw_mode(0o700)).map_err(|_| "STORE_STAGE")?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let handle = openat(dir, name, flags, Mode::empty()).map_err(|_| "STORE_STAGE")?;
    let handle = check_private(File::from(handle))?;
    let stage = Stage { path, handle, parent, committed: false };
    if !same(&stage.handle, &stage.path) { return Err("STORE_CHANGED"); }
    Ok(stage)
}

impl Drop for Stage {
    fn drop(&mut self) {
        if self.committed { return; }
        #[cfg(target_os = "linux")]
        let path = &self.path;
        #[cfg(target_os = "macos")]
        let path = &{
            // A renamed parent must not redirect cleanup into its replacement.
            let (Ok(parent), Some(name)) = (handle_path(&self.parent), self.path.file_name())
                else { return };
            parent.join(name)
        };
        if same(&self.handle, path) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn publish(
    destination: &Path,
    prepare: impl FnOnce(&Path) -> Result<(), &'static str>,
    recheck: impl Fn() -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let parent = destination.parent().ok_or("STORE_PARENT")?;
    let leaf = destination.file_name().ok_or("STORE_PARENT")?;
    if !destination.is_absolute()
        || parent.canonicalize().map_err(|_| "STORE_PARENT")?.join(leaf).as_os_str()
            != destination.as_os_str()
    {
        return Err("STORE_PARENT");
    }
    let dir = private_dir(parent)?;
    #[cfg(target_os = "linux")]
    let anchored = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
    // Early rejection avoids an expensive import. Only NOREPLACE below
    // makes the exclusion atomic, including against dangling symlinks.
    #[cfg(target_os = "linux")]
    match fs::symlink_metadata(anchored.join(leaf)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err("STORE_EXISTS"),
    }
    #[cfg(target_os = "macos")]
    if !matches!(statat(&dir, leaf, AtFlags::SYMLINK_NOFOLLOW), Err(rustix::io::Errno::NOENT)) {
        return Err("STORE_EXISTS");
    }
    let mut nonce = [0; 16];
    File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut nonce))
        .map_err(|_| "STORE_STAGE")?;
    let name = format!(".triai-{:032x}", u128::from_le_bytes(nonce));
    #[cfg(target_os = "linux")]
    let mut stage = {
        let path = anchored.join(&name);
        fs::DirBuilder::new().mode(0o700).create(&path).map_err(|_| "STORE_STAGE")?;
        let handle = private_dir(&path).inspect_err(|_| { let _ = fs::remove_dir(&path); })?;
        Stage { path, handle, committed: false }
    };
    #[cfg(target_os = "macos")]
    let mut stage = stage_dir(&dir, &name)?;
    prepare(&stage.path)?;
    stage.handle.sync_all().map_err(|_| "STORE_STAGE")?;
    recheck()?;
    if !same(&dir, parent) || !same(&stage.handle, &stage.path) {
        return Err("STORE_CHANGED");
    }
    #[cfg(target_os = "macos")]
    {
        // Also check the exact entry that renameatx_np will consume. A
        // path-based comparison alone can name a moved or replaced parent.
        let entry = statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| "STORE_CHANGED")?;
        let held = stage.handle.metadata().map_err(|_| "STORE_CHANGED")?;
        if (entry.st_dev as u64, entry.st_ino as u64) != (held.dev(), held.ino()) {
            return Err("STORE_CHANGED");
        }
    }
    // rustix maps NOREPLACE to renameatx_np(RENAME_EXCL) on Darwin.
    // Never retry with a replacing rename when a filesystem rejects it.
    renameat_with(&dir, name.as_str(), &dir, leaf, RenameFlags::NOREPLACE)
        .map_err(|_| "STORE_PUBLISH")?;
    stage.committed = true;
    // Once visible, never remove a directory that may have live readers.
    dir.sync_all().map_err(|_| "STORE_SYNC")
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(path).map_err(|_| "STORE_WRITE")?;
    file.set_permissions(fs::Permissions::from_mode(0o600)).map_err(|_| "STORE_WRITE")?;
    file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|_| "STORE_WRITE")
}

fn write_bound_policy(
    root: &Path,
    profile: &serde_json::Value,
    workspace: &str,
    release: &str,
    grammar: &str,
    policy: &[u8],
    api_slot: bool,
) -> Result<(), &'static str> {
    if policy.len() > selection_binding::MAX_POLICY { return Err("STORE_POLICY"); }
    let digest = selection_binding::digest_for(profile, workspace, release, grammar, policy, api_slot)?;
    write_private(&root.join("policy.json"), policy)?;
    write_private(&root.join("selection.sha256"), digest.as_bytes())
}

pub(super) fn install(
    destination: &Path,
    initial: &Initial,
    policy: &super::policy::PreparedPolicy,
    profile: &serde_json::Value,
    grammar: &str,
    api_slot: bool,
    recheck: impl Fn() -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let p = &initial.package;
    installed_model(policy)?;
    let publication = &initial.publication;
    if p.release != publication.release || p.parent.is_some() || p.schema != "triai/1" {
        return Err("STORE_PACKAGE");
    }
    let mut anchors = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let manifest = &anchors.next().ok_or("STORE_PACKAGE")?.1;
    if anchors.next().is_some() { return Err("STORE_PACKAGE"); }
    let raw = &p.objects.iter().find(|(id, _)| id == manifest).ok_or("STORE_PACKAGE")?.1;
    let snapshot = Snapshot::restore(raw, publication).map_err(|_| "STORE_PACKAGE")?;
    let workspace = &snapshot.inputs().workspace;
    publish(destination, |root| {
        write_bound_policy(root, profile, workspace, &publication.release, grammar, policy, api_slot)?;
        let verifier = Policy::read(root, workspace).map_err(|_| "STORE_POLICY")?;
        write_private(&root.join("workspace"), workspace.as_bytes())?;
        let objects = root.join("objects");
        fs::DirBuilder::new().mode(0o700).create(&objects).map_err(|_| "STORE_WRITE")?;
        let archive = Archive::open(objects).map_err(|_| "STORE_OBJECTS")?;
        let catalog = root.join("catalog.lbug");
        let db = lbug::Database::new(&catalog, lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
            .throw_on_wal_replay_failure(true)).map_err(|_| "STORE_OPEN")?;
        let mut store = Native::open(db, archive, verifier).map_err(|_| "STORE_OPEN")?;
        let writer = store.connect("bootstrap".into()).map_err(|_| "STORE_OPEN")?;
        let target = Target {
            generation: publication.target.generation,
            fingerprint: publication.target.fingerprint.clone(),
        };
        store.observe(target.clone()).map_err(|_| "STORE_TARGET")?;
        let bytes = serde_json::to_vec(p).map_err(|_| "STORE_PACKAGE")?;
        let release = store.init(&writer, &bytes, target, "triai/1").map_err(|_| "STORE_INIT")?;
        store.revoke(&writer).map_err(|_| "STORE_INIT")?;
        if release != publication.release { return Err("STORE_INIT"); }
        drop(store);
        #[cfg(target_os = "linux")]
        if let Some(pin) = policy.model.as_deref() {
            model::stage(root, pin, profile)?;
        }
        File::open(catalog).and_then(|f| f.sync_all()).map_err(|_| "STORE_WRITE")
    }, recheck)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn private() -> tempfile::TempDir {
        let dir = tempfile::tempdir_in(fs::canonicalize("/tmp").unwrap()).unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[test]
    fn binding_and_policy_are_private_and_published_together() {
        let dir = private();
        let dest = dir.path().join("store");
        let profile = serde_json::json!({
            "schema":"triai-selection/1",
            "repositories":[{
                "path":"/private/app","name":"app","device":"10","inode":"11",
                "branch":"main","commit":"a".repeat(40)
            }]
        });
        let grammar = "b".repeat(64);
        let policy = serde_json::to_vec(&serde_json::json!({
            "workspace":"w", "approved":{"a":"c".repeat(64)}, "replay":false, "text_search":[]
        })).unwrap();
        let prepare = |stage: &Path| write_bound_policy(stage, &profile, "w", "a", &grammar, &policy, false);
        assert_eq!(publish(&dest, |stage|
            write_bound_policy(stage, &profile, "w", "a", &grammar, &policy, true), || Ok(())),
            Err("BAD_PROFILE"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(publish(&dest, prepare, || Err("STALE")), Err("STALE"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        publish(&dest, prepare, || Ok(())).unwrap();
        let binding = dest.join("selection.sha256");
        assert_eq!(fs::metadata(&binding).unwrap().mode() & 0o7777, 0o600);
        let saved = fs::read_to_string(binding).unwrap();
        assert_eq!(saved.len(), 64);
        assert!(saved.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        let bytes = fs::read(dest.join("policy.json")).unwrap();
        assert_eq!(bytes, policy);
        assert_eq!(saved, selection_binding::digest(&profile, "w", "a", &grammar, &bytes).unwrap());
        assert_eq!(fs::read_dir(dest).unwrap().count(), 2);
    }

    #[test]
    fn oversized_policy_cannot_leave_a_partial_binding() {
        let dir = private();
        let bytes = vec![0; selection_binding::MAX_POLICY + 1];
        assert_eq!(write_bound_policy(dir.path(), &serde_json::Value::Null, "w", "a", "x", &bytes, false),
            Err("STORE_POLICY"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn publish_only_after_final_check_and_never_replace() {
        let dir = private();
        let dest = dir.path().join("store");
        let write = |stage: &Path| write_private(&stage.join("policy.json"), b"first");
        publish(&dest, write, || {
            assert!(!dest.exists());
            Ok(())
        }).unwrap();
        let policy = dest.join("policy.json");
        assert_eq!(fs::metadata(&dest).unwrap().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(&policy).unwrap().mode() & 0o777, 0o600);
        assert_eq!(publish(&dest, |_| panic!(), || panic!()), Err("STORE_EXISTS"));
        assert_eq!(fs::read(policy).unwrap(), b"first");
    }

    #[test]
    fn refusal_and_failed_prepare_clean_private_stage() {
        let dir = private();
        let dest = dir.path().join("store");
        let write = |stage: &Path| write_private(&stage.join("policy.json"), b"private");
        assert_eq!(publish(&dest, write, || Err("REVOKED")), Err("REVOKED"));
        assert_eq!(publish(&dest, |stage| {
            write(stage)?;
            Err("FAILED")
        }, || panic!()), Err("FAILED"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn concurrent_empty_directory_and_dangling_link_are_preserved() {
        let dir = private();
        let dest = dir.path().join("store");
        // A plain rename would silently replace this competing empty directory.
        let result = publish(&dest, |stage| write_private(&stage.join("owned"), b"x"), || {
            fs::create_dir(&dest).unwrap();
            Ok(())
        });
        assert_eq!(result, Err("STORE_PUBLISH"));
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        fs::remove_dir(&dest).unwrap();
        symlink("missing", &dest).unwrap();
        assert_eq!(publish(&dest, |_| panic!(), || panic!()), Err("STORE_EXISTS"));
        assert_eq!(fs::read_link(dest).unwrap(), Path::new("missing"));
    }

    #[test]
    fn unsafe_or_replaced_parent_cannot_receive_store() {
        let dir = private();
        let parent = dir.path().join("parent");
        let dest = parent.join("store");
        fs::create_dir(&parent).unwrap();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(publish(&dest, |_| panic!(), || panic!()), Err("STORE_PARENT"));
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
        let moved = dir.path().join("moved");
        assert_eq!(publish(&dest, |_| Ok(()), || {
            fs::rename(&parent, &moved).unwrap();
            fs::DirBuilder::new().mode(0o700).create(&parent).unwrap();
            Ok(())
        }), Err("STORE_CHANGED"));
        assert_eq!(fs::read_dir(moved).unwrap().count(), 0);
        assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
    }
}
