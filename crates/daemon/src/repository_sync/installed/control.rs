//! Owner-only control of one explicitly approved repository. One outstanding
//! request per session. A crash between mutation and receipt is indeterminate:
//! a new daemon chooses a new nonce and never retries the old request.
use super::super::{fleet::{DesktopHandle, Fleet}, identity, task_op, OP};
use crate::protocol::{Error, MAX_FRAME, Request, Response};
use serde::{Deserialize, de::{Error as _, MapAccess, Visitor}};
use serde_json::{json, value::RawValue};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet, fmt, fs::File, io::Write, path::Path,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    thread::{self, JoinHandle}, time::Duration,
};

const GRANT: &str = "repository-control.json";
const SESSION: &str = "control-session.json";
const REQUEST: &str = "control-request.json";
const RESPONSE: &str = "control-response.json";
const LAST: u64 = (1 << 53) - 1;
const DENY: Error = Error::Forbidden;
type Result<T> = std::result::Result<T, Error>;
type Live = Arc<dyn Fn() -> Result<()> + Send + Sync>;
type Record = (Vec<u8>, platform::Stamp);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant { workspace: String, repository: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message { nonce: String, sequence: u64, request: Request }

// Request.args normally decodes into Value, which loses duplicate keys.
// No control action takes an array, and the deepest mapping is selection.
struct Object(u8);
impl<'de> Visitor<'de> for Object {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("a control object") }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
        let mut seen = BTreeSet::new();
        while let Some((key, value)) = map.next_entry::<String, &'de RawValue>()? {
            if seen.len() >= 16 || !seen.insert(key) {
                return Err(A::Error::custom("invalid control fields"));
            }
            let text = value.get();
            if text.starts_with('[') || (text.starts_with('{')
                && (self.0 >= 4 || object(text.as_bytes(), self.0 + 1).is_err()))
            {
                return Err(A::Error::custom("invalid control object"));
            }
        }
        Ok(())
    }
}

fn object(bytes: &[u8], level: u8) -> Result<()> {
    use serde::Deserializer;
    let mut input = serde_json::Deserializer::from_slice(bytes);
    (&mut input).deserialize_map(Object(level)).map_err(|_| Error::BadFrame)?;
    input.end().map_err(|_| Error::BadFrame)
}

fn token() -> Result<String> {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    {
        use std::io::Read;
        File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes))
            .map_err(|_| Error::Internal)?;
    }
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(handle: *mut std::ffi::c_void, out: *mut u8, len: u32, flags: u32) -> i32;
        }
        // SAFETY: the system-preferred RNG writes to a 32-byte local buffer.
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 32, 2) } != 0 {
            return Err(Error::Internal);
        }
    }
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(crate) struct Control {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Drop for Control {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

struct Mailbox {
    root: platform::Root,
    approval: Record,
    session: Record,
    nonce: String,
    scope: Grant,
    stop: Arc<AtomicBool>,
    live: Live,
}
impl Drop for Mailbox {
    fn drop(&mut self) {
        if self.root.read(SESSION).is_ok_and(|v| v.as_ref() == Some(&self.session)) {
            self.root.remove(SESSION);
        }
    }
}

impl Mailbox {
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) { return Err(DENY); }
        (self.live)()?;
        if self.root.read(GRANT)?.as_ref() != Some(&self.approval)
            || self.root.read(SESSION)?.as_ref() != Some(&self.session)
        { return Err(DENY); }
        Ok(())
    }

    fn serve(&self, handle: DesktopHandle) -> Result<()> {
        let mut last = 0u64;
        let mut prior = None;
        while last < LAST {
            self.check()?;
            // Replacement may race an idle poll of the previous receipt's
            // request. Only resample before reserving a sequence. The live
            // check during dispatch never retries or substitutes another file.
            let request = self.root.read(REQUEST).or_else(|_| {
                self.check()?;
                self.root.read(REQUEST)
            })?;
            if let Some(record) = request {
                if prior.as_ref() != Some(&record.1) {
                    object(&record.0, 1)?;
                    let msg: Message = serde_json::from_slice(&record.0).map_err(|_| Error::BadFrame)?;
                    if msg.nonce == self.nonce {
                        if msg.sequence != last + 1 || !msg.request.valid_id() {
                            return Err(Error::BadFrame);
                        }
                        // Consume even denied operations. A persistence or
                        // liveness failure terminates this nonce, never retries.
                        last = msg.sequence;
                        self.dispatch(&handle, msg.request, last, &record)?;
                    }
                    prior = Some(record.1);
                }
            }
            thread::park_timeout(Duration::from_millis(100));
        }
        Ok(())
    }

    fn dispatch(&self, handle: &DesktopHandle, request: Request, sequence: u64, record: &Record)
        -> Result<()>
    {
        let live = || {
            self.check()?;
            if self.root.read(REQUEST)?.as_ref() != Some(record) { return Err(DENY); }
            Ok(())
        };
        live()?;
        let expected = self.root.read(RESPONSE)?;
        let result = if (request.op == OP || task_op(&request.op))
            && request.args.is_object()
            && request.args["workspace"] == self.scope.workspace
            && request.args["repository"] == self.scope.repository
        {
            handle.dispatch(&request, &live)
        } else { Err(DENY) };
        let response = result.unwrap_or_else(|error| Response::Failure { id: request.id.clone(), error });
        if response.id() != request.id { return Err(Error::BadFrame); }
        let data = serde_json::to_vec(&json!({
            "nonce":self.nonce, "sequence":sequence, "response":response
        })).map_err(|_| Error::Internal)?;
        self.root.write(RESPONSE, &data, &|| {
            live()?;
            if self.root.read(RESPONSE)? != expected { return Err(DENY); }
            Ok(())
        })
    }
}

