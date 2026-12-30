//! Local selection receipts. Loading a receipt never opens the recorded
//! paths or turns a previous selection into a fresh repository grant.
use serde_json::Value;
use std::path::Path;

type Reply<T> = Result<T, &'static str>;

#[cfg(installed_bootstrap)]
pub(super) fn query_choice(
    store: &Path, active: &dyn Fn() -> bool, prompt: impl FnOnce() -> Option<String>,
) -> Reply<()> {
    storage::query_choice(store, active, prompt)
}

pub(super) fn load(dir: &Path) -> Reply<Option<Value>> {
    storage::load(dir)
}

pub(super) fn with_imports<T>(dir: &Path, action: impl FnOnce() -> Reply<T>) -> Reply<T> {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    { storage::with_imports(dir, action) }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    { let _ = (dir, action); Err("UNAVAILABLE") }
}

#[cfg(windows)]
pub(super) fn unpublished(data: &Path) -> Reply<()> {
    storage::initial_target(data, false).map(|_| ())
}

#[cfg(windows)]
pub(super) fn prepare_initial(data: &Path) -> Reply<std::path::PathBuf> {
    storage::initial_target(data, true)?.ok_or(profile::IO)
}

pub(super) fn create_checked(
    dir: &Path, profile: &Value, check: impl FnOnce() -> Reply<()>,
) -> Reply<()> {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    { storage::create(dir, profile, check) }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    { check()?; storage::create(dir, profile) }
}

pub(super) fn clear_if_checked(
    dir: &Path, expected: Option<&Value>, check: impl FnOnce() -> Reply<()>,
) -> Reply<()> {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    { storage::clear_if(dir, expected, check) }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    { check()?; storage::clear_if(dir, expected) }
}

#[cfg(all(test, unix))]
pub(super) fn create(dir: &Path, profile: &Value) -> Reply<()> {
    create_checked(dir, profile, || Ok(()))
}

