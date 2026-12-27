//! Single-owner Darwin reader. The daemon must not install a SIGCHLD
//! reaper or wait for arbitrary children during the reader subsystem's lifetime.
//! Suspension lets the host check the actual image before SIGCONT. The
//! post-confinement handshake must still precede every snapshot transfer.
use super::Error;
use std::{
    ffi::CString,
    fs::File,
    io,
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, process::ExitStatusExt},
    },
    path::Path,
    process::ExitStatus,
    ptr,
    sync::{OnceLock, mpsc},
    time::Duration,
};

struct Actions(libc::posix_spawn_file_actions_t);
struct Attributes(libc::posix_spawnattr_t);

impl Drop for Actions {
    fn drop(&mut self) {
        // SAFETY: constructed only on successful initialization, never copied.
        unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: sole owner of an initialized attribute list.
        unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
    }
}

fn checked(code: libc::c_int) -> Result<(), Error> {
    if code == 0 { Ok(()) } else { Err(Error::Forbidden) }
}

fn require_waitable_children() -> Result<(), Error> {
    let mut disposition = MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: query only, with storage for the entire previous disposition.
    let disposition = unsafe {
        checked(libc::sigaction(libc::SIGCHLD, ptr::null(), disposition.as_mut_ptr()))?;
        disposition.assume_init()
    };
    if disposition.sa_sigaction != libc::SIG_DFL || disposition.sa_flags & libc::SA_NOCLDWAIT != 0 {
        return Err(Error::Forbidden);
    }
    Ok(())
}

// Exactly one waitpid call per pass. A stopped or interrupted child must
// never keep the reaper from checking the other PIDs it owns.
fn poll_child(pid: libc::pid_t) -> io::Result<Option<ExitStatus>> {
    if pid <= 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut raw = 0;
    // SAFETY: only the owning guard or its successor polls this exact PID.
    let result = unsafe { libc::waitpid(pid, &mut raw, libc::WNOHANG) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    if result == pid && (libc::WIFEXITED(raw) || libc::WIFSIGNALED(raw)) {
        return Ok(Some(ExitStatus::from_raw(raw)));
    }
    Ok(None)
}

fn reap(queue: mpsc::Receiver<libc::pid_t>) {
    let mut pending = Vec::new();
    loop {
        if pending.is_empty() {
            let Ok(pid) = queue.recv() else { return };
            pending.push(pid);
        }
        // Bound the intake per pass even under sustained cancellation.
        pending.extend(queue.try_iter().take(64));
        pending.retain(|&pid| match poll_child(pid) {
            Ok(status) => status.is_none(),
            // Never retry a PID after losing ownership. This thread never
            // sends signals, including when an earlier SIGKILL failed.
            Err(e) => e.raw_os_error() != Some(libc::ECHILD),
        });
        if !pending.is_empty() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn reaper() -> Result<&'static mpsc::Sender<libc::pid_t>, Error> {
    static REAPER: OnceLock<Option<mpsc::Sender<libc::pid_t>>> = OnceLock::new();
    REAPER.get_or_init(|| {
        let (send, receive) = mpsc::channel();
        std::thread::Builder::new()
            .name("triai-reader-reaper".into())
            .spawn(move || reap(receive))
            .ok()?;
        Some(send)
    }).as_ref().ok_or(Error::Internal)
}

fn pipe() -> Result<(File, File), Error> {
    let mut fds = [-1; 2];
    // SAFETY: pipe writes two distinct owned descriptors on success.
    let ends = unsafe {
        checked(libc::pipe(fds.as_mut_ptr()))?;
        (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1]))
    };
    for (end, mode) in [(&ends.0, libc::O_RDONLY), (&ends.1, libc::O_WRONLY)] {
        let fd = end.as_raw_fd();
        // No dup2 source can alias either destination. Darwin pipe(2)
        // lacks pipe2 flags; all reader spawns also use CLOEXEC_DEFAULT.
        if fd <= 2 { return Err(Error::Forbidden); }
        // SAFETY: the File owns this descriptor; F_GETFL takes no argument.
        let flags = unsafe {
            checked(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC))?;
            libc::fcntl(fd, libc::F_GETFL)
        };
        if flags < 0 || flags & (libc::O_ACCMODE | libc::O_NONBLOCK) != mode {
            return Err(Error::Forbidden);
        }
    }
    Ok(ends)
}

