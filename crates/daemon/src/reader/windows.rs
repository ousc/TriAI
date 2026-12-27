//! Windows startup boundary. A successful launch only establishes a checked
//! process and handshake. No snapshot or query may cross this interface.
mod container;
mod identity;
mod suspended;

use suspended::SuspendedReader;

use std::{
    io::{self, Error, ErrorKind, Write},
    os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
};
use windows_sys::Win32::{
    Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT, SetHandleInformation},
    Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE},
    System::Pipes::{CreatePipe, PeekNamedPipe},
    System::Threading::{
        DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        GetCurrentProcess, PROC_THREAD_ATTRIBUTE_JOB_LIST, UpdateProcThreadAttribute,
    },
};

const FLAGS: u32 = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
    | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    | JOB_OBJECT_LIMIT_JOB_MEMORY
    | JOB_OBJECT_LIMIT_PROCESS_MEMORY
    | JOB_OBJECT_LIMIT_PROCESS_TIME;
const LIMIT_SIZE: u32 = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;

fn denied() -> Error {
    ErrorKind::PermissionDenied.into()
}

fn available(pipe: windows_sys::Win32::Foundation::HANDLE) -> io::Result<usize> {
    let mut count = 0;
    // SAFETY: the caller owns the read end. No bytes are copied or consumed.
    if unsafe { PeekNamedPipe(pipe, null_mut(), 0, null_mut(), &mut count, null_mut()) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(count as usize)
}

/// A startup acknowledgement cannot authorize reading. Until Windows
/// confinement has been validated for data access, never return Ok here.
pub(super) fn isolate() -> Result<(), crate::protocol::Error> {
    use crate::protocol::Error::Forbidden;
    let input = io::stdin();
    let output = io::stdout();
    let mut member = 0;
    // SAFETY: current process pseudo-handle, live standard handles, and a
    // writable membership result. The host validates the specific job.
    let process = unsafe { GetCurrentProcess() };
    if unsafe { IsProcessInJob(process, null_mut(), &mut member) } == 0 || member == 0
        || unsafe { GetFileType(input.as_raw_handle()) } != FILE_TYPE_PIPE
        || unsafe { GetFileType(output.as_raw_handle()) } != FILE_TYPE_PIPE
        || available(input.as_raw_handle()).ok() != Some(0)
    {
        return Err(Forbidden);
    }
    container::verify(process, None).map_err(|_| Forbidden)?;
    let mut reply = output.lock();
    reply.write_all(super::READY).and_then(|_| reply.flush()).map_err(|_| Forbidden)?;
    // No snapshot is permitted. Fail on data, peer loss or wall timeout
    // without reading even a byte of the request.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && available(input.as_raw_handle()).ok() == Some(0) {
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(Forbidden)
}

/// Checked single-use startup. Deliberately no request, pipe or PID access.
#[must_use = "retain the guard only for the authorized startup lifetime"]
pub struct WindowsReader(SuspendedReader);

impl WindowsReader {
    /// Inspect the installed images only. This creates no process, opens no
    /// workspace and never returns a reader guard or authorizes data access.
    pub fn verify_installed_pair() -> io::Result<()> {
        identity::verify_installed_pair()
    }

    pub fn cancel_and_wait(self) -> io::Result<()> {
        self.0.cancel_and_wait()
    }
}

/// Launch the pinned sibling under a dedicated job and a fresh LPAC token.
/// Check the host's authorization before and after creation and throughout
/// startup. The returned guard indicates a handshake, not query availability.
///
/// # Safety
/// The host must exclude all other process creation with ambient handle
/// inheritance while this function runs, including from the check callback.
pub unsafe fn start_windows_reader(
    check: impl Fn() -> Result<(), crate::protocol::Error>,
) -> Result<WindowsReader, crate::protocol::Error> {
    use crate::protocol::Error::{Forbidden, Timeout};
    check()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let guard = || {
        check()?;
        if Instant::now() >= deadline { Err(Timeout) } else { Ok(()) }
    };
    let failed = |phase: &'static str| move |error: io::Error| {
        if option_env!("TRIAI_READER_PROBE") == Some("1") {
            eprintln!("reader startup: {phase}, win32={:?}", error.raw_os_error());
        }
        Forbidden
    };
    let worker = std::env::current_exe().map_err(failed("host"))?.with_file_name("triai-reader.exe");
    let job = ReaderJob::new(1024 * 1024 * 1024, Duration::from_secs(5)).map_err(failed("job"))?;
    // SAFETY: the caller excludes concurrent inheritance. Identity::open
    // authenticates the fixed sibling against the daemon's build-time digest.
    let mut child = unsafe { job.create_suspended(&worker) }.map_err(failed("suspended process"))?;
    guard()?;
    child.resume().map_err(failed("resume"))?;
    loop {
        guard()?;
        if child.ready().map_err(failed("ready"))? {
            guard()?;
            return Ok(WindowsReader(child));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Only these two non-inheritable ends survive creation in the host.
struct HostPipes {
    write_request: OwnedHandle,
    read_reply: OwnedHandle,
}

struct ReaderPipes {
    host: HostPipes,
    read_request: OwnedHandle,
    write_reply: OwnedHandle,
}

fn check_pipe(handle: &OwnedHandle, inherit: bool) -> io::Result<()> {
    let mut flags = 0;
    // SAFETY: the handle remains owned and flags is a writable DWORD.
    if unsafe { GetHandleInformation(handle.as_raw_handle(), &mut flags) } == 0
        || (flags & HANDLE_FLAG_INHERIT != 0) != inherit
        || unsafe { GetFileType(handle.as_raw_handle()) } != FILE_TYPE_PIPE
    {
        return Err(denied());
    }
    Ok(())
}

impl ReaderPipes {
    fn new() -> io::Result<Self> {
        fn pair() -> io::Result<(OwnedHandle, OwnedHandle)> {
            let (mut read, mut write) = (null_mut(), null_mut());
            // SAFETY: distinct writable outputs, null security attributes
            // request non-inheritable handles. Only use outputs on success.
            if unsafe { CreatePipe(&mut read, &mut write, null(), 64 * 1024) } == 0 {
                return Err(Error::last_os_error());
            }
            // SAFETY: each successful CreatePipe transfers two fresh handles.
            let (read, write) = unsafe {
                (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write))
            };
            check_pipe(&read, false)?;
            check_pipe(&write, false)?;
            Ok((read, write))
        }
        let (read_request, write_request) = pair()?;
        let (read_reply, write_reply) = pair()?;
        Ok(Self {
            host: HostPipes { write_request, read_reply },
            read_request,
            write_reply,
        })
    }

    fn into_launch(self) -> io::Result<(HostPipes, OwnedHandle, OwnedHandle)> {
        fn child_copy(end: &OwnedHandle) -> io::Result<OwnedHandle> {
            let child = end.as_handle().try_clone_to_owned()?;
            // SAFETY: only this temporary copy is made inheritable. On any
            // failure all copies and both original pipes drop automatically.
            if unsafe {
                SetHandleInformation(child.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)
            } == 0 {
                return Err(Error::last_os_error());
            }
            check_pipe(&child, true)?;
            Ok(child)
        }
        let input = child_copy(&self.read_request)?;
        let output = child_copy(&self.write_reply)?;
        Ok((self.host, input, output))
    }
}

struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: constructed only after successful initialization. The
        // backing storage and both handle arrays outlive this guard.
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

/// Keep the only job handle in the trusted host. Closing it on unwind or
/// service exit terminates the worker; never inherit it into the worker.
pub(super) struct ReaderJob {
    job: OwnedHandle,
    memory: usize,
    ticks: i64,
    used: bool,
}

impl ReaderJob {
    /// The time limit is user CPU time, in 100 ns units. The caller must
    /// still enforce the wall deadline, cancellation and lease revocation.
    pub(super) fn new(memory: usize, cpu: Duration) -> io::Result<Self> {
        let ticks = i64::try_from(cpu.as_nanos() / 100).map_err(|_| ErrorKind::InvalidInput)?;
        if memory == 0 || ticks == 0 {
            return Err(ErrorKind::InvalidInput.into());
        }
        // SAFETY: null security attributes and name request an anonymous,
        // non-inheritable job. No existing job is opened by name.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(Error::last_os_error());
        }
        // SAFETY: CreateJobObjectW returned one owned handle.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                LimitFlags: FLAGS,
                ActiveProcessLimit: 1,
                PerProcessUserTimeLimit: ticks,
                ..Default::default()
            },
            ProcessMemoryLimit: memory,
            JobMemoryLimit: memory,
            ..Default::default()
        };
        // SAFETY: the input type and byte count match the information class.
        if unsafe {
            SetInformationJobObject(
                raw, JobObjectExtendedLimitInformation, (&raw const limits).cast(), LIMIT_SIZE,
            )
        } == 0 {
            return Err(Error::last_os_error());
        }
        let result = Self { job, memory, ticks, used: false };
        result.verify_limits()?;
        Ok(result)
    }

    fn verify_limits(&self) -> io::Result<()> {
        let mut flags = 0;
        // SAFETY: the owned job handle is live; flags is a writable DWORD.
        if unsafe { GetHandleInformation(self.job.as_raw_handle(), &mut flags) } == 0
            || flags & HANDLE_FLAG_INHERIT != 0
        {
            return Err(denied());
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut written = 0;
        // SAFETY: both output pointers remain writable for the call.
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(), JobObjectExtendedLimitInformation,
                (&raw mut limits).cast(), LIMIT_SIZE, &mut written,
            )
        } == 0 {
            return Err(Error::last_os_error());
        }
        let basic = limits.BasicLimitInformation;
        if written != LIMIT_SIZE || basic.LimitFlags != FLAGS || basic.ActiveProcessLimit != 1
            || !(1..=self.ticks).contains(&basic.PerProcessUserTimeLimit)
            || !(1..=self.memory).contains(&limits.ProcessMemoryLimit)
            || !(1..=self.memory).contains(&limits.JobMemoryLimit)
        {
            return Err(denied());
        }
        Ok(())
    }

    /// Bind the job atomically at creation. A post-spawn assignment would
    /// leave an orphan if the service died between creation and assignment.
    /// An opaque guard owns the process and both pipes before membership
    /// checks. Even a failed membership check must reap the original process.
    ///
    /// # Safety
    /// The host must authenticate its installed reader and exclude concurrent
    /// process creation with ambient handle inheritance for this entire call.
    /// Never call this with a path provided by a client or repository.
    unsafe fn create_suspended(
        mut self,
        installed_worker: &Path,
    ) -> io::Result<SuspendedReader> {
        if self.used {
            return Err(denied());
        }
        self.used = true;
        self.verify_limits()?;
        let image = suspended::Image::open(installed_worker)?;
        let private = ReaderPipes::new()?;
        let jobs = [self.job.as_raw_handle()];
        // Win32 PROCESS_CREATION_CHILD_PROCESS_RESTRICTED (DWORD). This is
        // additive to the active-process limit, not a substitute for confinement.
        let child_policy = 0x01u32;
        let container = container::Container::new()?;
        const CAPACITY: u32 = 5;
        let mut size = 0;
        // SAFETY: a null list requests the required byte count only.
        unsafe { InitializeProcThreadAttributeList(null_mut(), CAPACITY, 0, &mut size) };
        if size == 0 || size > 64 * 1024 {
            return Err(denied());
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list: LPPROC_THREAD_ATTRIBUTE_LIST = storage.as_mut_ptr().cast();
        let (host, input, output) = private.into_launch()?;
        let pipes = [input.as_raw_handle(), output.as_raw_handle()];
        // SAFETY: storage is pointer-aligned, covers size bytes and is never
        // resized. The guard is dropped before storage and both handle arrays.
        if unsafe { InitializeProcThreadAttributeList(list, CAPACITY, 0, &mut size) } == 0 {
            return Err(Error::last_os_error());
        }
        let attributes = Attributes(list);
        // SAFETY: container is not moved until after attributes is destroyed.
        unsafe { container.apply(&attributes)? };
        for (key, values) in [
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice()),
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, pipes.as_slice()),
        ] {
            // SAFETY: each value points at the designated array of live
            // Windows handles, valid until the list is destroyed.
            if unsafe {
                UpdateProcThreadAttribute(
                    attributes.0, 0, key as usize, values.as_ptr().cast(),
                    std::mem::size_of_val(values), null_mut(), null(),
                )
            } == 0 {
                return Err(Error::last_os_error());
            }
        }
        // SAFETY: child_policy remains live through attribute-list destruction.
        if unsafe {
            UpdateProcThreadAttribute(
                attributes.0, 0, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY as usize,
                (&raw const child_policy).cast(), size_of::<u32>(), null_mut(), null(),
            )
        } == 0 {
            return Err(Error::last_os_error());
        }
        let created = image.create(&attributes, input.as_handle(), output.as_handle());
        drop(attributes);
        if created.is_err() && option_env!("TRIAI_READER_PROBE") == Some("1") {
            let mut nested = 0;
            // SAFETY: the current process pseudo-handle is valid and the output is writable.
            if unsafe { IsProcessInJob(GetCurrentProcess(), null_mut(), &mut nested) } != 0 {
                eprintln!("Windows reader: host in job={}", nested != 0);
            }
            if let Ok(info) = self.accounting() {
                eprintln!("Windows reader: job total={} active={} terminated={}",
                    info.TotalProcesses, info.ActiveProcesses, info.TotalTerminatedProcesses);
            }
        }
        // No spare host-side copy of the worker's ends may suppress EOF.
        drop((input, output));
        SuspendedReader::verified(self, created?, host, image, &container)
    }

    /// Check the original process handle while its initial thread is still
    /// suspended. A PID or membership in an arbitrary job is insufficient.
    pub(super) fn verify_member(&self, process: BorrowedHandle<'_>) -> io::Result<()> {
        let mut member = 0;
        // SAFETY: both handles are borrowed for the duration of this call.
        if unsafe {
            IsProcessInJob(process.as_raw_handle(), self.job.as_raw_handle(), &mut member)
        } == 0 {
            return Err(Error::last_os_error());
        }
        let accounting = self.accounting()?;
        if !self.used || member == 0
            || accounting.TotalProcesses != 1 || accounting.ActiveProcesses != 1
            || accounting.TotalTerminatedProcesses != 0
        {
            return Err(denied());
        }
        self.verify_limits()
    }

    fn accounting(&self) -> io::Result<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION> {
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let mut written = 0;
        let length = size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
        // SAFETY: the class, size and initialized output structure match.
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(), JobObjectBasicAccountingInformation,
                (&raw mut accounting).cast(), length, &mut written,
            )
        } == 0 {
            return Err(Error::last_os_error());
        }
        if written != length {
            return Err(denied());
        }
        Ok(accounting)
    }

    /// Consume the job even on failure, so kill-on-close remains a fallback.
    /// The caller waits for process exit before releasing the scheduler slot.
    pub(super) fn cancel(self) -> io::Result<()> {
        // SAFETY: the owned job is live and dedicated to this single worker.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 77) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }
}