pub(crate) fn serve(root: &Path, workspace: &str, fleet: &Fleet, live: Live) -> Result<Option<Control>> {
    if !super::present(&root.join(GRANT))? { return Ok(None); }
    let root = platform::Root::pin(root)?;
    let approval = root.read(GRANT)?.ok_or(DENY)?;
    object(&approval.0, 1)?;
    let scope: Grant = serde_json::from_slice(&approval.0).map_err(|_| DENY)?;
    if scope.workspace != workspace || !identity(workspace) || !identity(&scope.repository) {
        return Err(DENY);
    }
    live()?;
    let handle = fleet.desktop_handle(&scope.repository)?;
    let nonce = token()?;
    let data = serde_json::to_vec(&json!({
        "nonce":nonce, "workspace":workspace, "repository":scope.repository
    })).map_err(|_| Error::Internal)?;
    let old = root.read(SESSION)?;
    root.write(SESSION, &data, &|| {
        live()?;
        if root.read(GRANT)?.as_ref() != Some(&approval) || root.read(SESSION)? != old {
            return Err(DENY);
        }
        Ok(())
    })?;
    let session = root.read(SESSION)?.ok_or(DENY)?;
    if session.0 != data { return Err(DENY); }
    let stop = Arc::new(AtomicBool::new(false));
    let mailbox = Mailbox { root, approval, session, nonce, scope, stop: stop.clone(), live };
    mailbox.check()?;
    let worker = thread::Builder::new().name("triai-local-control".into())
        .spawn(move || { let _ = mailbox.serve(handle); }).map_err(|_| Error::Internal)?;
    Ok(Some(Control { stop, worker: Some(worker) }))
}

