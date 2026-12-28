//! Isolation boundary for the single-use Darwin reader. The host
//! must withhold the snapshot until the post-isolation pipe handshake.
use super::Error;
mod frame;
#[cfg(feature = "native")]
mod identity;
#[cfg(feature = "native")]
mod spawn;
#[cfg(feature = "native")]
mod transfer;

// Only the post-READY identity checks below can produce this handle.
// An EOF probe consumes it just like a request. Neither path can get
// the underlying pipes or substitute another process from the caller.
#[cfg(feature = "native")]
pub(super) struct Authenticated<'a, F> {
    child: spawn::Running,
    image: std::fs::File,
    original: std::fs::Metadata,
    path: &'a std::path::Path,
    check: F,
}

#[cfg(feature = "native")]
fn unchanged(file: &std::fs::File, meta: &std::fs::Metadata, path: &std::path::Path) -> Result<(), Error> {
    use std::os::unix::fs::MetadataExt;
    let stamp = |m: &std::fs::Metadata| {
        (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec(), m.mode(), m.nlink())
    };
    if stamp(&file.metadata().map_err(|_| DENY)?) != stamp(meta)
        || stamp(&path.symlink_metadata().map_err(|_| DENY)?) != stamp(meta)
        || path.canonicalize().map_err(|_| DENY)?.as_os_str() != path.as_os_str()
    {
        return Err(DENY);
    }
    Ok(())
}

#[cfg(feature = "native")]
impl<F: Fn() -> Result<(), Error>> Authenticated<'_, F> {
    pub(super) fn exchange(self, data: &[u8]) -> Result<Vec<u8>, Error> {
        let Self { child, image, original, path, check } = self;
        transfer::exchange(child, data, || {
            check()?;
            unchanged(&image, &original, path)
        })
    }

    pub(super) fn verify_eof(mut self) -> Result<(), Error> {
        use std::time::{Duration, Instant};
        drop(self.child.stdin.take().ok_or(Error::Internal)?);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().map_err(|_| Error::Internal)? {
                if status.code() != Some(65) { return Err(DENY); }
                transfer::verify_empty_eof(&mut self.child)?;
                unchanged(&self.image, &self.original, self.path)?;
                return (self.check)();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(DENY)
    }
}

// Only the daemon carries the signed reader identity. These values are
// pinned before the daemon is signed, never supplied by a launch request.
#[cfg(feature = "native")]
pub(super) fn authenticated_reader<F: Fn() -> Result<(), Error>>(
    path: &std::path::Path,
    check: F,
) -> Result<Authenticated<'_, F>, Error> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let team = option_env!("TRIAI_MAC_READER_TEAM");
    #[cfg(triai_mac_internal_adhoc)]
    identity::verify_internal_daemon()?;
    let cdhash = option_env!("TRIAI_MAC_READER_CDHASH").ok_or(DENY)?;
    let sha = option_env!("TRIAI_INSTALLED_READER_SHA256").ok_or(DENY)?;
    let host = std::env::current_exe().map_err(|_| DENY)?;
    if !host.ends_with("triAI.app/Contents/MacOS/triai-daemon")
        || host.with_file_name("triai-reader").as_os_str() != path.as_os_str()
        || path.canonicalize().map_err(|_| DENY)?.as_os_str() != path.as_os_str()
    {
        return Err(DENY);
    }
    check()?;
    let mut file = std::fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path).map_err(|_| DENY)?;
    let meta = file.metadata().map_err(|_| DENY)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o6022 != 0
        || meta.len() == 0 || meta.len() > 1 << 30
    {
        return Err(DENY);
    }
    identity::native_image(&file)?;
    let mut hash = Sha256::new();
    if io::copy(&mut io::Read::take(&mut file, meta.len() + 1), &mut hash).map_err(|_| DENY)? != meta.len()
        || format!("{:x}", hash.finalize()) != sha
    {
        return Err(DENY);
    }
    let recheck = || {
        unchanged(&file, &meta, path)?;
        check()
    };
    recheck()?;
    identity::verify_file(path, team, cdhash)?;
    recheck()?;
    let child = spawn::Suspended::new(path)?;
    let mut child = child.resume(|pid| {
        identity::verify_pid(pid, path, team, cdhash)?;
        recheck()
    })?;
    super::await_reader(child.stdout.as_mut().ok_or(DENY)?, &check)?;
    identity::verify_pid(child.id(), path, team, cdhash)?;
    verify_channels(&child)?;
    recheck()?;
    // The reader may have timed out during the post-READY identity check.
    if child.try_wait().map_err(|_| DENY)?.is_some() {
        return Err(DENY);
    }
    Ok(Authenticated { child, image: file, original: meta, path, check })
}
use libc::{c_char, c_int};
use std::{io, mem::{MaybeUninit, size_of, size_of_val}, ptr};

