//! Retain the initial thread only until the checked, single-use resume.
mod transfer;
mod launcher;

use super::{Attributes, HostPipes, ReaderJob, container, denied};
use std::{
    fs::File,
    io::{self, Error, ErrorKind, Read},
    os::windows::{
        ffi::OsStrExt,
        io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::SystemInformation::GetSystemDirectoryW,
    System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        ResumeThread, TerminateProcess, WaitForSingleObject,
    },
};

const WORKER: &str = "triai-reader.exe";

// Isolate the loader's SystemRoot dependency in startup probes. Never
// inherit the host's environment or resolve the directory through PATH.
fn startup_environment() -> io::Result<Vec<u16>> {
    if option_env!("TRIAI_READER_PROBE") != Some("1") {
        return Ok(vec![0, 0]);
    }
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut root = vec![0u16; 32768];
    // SAFETY: root is writable for the supplied count of UTF-16 units.
    let len = unsafe { GetSystemWindowsDirectoryW(root.as_mut_ptr(), root.len() as u32) } as usize;
    if len == 0 {
        return Err(Error::last_os_error());
    }
    if !(3..root.len()).contains(&len) || root[len] != 0 || root[..len].contains(&0)
        || !u8::try_from(root[0]).is_ok_and(|c| c.is_ascii_alphabetic())
        || root[1] != u16::from(b':') || root[2] != u16::from(b'\\')
    {
        return Err(denied());
    }
    let system = "SystemRoot=".encode_utf16().chain(root[..len].iter().copied()).chain([0]);
    // Keep loader variables present without provisioning a writable profile.
    // Only the hosted non-storage diagnostic gets this environment. All three
    // paths point to the same system directory as the child's working directory.
    #[cfg(not(feature = "native"))]
    if option_env!("TRIAI_WINDOWS_ENV_PROBE") == Some("1") {
        let directory = system_directory()?;
        let field = |key: &'static str| key.encode_utf16().chain(directory.iter().copied());
        let block: Vec<u16> = field("LOCALAPPDATA=").chain(system)
            .chain(field("TEMP=")).chain(field("TMP=")).chain([0]).collect();
        if block.len() > 32767 { return Err(denied()); }
        return Ok(block);
    }
    Ok(system.chain([0]).collect())
}

pub(super) fn startup_error(stage: &str, error: &io::Error) {
    if option_env!("TRIAI_READER_PROBE") == Some("1") {
        eprintln!("Windows reader: {stage}, win32={:?}", error.raw_os_error());
    }
}

// The LPAC must not need a grant to enter the installation directory.
// Never inherit the daemon's working directory or derive one from its environment.
fn system_directory() -> io::Result<Vec<u16>> {
    let mut path = vec![0u16; 32768];
    // SAFETY: the writable buffer has capacity for the supplied count of UTF-16
    // units. Success excludes the NUL; an insufficient buffer returns the
    // required size including the NUL and is rejected below.
    let len = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if len == 0 {
        return Err(Error::last_os_error());
    }
    if len >= path.len() || len < 3 || path[len] != 0 || path[..len].contains(&0)
        || !u8::try_from(path[0]).is_ok_and(|drive| drive.is_ascii_alphabetic())
        || path[1] != u16::from(b':') || path[2] != u16::from(b'\\')
    {
        return Err(denied());
    }
    path.truncate(len + 1);
    Ok(path)
}

pub(super) struct Image {
    executable: Vec<u16>,
    command: Vec<u16>,
    environment: Vec<u16>,
    directory: Vec<u16>,
    identity: super::identity::Identity,
}