fn flush(mut file: File, bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME as usize { return Err(Error::BadFrame); }
    file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|_| Error::Internal)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::{fs::{AtFlags, FileType, Mode, OFlags, open, openat, renameat, statat, unlinkat},
                 io::Errno, process::geteuid};
    use std::{io::Read, os::unix::fs::MetadataExt, path::{Component, PathBuf}};

    pub(super) type Stamp = (u64, u64, i64, i64, u64);
    pub(super) struct Root { dir: File, path: PathBuf }
    impl Root {
        pub(super) fn pin(path: &Path) -> Result<Self> {
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            if !path.is_absolute() { return Err(DENY); }
            let mut dir = File::from(open("/", flags, Mode::empty()).map_err(|_| DENY)?);
            for part in path.components().skip(1) {
                let Component::Normal(name) = part else { return Err(DENY) };
                dir = File::from(openat(&dir, name, flags, Mode::empty()).map_err(|_| DENY)?);
                let m = dir.metadata().map_err(|_| DENY)?;
                if (m.uid() != geteuid().as_raw() && m.uid() != 0)
                    || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
                { return Err(DENY); }
            }
            let root = Self { dir, path: path.to_owned() };
            root.check()?;
            Ok(root)
        }
        fn check(&self) -> Result<()> {
            let m = self.dir.metadata().map_err(|_| DENY)?;
            if m.uid() != geteuid().as_raw() || m.mode() & 0o7777 != 0o700
                || super::super::directory(&self.path)? != (m.dev(), m.ino())
            { return Err(DENY); }
            Ok(())
        }
        pub(super) fn read(&self, name: &str) -> Result<Option<Record>> {
            self.check()?;
            match statat(&self.dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                Err(Errno::NOENT) => return Ok(None),
                Ok(s) if FileType::from_raw_mode(s.st_mode) == FileType::RegularFile => (),
                _ => return Err(DENY),
            }
            let file = match openat(&self.dir, name, OFlags::RDONLY | OFlags::CLOEXEC
                | OFlags::NOFOLLOW | OFlags::NONBLOCK, Mode::empty()) {
                Ok(fd) => File::from(fd),
                Err(_) => return Err(DENY),
            };
            #[cfg(target_os = "macos")]
            {
                let mut entries = rustix::fs::Dir::read_from(&self.dir).map_err(|_| DENY)?;
                if !entries.any(|entry| entry.is_ok_and(|e| e.file_name().to_bytes() == name.as_bytes())) {
                    return Err(DENY);
                }
            }
            let stamp = |m: std::fs::Metadata| -> Result<Stamp> {
                if !m.is_file() || m.uid() != geteuid().as_raw() || m.nlink() != 1
                    || !matches!(m.mode() & 0o7777, 0o400 | 0o600)
                    || !(1..=u64::from(MAX_FRAME)).contains(&m.len())
                { return Err(DENY); }
                Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
            };
            let before = stamp(file.metadata().map_err(|_| DENY)?)?;
            let mut bytes = Vec::new();
            (&file).take(before.4 + 1).read_to_end(&mut bytes).map_err(|_| DENY)?;
            if bytes.len() as u64 != before.4 || stamp(file.metadata().map_err(|_| DENY)?)? != before
                || stamp(self.path.join(name).symlink_metadata().map_err(|_| DENY)?)? != before
            { return Err(DENY); }
            self.check()?;
            Ok(Some((bytes, before)))
        }
        pub(super) fn remove(&self, name: &str) {
            let _ = unlinkat(&self.dir, name, AtFlags::empty());
        }
        pub(super) fn write(&self, name: &str, bytes: &[u8], check: &dyn Fn() -> Result<()>) -> Result<()> {
            self.check()?;
            let tmp = format!(".control-{}", token()?);
            let file = openat(&self.dir, tmp.as_str(), OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL
                | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::RUSR | Mode::WUSR).map_err(|_| DENY)?;
            let result = (|| {
                flush(File::from(file), bytes)?;
                if self.read(&tmp)?.is_none_or(|record| record.0 != bytes) { return Err(DENY); }
                check()?;
                renameat(&self.dir, tmp.as_str(), &self.dir, name).map_err(|_| Error::Internal)?;
                self.dir.sync_all().map_err(|_| Error::Internal)
            })();
            if result.is_err() { self.remove(&tmp); }
            result
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::windows_policy::{pin_parent, private_stamped, security::Private};
    use std::{io, os::windows::{ffi::OsStrExt, io::FromRawHandle}, path::PathBuf, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{ERROR_SHARING_VIOLATION, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_GENERIC_WRITE, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        },
    };

    pub(super) type Stamp = crate::windows_policy::Stamp;
    pub(super) struct Root { path: PathBuf, id: super::super::Id, _pins: Vec<File> }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    impl Root {
        pub(super) fn pin(path: &Path) -> Result<Self> {
            let pins = pin_parent(path)?;
            let id = super::super::directory(path)?;
            Ok(Self { path: path.to_owned(), id, _pins: pins })
        }
        fn check(&self) -> Result<()> {
            if super::super::directory(&self.path)? != self.id { return Err(DENY); }
            Private::new()?.check(self._pins.last().ok_or(DENY)?)
        }
        pub(super) fn read(&self, name: &str) -> Result<Option<Record>> {
            self.check()?;
            let path = self.path.join(name);
            if !super::super::present(&path)? { return Ok(None); }
            let record = private_stamped(&path)?;
            if record.0.is_empty() || record.0.len() > MAX_FRAME as usize { return Err(DENY); }
            self.check()?;
            Ok(Some(record))
        }
        pub(super) fn remove(&self, name: &str) {
            if self.check().is_ok() { let _ = std::fs::remove_file(self.path.join(name)); }
        }
        pub(super) fn write(&self, name: &str, bytes: &[u8], check: &dyn Fn() -> Result<()>) -> Result<()> {
            self.check()?;
            let tmp = format!(".control-{}", token()?);
            let from = wide(&self.path.join(&tmp));
            let to = wide(&self.path.join(name));
            let acl = Private::new()?;
            // SAFETY: paths and descriptor remain live, exclusively create a
            // private file in the pinned directory and never follow a link.
            let handle = unsafe {
                CreateFileW(from.as_ptr(), FILE_GENERIC_WRITE, 0, &acl.attributes(), CREATE_NEW,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, null_mut())
            };
            if handle == INVALID_HANDLE_VALUE { return Err(DENY); }
            // SAFETY: CreateFileW transferred this new handle to the caller.
            let file = unsafe { File::from_raw_handle(handle) };
            let result = (|| {
                flush(file, bytes)?;
                for _ in 0..25 {
                    if self.read(&tmp)?.is_none_or(|record| record.0 != bytes) { return Err(DENY); }
                    check()?;
                    // A client may be finishing a bounded private read. Only
                    // retry the atomic rename, never the dispatched operation.
                    // SAFETY: both buffers are live terminated fixed paths.
                    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(),
                        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } != 0 { return Ok(()); }
                    if io::Error::last_os_error().raw_os_error() != Some(ERROR_SHARING_VIOLATION as i32) {
                        return Err(Error::Internal);
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(Error::Busy)
            })();
            if result.is_err() { self.remove(&tmp); }
            result
        }
    }
}