const DENY: Error = Error::Forbidden;
const SANDBOX_NAMED: u64 = 1;
const PROC_PIDFDPIPEINFO: c_int = 6;
const GROWTH: usize = 1024 * 1024 * 1024;

// Darwin libSystem. sandbox_init is deprecated; a system that cannot
// install the named profile or attest its restrictions must refuse the job.
unsafe extern "C" {
    static kSBXProfilePureComputation: c_char;
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
    fn sandbox_free_error(error: *mut c_char);
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, filter: c_int, ...) -> c_int;
}

// sys/proc_info.h: proc_fileinfo followed by pipe_info. Pipe handles are
// opaque kernel identifiers. Never emit them in diagnostics or on the wire.
#[repr(C)]
struct PipeInfo {
    open_flags: u32,
    status: u32,
    offset: libc::off_t,
    kind: i32,
    guard: u32,
    stat: libc::vinfo_stat,
    handle: u64,
    peer: u64,
    pipe_status: c_int,
    reserved: c_int,
}

fn pipe_handles(pid: libc::pid_t, fd: c_int) -> Result<(u64, u64), Error> {
    let mut info = MaybeUninit::<PipeInfo>::zeroed();
    let size = size_of::<PipeInfo>() as c_int;
    // SAFETY: the output buffer has the SDK layout and only integer fields.
    // A denied or truncated inspection cannot authenticate the channel.
    let info = unsafe {
        if libc::proc_pidfdinfo(pid, fd, PROC_PIDFDPIPEINFO, info.as_mut_ptr().cast(), size) != size
        {
            return Err(DENY);
        }
        info.assume_init()
    };
    if info.stat.vst_mode & libc::S_IFMT != libc::S_IFIFO
        || info.handle == 0 || info.peer == 0 || info.handle == info.peer
    {
        return Err(DENY);
    }
    Ok((info.handle, info.peer))
}

fn pipe(fd: c_int, direction: c_int) -> Result<(u64, u64), Error> {
    // SAFETY: F_GETFL takes no additional argument.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || flags & (libc::O_ACCMODE | libc::O_NONBLOCK) != direction {
        return Err(DENY);
    }
    pipe_handles(std::process::id() as libc::pid_t, fd)
}

// Inspect the same unreaped PID whose signing identity was just verified.
// Both sides of all comparisons are examined by the daemon. The reader
// never supplies or learns the host's expected kernel handles over IPC.
#[cfg(feature = "native")]
fn verify_channels(child: &spawn::Running) -> Result<(), Error> {
    use std::os::fd::AsRawFd;
    let pid = libc::pid_t::try_from(child.id()).map_err(|_| DENY)?;
    if pid <= 1 { return Err(DENY); }
    descriptors(pid, false)?;
    let writer = pipe(child.stdin.as_ref().ok_or(DENY)?.as_raw_fd(), libc::O_WRONLY)?;
    let reader = pipe(child.stdout.as_ref().ok_or(DENY)?.as_raw_fd(), libc::O_RDONLY)?;
    if [writer.0, writer.1].iter().any(|v| *v == reader.0 || *v == reader.1)
        || pipe_handles(pid, 0)? != (writer.1, writer.0)
        || pipe_handles(pid, 1)? != (reader.1, reader.0)
    {
        return Err(DENY);
    }
    Ok(())
}

fn pipes() -> Result<[(u64, u64); 2], Error> {
    let input = pipe(0, libc::O_RDONLY)?;
    let output = pipe(1, libc::O_WRONLY)?;
    if [input.0, input.1].iter().any(|v| *v == output.0 || *v == output.1) {
        return Err(DENY);
    }
    Ok([input, output])
}

// An inherited descriptor can be above the current soft limit. Enumerate
// actual open descriptors, closing in bounded batches until only 0/1 remain.
fn descriptors(pid: libc::pid_t, close_extras: bool) -> Result<(), Error> {
    if close_extras && pid != std::process::id() as libc::pid_t { return Err(DENY); }
    let mut entries = [libc::proc_fdinfo { proc_fd: -1, proc_fdtype: 0 }; 256];
    loop {
        // SAFETY: a writable array sized in bytes. Remote inspection is read-only.
        let bytes = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0,
                entries.as_mut_ptr().cast(), size_of_val(&entries) as c_int)
        };
        if bytes <= 0 || bytes % libc::PROC_PIDLISTFD_SIZE != 0 {
            return Err(DENY);
        }
        let count = (bytes / libc::PROC_PIDLISTFD_SIZE) as usize;
        let mut seen = [false; 2];
        for entry in entries.get(..count).ok_or(DENY)? {
            match entry.proc_fd {
                fd @ (0 | 1) if entry.proc_fdtype == libc::PROX_FDTYPE_PIPE as u32 => {
                    seen[fd as usize] = true;
                }
                fd if fd >= 2 && close_extras => {
                    // SAFETY: worker() requires exclusive ownership of all
                    // inherited descriptors and no other threads.
                    if unsafe { libc::close(fd) } != 0 { return Err(DENY); }
                }
                _ => return Err(DENY),
            }
        }
        if count <= 2 {
            return if seen == [true, true] { Ok(()) } else { Err(DENY) };
        }
    }
}

