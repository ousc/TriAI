//! A single, host-authorized file exchange. Publishing a request is the
//! point of no return. Never resend it, even if the reply times out.
use serde::{Deserialize, Serialize};
use std::{
    fs::File, path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};
use triai_daemon::{
    protocol::{Error, Request, Response, MAX_FRAME},
    repository_sync::{OP, Status, identity, task_op},
};

const AUTH: &str = "repository-control.json";
const SESSION: &str = "control-session.json";
const REQUEST: &str = "control-request.json";
const RESPONSE: &str = "control-response.json";
const LOCK: &str = "control-client.lock";
const MAX_SEQUENCE: u64 = 9_007_199_254_740_991;
const LIMIT: usize = MAX_FRAME as usize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authorization { workspace: String, repository: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session { workspace: String, repository: String, nonce: String }

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input { nonce: String, sequence: u64, request: Request }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output { nonce: String, sequence: u64, response: Response }

#[derive(PartialEq, Eq)]
struct Record { bytes: Vec<u8>, stamp: platform::Stamp }

impl Record {
    fn parse<T: serde::de::DeserializeOwned>(&self) -> Result<T, Error> {
        if self.bytes.len() > LIMIT || self.bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(Error::BadFrame);
        }
        serde_json::from_slice(&self.bytes).map_err(|_| Error::BadFrame)
    }
}

pub(super) struct Client {
    dir: platform::Directory,
    grant: Record,
    receipt: Record,
    session: Session,
    stopped: AtomicBool,
    sent: AtomicU64,
}

impl Client {
    pub(super) fn open(root: &Path, workspace: &str) -> Option<Self> {
        let dir = platform::Directory::open(root).ok()?;
        let grant = dir.read(AUTH).ok()??;
        let receipt = dir.read(SESSION).ok()??;
        let auth: Authorization = grant.parse().ok()?;
        let session: Session = receipt.parse().ok()?;
        if !identity(workspace) || !identity(&auth.repository)
            || auth.workspace != workspace || session.workspace != workspace
            || auth.repository != session.repository || !nonce(&session.nonce)
        { return None; }
        let client = Self { dir, grant, receipt, session, stopped: AtomicBool::new(false), sent: AtomicU64::new(0) };
        client.current().then_some(client)
    }

    pub(super) fn repository(&self) -> &str { &self.session.repository }

    pub(super) fn disconnect(&self) { self.stopped.store(true, Ordering::Release); }

    pub(super) fn current(&self) -> bool {
        if self.stopped.load(Ordering::Acquire) { return false; }
        if !self.dir.current() || self.dir.read(AUTH).ok().flatten().as_ref() != Some(&self.grant)
            || self.dir.read(SESSION).ok().flatten().as_ref() != Some(&self.receipt)
        { self.disconnect(); }
        !self.stopped.load(Ordering::Acquire)
    }

    fn check(&self, deadline: Instant) -> Result<(), Error> {
        if !self.current() { return Err(Error::Forbidden); }
        if Instant::now() >= deadline { return Err(Error::Timeout); }
        Ok(())
    }

    fn verify(&self, req: &Request, resp: &Response) -> Result<(), Error> {
        if !req.valid_id() || req.args["workspace"] != self.session.workspace
            || req.args["repository"] != self.session.repository || req.id != resp.id()
            || (req.op != OP && !task_op(&req.op))
        { return Err(Error::BadFrame); }
        if let Response::Success { result, .. } = resp {
            if req.op == OP {
                let status: Status = serde_json::from_value(result.clone()).map_err(|_| Error::BadFrame)?;
                status.check(&self.session.workspace, self.repository())?;
            } else {
                super::validate_task_reply(&req.op, &req.args, result)?;
            }
        }
        Ok(())
    }

    fn next(&self, previous: Option<&Record>, reply: Option<&Record>) -> Result<u64, Error> {
        let old = previous.map(Record::parse::<Input>).transpose()?;
        let answer = reply.map(Record::parse::<Output>).transpose()?;
        let same = |key: &str| key == self.session.nonce;
        let last = match (old.filter(|i| same(&i.nonce)), answer.filter(|o| same(&o.nonce))) {
            (None, None) => 0,
            (Some(i), Some(o)) if i.sequence == o.sequence && i.sequence > 0 => {
                self.verify(&i.request, &o.response)?;
                i.sequence
            }
            // Unknown execution status. A fresh client must not write over it.
            _ => return Err(Error::Busy),
        };
        if last < self.sent.load(Ordering::Acquire) || last >= MAX_SEQUENCE {
            return Err(Error::BadProtocol);
        }
        Ok(last + 1)
    }

