//! Build on the destination volume. The only operation making the store
//! visible under its final name is a non-replacing directory handle rename.
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use triai_analysis::workspace::initial::Initial;
use triai_core::{session::Target, workspace::{Selection, Snapshot}};
use triai_daemon::{
    selection_binding, service::Policy,
    windows_policy::{self, security::{Private, current_sid}},
};
use triai_store::{archive::{Archive, ObjectKey}, catalog::{Catalog, commit::Native}};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            SE_FILE_OBJECT, SetSecurityInfo},
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
    },
    Storage::FileSystem::{
        CreateDirectoryW, DELETE, FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_GENERIC_WRITE, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_RENAME_INFO,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_STANDARD_INFO, FileIdInfo, FileRenameInfo,
        FileStandardInfo, GetFileInformationByHandleEx, READ_CONTROL, SetFileInformationByHandle,
        WRITE_DAC,
    },
};

type Reply<T> = Result<T, &'static str>;
type Id = (u64, [u8; 16]);
const CHANGED: &str = "STORE_CHANGED";
const WRITE: &str = "STORE_WRITE";

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn identity(file: &File, directory: bool) -> Reply<Id> {
    let mut id = FILE_ID_INFO::default();
    let mut info = FILE_STANDARD_INFO::default();
    // SAFETY: both output buffers have the declared class and size.
    unsafe {
        if GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo,
            (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) == 0
            || GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo,
                (&raw mut info).cast(), size_of::<FILE_STANDARD_INFO>() as u32) == 0
        { return Err(CHANGED); }
    }
    let blocked = FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    if file.metadata().map_err(|_| CHANGED)?.file_attributes() & blocked != 0
        || info.Directory != directory || info.DeletePending || (!directory && info.NumberOfLinks != 1)
        || id.FileId.Identifier == [0; 16]
    { return Err(CHANGED); }
    Ok((id.VolumeSerialNumber, id.FileId.Identifier))
}

fn open(path: &Path, extra: u32, share: u32) -> Reply<File> {
    OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL | extra)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(share).open(path).map_err(|_| CHANGED)
}

fn protect(file: &File, descriptor: *mut std::ffi::c_void) -> Reply<()> {
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = null_mut();
    // SAFETY: both callers keep their descriptor live until SetSecurityInfo
    // has consumed the contained ACL. Never install a NULL or missing DACL.
    unsafe {
        if GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted) == 0
            || present == 0 || acl.is_null()
            || SetSecurityInfo(file.as_raw_handle(), SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(), null_mut(), acl, null_mut()) != 0
        { return Err(WRITE); }
    }
    Ok(())
}

// Native libraries create files without SECURITY_ATTRIBUTES. Before any
// of those writes allow only this user, including on inherited child ACLs.
fn inherit(dir: &File) -> Reply<()> {
    let sid = current_sid().map_err(|_| WRITE)?;
    let text: Vec<u16> = format!("O:{sid}D:P(A;OICI;FA;;;{sid})").encode_utf16().chain([0]).collect();
    let mut raw = null_mut();
    // SAFETY: nul terminated SDDL built from the current process token.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text.as_ptr(), SDDL_REVISION_1, &mut raw, null_mut()) } == 0 { return Err(WRITE); }
    let result = protect(dir, raw);
    // SAFETY: the successful conversion returned a LocalAlloc allocation.
    unsafe { LocalFree(raw); }
    result
}

fn seal(file: &File, private: &Private) -> Reply<()> {
    protect(file, private.attributes().lpSecurityDescriptor)?;
    private.check(file).map_err(|_| CHANGED)
}

fn flush_files(path: &Path, objects: bool, volume: u64, private: &Private) -> Reply<()> {
    for entry in fs::read_dir(path).map_err(|_| WRITE)? {
        let entry = entry.map_err(|_| WRITE)?;
        let name = entry.file_name();
        let name = name.to_str().ok_or(CHANGED)?;
        if !objects && name == "objects" { continue; }
        if objects {
            name.parse::<ObjectKey>().map_err(|_| CHANGED)?;
        } else if !matches!(name, "policy.json" | "selection.sha256" | "workspace"
            | "catalog.lbug" | "catalog.lbug.wal" | "catalog.lbug.checkpoint.intent.lock"
            | "catalog.lbug.checkpoint.apply.lock" | "catalog.lbug.pinned.tmp")
        { return Err(CHANGED); }
        let file = open(&entry.path(), WRITE_DAC | FILE_GENERIC_WRITE, 0)?;
        if identity(&file, false)?.0 != volume { return Err(CHANGED); }
        seal(&file, private)?;
        file.sync_all().map_err(|_| WRITE)?;
    }
    Ok(())
}

