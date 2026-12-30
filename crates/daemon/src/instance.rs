//! Single writer for an existing local store directory on Linux and macOS.
//!
//! Acquire before opening the database and retain until all writes stop. The
//! flock is attached to the directory inode, not a replaceable PID file. A
//! crash releases the kernel lock even though a socket name may survive.
//! Peer identity authenticates the OS account only, never a workspace role.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use rustix::{
    fs::{FlockOperation, Mode, OFlags, fcntl_setfl, flock, open},
    io::{Errno, FdFlags, fcntl_setfd},
    net::{AddressFamily, SocketAddrUnix, SocketType, connect, socket},
    process::geteuid,
};
use std::{
    fs::{self, File, Metadata},
    io::{self, ErrorKind},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
};
#[cfg(any(target_os = "linux", test))]
use std::{fs::Permissions, os::unix::fs::PermissionsExt};

const RUN: &str = ".triai-ipc";
const ENDPOINT: &str = "local.sock";

#[cfg(target_os = "macos")]
mod darwin;

fn permission_denied() -> io::Error {
    ErrorKind::PermissionDenied.into()
}

fn check_owner(uid: u32) -> io::Result<()> {
    if uid != geteuid().as_raw() {
        return Err(permission_denied());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    Ok(rustix::net::sockopt::socket_peercred(stream)?.uid.as_raw())
}

#[cfg(target_os = "macos")]
fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let (mut uid, mut gid): (libc::uid_t, libc::gid_t) = (0, 0);
    // SAFETY: Both writable locals outlive
    // the call, and borrowing the UnixStream keeps its descriptor alive.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

#[derive(Debug)]
pub struct Peer {
    stream: UnixStream,
    uid: u32,
}

impl Peer {
    fn authenticate(stream: UnixStream) -> io::Result<Self> {
        let uid = peer_uid(&stream)?;
        // A disconnect while replying must produce EPIPE, not terminate a host
        // which has a default SIGPIPE handler. Never change process signals.
        #[cfg(target_os = "macos")]
        rustix::net::sockopt::set_socket_nosigpipe(&stream, true)?;
        Self::verify_account(stream, uid)
    }

    // Only authenticate() supplies this value in production. Keep the
    // account check private and independent of any client frame.
    fn verify_account(stream: UnixStream, uid: u32) -> io::Result<Self> {
        check_owner(uid)?;
        Ok(Self { stream, uid })
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }

    pub fn into_stream(self) -> UnixStream {
        self.stream
    }
}

fn directory(root: &Path) -> io::Result<(PathBuf, File)> {
    let path = root.canonicalize()?;
    let fd = open(
        &path,
        OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY,
        Mode::empty(),
    )?;
    let file = File::from(fd);
    let meta = file.metadata()?;
    check_owner(meta.uid())?;
    if meta.mode() & 0o022 != 0 {
        return Err(permission_denied());
    }
    Ok((path, file))
}

fn endpoint(root: &Path, create: bool) -> io::Result<PathBuf> {
    let run = root.join(RUN);
    #[cfg(target_os = "macos")]
    let name = darwin::endpoint_name(&run)?;
    #[cfg(not(target_os = "macos"))]
    let name = ENDPOINT;
    if create {
        match fs::DirBuilder::new().mode(0o700).create(&run) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            other => other?,
        }
    }
    let meta = fs::symlink_metadata(&run)?;
    check_owner(meta.uid())?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 {
        return Err(permission_denied());
    }
    Ok(run.join(name))
}

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let meta: Metadata = fs::symlink_metadata(path)?;
    check_owner(meta.uid())?;
    if !meta.file_type().is_socket() || meta.nlink() != 1 {
        return Err(permission_denied());
    }
    Ok((meta.dev(), meta.ino()))
}

#[cfg(target_os = "linux")]
fn remove_if_same(path: &Path, expected: (u64, u64)) -> io::Result<()> {
    if identity(path)? != expected {
        return Err(permission_denied());
    }
    fs::remove_file(path)
}

