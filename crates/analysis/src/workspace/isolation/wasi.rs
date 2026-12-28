//! Linux adapter for a host-approved Wasmtime runner and a pinned, binary
//! WASI preview-1 command. The command reads a single framed input on fd 0
//! and writes an archive on fd 1. No directory preopens or network grants.
//! The environment in the frame is data, not the native runner environment.
use super::{DigestId, Gap, Invocation, Receipt, Sandbox};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{ErrorKind, Read, Seek, Write},
    os::{fd::{AsRawFd, FromRawFd}, unix::process::CommandExt},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const MAX: usize = 128 << 20;

pub struct Runner {
    executable: File,
    timeout: Duration,
}

// Accept only core binary modules. Wasmtime performs complete validation.
// Restrict imports independently: no clocks, entropy, mutable filesystem,
// socket access or other untracked environmental observations.
fn integer(bytes: &mut &[u8]) -> Option<usize> {
    let mut n = 0usize;
    for i in 0..5 {
        let (&x, rest) = bytes.split_first()?;
        if i == 4 && x > 15 { return None; }
        *bytes = rest;
        n |= usize::from(x & 127) << (7 * i);
        if x < 128 { return Some(n); }
    }
    None
}

fn field<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = integer(bytes)?;
    let (data, rest) = bytes.split_at_checked(n)?;
    *bytes = rest;
    Some(data)
}

fn allowed(module: &[u8]) -> Option<()> {
    let mut bytes = module.strip_prefix(b"\0asm\x01\0\0\0")?;
    let mut imported = false;
    while let Some((&kind, rest)) = bytes.split_first() {
        bytes = rest;
        let mut section = field(&mut bytes)?;
        if kind != 2 { continue; }
        if imported { return None; }
        imported = true;
        let count = integer(&mut section)?;
        if count > 16 { return None; }
        for _ in 0..count {
            if field(&mut section)? != b"wasi_snapshot_preview1"
                || !matches!(field(&mut section)?, b"fd_read" | b"fd_write" | b"proc_exit")
            { return None; }
            section = section.strip_prefix(&[0])?; // function import
            integer(&mut section)?;
        }
        if !section.is_empty() { return None; }
    }
    imported.then_some(())
}

fn memory() -> Result<File, Gap> {
    // SAFETY: the kernel returns a fresh owned descriptor on success.
    let fd = unsafe {
        libc::memfd_create(c"triai".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING)
    };
    if fd < 0 { return Err(Gap::IsolationUnavailable); }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn seal(mut file: File) -> Result<File, Gap> {
    file.rewind().map_err(|_| Gap::ExecutionFailed)?;
    let seals = libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL;
    // SAFETY: fcntl takes an integer bit mask for F_ADD_SEALS.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } != 0 {
        return Err(Gap::IsolationUnavailable);
    }
    Ok(file)
}

fn image(bytes: &[u8]) -> Result<File, Gap> {
    let mut file = memory()?;
    file.write_all(bytes).map_err(|_| Gap::ExecutionFailed)?;
    seal(file)
}

struct Worker(Child);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Runner {
    /// Both runner bytes and the independent approved hash come from the
    /// host. No executable lookup through PATH or repository configuration.
    pub fn new(binary: &[u8], approved: DigestId, timeout: Duration) -> Result<Self, Gap> {
        if binary.is_empty() || binary.len() > MAX || timeout.is_zero()
            || timeout > Duration::from_secs(300)
        { return Err(Gap::InvalidBoundary); }
        let hash: DigestId = Sha256::digest(binary).into();
        if hash != approved { return Err(Gap::ContentMismatch); }
        Ok(Self { executable: image(binary)?, timeout })
    }
}

impl Sandbox for Runner {
    fn execute(&mut self, inv: Invocation<'_>) -> Result<Receipt, Gap> {
        if inv.image.len() > MAX || inv.inputs.len() > 16384 { return Err(Gap::InvalidBoundary); }
        allowed(inv.image).ok_or(Gap::Unauthorized)?;
        let module = image(inv.image)?;
        let items: Vec<_> = inv.inputs.iter().map(|(name, bytes)| (name, bytes.len())).collect();
        let header = serde_json::to_vec(&("triai-wasi/1", inv.plan, inv.kind,
            inv.arguments, inv.environment, items)).map_err(|_| Gap::Manifest)?;
        let mut size = header.len();
        if size > 1024 * 1024 { return Err(Gap::InvalidBoundary); }
        let mut input = memory()?;
        input.write_all(&(header.len() as u32).to_le_bytes())
            .and_then(|_| input.write_all(&header)).map_err(|_| Gap::ExecutionFailed)?;
        for bytes in inv.inputs.values() {
            size = size.checked_add(bytes.len()).ok_or(Gap::InvalidBoundary)?;
            if size > MAX { return Err(Gap::InvalidBoundary); }
            input.write_all(bytes).map_err(|_| Gap::ExecutionFailed)?;
        }
        let fd = module.as_raw_fd();
        if fd < 3 || self.executable.as_raw_fd() < 3 { return Err(Gap::IsolationUnavailable); }
        let mut cmd = Command::new(format!("/proc/self/fd/{}", self.executable.as_raw_fd()));
        cmd.env_clear().current_dir("/").arg("run").arg(format!("/proc/self/fd/{fd}"))
            .stdin(Stdio::from(seal(input)?)).stdout(Stdio::piped()).stderr(Stdio::null());
        // SAFETY: child-only async-signal-safe syscalls, no allocation.
        // Mark unrelated inherited capabilities close-on-exec, then retain
        // just the sealed module fd. The guest sees only WASI stdio.
        unsafe {
            cmd.pre_exec(move || {
                if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32) != 0
                    || libc::fcntl(fd, libc::F_SETFD, 0) != 0
                    || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
                { return Err(std::io::Error::last_os_error()); }
                let limit = libc::rlimit { rlim_cur: 16 << 30, rlim_max: 16 << 30 };
                if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let deadline = Instant::now() + self.timeout;
        let mut worker = Worker(cmd.spawn().map_err(|_| Gap::IsolationUnavailable)?);
        let mut pipe = worker.0.stdout.take().ok_or(Gap::ExecutionFailed)?;
        // SAFETY: this is a private read-only pipe with one reader.
        if unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } != 0 {
            return Err(Gap::ExecutionFailed);
        }
        let mut output = Vec::new();
        let mut chunk = [0; 16384];
        loop {
            if Instant::now() >= deadline { return Err(Gap::ExecutionFailed); }
            match pipe.read(&mut chunk) {
                Ok(0) => match worker.0.try_wait().map_err(|_| Gap::ExecutionFailed)? {
                    Some(status) if status.success() => break,
                    Some(_) => return Err(Gap::ExecutionFailed),
                    None => {}
                },
                Ok(n) if output.len() + n <= MAX => {
                    output.extend_from_slice(&chunk[..n]);
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                _ => return Err(Gap::ExecutionFailed),
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // Conservative dependency set: every delivered input is charged,
        // including files the guest may have skipped.
        Ok(Receipt { run: super::supervisor::challenge()?, plan: inv.plan,
            image: Sha256::digest(inv.image).into(), reads: inv.inputs.keys().cloned().collect(),
            reads_closed: true, output })
    }
}