fn write(path: &Path, data: &[u8], private: &Private) -> Reply<()> {
    let mut file = OpenOptions::new().write(true).create_new(true)
        .access_mode(FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC)
        .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path).map_err(|_| WRITE)?;
    identity(&file, false)?;
    seal(&file, private)?;
    file.write_all(data).and_then(|_| file.sync_all()).map_err(|_| WRITE)
}

fn rename(file: &File, destination: &Path) -> Reply<()> {
    let name = wide(destination);
    let bytes = size_of::<FILE_RENAME_INFO>() + name.len() * size_of::<u16>();
    let mut words = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let info = words.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: aligned and zero-initialized, including ReplaceIfExists=false.
    // The absolute destination fits in the trailing WCHAR array.
    let ok = unsafe {
        (*info).FileNameLength = ((name.len() - 1) * size_of::<u16>()) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast(), name.len());
        SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfo, info.cast(), bytes as u32)
    };
    if ok == 0 { return Err("STORE_PUBLISH"); }
    Ok(())
}

struct Stage {
    path: PathBuf,
    // Keep the file ID live across the transition to a DELETE-capable handle.
    identity_handle: File,
    id: Id,
    committed: bool,
}

impl Stage {
    fn create(parent: &Path, volume: u64, private: &Private) -> Reply<Self> {
        // RandomState is independently seeded by Windows. Only exclusive
        // creation is authoritative, even in case of a name collision.
        use std::hash::{BuildHasher, RandomState};
        let random = RandomState::new();
        let path = parent.join(format!(".triai-{:016x}{:016x}",
            random.hash_one(0u8), random.hash_one(1u8)));
        // SAFETY: the private descriptor and terminated path live through creation.
        if unsafe { CreateDirectoryW(wide(&path).as_ptr(), &private.attributes()) } == 0 {
            return Err("STORE_STAGE");
        }
        let identity_handle = open(&path, 0, FILE_SHARE_READ | FILE_SHARE_DELETE)?;
        private.check(&identity_handle).map_err(|_| CHANGED)?;
        let id = identity(&identity_handle, true)?;
        if id.0 != volume { return Err(CHANGED); }
        Ok(Self { path, identity_handle, id, committed: false })
    }

    fn lock(&self, access: u32) -> Reply<File> {
        let file = open(&self.path, access, FILE_SHARE_READ)?;
        if identity(&file, true)? != self.id || identity(&self.identity_handle, true)? != self.id {
            return Err(CHANGED);
        }
        Ok(file)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if self.committed { return; }
        let Ok(dir) = self.lock(DELETE) else { return };
        // Only clean the two known levels. Never descend through a junction.
        let Ok(items) = fs::read_dir(&self.path) else { return };
        for item in items.flatten() {
            if item.file_name() == "objects" {
                let Ok(objects) = open(&item.path(), DELETE, FILE_SHARE_READ) else { continue };
                if !identity(&objects, true).is_ok_and(|id| id.0 == self.id.0) { continue; }
                if let Ok(files) = fs::read_dir(item.path()) {
                    for file in files.flatten() { let _ = fs::remove_file(file.path()); }
                }
                discard(&objects);
            } else {
                let _ = fs::remove_file(item.path());
            }
        }
        discard(&dir);
    }
}

fn discard(dir: &File) {
    use windows_sys::Win32::Storage::FileSystem::{FILE_DISPOSITION_INFO, FileDispositionInfo};
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: on failure leave the private staging directory in place.
    unsafe {
        SetFileInformationByHandle(dir.as_raw_handle(), FileDispositionInfo,
            (&raw const info).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32);
    }
}

