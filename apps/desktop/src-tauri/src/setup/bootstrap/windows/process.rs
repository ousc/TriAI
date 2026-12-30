//! One invocation of the bootstrap image pinned by the caller. No shell,
//! ambient environment, persistent service or inherited desktop handles.
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read, Write},
    mem::size_of_val,
    os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}},
    path::Path,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_BROKEN_PIPE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    System::{
        JobObjects::{
            CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Pipes::{CreatePipe, PeekNamedPipe},
        SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW},
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
            InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
            QueryFullProcessImageNameW, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
            TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

type Reply<T> = Result<T, &'static str>;
const IO: &str = "UNAVAILABLE";
const INVALID: &str = "BAD_FRAME";
const MAX_INPUT: usize = 8 + 2 * triai_daemon::selection_binding::MAX_PROFILE;
const MAX_OUTPUT: usize = 4096;
const POLL: Duration = Duration::from_millis(10);

fn command(args: &[OsString]) -> Reply<Vec<u16>> {
    // lpApplicationName supplies the absolute path separately. Quote every
    // argument using the Windows CRT rules, including trailing backslashes.
    let mut line: Vec<u16> = "triai-bootstrap.exe".encode_utf16().collect();
    for arg in args {
        line.extend([32, 34]);
        let mut slashes = 0;
        for unit in arg.encode_wide() {
            if unit == 0 || line.len() + slashes >= 32767 { return Err(INVALID); }
            if unit == 92 {
                slashes += 1;
                continue;
            }
            let n = if unit == 34 { 2 * slashes + 1 } else { slashes };
            line.extend(std::iter::repeat_n(92, n));
            line.push(unit);
            slashes = 0;
        }
        line.extend(std::iter::repeat_n(92, 2 * slashes));
        line.push(34);
        if line.len() >= 32767 { return Err(INVALID); }
    }
    line.push(0);
    Ok(line)
}

pub(super) fn system_path(windows: bool) -> Reply<Vec<u16>> {
    let mut path = vec![0u16; 32768];
    // SAFETY: both functions accept a writable buffer sized in UTF-16 units.
    let n = unsafe {
        if windows { GetSystemWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) }
        else { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) }
    } as usize;
    if !(3..path.len()).contains(&n) || path[n] != 0 || path[..n].contains(&0)
        || !u8::try_from(path[0]).is_ok_and(|c| c.is_ascii_alphabetic())
        || path[1..3] != [58, 92]
    { return Err(IO); }
    path.truncate(n + 1);
    Ok(path)
}

fn pipe() -> Reply<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: null security attributes create non-inheritable endpoints.
    if unsafe { CreatePipe(&mut read, &mut write, null(), 65536) } == 0 { return Err(IO); }
    // SAFETY: successful creation transferred both handles.
    Ok(unsafe { (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)) })
}

struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: initialized exactly once, with storage still alive.
        unsafe { DeleteProcThreadAttributeList(self.0); }
    }
}

struct Child {
    job: OwnedHandle,
    process: OwnedHandle,
}

impl Child {
    fn empty(&self) -> Reply<bool> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let size = size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
        let mut bytes = 0;
        // SAFETY: class and output buffer agree, job is alive.
        if unsafe { QueryInformationJobObject(self.job.as_raw_handle(),
            JobObjectBasicAccountingInformation, (&raw mut info).cast(), size, &mut bytes)
        } == 0 || bytes != size { return Err(IO); }
        Ok(info.ActiveProcesses == 0)
    }

    fn exited(&self) -> Reply<bool> {
        let handle = self.process.as_raw_handle();
        // SAFETY: nonblocking wait on the original process, never a PID lookup.
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_TIMEOUT => Ok(false),
            WAIT_OBJECT_0 => {
                let mut status = 0;
                // SAFETY: the process is signalled and status is writable.
                if unsafe { GetExitCodeProcess(handle, &mut status) } == 0 {
                    return Err(IO);
                }
                match status {
                    0 => Ok(true),
                    triai_daemon::selection_binding::SELECTION_CHANGED => Err("STALE"),
                    triai_daemon::selection_binding::SELECTION_DENIED => Err("FORBIDDEN"),
                    triai_daemon::selection_binding::NO_SOURCES => Err("NO_SOURCES"),
                    triai_daemon::selection_binding::INVALID_SOURCES => Err("INVALID_SOURCES"),
                    triai_daemon::selection_binding::OFFLINE => Err("OFFLINE"),
                    _ => Err("BOOTSTRAP_EXIT"),
                }
            }
            _ => Err(IO),
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: terminate all descendants even if the bootstrap itself
        // has exited. Also cover an unexpected job membership failure.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
            TerminateProcess(self.process.as_raw_handle(), 1);
            WaitForSingleObject(self.process.as_raw_handle(), 5000);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && matches!(self.empty(), Ok(false)) {
            thread::sleep(POLL);
        }
        // Last handle close also enforces KILL_ON_JOB_CLOSE on any error.
    }
}