    pub(super) fn call(&self, request: Request) -> Result<Response, Error> {
        if !request.valid_id() || request.args["workspace"] != self.session.workspace
            || request.args["repository"] != self.session.repository
            || !(request.op == OP || task_op(&request.op))
        { return Err(Error::Forbidden); }
        let deadline = Instant::now() + Duration::from_secs(30);
        self.check(deadline)?;
        let _lock = self.dir.lock()?;
        let previous = self.dir.read(REQUEST)?;
        let reply = self.dir.read(RESPONSE)?;
        let sequence = self.next(previous.as_ref(), reply.as_ref())?;
        let input = Input { nonce: self.session.nonce.clone(), sequence, request };
        let bytes = serde_json::to_vec(&input).map_err(|_| Error::BadFrame)?;
        if bytes.len() > LIMIT { return Err(Error::BadFrame); }
        let tmp = format!(".control-{}-{}-{sequence}", std::process::id(), input.nonce);
        self.dir.publish(&tmp, &bytes, || {
            if self.dir.read(REQUEST)? != previous || self.dir.read(RESPONSE)? != reply {
                return Err(Error::Busy);
            }
            self.check(deadline)
        })?;
        self.sent.store(sequence, Ordering::Release);
        let posted = self.dir.read(REQUEST)?.ok_or(Error::BadFrame)?;
        if posted.bytes != bytes { return Err(Error::BadFrame); }
        loop {
            self.check(deadline)?;
            let fresh = self.dir.read(RESPONSE)?;
            if fresh != reply {
                let response: Output = fresh.ok_or(Error::BadFrame)?.parse()?;
                if response.nonce != input.nonce || response.sequence != sequence
                    || self.dir.read(REQUEST)?.as_ref() != Some(&posted)
                { return Err(Error::BadFrame); }
                self.verify(&input.request, &response.response)?;
                self.check(deadline)?;
                return Ok(response.response);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

fn nonce(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::{
        fs::{AtFlags, FileType, FlockOperation, Mode, OFlags, flock, open, openat, renameat,
             statat, unlinkat},
        io::Errno, process::geteuid,
    };
    use std::{io::{Read, Write}, os::unix::fs::MetadataExt, path::Component};

    pub(super) type Stamp = (u64, u64, i64, i64, u64);

    pub(super) struct Directory { path: PathBuf, handle: File }

    fn flags() -> OFlags {
        OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY
    }

    fn stamp(file: &File) -> Result<Stamp, Error> {
        let m = file.metadata().map_err(|_| Error::Forbidden)?;
        if !m.is_file() || m.nlink() != 1 || m.uid() != geteuid().as_raw()
            || !matches!(m.mode() & 0o7777, 0o600 | 0o400) || m.len() > LIMIT as u64
        { return Err(Error::Forbidden); }
        Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
    }

    impl Directory {
        pub(super) fn open(path: &Path) -> Result<Self, Error> {
            let tail = path.to_str().and_then(|s| s.strip_prefix('/')).ok_or(Error::Forbidden)?;
            if tail.split('/').any(|s| matches!(s, "" | "." | "..")) { return Err(Error::Forbidden); }
            let mode = flags() | OFlags::DIRECTORY | OFlags::RDONLY;
            let mut dir = File::from(open("/", mode, Mode::empty()).map_err(|_| Error::Forbidden)?);
            for part in path.components().skip(1) {
                let Component::Normal(name) = part else { return Err(Error::Forbidden) };
                dir = File::from(openat(&dir, name, mode, Mode::empty()).map_err(|_| Error::Forbidden)?);
                let m = dir.metadata().map_err(|_| Error::Forbidden)?;
                if (m.uid() != geteuid().as_raw() && m.uid() != 0)
                    || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
                { return Err(Error::Forbidden); }
            }
            let m = dir.metadata().map_err(|_| Error::Forbidden)?;
            if m.uid() != geteuid().as_raw() || m.mode() & 0o7777 != 0o700 { return Err(Error::Forbidden); }
            Ok(Self { path: path.into(), handle: dir })
        }

        pub(super) fn current(&self) -> bool {
            let Ok(new) = Self::open(&self.path) else { return false };
            matches!((new.handle.metadata(), self.handle.metadata()),
                (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
        }

        fn same(&self, name: &str, id: Stamp) -> bool {
            #[cfg(target_os="macos")]
            {
                let Ok(mut entries) = rustix::fs::Dir::read_from(&self.handle) else { return false };
                if !entries.any(|e| e.is_ok_and(|entry| entry.file_name().to_bytes() == name.as_bytes())) {
                    return false;
                }
            }
            statat(&self.handle, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s|
                FileType::from_raw_mode(s.st_mode) == FileType::RegularFile
                && s.st_dev as u64 == id.0 && s.st_ino as u64 == id.1)
        }

        pub(super) fn read(&self, name: &str) -> Result<Option<Record>, Error> {
            match statat(&self.handle, name, AtFlags::SYMLINK_NOFOLLOW) {
                Err(Errno::NOENT) => return Ok(None),
                Ok(s) if FileType::from_raw_mode(s.st_mode) == FileType::RegularFile => {}
                _ => return Err(Error::Forbidden),
            }
            let file = File::from(openat(&self.handle, name, flags() | OFlags::RDONLY, Mode::empty())
                .map_err(|_| Error::Forbidden)?);
            let id = stamp(&file)?;
            let mut bytes = Vec::with_capacity(id.4 as usize);
            (&file).take(id.4 + 1).read_to_end(&mut bytes).map_err(|_| Error::Forbidden)?;
            if id.4 != bytes.len() as u64 || stamp(&file)? != id || !self.same(name, id) {
                return Err(Error::Forbidden);
            }
            Ok(Some(Record { stamp: id, bytes }))
        }

        pub(super) fn lock(&self) -> Result<File, Error> {
            let file = File::from(openat(&self.handle, LOCK, flags() | OFlags::CREATE | OFlags::RDONLY,
                Mode::from_raw_mode(0o600)).map_err(|_| Error::Forbidden)?);
            flock(&file, FlockOperation::NonBlockingLockExclusive)
                .map_err(|e| if e == Errno::AGAIN { Error::Busy } else { Error::Forbidden })?;
            let id = stamp(&file)?;
            if id.4 != 0 || !self.same(LOCK, id) { return Err(Error::Forbidden); }
            Ok(file)
        }

        pub(super) fn publish(&self, name: &str, bytes: &[u8], check: impl Fn() -> Result<(), Error>)
            -> Result<(), Error>
        {
            let mut file = File::from(openat(&self.handle, name,
                flags() | OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY,
                Mode::from_raw_mode(0o600)).map_err(|_| Error::Forbidden)?);
            let id = stamp(&file)?;
            let result = (|| {
                file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| Error::Internal)?;
                check()?;
                if !self.same(name, id) || self.read(name)?.is_none_or(|r| r.bytes != bytes) {
                    return Err(Error::Forbidden);
                }
                renameat(&self.handle, name, &self.handle, REQUEST).map_err(|_| Error::Internal)?;
                self.handle.sync_all().map_err(|_| Error::Internal)
            })();
            if result.is_err() && self.same(name, id) {
                let _ = unlinkat(&self.handle, name, AtFlags::empty());
            }
            result
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        io::{ErrorKind, Write},
        os::windows::{ffi::OsStrExt, fs::MetadataExt, io::{AsRawHandle, FromRawHandle}},
        ptr::null_mut,
    };
    use triai_daemon::windows_policy::{pin_parent, private_stamped, security::Private};
    pub(super) use triai_daemon::windows_policy::Stamp;
    use windows_sys::Win32::{
        Foundation::{ERROR_SHARING_VIOLATION, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_ID_INFO, FileIdInfo,
            FILE_FLAG_WRITE_THROUGH, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_STANDARD_INFO,
            FileStandardInfo, GetFileInformationByHandleEx, MOVEFILE_REPLACE_EXISTING,
            MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_ALWAYS,
        },
    };

    type Id = (u64, [u8; 16]);
    pub(super) struct Directory { path: PathBuf, _pins: Vec<File>, id: Id }

    fn identity_of(pins: &[File]) -> Result<Id, Error> {
        let file = pins.last().ok_or(Error::Forbidden)?;
        let mut id = FILE_ID_INFO::default();
        // SAFETY: the pinned leaf stays open; the buffer exactly matches FileIdInfo.
        if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo,
            (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) } == 0
            || id.FileId.Identifier == [0; 16] { return Err(Error::Forbidden); }
        Ok((id.VolumeSerialNumber, id.FileId.Identifier))
    }

    fn wide(path: &Path) -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() }

    impl Directory {
        pub(super) fn open(root: &Path) -> Result<Self, Error> {
            let pins = pin_parent(root)?;
            let text = root.to_str().ok_or(Error::Forbidden)?;
            let path = PathBuf::from(format!(r"\\?\{}", text.strip_prefix(r"\\?\").unwrap_or(text)));
            Ok(Self { path, id: identity_of(&pins)?, _pins: pins })
        }

        pub(super) fn current(&self) -> bool {
            pin_parent(&self.path).and_then(|pins| identity_of(&pins)) == Ok(self.id)
        }

        pub(super) fn read(&self, name: &str) -> Result<Option<Record>, Error> {
            let path = self.path.join(name);
            match path.symlink_metadata() {
                Ok(m) if m.is_file() && m.len() <= LIMIT as u64
                    && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                _ => return Err(Error::Forbidden),
            }
            let (bytes, stamp) = private_stamped(&path)?;
            if bytes.len() > LIMIT { return Err(Error::Forbidden); }
            Ok(Some(Record { stamp, bytes }))
        }

        fn exclusive(&self, name: &str, lock: bool) -> Result<File, Error> {
            let private = Private::new()?;
            let attr = private.attributes();
            let path = wide(&self.path.join(name));
            // SAFETY: the pinned local directory, UTF-16 name and private descriptor
            // outlive the call. No write, delete or read sharing on this handle.
            let raw = unsafe { CreateFileW(path.as_ptr(), FILE_GENERIC_READ | FILE_GENERIC_WRITE, 0,
                &attr, if lock { OPEN_ALWAYS } else { CREATE_NEW },
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH, null_mut()) };
            if raw == INVALID_HANDLE_VALUE {
                let code = std::io::Error::last_os_error().raw_os_error();
                return Err(if code == Some(ERROR_SHARING_VIOLATION as i32) { Error::Busy } else { Error::Forbidden });
            }
            // SAFETY: CreateFileW transferred exactly one handle.
            let file = unsafe { File::from_raw_handle(raw) };
            let m = file.metadata().map_err(|_| Error::Forbidden)?;
            let mut info = FILE_STANDARD_INFO::default();
            // SAFETY: the output storage matches FileStandardInfo's required layout.
            if !m.is_file() || m.len() != 0 || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                || unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo,
                    (&raw mut info).cast(), size_of::<FILE_STANDARD_INFO>() as u32) } == 0
                || info.NumberOfLinks != 1 || info.DeletePending || info.Directory
            { return Err(Error::Forbidden); }
            private.check(&file)?;
            Ok(file)
        }

        pub(super) fn lock(&self) -> Result<File, Error> { self.exclusive(LOCK, true) }

        pub(super) fn publish(&self, name: &str, bytes: &[u8], check: impl Fn() -> Result<(), Error>)
            -> Result<(), Error>
        {
            let mut file = self.exclusive(name, false)?;
            let path = self.path.join(name);
            file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| Error::Internal)?;
            drop(file);
            let record = self.read(name)?.ok_or(Error::Forbidden)?;
            if record.bytes != bytes { return Err(Error::Forbidden); }
            let result = self.move_request(name, &record, check);
            if result.is_err() && self.current() && self.read(name).ok().flatten().as_ref() == Some(&record) {
                let _ = std::fs::remove_file(path);
            }
            result
        }

        fn move_request(&self, name: &str, record: &Record, check: impl Fn() -> Result<(), Error>)
            -> Result<(), Error>
        {
            let source = wide(&self.path.join(name));
            let destination = wide(&self.path.join(REQUEST));
            for _ in 0..10 {
                check()?;
                if self.read(name)?.as_ref() != Some(record) { return Err(Error::Forbidden); }
                // SAFETY: these are terminated fixed local names in the same pinned
                // directory. A prior reader can transiently disallow deletion.
                if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } != 0 { return Ok(()); }
                if std::io::Error::last_os_error().raw_os_error() != Some(ERROR_SHARING_VIOLATION as i32) {
                    return Err(Error::Internal);
                }
                // Only a failed rename can be retried, never an issued command.
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(Error::Busy)
        }
    }
}