fn task_size() -> Result<u64, Error> {
    let mut info = MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = size_of::<libc::proc_taskinfo>() as c_int;
    // SAFETY: the kernel supplies the entire task record on success.
    let info = unsafe {
        if libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDTASKINFO, 0,
            info.as_mut_ptr().cast(), size) != size
        {
            return Err(DENY);
        }
        info.assume_init()
    };
    if info.pti_threadnum != 1 || info.pti_virtual_size == 0 { return Err(DENY); }
    Ok(info.pti_virtual_size)
}

fn limits(resource: c_int) -> Result<libc::rlimit, Error> {
    let mut value = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: valid writable output record.
    if unsafe { libc::getrlimit(resource, &mut value) } != 0 { return Err(DENY); }
    Ok(value)
}

fn restrict(resource: c_int, ceiling: u64) -> Result<(), Error> {
    let current = limits(resource)?;
    let cap = ceiling.min(current.rlim_cur).min(current.rlim_max);
    let limit = libc::rlimit { rlim_cur: cap, rlim_max: cap };
    // SAFETY: both fields initialized; never increase inherited limits.
    if unsafe { libc::setrlimit(resource, &limit) } != 0 { return Err(DENY); }
    let actual = limits(resource)?;
    if actual.rlim_cur != cap || actual.rlim_max != cap { return Err(DENY); }
    Ok(())
}

// Darwin counts shared mappings in virtual size. Bound additional space,
// then require that the same large reservation that worked before now fails.
// PROT_NONE never touches pages. Refuse kernels with advisory-only limits.
fn can_reserve() -> Result<bool, Error> {
    let len = GROWTH * 2;
    // SAFETY: no fixed address, file backing, dereference or live alias.
    let addr = unsafe {
        libc::mmap(ptr::null_mut(), len, libc::PROT_NONE,
            libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0)
    };
    if addr == libc::MAP_FAILED {
        if io::Error::last_os_error().raw_os_error() == Some(libc::ENOMEM) {
            return Ok(false);
        }
        return Err(DENY);
    }
    // SAFETY: release exactly the reservation just acquired.
    if unsafe { libc::munmap(addr, len) } != 0 { return Err(DENY); }
    Ok(true)
}

fn confine() -> Result<(), Error> {
    let mut message = ptr::null_mut();
    // SAFETY: sandbox.h exports the NUL-terminated named profile. No source
    // bytes, user-defined paths or injected profile strings reach the API.
    let status = unsafe {
        sandbox_init(&raw const kSBXProfilePureComputation, SANDBOX_NAMED, &mut message)
    };
    if !message.is_null() {
        // SAFETY: the string was allocated by sandbox_init.
        unsafe { sandbox_free_error(message) };
        return stage(101, Err(DENY));
    }
    if status != 0 { return stage(100, Err(DENY)); }
    for (operation, allowed, failed) in [
        (c"file-read-data", 102, 110),
        (c"file-write-data", 103, 111),
        (c"network-outbound", 104, 112),
        (c"network-inbound", 105, 113),
        (c"mach-lookup", 106, 114),
        (c"mach-register", 107, 115),
        (c"process-exec", 108, 116),
        (c"process-fork", 109, 117),
    ] {
        // Probe the actual syscall before any worker receives input. A
        // successful exec replaces this process and cannot produce READY.
        if operation == c"process-exec" {
            let program = c"/usr/bin/true";
            let args = [program.as_ptr(), ptr::null()];
            let environment = [ptr::null()];
            // SAFETY: fixed system image, terminated argv and empty envp.
            // No snapshot, user-supplied path or input has been received.
            unsafe { libc::execve(program.as_ptr(), args.as_ptr(), environment.as_ptr()) };
            if io::Error::last_os_error().raw_os_error() != Some(libc::EPERM) {
                return stage(failed, Err(DENY));
            }
            continue;
        }
        // SAFETY: NUL-terminated operation, no filter or filter arguments.
        let result = unsafe { sandbox_check(libc::getpid(), operation.as_ptr(), 0) };
        // Only an explicit denial is accepted. An API error is not a denial.
        match result {
            1 => {}
            0 => return stage(allowed, Err(DENY)),
            _ => return stage(failed, Err(DENY)),
        }
    }
    // Probe before reducing NOFILE so exhaustion cannot mimic confinement.
    for (write, allowed, failed) in [(false, 118, 119), (true, 120, 121)] {
        let opened = std::fs::OpenOptions::new().read(!write).write(write).open("/dev/null");
        match opened {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EPERM | libc::EACCES)) => {}
            Ok(_) => return stage(allowed, Err(DENY)),
            Err(_) => return stage(failed, Err(DENY)),
        }
    }
    Ok(())
}