fn create(exe: &Path, args: &[OsString], input: OwnedHandle, output: OwnedHandle)
    -> Reply<(Child, OwnedHandle)>
{
    let application: Vec<u16> = exe.as_os_str().encode_wide().collect();
    if !exe.is_absolute() || application.contains(&0) || application.len() >= 32767 {
        return Err(INVALID);
    }
    let mut application = application;
    application.push(0);
    let mut line = command(args)?;
    let directory = system_path(false)?;
    let root = system_path(true)?;
    let mut host = Vec::new();
    if let Some(dir) = super::super::clause_dir() {
        host.extend("TRIAI_CLAUSE_HOST=".encode_utf16());
        host.extend(dir.as_os_str().encode_wide());
        host.push(0);
    }
    if std::env::var("TRIAI_STRUCTURE").as_deref()==Ok("1") {
        host.extend("TRIAI_STRUCTURE=1".encode_utf16());
        host.push(0);
    }
    let environment: Vec<u16> = "SystemRoot=".encode_utf16().chain(root.iter().copied())
        .chain(host).chain("windir=".encode_utf16()).chain(root.iter().copied()).chain([0]).collect();
    if environment.len() > 32767 { return Err(IO); }

    // SAFETY: unnamed job, no inheritable job handle, no breakaway flags.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() { return Err(IO); }
    // SAFETY: the returned handle is uniquely owned.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: limits is the exact size and type requested by the class.
    if unsafe { SetInformationJobObject(raw, JobObjectExtendedLimitInformation,
        (&raw const limits).cast(), size_of_val(&limits) as u32) } == 0 { return Err(IO); }

    let mut size = 0;
    // SAFETY: query allocation size for exactly two attributes.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size); }
    if !(1..=65536).contains(&size) { return Err(IO); }
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = storage.as_mut_ptr().cast();
    let jobs = [raw];
    let pipes = [input.as_raw_handle(), output.as_raw_handle()];
    // SAFETY: pointer-aligned allocation lives beyond the attribute guard.
    if unsafe { InitializeProcThreadAttributeList(list, 2, 0, &mut size) } == 0 { return Err(IO); }
    let attributes = Attributes(list);
    for (key, values) in [
        (PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice()),
        (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, pipes.as_slice()),
    ] {
        // SAFETY: both arrays and all handles outlive the attributes.
        if unsafe { UpdateProcThreadAttribute(attributes.0, 0, key as usize, values.as_ptr().cast(),
            size_of_val(values), null_mut(), null()) } == 0 { return Err(IO); }
    }
    let mut startup = STARTUPINFOEXW::default();
    startup.lpAttributeList = attributes.0;
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = pipes[0];
    startup.StartupInfo.hStdOutput = pipes[1];
    startup.StartupInfo.hStdError = null_mut();
    let mut process = PROCESS_INFORMATION::default();
    for handle in pipes {
        // SAFETY: only child pipe ends are temporarily inheritable.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(IO);
        }
    }
    let flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT
        | EXTENDED_STARTUPINFO_PRESENT;
    // SAFETY: explicit image, mutable quoted command line, double-NUL environment.
    // Windows applies the job and handle allowlist atomically at creation.
    let created = unsafe { CreateProcessW(application.as_ptr(), line.as_mut_ptr(), null(), null(),
        1, flags, environment.as_ptr().cast(), directory.as_ptr(), (&raw const startup).cast(),
        &mut process) };
    drop(attributes);
    drop((input, output));
    if created == 0 { return Err(IO); }
    // SAFETY: success transfers ownership of both handles to this process.
    let process_handle = unsafe { OwnedHandle::from_raw_handle(process.hProcess) };
    let thread = unsafe { OwnedHandle::from_raw_handle(process.hThread) };
    let child = Child { job, process: process_handle };
    let mut member = 0;
    let mut image = vec![0u16; 32768];
    let mut n = image.len() as u32;
    // SAFETY: process is still suspended, output buffers are valid.
    if unsafe { IsProcessInJob(process.hProcess, raw, &mut member) } == 0 || member == 0
        || unsafe { QueryFullProcessImageNameW(process.hProcess, 0, image.as_mut_ptr(), &mut n) } == 0
        || n == 0 || n as usize >= image.len()
    { return Err(IO); }
    use std::os::windows::ffi::OsStringExt;
    let launched = OsString::from_wide(&image[..n as usize]);
    if Path::new(&launched).canonicalize().map_err(|_| IO)? != exe.canonicalize().map_err(|_| IO)? {
        return Err("FORBIDDEN");
    }
    Ok((child, thread))
}