#[cfg(all(test, unix))]
pub(super) fn clear_if(dir: &Path, expected: Option<&Value>) -> Reply<()> {
    clear_if_checked(dir, expected, || Ok(()))
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
pub(super) fn clear(dir: &Path) -> Reply<()> {
    clear_if(dir, load(dir)?.as_ref())
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn clear_compares_the_private_identity_not_only_the_displayed_summary() {
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap().join("selection");
    let original = json!({"schema":"triai-selection/1","repositories":[{
        "name":"app","branch":"main","commit":"a".repeat(40),
        "path":"/repos/app","device":"1","inode":"42"
    }]});
    assert_eq!(clear_if(&dir, Some(&original)), Err("STALE"));
    assert_eq!(clear_if(&dir, None), Ok(()));
    assert!(!dir.exists());
    create(&dir, &original).unwrap();
    let observed = load(&dir).unwrap().unwrap();
    clear_if(&dir, Some(&observed)).unwrap();
    assert_eq!(clear_if(&dir, Some(&observed)), Err("STALE"));
    let mut replacement = original.clone();
    replacement["repositories"][0]["inode"] = json!("43");
    create(&dir, &replacement).unwrap();
    assert_eq!(clear_if(&dir, None), Err("STALE"));
    assert_eq!(clear_if(&dir, Some(&observed)), Err("STALE"));
    assert_eq!(load(&dir), Ok(Some(replacement.clone())));
    clear_if(&dir, Some(&replacement)).unwrap();
    assert_eq!(load(&dir), Ok(None));
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod profile;

#[cfg(windows)]
mod security;

#[cfg(windows)]
#[path = "record/windows.rs"]
mod storage;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod storage {
    use super::*;
    pub(super) fn load(_: &Path) -> Reply<Option<Value>> { Err("UNAVAILABLE") }
    pub(super) fn create(_: &Path, _: &Value) -> Reply<()> { Err("UNAVAILABLE") }
    pub(super) fn clear_if(_: &Path, _: Option<&Value>) -> Reply<()> { Err("UNAVAILABLE") }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod storage {
    use super::profile::{decode, NAME, LIMIT, INVALID, IO};
    use super::*;
    use rustix::{
        fs::{flock, mkdirat, open, openat, renameat_with, statat, unlinkat,
             AtFlags, FileType, FlockOperation, Mode, OFlags, RenameFlags},
        io::Errno,
        process::geteuid,
    };
    use std::{
        fs::{File, Metadata},
        io::{Read, Write},
        os::unix::fs::MetadataExt,
        path::Component,
        sync::atomic::{AtomicU64, Ordering},
    };
    static SERIAL: AtomicU64 = AtomicU64::new(0);

    fn base() -> OFlags {
        OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC
    }

    struct Locked(File);

    pub(super) fn with_imports<T>(path: &Path, action: impl FnOnce() -> Reply<T>) -> Reply<T> {
        let _lock = directory(path, true)?.ok_or(IO)?;
        action()
    }

    impl Drop for Locked {
        fn drop(&mut self) {
            // A concurrent process spawn can hold a duplicate of the open
            // file description until exec. End our critical section now.
            let _ = flock(&self.0, FlockOperation::Unlock);
        }
    }

    #[test]
    fn unlock_does_not_wait_for_an_inherited_descriptor() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let root = tempfile::tempdir_in("/tmp").unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        // Darwin's /tmp is a symlink. Only resolve the fixture itself;
        // production directory traversal still refuses every symlink.
        let path = root.path().canonicalize().unwrap();
        let dir = directory(&path, false).unwrap().unwrap();
        let inherited = dir.0.try_clone().unwrap();
        assert_eq!(load(&path), Err("BUSY"));
        drop(dir);
        assert_eq!(load(&path), Ok(None));
        drop(inherited);
    }

    fn directory(path: &Path, create: bool) -> Reply<Option<Locked>> {
        let spelling = path.to_str().ok_or(IO)?;
        let relative = spelling.strip_prefix('/').ok_or(IO)?;
        if relative.split('/').any(|s| matches!(s, "" | "." | ".."))
            || relative.split('/').count() > 128 || spelling.len() > 4096
        {
            return Err(IO);
        }
        let flags = base() | OFlags::DIRECTORY | OFlags::RDONLY;
        let mut dir = File::from(open("/", flags, Mode::empty()).map_err(|_| IO)?);
        let uid = geteuid().as_raw();
        for part in path.components().skip(1) {
            let Component::Normal(part) = part else { return Err(IO) };
            dir = match openat(&dir, part, flags, Mode::empty()) {
                Ok(next) => File::from(next),
                Err(Errno::NOENT) if !create => return Ok(None),
                Err(Errno::NOENT) => {
                    match mkdirat(&dir, part, Mode::from_raw_mode(0o700)) {
                        Ok(()) => dir.sync_all().map_err(|_| IO)?,
                        Err(Errno::EXIST) => {}
                        Err(_) => return Err(IO),
                    }
                    File::from(openat(&dir, part, flags, Mode::empty()).map_err(|_| IO)?)
                }
                Err(_) => return Err(IO),
            };
            let meta = dir.metadata().map_err(|_| IO)?;
            // Only a root-owned sticky ancestor (e.g. /tmp) can be public-writable.
            if (meta.uid() != uid && meta.uid() != 0)
                || (meta.mode() & 0o022 != 0 && !(meta.uid() == 0 && meta.mode() & 0o1000 != 0))
            {
                return Err(IO);
            }
        }
        let meta = dir.metadata().map_err(|_| IO)?;
        if meta.uid() != uid || meta.mode() & 0o7777 != 0o700 { return Err(IO); }
        // The lock lives on the directory, including across rename and removal.
        flock(&dir, FlockOperation::NonBlockingLockExclusive)
            .map_err(|e| if e == Errno::AGAIN { "BUSY" } else { IO })?;
        Ok(Some(Locked(dir)))
    }

    fn private(meta: &Metadata) -> bool {
        meta.is_file() && meta.uid() == geteuid().as_raw() && meta.nlink() == 1
            && meta.mode() & 0o7777 == 0o600 && meta.len() <= LIMIT
    }

    fn same(dir: &File, name: &str, file: &File) -> bool {
        let Ok(meta) = file.metadata() else { return false };
        // On case-insensitive APFS, statat("profile.json") alone could
        // authorize reading or deleting a differently named directory entry.
        // Compare the bytes reported by the already locked directory.
        #[cfg(target_os = "macos")]
        {
            let Ok(entries) = rustix::fs::Dir::read_from(dir) else { return false };
            let mut found = false;
            for entry in entries {
                let Ok(entry) = entry else { return false };
                if entry.file_name().to_bytes() == name.as_bytes() {
                    found = true;
                    break;
                }
            }
            if !found { return false; }
        }
        statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s| {
            FileType::from_raw_mode(s.st_mode) == FileType::RegularFile
                && s.st_dev as u64 == meta.dev() && s.st_ino as u64 == meta.ino()
        })
    }

    fn read(dir: &File) -> Reply<Option<(Value, File)>> {
        match statat(dir, NAME, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Ok(None),
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {}
            _ => return Err(IO),
        }
        let file = File::from(openat(dir, NAME, base() | OFlags::RDONLY, Mode::empty()).map_err(|_| IO)?);
        let before = file.metadata().map_err(|_| IO)?;
        if !private(&before) { return Err(IO); }
        let mut bytes = Vec::new();
        (&file).take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| IO)?;
        let after = file.metadata().map_err(|_| IO)?;
        if !private(&after) || bytes.len() as u64 != before.len() || after.len() != before.len()
            || before.ctime() != after.ctime() || before.ctime_nsec() != after.ctime_nsec()
            || !same(dir, NAME, &file)
        {
            return Err(IO);
        }
        Ok(Some((decode(&bytes)?, file)))
    }

    pub(super) fn load(path: &Path) -> Reply<Option<Value>> {
        let Some(dir) = directory(path, false)? else { return Ok(None) };
        Ok(read(&dir.0)?.map(|(value, _)| value))
    }

    pub(super) fn create(path: &Path, profile: &Value, check: impl FnOnce() -> Reply<()>) -> Reply<()> {
        let bytes = serde_json::to_vec(profile).map_err(|_| INVALID)?;
        decode(&bytes)?;
        let locked = directory(path, true)?.ok_or(IO)?;
        let dir = &locked.0;
        if read(dir)?.is_some() { return Err("STALE"); }
        check()?;
        write_new(dir, NAME, &bytes, || Ok(()))
    }

    #[cfg(installed_bootstrap)]
    pub(super) fn query_choice(
        path: &Path, active: &dyn Fn() -> bool, prompt: impl FnOnce() -> Option<String>,
    ) -> Reply<()> {
        const KEY: &str = "query-mode";
        let locked = directory(path, false)?.ok_or(IO)?;
        let dir = &locked.0;
        match statat(dir, KEY, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => return Ok(()),
            Err(Errno::NOENT) => {}
            Err(_) => return Err(IO),
        }
        let identity = dir.metadata().map_err(|_| IO)?;
        let check = || {
            if !active() { return Err("STALE"); }
            let current = std::fs::symlink_metadata(path).map_err(|_| IO)?;
            if !current.is_dir() || current.dev() != identity.dev() || current.ino() != identity.ino()
                || current.uid() != geteuid().as_raw() || current.mode() & 0o7777 != 0o700
            { return Err("STALE"); }
            Ok(())
        };
        check()?;
        let Some(bytes) = prompt() else { return Ok(()) };
        check()?;
        write_new(dir, KEY, bytes.as_bytes(), check)
    }

    fn write_new(dir: &File, name: &str, bytes: &[u8], check: impl FnOnce() -> Reply<()>) -> Reply<()> {
        let temp = format!(".profile-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
        let flags = base() | OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY;
        let mut file = File::from(openat(dir, temp.as_str(), flags, Mode::from_raw_mode(0o600)).map_err(|_| IO)?);
        let result = (|| {
            if !private(&file.metadata().map_err(|_| IO)?) { return Err(IO); }
            file.write_all(bytes).map_err(|_| IO)?;
            file.sync_all().map_err(|_| IO)?;
            check()?;
            if !private(&file.metadata().map_err(|_| IO)?) || !same(dir, &temp, &file) { return Err(IO); }
            renameat_with(dir, temp.as_str(), dir, name, RenameFlags::NOREPLACE)
                .map_err(|e| if e == Errno::EXIST { "STALE" } else { IO })
        })();
        if result.is_err() && same(dir, &temp, &file) {
            let _ = unlinkat(dir, temp.as_str(), AtFlags::empty());
        }
        result?;
        dir.sync_all().map_err(|_| IO)
    }

    pub(super) fn clear_if(
        path: &Path, expected: Option<&Value>, check: impl FnOnce() -> Reply<()>,
    ) -> Reply<()> {
        // None means that the caller observed an empty selection. It never
        // authorizes deleting a receipt created since that observation.
        let absent = || if expected.is_none() { Ok(()) } else { Err("STALE") };
        let Some(locked) = directory(path, false)? else { return absent() };
        let dir = &locked.0;
        let Some((current, file)) = read(dir)? else { return absent() };
        if Some(&current) != expected { return Err("STALE"); }
        // Bootstrap holds a shared lock on this same directory across
        // publication. Recheck the store after taking our exclusive lock.
        check()?;
        if !same(dir, NAME, &file) { return Err("STALE"); }
        unlinkat(dir, NAME, AtFlags::empty()).map_err(|_| IO)?;
        dir.sync_all().map_err(|_| IO)
    }
}