// The isolated reader has no stderr. A diagnostic build reports only a
// fixed failure stage via exit status, never handles, names or input data.
fn stage<T>(code: i32, result: Result<T, Error>) -> Result<T, Error> {
    if result.is_err() && option_env!("TRIAI_READER_PROBE") == Some("1") {
        std::process::exit(code);
    }
    result
}

// A protocol candidate is distinct from both the startup probe and the
// ordinary compile-only image. Neither a runtime variable nor this build
// selection confers permission to query a published snapshot.
pub(super) fn worker() -> Result<(), Error> {
    isolate()?;
    if let Some(mode) = option_env!("TRIAI_MAC_READER_PROTOCOL") {
        if mode == "request-v1" && !cfg!(any(feature = "native", debug_assertions))
            && option_env!("TRIAI_READER_PROBE").is_none()
        {
            return request();
        }
        return Err(DENY);
    }
    handshake_only()
}

fn request() -> Result<(), Error> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(30);
    frame::write_frame(super::READY, deadline)?;
    // The daemon owns the snapshot and its grant. It verifies the running
    // image and pipe pair after READY before sending any bytes. An empty
    // input is the installation check and must exit BadFrame without a reply.
    let data = frame::read_frame(deadline)?;
    let check = || {
        if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
    };
    check()?;
    let input: super::Input = serde_json::from_slice(&data).map_err(|_| Error::BadFrame)?;
    drop(data);
    if input.budget == 0 || input.budget > 2_000_000 { return Err(DENY); }
    check()?;
    let reply = super::evaluate(input);
    check()?;
    let bytes = super::request::encode(&reply, &check)?;
    check()?;
    frame::write_frame(&bytes, deadline)
}

fn handshake_only() -> Result<(), Error> {
    use io::Write;
    let mut out = io::stdout().lock();
    out.write_all(super::READY).and_then(|_| out.flush()).map_err(|_| Error::Internal)?;
    drop(out);
    // The installation host rechecks the running signature and file after
    // READY. Its outer limit is 30 s. Keep the diagnostic's shorter limit so
    // a silent timeout cannot pass its one-byte rejection check.
    let seconds = if option_env!("TRIAI_READER_PROBE") == Some("1") { 5 } else { 30 };
    reject_input(std::time::Instant::now() + std::time::Duration::from_secs(seconds))
}

fn reject_input(deadline: std::time::Instant) -> Result<(), Error> {
    let mut pipe = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { return Err(DENY); }
        // SAFETY: a single live pollfd, stdin already checked by isolate().
        let ready = unsafe { libc::poll(&mut pipe, 1, left.as_millis().max(1) as c_int) };
        if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if ready != 1 || std::time::Instant::now() >= deadline
            || pipe.revents & (libc::POLLERR | libc::POLLNVAL) != 0
            || pipe.revents & (libc::POLLIN | libc::POLLHUP) == 0
        {
            return Err(DENY);
        }
        break;
    }
    let mut byte = 0u8;
    // SAFETY: at most one byte into a live buffer, solely to distinguish EOF.
    match unsafe { libc::read(0, (&raw mut byte).cast(), 1) } {
        0 => Err(Error::BadFrame),
        _ => Err(DENY),
    }
}

fn isolate() -> Result<(), Error> {
    let pid = std::process::id() as libc::pid_t;
    stage(80, task_size())?;
    stage(81, descriptors(pid, true))?;
    let original = stage(82, pipes())?;
    stage(83, restrict(libc::RLIMIT_CORE, 0))?;
    stage(84, restrict(libc::RLIMIT_CPU, 30))?;
    stage(85, restrict(libc::RLIMIT_FSIZE, 0))?;
    if !stage(86, can_reserve())? { return stage(86, Err(DENY)); }
    let ceiling = stage(87, task_size())?.checked_add(GROWTH as u64).ok_or(DENY)?;
    stage(88, restrict(libc::RLIMIT_AS, ceiling))?;
    if stage(89, can_reserve())? { return stage(89, Err(DENY)); }
    stage(90, confine())?;
    stage(91, restrict(libc::RLIMIT_NOFILE, 2))?;
    stage(92, task_size())?;
    stage(93, descriptors(pid, false))?;
    if stage(94, pipes())? != original { return stage(94, Err(DENY)); }
    Ok(())
}