// The public policy parser validates all other fields. Check the installation
// grant independently before creating a cache or making a publication visible.
fn installed_model(policy: &[u8], release: &str) -> Reply<Option<Vec<File>>> {
    #[derive(serde::Deserialize)]
    struct Grants { text_search: Vec<Grant> }
    #[derive(serde::Deserialize)]
    struct Grant { release: String, vector_manifest: Option<String> }
    const MODEL: &str = "STORE_MODEL";
    if std::env::var_os("TRIAI_INSTALLED_MODEL_SHA256").is_some() { return Err(MODEL); }
    let grants: Grants = serde_json::from_slice(policy).map_err(|_| MODEL)?;
    if grants.text_search.is_empty() { return Ok(None); }
    let [grant] = grants.text_search.as_slice() else { return Err(MODEL) };
    let expected = option_env!("TRIAI_INSTALLED_MODEL_SHA256");
    if grant.release != release || grant.vector_manifest.as_deref() != expected {
        return Err(MODEL);
    }
    let Some(pin) = expected else { return Ok(None) };
    let exe = std::env::current_exe().map_err(|_| MODEL)?;
    let model = exe.parent().ok_or(MODEL)?.join("staged").join("assets").join("model");
    windows_policy::pin_model(&model, pin).map(Some).map_err(|_| MODEL)
}