/// A second implementation might already be listening without our flock.
/// A busy backlog, permission failure, or ambiguous error is not proof of
/// staleness. Never block startup waiting on the old listener's backlog.
fn remove_stale(path: &Path, remove: impl FnOnce((u64, u64)) -> io::Result<()>) -> io::Result<()> {
    let old = match identity(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    let probe = socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    fcntl_setfd(&probe, FdFlags::CLOEXEC)?;
    fcntl_setfl(&probe, OFlags::NONBLOCK)?;
    match connect(&probe, &SocketAddrUnix::new(path)?) {
        Err(Errno::CONNREFUSED) => remove(old),
        _ => Err(ErrorKind::AddrInUse.into()),
    }
}

// A concurrent fork can retain the open file description until exec, even
// with CLOEXEC. Release the flock explicitly on every post-lock error and
// after the listener closes, without waiting for that unrelated descriptor.
#[derive(Debug)]
struct WriterLock {
    file: File,
    owner: u32,
}

impl Drop for WriterLock {
    fn drop(&mut self) {
        if self.owner == std::process::id() {
            let _ = flock(&self.file, FlockOperation::Unlock);
        }
    }
}

#[derive(Debug)]
pub struct Instance {
    root: PathBuf,
    endpoint: PathBuf,
    socket: (u64, u64),
    listener: UnixListener,
    #[cfg(target_os = "macos")]
    run: darwin::Run,
    // Drop after the listener. Never unlink or replace the locked inode.
    lock: WriterLock,
}

impl Instance {
    pub fn acquire(root: impl AsRef<Path>) -> io::Result<Self> {
        let (root, lock) = directory(root.as_ref())?;
        match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Err(Errno::WOULDBLOCK) => return Err(ErrorKind::AddrInUse.into()),
            other => other?,
        }
        let lock = WriterLock { file: lock, owner: std::process::id() };
        let endpoint = endpoint(&root, true)?;
        #[cfg(target_os = "macos")]
        let run = darwin::Run::open(&lock.file, &endpoint)?;
        #[cfg(target_os = "macos")]
        remove_stale(&endpoint, |old| run.remove(old))?;
        #[cfg(target_os = "linux")]
        remove_stale(&endpoint, |old| remove_if_same(&endpoint, old))?;
        let listener = UnixListener::bind(&endpoint)?;
        let socket = identity(&endpoint)?;
        let instance = Self {
            root,
            endpoint,
            socket,
            listener,
            #[cfg(target_os = "macos")]
            run,
            lock,
        };
        #[cfg(target_os = "linux")]
        fs::set_permissions(&instance.endpoint, Permissions::from_mode(0o600))?;
        #[cfg(target_os = "macos")]
        instance.run.secure(&instance.endpoint, socket)?;
        Ok(instance)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn endpoint(&self) -> &Path {
        &self.endpoint
    }

    pub fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        self.listener.set_nonblocking(enabled)
    }

    pub fn accept(&self) -> io::Result<Peer> {
        let peer = Peer::authenticate(self.listener.accept()?.0)?;
        #[cfg(target_os = "macos")]
        self.run.verify(&self.endpoint, self.socket)?;
        Ok(peer)
    }

    /// Clients also check the server account before sending any data.
    pub fn connect(root: impl AsRef<Path>) -> io::Result<Peer> {
        let (root, _dir) = directory(root.as_ref())?;
        let endpoint = endpoint(&root, false)?;
        #[cfg(target_os = "linux")]
        {
            identity(&endpoint)?;
            Peer::authenticate(UnixStream::connect(endpoint)?)
        }
        #[cfg(target_os = "macos")]
        {
            let run = darwin::Run::open(&_dir, &endpoint)?;
            let socket = identity(&endpoint)?;
            run.verify(&endpoint, socket)?;
            let peer = Peer::authenticate(UnixStream::connect(&endpoint)?)?;
            run.verify(&endpoint, socket)?;
            Ok(peer)
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if self.lock.owner != std::process::id() { return; }
        #[cfg(target_os = "linux")]
        let _ = remove_if_same(&self.endpoint, self.socket);
        #[cfg(target_os = "macos")]
        let _ = self.run.remove(self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::symlink,
        process::{self, Command},
        sync::{
            Arc, Barrier,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
    };

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "ti-{}-{}",
                process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn inherited_descriptor_does_not_outlive_writer_lease() {
        let temp = Temp::new();
        let service = Instance::acquire(&temp.0).unwrap();
        // Like a fork before exec, try_clone keeps the same file description.
        let inherited = service.lock.file.try_clone().unwrap();
        assert_eq!(Instance::acquire(&temp.0).unwrap_err().kind(), ErrorKind::AddrInUse);
        let path = service.endpoint().to_owned();
        drop(service);
        fs::write(&path, b"untouched").unwrap();
        assert_eq!(Instance::acquire(&temp.0).unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&path).unwrap(), b"untouched");
        fs::remove_file(path).unwrap();
        let restarted = Instance::acquire(&temp.0).unwrap();
        drop(inherited);
        assert_eq!(Instance::acquire(&temp.0).unwrap_err().kind(), ErrorKind::AddrInUse);
        drop(restarted);
    }

    #[test]
    fn canonical_aliases_compete_for_one_writer() {
        let temp = Temp::new();
        let alias = temp.0.join("alias");
        symlink(&temp.0, &alias).unwrap();
        let start = Arc::new(Barrier::new(2));
        let workers = [temp.0.clone(), alias].map(|path| {
            let start = Arc::clone(&start);
            thread::spawn(move || {
                start.wait();
                Instance::acquire(path)
            })
        });
        let mut held = Vec::new();
        for worker in workers {
            match worker.join().unwrap() {
                Ok(instance) => held.push(instance),
                Err(e) => assert_eq!(e.kind(), ErrorKind::AddrInUse),
            }
        }
        assert_eq!(held.len(), 1);
        let listener = &held[0];
        assert_eq!(listener.root(), temp.0.canonicalize().unwrap());
        assert_eq!(
            fs::metadata(listener.endpoint()).unwrap().mode() & 0o777,
            0o600
        );
        let client = Instance::connect(&temp.0).unwrap();
        let server = listener.accept().unwrap();
        assert_eq!(client.uid(), geteuid().as_raw());
        assert_eq!(server.uid(), client.uid());
        let path = listener.endpoint().to_owned();
        drop(held);
        assert!(!path.exists());
    }

    #[test]
    fn simulated_mismatched_credentials_close_the_connection() {
        use std::io::Read;
        let (stream, mut peer) = UnixStream::pair().unwrap();
        let uid = peer_uid(&stream).unwrap();
        assert_eq!(uid, geteuid().as_raw());
        let denied = Peer::verify_account(stream, uid.wrapping_add(1)).unwrap_err();
        assert_eq!(denied.kind(), ErrorKind::PermissionDenied);
        peer.set_nonblocking(true).unwrap();
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn refuses_other_users_and_public_directories() {
        let temp = Temp::new();
        let other = geteuid().as_raw().wrapping_add(1);
        assert_eq!(
            check_owner(other).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        fs::create_dir(temp.0.join(RUN)).unwrap();
        fs::set_permissions(temp.0.join(RUN), Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            Instance::acquire(&temp.0).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn refuses_foreign_endpoints_and_preserves_replacements() {
        let temp = Temp::new();
        let path = endpoint(&temp.0, true).unwrap();
        let live = UnixListener::bind(&path).unwrap();
        assert_eq!(
            Instance::acquire(&temp.0).unwrap_err().kind(),
            ErrorKind::AddrInUse
        );
        assert!(path.exists());
        drop(live);
        let service = Instance::acquire(&temp.0).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"replacement").unwrap();
        drop(service);
        assert!(Instance::acquire(&temp.0).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        fs::remove_file(&path).unwrap();
        symlink(&temp.0, &path).unwrap();
        assert!(Instance::acquire(&temp.0).is_err());
        assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
    }

    // Optional integration check for a disposable Linux runner already
    // running as root. Only the short-lived test child drops credentials.
    #[cfg(target_os="linux")]
    #[test]
    #[ignore = "requires an isolated Linux runner already running as root"]
    fn rejects_another_os_account(){
        const KEY:&str="TRIAI_TEST_FOREIGN_PEER";
        if let Some(path)=std::env::var_os(KEY){
            // SAFETY: only scalar IDs are supplied. This subprocess never
            // serves requests or returns to a privileged parent context.
            unsafe{
                assert_eq!(libc::setgroups(0,std::ptr::null()),0);
                assert_eq!(libc::setresgid(65534,65534,65534),0);
                assert_eq!(libc::setresuid(65534,65534,65534),0);
            }
            assert_eq!(geteuid().as_raw(),65534);
            let path=PathBuf::from(path);
            assert_eq!(UnixStream::connect(path.join(RUN).join(ENDPOINT)).unwrap_err().kind(),ErrorKind::PermissionDenied);
            // A separate empty listener isolates the peer credential check
            // from the filesystem access check. No real socket is exposed.
            let _client=UnixStream::connect(path.join("probe")).unwrap();
            return;
        }
        assert_eq!(geteuid().as_raw(),0);
        let root=Temp::new();
        let _service=Instance::acquire(&root.0).unwrap();
        let path=root.0.join("probe");
        let listener=UnixListener::bind(&path).unwrap();
        fs::set_permissions(&path,Permissions::from_mode(0o622)).unwrap();
        fs::set_permissions(&root.0,Permissions::from_mode(0o711)).unwrap();
        let result=Command::new(std::env::current_exe().unwrap())
            .args(["--ignored","--exact","instance::tests::rejects_another_os_account"])
            .env(KEY,&root.0).status().unwrap();
        assert!(result.success());
        listener.set_nonblocking(true).unwrap();
        let stream=listener.accept().unwrap().0;
        assert_eq!(peer_uid(&stream).unwrap(),65534);
        assert!(matches!(Peer::authenticate(stream),Err(e) if e.kind()==ErrorKind::PermissionDenied));
    }

    #[test]
    fn restart_after_process_exit() {
        const KEY: &str = "TRIAI_TEST_INSTANCE_CHILD";
        if let Some(path) = std::env::var_os(KEY) {
            let _service = Instance::acquire(path).unwrap();
            process::exit(73); // No Drop. Leave the endpoint behind.
        }
        let temp = Temp::new();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "instance::tests::restart_after_process_exit"])
            .env(KEY, &temp.0)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        let stale = endpoint(&temp.0, false).unwrap();
        assert!(stale.exists());
        let service = Instance::acquire(&temp.0).unwrap();
        assert_eq!(service.endpoint(), stale.canonicalize().unwrap());
    }
}