fn drain(pipe: &mut File, result: &mut Vec<u8>) -> Reply<bool> {
    let mut count = 0;
    // SAFETY: this is the sole reader. Never perform a blocking read for
    // more than the number of bytes already present in the pipe.
    if unsafe { PeekNamedPipe(pipe.as_raw_handle(), null_mut(), 0, null_mut(), &mut count,
        null_mut()) } == 0
    {
        if io::Error::last_os_error().raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
            return Ok(true);
        }
        return Err(IO);
    }
    let start = result.len();
    if count as usize > MAX_OUTPUT - start { return Err(INVALID); }
    if count != 0 {
        result.resize(start + count as usize, 0);
        pipe.read_exact(&mut result[start..]).map_err(|_| IO)?;
    }
    Ok(false)
}

pub(super) fn run(
    exe: &Path,
    args: &[OsString],
    input: &[u8],
    active: impl Fn() -> bool,
) -> Reply<Vec<u8>> {
    if input.is_empty() || input.len() > MAX_INPUT { return Err(INVALID); }
    let deadline = Instant::now() + super::super::INDEX_TIMEOUT;
    let check = || {
        if !active() { return Err("STALE"); }
        if Instant::now() >= deadline { return Err("BOOTSTRAP_TIMEOUT"); }
        Ok(())
    };
    check()?;
    let (stdin, writer) = pipe()?;
    let (reader, stdout) = pipe()?;
    let mut reply = File::from(reader);
    let (child, primary) = create(exe, args, stdin, stdout)?;
    check()?;
    // SAFETY: the unique primary thread is suspended exactly once.
    if unsafe { ResumeThread(primary.as_raw_handle()) } != 1 { return Err(IO); }
    drop(primary);
    thread::scope(move |scope| {
        // Drop the process tree *before* the scoped write is joined on any
        // failure. Even if a child never consumes stdin it cannot own the clock.
        let running = child;
        check()?;
        let sending = thread::Builder::new().spawn_scoped(scope, move || {
            let mut pipe = File::from(writer);
            pipe.write_all(input)
        }).map_err(|_| IO)?;
        let mut bytes = Vec::new();
        let mut eof = false;
        loop {
            check()?;
            // An early denial can close stdin before the write completes.
            // Only the pinned child's exit code can classify that failure.
            let exited = running.exited()?;
            if !eof { eof = drain(&mut reply, &mut bytes)?; }
            if exited && eof && sending.is_finished() {
                sending.join().map_err(|_| IO)?.map_err(|_| IO)?;
                if !running.empty()? { return Err(IO); }
                check()?;
                return Ok(bytes);
            }
            thread::sleep(POLL);
        }
    })
}