/// No pipe access before the caller has authenticated the suspended image.
pub(crate) struct Suspended(Running);

impl Suspended {
    pub(crate) fn new(path: &Path) -> Result<Self, Error> {
        if !path.is_absolute() { return Err(Error::Forbidden); }
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| Error::Forbidden)?;
        require_waitable_children()?;
        let reaper = reaper()?;
        let (input, writer) = pipe()?;
        let (reader, output) = pipe()?;
        let mut actions = ptr::null_mut();
        let mut attrs = ptr::null_mut();
        let mut pid = 0;
        let argv = [path.as_ptr().cast_mut(), ptr::null_mut()];
        let env = [ptr::null_mut()];
        let flags = libc::POSIX_SPAWN_START_SUSPENDED | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
        // SAFETY: initialized lists live through posix_spawn, the two pipe
        // ends remain open, and argv/envp are terminated and read-only.
        unsafe {
            checked(libc::posix_spawn_file_actions_init(&mut actions))?;
            let mut actions = Actions(actions);
            checked(libc::posix_spawnattr_init(&mut attrs))?;
            let mut attrs = Attributes(attrs);
            checked(libc::posix_spawnattr_setflags(&mut attrs.0, flags as libc::c_short))?;
            checked(libc::posix_spawn_file_actions_addchdir_np(&mut actions.0, c"/".as_ptr()))?;
            checked(libc::posix_spawn_file_actions_adddup2(&mut actions.0, input.as_raw_fd(), 0))?;
            checked(libc::posix_spawn_file_actions_adddup2(&mut actions.0, output.as_raw_fd(), 1))?;
            checked(libc::posix_spawn(
                &mut pid, path.as_ptr(), &actions.0, &attrs.0, argv.as_ptr(), env.as_ptr(),
            ))?;
        }
        if pid <= 1 { return Err(Error::Forbidden); }
        Ok(Self(Running {
            pid,
            reaper,
            lost: false,
            status: None,
            stdin: Some(writer),
            stdout: Some(reader),
        }))
    }

    pub(crate) fn id(&self) -> u32 {
        self.0.id()
    }

    pub(crate) fn resume(mut self, verify: impl FnOnce(u32) -> Result<(), Error>) -> Result<Running, Error> {
        verify(self.id())?;
        self.0.signal(libc::SIGCONT).map_err(|_| Error::Forbidden)?;
        Ok(self.0)
    }
}

pub(crate) struct Running {
    pid: libc::pid_t,
    reaper: &'static mpsc::Sender<libc::pid_t>,
    lost: bool,
    status: Option<ExitStatus>,
    pub(crate) stdin: Option<File>,
    pub(crate) stdout: Option<File>,
}

impl Running {
    pub(crate) fn id(&self) -> u32 {
        self.pid as u32
    }

    fn signal(&mut self, signal: libc::c_int) -> io::Result<()> {
        if self.try_wait()?.is_some() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: only this guard waits on the positive child PID. Even
        // if it exits here, its PID remains reserved until waitpid.
        if unsafe { libc::kill(self.pid, signal) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.lost { return Err(io::Error::from_raw_os_error(libc::ECHILD)); }
        if self.status.is_some() { return Ok(self.status); }
        loop {
            match poll_child(self.pid) {
                Ok(status) => {
                    self.status = status;
                    return Ok(status);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.lost = e.raw_os_error() == Some(libc::ECHILD);
                    return Err(e);
                }
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.stdin.take());
        drop(self.stdout.take());
        if self.status.is_some() || self.lost { return; }
        let _ = self.signal(libc::SIGKILL);
        let _ = self.try_wait();
        if self.status.is_none() && !self.lost {
            // Sole ownership passes once. Never block a request on waitpid,
            // even when termination was refused or the child is stuck.
            let _ = self.reaper.send(self.pid);
        }
    }
}
