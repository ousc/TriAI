//! Immutable, local bytes only. The catalogue owns references and publication.
//! Open a private, existing object directory under a durable workspace.
//! On Unix the first write also persists the directory's own name.

use std::{fs::File, io, ops::Range, path::Path, str::FromStr};
#[cfg(unix)]
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};

use bytes::Bytes;
#[cfg(not(windows))]
use object_store::ObjectStoreExt;
use object_store::{ObjectStore, PutMode, local::LocalFileSystem, path::Path as Key};
use sha2::{Digest, Sha256, Sha512_256};
use thiserror::Error;
#[cfg(windows)]
mod windows_read;

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("invalid content key")]
    InvalidKey,
    #[error("archived bytes do not match the object reference")]
    Integrity,
    #[error("invalid half-open source range")]
    Range,
    #[error("object storage failed: {0}")]
    Storage(#[from] object_store::Error),
    #[error("archive sync failed: {0}")]
    Sync(#[from] io::Error),
    #[error("archive worker failed: {0}")]
    Worker(#[from] tokio::task::JoinError),
}

type Result<T> = std::result::Result<T, ArchiveError>;

/// The catalogue may restore a canonical digest, never a caller-supplied path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    fn primary(bytes: &[u8]) -> Self {
        Self(format!("{:x}", Sha256::digest(bytes)))
    }

    // A valid, distinct object with the same primary digest must remain readable.
    fn disambiguate(&self, bytes: &[u8]) -> Self {
        Self(format!("{}-{:x}", self.0, Sha512_256::digest(bytes)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ObjectKey {
    type Err = ArchiveError;

    fn from_str(s: &str) -> Result<Self> {
        let valid = |part: &str| {
            part.len() == 64
                && part
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        let ok = match s.split_once('-') {
            Some((a, b)) => valid(a) && valid(b),
            None => valid(s),
        };
        if !ok {
            return Err(ArchiveError::InvalidKey);
        }
        Ok(Self(s.to_owned()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectRef {
    pub key: ObjectKey,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct Archive {
    store: LocalFileSystem,
    #[cfg(feature = "native")]
    recovery: Option<std::sync::Arc<std::sync::Mutex<Vec<ObjectKey>>>>,
    #[cfg(target_os = "macos")]
    root_handle: Arc<File>,
    #[cfg(unix)]
    directory_synced: Arc<AtomicBool>,
    #[cfg(test)]
    test_key: Option<fn(&[u8]) -> ObjectKey>,
    #[cfg(test)]
    create_failure: Option<(ObjectKey, SyncFault)>,
    #[cfg(all(windows,test))]
    observe_move: Option<fn(windows_restart::Boundary)>,
}

impl Archive {
    /// Track only successful exclusive creates through this private writer.
    /// Reused bytes and ambiguous I/O failures remain outside the cleanup set.
    #[cfg(feature = "native")]
    pub(crate) fn recovery_writer(&self) -> Self {
        let mut writer = self.clone();
        writer.recovery = Some(Default::default());
        writer
    }

    #[cfg(feature = "native")]
    pub(crate) fn into_created(self) -> Vec<ObjectKey> {
        self.recovery.and_then(std::sync::Arc::into_inner)
            .and_then(|journal| journal.into_inner().ok()).unwrap_or_default()
    }

    pub(crate) fn directory(&self) -> Result<std::path::PathBuf> {
        let mut path = self.store.path_to_filesystem(&Key::from("anchor"))?;
        if !path.pop() {
            return Err(ArchiveError::InvalidKey);
        }
        #[cfg(target_os = "macos")]
        self.check_directory(&path)?;
        Ok(path)
    }

    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        #[cfg(target_os = "macos")]
        let root_handle = Arc::new(darwin_directory(root.as_ref())?);
        let store = LocalFileSystem::new_with_prefix(root)?.with_fsync(true);
        let archive = Self {
            store,
            #[cfg(feature = "native")]
            recovery: None,
            #[cfg(target_os = "macos")]
            root_handle,
            #[cfg(unix)]
            directory_synced: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            test_key: None,
            #[cfg(test)]
            create_failure: None,
            #[cfg(all(windows,test))]
            observe_move: None,
        };
        #[cfg(target_os = "macos")]
        archive.directory()?;
        Ok(archive)
    }

    #[cfg(target_os = "macos")]
    fn check_directory(&self, path: &Path) -> Result<()> {
        let current = path.symlink_metadata()?;
        if !current.is_dir() || !same_file(&self.root_handle.metadata()?, &current) {
            return Err(ArchiveError::Integrity);
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn check_entry(&self, location: &Key, allow_missing: bool) -> Result<()> {
        let path = self.store.path_to_filesystem(location)?;
        self.check_directory(path.parent().ok_or(ArchiveError::InvalidKey)?)?;
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => Ok(()),
            Ok(_) => Err(ArchiveError::Integrity),
            // Keep the store's normal create and NotFound semantics.
            Err(e) if allow_missing && e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    // LocalFileSystem syncs the directory *containing each new object*.
    // The caller may just have created that directory itself. Persist its
    // entry in the workspace too. Concurrent first writers may repeat this
    // harmlessly. A failed attempt never sets the flag, even for clones.
    #[cfg(unix)]
    async fn prepare_directory(
        &self,
        mut sync: impl FnMut(&File)->io::Result<()> + Send + 'static,
    )->Result<()> {
        if self.directory_synced.load(Ordering::Acquire) {return Ok(())}
        let root=self.directory()?;
        let mut barrier=move || -> io::Result<()> {
            sync(&File::open(&root)?)?;
            if let Some(parent)=root.parent() {
                sync(&File::open(parent)?)?;
            }
            Ok(())
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime)=>runtime.spawn_blocking(barrier).await??,
            Err(_)=>barrier()?,
        }
        self.directory_synced.store(true,Ordering::Release);
        Ok(())
    }

    fn primary_key(&self, bytes: &[u8]) -> ObjectKey {
        #[cfg(test)]
        if let Some(stub) = self.test_key {
            return stub(bytes);
        }
        ObjectKey::primary(bytes)
    }

    #[cfg(test)]
    pub(crate) fn inject_failure(&mut self, key: &ObjectKey, fault: SyncFault) {
        self.create_failure = Some((key.clone(), fault));
    }

    // Model both externally visible failure states: no link yet, or a link
    // visible despite a failed acknowledgement. Never expose a reference on error.
    async fn create(&self, location: &Key, data: &[u8]) -> object_store::Result<()> {
        #[cfg(test)]
        let failure = self.create_failure.as_ref()
            .filter(|(key, _)| key.as_str() == location.as_ref())
            .map(|(_, fault)| *fault);
        #[cfg(test)]
        if matches!(failure, Some(SyncFault::File)) {
            return Err(SyncFault::File.error());
        }
        #[cfg(windows)]
        self.create_windows(location, data).await?;
        #[cfg(not(windows))]
        self.store
            .put_opts(
                location,
                Bytes::copy_from_slice(data).into(),
                PutMode::Create.into(),
            )
            .await?;
        #[cfg(test)]
        if matches!(failure, Some(SyncFault::Directory)) {
            return Err(SyncFault::Directory.error());
        }
        Ok(())
    }

    // LocalFileSystem fsyncs the file on Windows but does not sync directory
    // entries. Publish an already synchronized sibling using write-through,
    // without MOVEFILE_REPLACE_EXISTING or a cross-volume copy fallback.
    #[cfg(windows)]
    async fn create_windows(&self, location: &Key, data: &[u8]) -> object_store::Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let destination = self.store.path_to_filesystem(location)?;
        let payload = Bytes::copy_from_slice(data);
        let stage = loop {
            let suffix = NEXT.fetch_add(1, Ordering::Relaxed);
            let tmp = Key::from(format!("pending-{}-{suffix}", std::process::id()));
            let path = self.store.path_to_filesystem(&tmp)?;
            match self.store.put_opts(&tmp, payload.clone().into(), PutMode::Create.into()).await {
                Ok(_) => break path,
                Err(object_store::Error::AlreadyExists { .. }) => continue,
                Err(e) => return Err(e),
            }
        };
        let key = location.to_string();
        #[cfg(test)]
        let observe = self.observe_move;
        let publish = move || {
            #[cfg(test)]
            if let Some(observe) = observe {
                observe(windows_restart::Boundary::Staged);
            }
            if let Err(e) = move_new_write_through(&stage, &destination) {
                let _ = std::fs::remove_file(stage);
                return Err(if e.kind() == io::ErrorKind::AlreadyExists {
                    object_store::Error::AlreadyExists { path: key, source: Box::new(e) }
                } else {
                    object_store::Error::Generic { store: "archive-publish", source: Box::new(e) }
                });
            }
            #[cfg(test)]
            if let Some(observe) = observe {
                observe(windows_restart::Boundary::Moved);
            }
            Ok(())
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => rt.spawn_blocking(publish).await.map_err(|e| object_store::Error::Generic {
                store: "archive-worker", source: Box::new(e)
            })?,
            Err(_) => publish(),
        }
    }

    /// Create once, or reuse an existing object only after comparing its original bytes.
    pub async fn put(&self, original: &[u8]) -> Result<ObjectRef> {
        self.put_with_retry_sync(original, File::sync_all).await
    }

    async fn put_with_retry_sync(
        &self,
        original: &[u8],
        sync: impl FnMut(&File) -> io::Result<()> + Send + 'static,
    ) -> Result<ObjectRef> {
        #[cfg(unix)]
        self.prepare_directory(File::sync_all).await?;
        let primary = self.primary_key(original);
        let mut key = primary.clone();
        loop {
            let location = Key::from(key.as_str());
            #[cfg(target_os = "macos")]
            self.check_entry(&location, true)?;
            let created = match self.create(&location, original).await {
                Ok(_) => true,
                Err(object_store::Error::AlreadyExists { .. }) => false,
                Err(e) => return Err(e.into()),
            };
            #[cfg(feature = "native")]
            if created && let Some(journal) = &self.recovery {
                journal.lock().map_err(|_| ArchiveError::Integrity)?.push(key.clone());
            }
            #[cfg(target_os = "macos")]
            self.check_entry(&location, false)?;
            let actual = self.load_object(&location, None).await?;
            if actual != original {
                // Only a genuine primary collision gets a second key. Corruption
                // must block publication even if we still have the original input.
                if !created && key == primary && self.primary_key(&actual) == primary {
                    key = primary.disambiguate(original);
                    continue;
                }
                return Err(ArchiveError::Integrity);
            }
            if !created {
                // A previous hard-link may have succeeded but its parent sync failed.
                // Do not acknowledge that object until the durability barrier succeeds.
                let path = self.store.path_to_filesystem(&location)?;
                let barrier = move || sync_existing(&path, sync);
                match tokio::runtime::Handle::try_current() {
                    Ok(runtime) => runtime.spawn_blocking(barrier).await??,
                    Err(_) => barrier()?,
                }
                // A failed prior write may have left a visible entry. The
                // pre-sync read cannot attest to the bytes after recovery.
                if self.load_object(&location, None).await? != original {
                    return Err(ArchiveError::Integrity);
                }
            }
            #[cfg(target_os = "macos")]
            self.check_entry(&location, false)?;
            return Ok(ObjectRef {
                key,
                size: actual.len() as u64,
            });
        }
    }

    #[cfg(not(windows))]
    async fn load_object(&self, location: &Key, size: Option<u64>) -> Result<Bytes> {
        let data = self.store.get(location).await?;
        if size.is_some_and(|expected| data.meta.size != expected) {
            return Err(ArchiveError::Integrity);
        }
        Ok(data.bytes().await?)
    }

    #[cfg(windows)]
    async fn load_object(&self, location: &Key, size: Option<u64>) -> Result<Bytes> {
        let path = self.store.path_to_filesystem(location)?;
        let load = move || windows_read::read(&path, size);
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => rt.spawn_blocking(load).await?,
            Err(_) => load(),
        }
    }

    /// Verify the whole object even when the caller will read only a fragment.
    pub async fn read(&self, object: &ObjectRef) -> Result<Bytes> {
        let location = Key::from(object.key.as_str());
        #[cfg(target_os = "macos")]
        self.check_entry(&location, true)?;
        let bytes = self.load_object(&location, Some(object.size)).await?;
        #[cfg(target_os = "macos")]
        self.check_entry(&location, false)?;
        let primary = self.primary_key(&bytes);
        if object.size != bytes.len() as u64
            || (primary != object.key && primary.disambiguate(&bytes) != object.key)
        {
            return Err(ArchiveError::Integrity);
        }
        Ok(bytes)
    }

    pub async fn verify(&self, object: &ObjectRef, original: &[u8]) -> Result<()> {
        if self.read(object).await? != original {
            return Err(ArchiveError::Integrity);
        }
        Ok(())
    }

    /// Half-open byte offsets. Empty ranges at the end of the object are valid.
    pub async fn read_range(&self, object: &ObjectRef, range: Range<u64>) -> Result<Bytes> {
        if range.start > range.end || range.end > object.size {
            return Err(ArchiveError::Range);
        }
        let data = self.read(object).await?;
        // Bounds are now proven against the in-memory byte length.
        Ok(data.slice(range.start as usize..range.end as usize))
    }
}

#[cfg(target_os = "macos")]
fn same_file(left: &std::fs::Metadata, right: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (left.dev(), left.ino()) == (right.dev(), right.ino())
}

#[cfg(target_os = "macos")]
fn darwin_directory(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // Darwin <sys/fcntl.h>. Keep the directory identity alive for as long
    // as any clone can reuse its first-write durability barrier.
    const O_DIRECTORY: i32 = 0x0010_0000;
    const O_NOFOLLOW: i32 = 0x100;
    File::options().read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

#[cfg(windows)]
fn extended_archive_path(path: &Path) -> io::Result<Vec<u16>> {
    // LocalFileSystem round-trips its canonical prefix through a file URL,
    // losing the extended-length prefix. The destination does not yet exist.
    // Validate the raw spelling: Path::components would hide "." and duplicate
    // separators, whose interpretation changes under verbatim Win32 syntax.
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let raw = path.to_str().ok_or_else(invalid)?;
    let dos = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let bytes = dos.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || &bytes[1..3] != br":\" {
        return Err(invalid());
    }
    for part in dos[3..].split('\\') {
        if part.is_empty() || part.ends_with([' ', '.']) || part.encode_utf16().count() > 255
            || part.chars().any(|c| c.is_control() || r#"/:"*?<>|"#.contains(c))
        {
            return Err(invalid());
        }
        let stem = part.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
        if matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$" | "CLOCK$")
            || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|n| matches!(n, "¹" | "²" | "³") || (n.len() == 1 && n.as_bytes()[0].is_ascii_digit()))
        {
            return Err(invalid());
        }
    }
    let wide: Vec<_> = r"\\?\".encode_utf16().chain(dos.encode_utf16()).chain([0]).collect();
    if wide.len() > 32_767 { return Err(invalid()); }
    Ok(wide)
}

#[cfg(windows)]
fn move_new_write_through(stage: &Path, target: &Path) -> io::Result<()> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let from = extended_archive_path(stage)?;
    let to = extended_archive_path(target)?;
    // SAFETY: both file paths come from the same existing archive directory,
    // have generated ASCII names, and remain NUL terminated throughout the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn sync_existing(path: &Path, mut sync: impl FnMut(&File) -> io::Result<()>) -> io::Result<()> {
    if !std::fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    #[cfg(windows)]
    let file = windows_read::checked_file(path, true)?;
    #[cfg(not(windows))]
    let file = File::options().read(true).open(path)?;
    sync(&file)?;
    #[cfg(unix)]
    sync(&File::open(
        path.parent().ok_or(io::ErrorKind::InvalidInput)?,
    )?)?;
    Ok(())
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum SyncFault {
    File,
    Directory,
}

#[cfg(test)]
impl SyncFault {
    fn error(self) -> object_store::Error {
        object_store::Error::Generic {
            store: "archive-fault",
            source: io::Error::other(format!("{self:?} sync failed")).into(),
        }
    }
}

#[cfg(all(windows,test))]
mod windows_restart;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn directory_creation_failure_cannot_prime_a_clone()->Result<()> {
        use std::os::unix::fs::MetadataExt;
        for fail_at in [0,1] {
            let workspace=tempfile::tempdir()?;
            let root=workspace.path().join("objects");
            std::fs::create_dir(&root)?;
            let archive=Archive::open(&root)?;
            let retry=archive.clone();
            let expected=[std::fs::metadata(&root)?.ino(),std::fs::metadata(workspace.path())?.ino()];
            let mut call=0;
            let failure=archive.prepare_directory(move |handle|{
                assert!(handle.metadata()?.is_dir());
                assert_eq!(handle.metadata()?.ino(),expected[call]);
                if call==fail_at {return Err(io::Error::other("directory unavailable"))}
                call+=1;
                handle.sync_all()
            }).await;
            assert!(matches!(failure,Err(ArchiveError::Sync(_))));
            assert!(!retry.directory_synced.load(Ordering::Acquire));
            assert_eq!(std::fs::read_dir(&root)?.count(),0);
            let saved=retry.put(b"first").await?;
            assert!(archive.directory_synced.load(Ordering::Acquire));
            archive.prepare_directory(|_|panic!("redundant root barrier")).await?;
            let reopened=Archive::open(&root)?;
            assert!(!reopened.directory_synced.load(Ordering::Acquire));
            assert_eq!(reopened.put(b"first").await?,saved);
            assert!(reopened.directory_synced.load(Ordering::Acquire));
        }
        Ok(())
    }

    #[tokio::test]
    async fn bytes_changed_during_retry_are_not_acknowledged()->Result<()> {
        let root=tempfile::tempdir()?;
        let archive=Archive::open(root.path())?;
        let saved=archive.put(b"original").await?;
        let path=root.path().join(saved.key.as_str());
        let result=archive.put_with_retry_sync(b"original",move |handle|{
            if handle.metadata()?.is_file() {std::fs::write(&path,b"modified")?;}
            handle.sync_all()
        }).await;
        assert!(matches!(result,Err(ArchiveError::Integrity)));
        let reopened=Archive::open(root.path())?;
        assert!(matches!(reopened.read(&saved).await,Err(ArchiveError::Integrity)));
        assert!(matches!(reopened.put(b"original").await,Err(ArchiveError::Integrity)));
        Ok(())
    }

    #[tokio::test]
    async fn failed_create_never_acknowledges_a_reference() -> Result<()> {
        for fault in [SyncFault::File, SyncFault::Directory] {
            let dir = tempfile::tempdir()?;
            let mut archive = Archive::open(dir.path())?;
            let data = b"original";
            let expected = ObjectKey::primary(data);
            archive.inject_failure(&expected, fault);
            assert!(matches!(
                archive.put(data).await,
                Err(ArchiveError::Storage(_))
            ));
            let path = dir.path().join(expected.as_str());
            assert_eq!(path.exists(), matches!(fault, SyncFault::Directory));
            drop(archive);
            let reopened = Archive::open(dir.path())?;
            let object = reopened.put(data).await?;
            assert_eq!(object.key, expected);
            reopened.verify(&object, data).await?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn distinct_objects_sharing_a_stub_key_survive_reopen() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let open = || {
            let mut archive = Archive::open(dir.path()).unwrap();
            archive.test_key = Some(|_| ObjectKey("0".repeat(64)));
            archive
        };
        let archive = open();
        let left = archive.put(b"left").await?;
        let right = archive.put(b"rite").await?;
        assert_ne!(left.key, right.key);
        drop(archive);
        let archive = open();
        for (object, data) in [(left, b"left"), (right, b"rite")] {
            let restored = ObjectRef {
                key: object.key.as_str().parse()?,
                size: object.size,
            };
            archive.verify(&restored, data).await?;
            assert_eq!(archive.put(data).await?, restored);
        }
        Ok(())
    }

    #[tokio::test]
    async fn retry_propagates_file_and_directory_sync_failures() {
        let root = tempfile::tempdir().unwrap();
        let archive = Archive::open(root.path()).unwrap();
        let data = b"unchanged";
        let existing = archive.put(data).await.unwrap();
        for fail_at in 1..=if cfg!(unix) { 2 } else { 1 } {
            let mut calls = 0;
            let result = archive
                .put_with_retry_sync(data, move |handle| {
                    calls += 1;
                    assert_eq!(handle.metadata()?.is_dir(), calls == 2);
                    if calls == fail_at {
                        return Err(io::Error::other("injected sync failure"));
                    }
                    handle.sync_all()
                })
                .await;
            assert!(
                matches!(result, Err(ArchiveError::Sync(e)) if e.to_string() == "injected sync failure")
            );
            archive.verify(&existing, data).await.unwrap();
            assert_eq!(archive.put(data).await.unwrap(), existing);
        }
    }
}