pub(super) fn install(
    destination: &Path,
    initial: &Initial,
    policy: &super::policy::PreparedPolicy,
    profile: &serde_json::Value,
    grammar: &str,
    api_slot: bool,
    recheck: impl Fn() -> Result<(), &'static str>,
) -> Reply<()> {
    if policy.model.is_some() || std::env::var_os("TRIAI_LOCAL_MODEL_SHA256").is_some() {
        return Err("STORE_MODEL");
    }
    let p = &initial.package;
    let publication = &initial.publication;
    if p.release != publication.release || p.parent.is_some() || p.schema != "triai/1" {
        return Err("STORE_PACKAGE");
    }
    let mut anchors = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let manifest = &anchors.next().ok_or("STORE_PACKAGE")?.1;
    if anchors.next().is_some() { return Err("STORE_PACKAGE"); }
    let raw = &p.objects.iter().find(|(id, _)| id == manifest).ok_or("STORE_PACKAGE")?.1;
    let snapshot = Snapshot::restore(raw, publication).map_err(|_| "STORE_PACKAGE")?;
    if api_slot {
        // Bind ordered, independently granted roots to the actual pinned
        // snapshot. The public import name is a slot, not a repository ID.
        let rows = profile["repositories"].as_array().ok_or("STORE_PACKAGE")?;
        let [primary, dependency] = rows.as_slice() else { return Err("STORE_PACKAGE") };
        let inputs = snapshot.inputs();
        let api = inputs.dependencies.get("api").ok_or("STORE_PACKAGE")?;
        if inputs.dependencies.len() != 1 || inputs.root.repository != "root"
            || api.repository != "dependency"
            || !matches!(&inputs.root.selection, Selection::Commit(id)
                if primary["commit"].as_str() == Some(id.as_str()))
            || !matches!(&api.selection, Selection::Commit(id)
                if dependency["commit"].as_str() == Some(id.as_str()))
        {
            return Err("STORE_PACKAGE");
        }
    }
    let workspace = &snapshot.inputs().workspace;
    let digest = selection_binding::digest_for(profile, workspace, &publication.release,
        grammar, policy, api_slot)?;
    let parent = destination.parent().ok_or("STORE_PARENT")?;
    let leaf = destination.file_name().and_then(|s| s.to_str()).ok_or("STORE_PARENT")?;
    if !windows_policy::valid(leaf) || parent.join(leaf).as_os_str() != destination.as_os_str() {
        return Err("STORE_PARENT");
    }
    let parents = windows_policy::pin_parent(parent).map_err(|_| "STORE_PARENT")?;
    let parent_id = identity(parents.last().ok_or("STORE_PARENT")?, true)?;
    if !matches!(fs::symlink_metadata(destination), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return Err("STORE_EXISTS");
    }
    let model = installed_model(policy, &publication.release)?;
    let private = Private::new().map_err(|_| "STORE_PARENT")?;
    let mut stage = Stage::create(parent, parent_id.0, &private)?;
    let dir = stage.lock(WRITE_DAC | FILE_LIST_DIRECTORY)?;
    let root = &stage.path;
    private.check(&dir).map_err(|_| CHANGED)?;
    inherit(&dir)?;
    write(&root.join("policy.json"), policy, &private)?;
    write(&root.join("selection.sha256"), digest.as_bytes(), &private)?;
    write(&root.join("workspace"), workspace.as_bytes(), &private)?;
    let verifier: Policy = serde_json::from_slice(policy).map_err(|_| "STORE_POLICY")?;
    let objects = root.join("objects");
    fs::create_dir(&objects).map_err(|_| WRITE)?;
    let object_dir = open(&objects, WRITE_DAC | FILE_LIST_DIRECTORY, FILE_SHARE_READ)?;
    if identity(&object_dir, true)?.0 != parent_id.0 { return Err(CHANGED); }
    inherit(&object_dir)?;
    {
        let archive = Archive::open(&objects).map_err(|_| "STORE_OBJECTS")?;
        let db = lbug::Database::new(root.join("catalog.lbug"), lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
            .throw_on_wal_replay_failure(true)).map_err(|_| "STORE_OPEN")?;
        let mut store = Native::open(db, archive, verifier.clone()).map_err(|_| "STORE_OPEN")?;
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
    }
    // Database destruction can still write its checkpoint and close WALs.
    // Seal leaves before parents so no inherited grants remain at publication.
    flush_files(&objects, true, parent_id.0, &private)?;
    seal(&object_dir, &private)?;
    drop(object_dir);
    flush_files(root, false, parent_id.0, &private)?;
    seal(&dir, &private)?;
    {
        let _guard = windows_policy::verify_root(root).map_err(|_| CHANGED)?;
        if Policy::read(root, workspace).map_err(|_| "STORE_POLICY")? != verifier {
            return Err("STORE_POLICY");
        }
        for (name, expected) in [("policy.json", &policy[..]), ("workspace", workspace.as_bytes()),
            ("selection.sha256", digest.as_bytes())]
        {
            let (bytes, _) = windows_policy::private_stamped(&root.join(name)).map_err(|_| CHANGED)?;
            if bytes != expected { return Err(CHANGED); }
        }
        // Exercise the service's read-only path after checkpoint and ACL sealing.
        let archive = Archive::open(&objects).map_err(|_| "STORE_OBJECTS")?;
        let db = lbug::Database::new(root.join("catalog.lbug"), lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
            .throw_on_wal_replay_failure(true).read_only(true)).map_err(|_| "STORE_REOPEN")?;
        let store = Native::open_existing(db, archive, verifier).map_err(|_| "STORE_REOPEN")?;
        let grant = store.connect("bootstrap".into()).map_err(|_| "STORE_REOPEN")?;
        if store.current(&grant).map_err(|_| CHANGED)?.as_ref() != Some(&p.release) {
            return Err(CHANGED);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let lease = store.pin(&grant, &p.release, "triai/1", deadline).map_err(|_| CHANGED)?;
        if &store.read(&grant, &lease).map_err(|_| CHANGED)? != p {
            return Err(CHANGED);
        }
        store.revoke(&grant).map_err(|_| CHANGED)?;
    }
    drop(dir);
    // The read guards deny DELETE sharing. Reacquire by the still-live file
    // identity, and hold this exact directory until rename has completed.
    let source = stage.lock(DELETE)?;
    private.check(&source).map_err(|_| CHANGED)?;
    let _cache = if model.is_some() {
        recheck()?;
        Some(windows_policy::prepare_vector_cache(destination, workspace).map_err(|_| "STORE_MODEL")?)
    } else {
        None
    };
    recheck()?;
    let checked = windows_policy::pin_parent(parent).map_err(|_| CHANGED)?;
    if identity(checked.last().ok_or(CHANGED)?, true)? != parent_id { return Err(CHANGED); }
    rename(&source, destination)?;
    stage.committed = true;
    Ok(())
}