impl Image {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let identity = super::identity::Identity::open(path)
            .inspect_err(|e| startup_error("image pin", e))?;
        let full = identity.launch_path().inspect_err(|e| startup_error("launch path", e))?;
        full.parent().ok_or_else(denied)?;
        Ok(Self {
            executable: full.as_os_str().encode_wide().chain([0]).collect(),
            // local_command replaces the entire buffer for the real service.
            command: if option_env!("TRIAI_READER_PROBE") == Some("1") {
                format!("{WORKER} --probe-empty-reader").encode_utf16().chain([0]).collect()
            } else {
                WORKER.encode_utf16().chain([0]).collect()
            },
            environment: startup_environment().inspect_err(|e| startup_error("environment", e))?,
            directory: system_directory().inspect_err(|e| startup_error("system directory", e))?,
            identity,
        })
    }

    pub(super) fn local_command(&mut self, nonce: [u8; 16]) {
        self.command = format!("{WORKER} --local-reader {} {:032x}", std::process::id(),
                               u128::from_le_bytes(nonce)).encode_utf16().chain([0]).collect();
    }

    pub(super) fn create(
        &mut self,
        attributes: &Attributes,
        diagnostic: Option<(BorrowedHandle<'_>, BorrowedHandle<'_>)>,
    ) -> io::Result<Process> {
        let mut startup = STARTUPINFOEXW::default();
        startup.lpAttributeList = attributes.0;
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        if let Some((input, output)) = diagnostic {
            startup.StartupInfo.hStdInput = input.as_raw_handle();
            startup.StartupInfo.hStdOutput = output.as_raw_handle();
            // STARTF_USESTDHANDLES copies all three fields verbatim. Keep
            // stderr valid without inheriting a console or a third handle.
            // Extra bytes still fail the exact greeting / empty EOF check.
            startup.StartupInfo.hStdError = output.as_raw_handle();
        }
        let mut info = PROCESS_INFORMATION::default();
        let flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT
            | EXTENDED_STARTUPINFO_PRESENT;
        // SAFETY: explicit application and directory are terminated UTF-16.
        // The command is writable and the environment double-terminated.
        // Extended attributes, job and optional diagnostic handles outlive
        // this call. Production sets bInheritHandles=FALSE and null stdio.
        if unsafe {
            CreateProcessW(
                self.executable.as_ptr(), self.command.as_mut_ptr(), null(), null(),
                i32::from(diagnostic.is_some()), flags,
                self.environment.as_ptr().cast(), self.directory.as_ptr(), (&raw const startup).cast(),
                &mut info,
            )
        } == 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: successful CreateProcessW transfers one handle of each kind.
        // Guard both handles before any fallible checks.
        let handle = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
        let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
        Ok(Process { handle, thread: Some(thread), exited: false })
    }
}

pub(super) struct Process {
    handle: OwnedHandle,
    thread: Option<OwnedHandle>,
    exited: bool,
}

impl Process {
    fn terminate_and_wait(&mut self) -> io::Result<()> {
        if self.exited { return Ok(()); }
        let raw = self.handle.as_raw_handle();
        // SAFETY: the original process handle remains live through both calls.
        // Do not rely on job membership when verification itself has failed.
        // Termination can report access denied for an already exited process.
        unsafe { TerminateProcess(raw, 77) };
        match unsafe { WaitForSingleObject(raw, 5000) } {
            WAIT_OBJECT_0 => { self.exited = true; Ok(()) }
            WAIT_TIMEOUT => Err(ErrorKind::TimedOut.into()),
            _ => Err(Error::last_os_error()),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.terminate_and_wait();
    }
}

#[must_use = "the reader must be cancelled and reaped"]
pub(super) struct SuspendedReader {
    local: bool,
    job: Option<ReaderJob>,
    nonce: [u8; 16],
    process: Process,
    input: Option<OwnedHandle>,
    reply: File,
    // Keep parent directories and executable pinned until after process cleanup.
    image: Image,
}

impl SuspendedReader {
    pub(super) fn report_before_ready(&mut self, deadline: std::time::Instant) {
        if self.local || option_env!("TRIAI_READER_PROBE") != Some("1") { return; }
        let pipe = super::available(self.reply.as_raw_handle());
        eprintln!("Windows reader: before READY available={:?} pipe_error={:?}",
                  pipe.as_ref().ok(), pipe.as_ref().err().and_then(Error::raw_os_error));
        // A loader failure or child-side rejection can close stdout just
        // before the process becomes signalled. Never report a parent kill
        // as the worker's exit. Keep this wait within the original deadline.
        let wait = deadline.saturating_duration_since(std::time::Instant::now())
            .as_millis().min(200) as u32;
        // SAFETY: the original process handle is retained for this wait.
        unsafe { WaitForSingleObject(self.process.handle.as_raw_handle(), wait); }
        match self.process.exit_code() {
            Ok(Some(code)) => {
                let stage = match code {
                    80 => "job",
                    81 => "stdin type",
                    82 => "stdout type",
                    83 => "stdin peek",
                    84 => "self token",
                    85 => "READY write",
                    0xc000_0135 => "DLL not found",
                    0xc000_0142 => "DLL initialization",
                    0xc000_0022 => "access denied",
                    _ => "other",
                };
                eprintln!("Windows reader: before READY exit={code:#010x} stage={stage}");
            }
            Ok(None) => eprintln!("Windows reader: still running before READY"),
            Err(_) => eprintln!("Windows reader: exit status unavailable before READY"),
        }
    }

