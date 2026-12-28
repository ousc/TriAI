//! Fixed one-shot parent protocol: no inherited handles, environment,
//! workspace, pipe name, or request. The only reply is the exit code of the
//! original process plus independent kernel accounting for the process tree.
use super::{Process, system_directory};
use crate::{
    protocol::Error,
    reader::windows::{Attributes, ReaderJob, WindowsReader, denied, identity::Identity},
};
use std::{
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{
    JobObjects::TerminateJobObject,
    Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
        ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
    },
};

struct Launch {
    job: ReaderJob,
    process: Process,
    drained: bool,
}

impl Drop for Launch {
    fn drop(&mut self) {
        if self.drained { return; }
        // SAFETY: only the outer job created here. On cancellation also kill
        // the descendant, even if the launcher has already exited. Closing
        // the job on return remains a fallback if termination fails.
        if unsafe { TerminateJobObject(self.job.job.as_raw_handle(), 77) } != 0 {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until
                && self.job.accounting().is_ok_and(|a| a.ActiveProcesses != 0)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn suspended(host: &Identity) -> io::Result<Launch> {
    let job = ReaderJob::launcher_job()?;
    let jobs = [job.job.as_raw_handle()];
    let mut size = 0;
    // SAFETY: sizing call only, followed by stable pointer-aligned storage.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
    if !(1..=65536).contains(&size) { return Err(denied()); }
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list: LPPROC_THREAD_ATTRIBUTE_LIST = storage.as_mut_ptr().cast();
    // SAFETY: the allocation covers size bytes until attributes is dropped.
    if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let attributes = Attributes(list);
    // SAFETY: the job handle and array outlive the list. No post-spawn
    // assignment window and no fallback when nested jobs are unsupported.
    if unsafe {
        UpdateProcThreadAttribute(
            attributes.0, 0, PROC_THREAD_ATTRIBUTE_JOB_LIST as usize, jobs.as_ptr().cast(),
            std::mem::size_of_val(&jobs), null_mut(), null(),
        )
    } == 0 {
        return Err(io::Error::last_os_error());
    }
    let path: Vec<u16> = host.launch_path()?.as_os_str().encode_wide().chain([0]).collect();
    let mut command: Vec<u16> = "triai-daemon.exe --verify-reader-startup"
        .encode_utf16().chain([0]).collect();
    let directory = system_directory()?;
    let environment = [0u16; 2];
    let mut startup = STARTUPINFOEXW::default();
    startup.lpAttributeList = attributes.0;
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: application and directory are terminated, command is writable,
    // environment is empty and double-terminated. All standard handles null,
    // bInheritHandles FALSE. The suspended process cannot start another child.
    if unsafe {
        CreateProcessW(
            path.as_ptr(), command.as_mut_ptr(), null(), null(), 0,
            CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT
                | EXTENDED_STARTUPINFO_PRESENT,
            environment.as_ptr().cast(), directory.as_ptr(), (&raw const startup).cast(),
            &mut info,
        )
    } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful creation transferred both handles exactly once.
    let process = unsafe { Process {
        handle: OwnedHandle::from_raw_handle(info.hProcess),
        thread: Some(OwnedHandle::from_raw_handle(info.hThread)),
        exited: false,
    } };
    drop(attributes);
    let mut launch = Launch { job, process, drained: false };
    launch.job.used = true;
    let child = launch.process.handle.as_handle();
    host.verify_process(child)?;
    launch.job.verify_member(child)?;
    Ok(launch)
}

impl WindowsReader {
    /// Run the installed daemon's single-purpose startup check in a separate
    /// process. The caller supplies the independently approved daemon digest
    /// and a live authorization check. Success proves only the empty-input
    /// diagnostic, never admission, a usable worker, or permission to query.
    pub fn verify_dedicated_startup(
        daemon_sha256: &[u8; 32],
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<(), Error> {
        // Never turn a diagnostic build with a modified environment or
        // deterministic probe identity into an installed-startup result.
        if option_env!("TRIAI_READER_PROBE").is_some()
            || option_env!("TRIAI_WINDOWS_ENV_PROBE").is_some()
            || option_env!("TRIAI_WINDOWS_PROBE_ID").is_some()
        {
            return Err(Error::Forbidden);
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        let guard = || {
            check()?;
            if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
        };
        guard()?;
        let (host, _reader) = Identity::launcher(daemon_sha256).map_err(|_| Error::Forbidden)?;
        guard()?;
        let mut launch = suspended(&host).map_err(|_| Error::Forbidden)?;
        guard()?;
        let thread = launch.process.thread.take().ok_or(Error::Forbidden)?;
        // SAFETY: the retained primary thread of the image-checked child.
        if unsafe { ResumeThread(thread.as_raw_handle()) } != 1 {
            return Err(Error::Forbidden);
        }
        drop(thread);
        loop {
            guard()?;
            let code = launch.process.exit_code()?;
            let counts = launch.job.accounting().map_err(|_| Error::Forbidden)?;
            if counts.TotalProcesses > 2 || counts.TotalTerminatedProcesses != 0 {
                return Err(Error::Forbidden);
            }
            if let Some(status) = code {
                if status != 0 || counts.TotalProcesses != 2 {
                    return Err(Error::Forbidden);
                }
                if counts.ActiveProcesses == 0 {
                    launch.job.verify_limits().map_err(|_| Error::Forbidden)?;
                    guard()?;
                    launch.drained = true;
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