    pub(super) fn verified(job: ReaderJob, process: Process, pipes: HostPipes, image: Image,
                           expected: &container::Container, local: bool) -> io::Result<Self> {
        let child = Self {
            local, job: Some(job), nonce: expected.nonce(), process, input: Some(pipes.write_request),
            reply: File::from(pipes.read_reply), image,
        };
        // The process cannot resume until all checks succeed. Verify only
        // after the parent has closed both inheritable copies.
        child.image.identity.verify_process(child.process.handle.as_handle())
            .inspect_err(|e| startup_error("suspended image", e))?;
        container::verify(child.process.handle.as_raw_handle(), Some(expected))
            .inspect_err(|e| startup_error("LPAC token", e))?;
        let job = child.job.as_ref().ok_or_else(denied)?;
        if let Err(error) = job.verify_member(child.process.handle.as_handle()) {
            startup_error("job membership", &error);
            child.cancel_and_wait()?;
            return Err(error);
        }
        Ok(child)
    }

    pub(super) fn resume(&mut self) -> io::Result<()> {
        let thread = self.process.thread.take().ok_or_else(denied)?;
        // SAFETY: original primary thread, checked job, image and LPAC token.
        // Any unexpected suspend count is fatal. Drop reaps the entire job.
        if unsafe { ResumeThread(thread.as_raw_handle()) } != 1 {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn ready(&mut self) -> io::Result<bool> {
        if self.local {
            // SAFETY: the original process handle is retained. A reader
            // rejected during LPAC pipe setup cannot become ready later.
            if unsafe { WaitForSingleObject(self.process.handle.as_raw_handle(), 0) } != WAIT_TIMEOUT {
                return Err(denied());
            }
            let input = self.input.as_ref().ok_or_else(denied)?;
            if !super::local::connected(self.process.handle.as_handle(), input, &self.reply)? {
                return Ok(false);
            }
        }
        let mut bytes = [0u8; crate::reader::READY.len()];
        match super::available(self.reply.as_raw_handle())?.cmp(&bytes.len()) {
            std::cmp::Ordering::Less => return Ok(false),
            std::cmp::Ordering::Greater => return Err(denied()),
            std::cmp::Ordering::Equal => {}
        }
        // This is the sole read handle. PeekNamedPipe reported a complete
        // greeting so a slow writer cannot block the deadline loop.
        self.reply.read_exact(&mut bytes)?;
        if bytes != crate::reader::READY {
            return Err(denied());
        }
        self.verify_running()?;
        Ok(true)
    }

    fn verify_running(&self) -> io::Result<()> {
        self.image.identity.verify_process(self.process.handle.as_handle())?;
        self.job.as_ref().ok_or_else(denied)?.verify_member(self.process.handle.as_handle())?;
        container::recheck(self.process.handle.as_raw_handle(), self.nonce)
    }

    pub(super) fn cancel_and_wait(mut self) -> io::Result<()> {
        // Closing the sole job handle is a fallback even if cancellation
        // fails. Independently confirm exit on the exact process handle.
        let cancelled = self.job.take().ok_or_else(denied)?.cancel();
        self.process.terminate_and_wait()?;
        cancelled
    }
}
