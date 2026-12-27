//! One request, one response, then EOF. Only WindowsReader (issued after
//! READY) can start an exchange. There is no independent raw pipe API.
use super::{Process, SuspendedReader};
use crate::{
    protocol::Error,
    reader::{
        Job, MAX_TRANSFER, Operation, Reply, map_store, require_verified_reader,
        windows::{WindowsReader, available},
    },
};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::io::AsRawHandle,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};
use triai_core::session::Grant;
use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{GetExitCodeProcess, WaitForSingleObject},
};

const BLOCK: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(3);

// Never allocate an unbounded JSON request and check its length afterwards.
struct Request<'a> {
    bytes: Vec<u8>,
    check: &'a dyn Fn() -> Result<(), Error>,
    next_check: usize,
    failure: Option<Error>,
}

impl Write for Request<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_TRANSFER as usize - self.bytes.len() {
            self.failure = Some(Error::BadFrame);
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self.bytes.len() + bytes.len() >= self.next_check {
            if let Err(reason) = (self.check)() {
                self.failure = Some(reason);
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            self.next_check = self.bytes.len() + bytes.len() + BLOCK;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Process {
    fn exit_code(&mut self) -> Result<Option<u32>, Error> {
        let process = self.handle.as_raw_handle();
        // SAFETY: original process handle, nonblocking wait. Exit codes are
        // meaningful only after the kernel signals this exact process.
        match unsafe { WaitForSingleObject(process, 0) } {
            WAIT_TIMEOUT => return Ok(None),
            WAIT_OBJECT_0 => self.exited = true,
            _ => return Err(Error::Internal),
        }
        let mut code = 0;
        // SAFETY: handle remains live and code is a writable DWORD.
        if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
            return Err(Error::Internal);
        }
        Ok(Some(code))
    }

    fn status(&mut self) -> Result<bool, Error> {
        match self.exit_code()? {
            None => Ok(false),
            Some(0) => Ok(true),
            Some(65) => Err(Error::BadFrame),
            Some(77) => Err(Error::Forbidden),
            _ => Err(Error::Internal),
        }
    }
}

enum ReadState {
    Empty,
    Progress,
    Eof,
}

// A synchronous anonymous pipe has exactly one host reader. Only issue a
// read for bytes already available; a stalled child must not own the clock.
fn drain(pipe: &mut File, reply: &mut Vec<u8>) -> Result<ReadState, Error> {
    let count = match available(pipe.as_raw_handle()) {
        Ok(0) => return Ok(ReadState::Empty),
        Ok(n) => n,
        Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => return Ok(ReadState::Eof),
        Err(_) => return Err(Error::Internal),
    };
    let start = reply.len();
    if count > MAX_TRANSFER as usize - start {
        return Err(Error::BadFrame);
    }
    reply.resize(start + count.min(BLOCK), 0);
    pipe.read_exact(&mut reply[start..]).map_err(|_| Error::BadFrame)?;
    Ok(ReadState::Progress)
}

impl WindowsReader {
    /// Candidate-only startup diagnostic. Require the pinned worker's checked
    /// READY, then its refusal of an empty input. Never issue a query or
    /// return a guard. Success says nothing about access to external resources.
    ///
    /// # Safety
    /// The caller must exclude concurrent process creation with ambient
    /// handle inheritance for the duration of this diagnostic.
    pub unsafe fn verify_restricted_startup() -> Result<(), Error> {
        Self::verify_installed_pair().map_err(|_| Error::Forbidden)?;
        // Stay inside the worker's own five-second idle cutoff so an
        // unresponsive pipe cannot pass merely by timing out in the child.
        let deadline = Instant::now() + Duration::from_secs(5);
        // SAFETY: exclusive process creation is required by the caller above.
        let WindowsReader(mut child) = unsafe { crate::reader::windows::start_windows_reader(|| Ok(())) }?;
        child.verify_running().map_err(|_| Error::Forbidden)?;
        if available(child.reply.as_raw_handle()).ok() != Some(0) {
            return Err(Error::BadFrame);
        }
        drop(child.input.take().ok_or(Error::Forbidden)?);
        loop {
            if Instant::now() >= deadline {
                child.cancel_and_wait().map_err(|_| Error::Internal)?;
                return Err(Error::Timeout);
            }
            match child.process.exit_code()? {
                None => thread::sleep(POLL),
                Some(77) => break,
                Some(_) => return Err(Error::Forbidden),
            }
        }
        // No response bytes, surviving writer, or host-forced termination.
        match available(child.reply.as_raw_handle()) {
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32)
                && Instant::now() < deadline => Ok(()),
            _ => Err(Error::BadFrame),
        }
    }

    // Kept private to reader until Job::run_checked can dispatch on Windows.
    // Even an internal caller cannot enable this by accepting a handshake.
    #[allow(dead_code)]
    pub(in crate::reader) fn run(
        self,
        job: Job<'_>,
        grant: &Grant,
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<Reply, Error> {
        require_verified_reader()?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let authorized = || {
            require_verified_reader()?;
            check()?;
            job.lease.revision(grant).map_err(map_store)?;
            if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
        };
        authorized()?;
        let mut request = Request {
            bytes: Vec::new(), check: &authorized, next_check: BLOCK, failure: None,
        };
        serde_json::to_writer(&mut request, &job.input)
            .map_err(|_| request.failure.unwrap_or(Error::Internal))?;
        self.0.verify_running().map_err(|_| Error::Forbidden)?;
        if available(self.0.reply.as_raw_handle()).ok() != Some(0) {
            return Err(Error::BadFrame);
        }
        authorized()?;
        let bytes = self.exchange(request.bytes, &authorized)?;
        authorized()?;
        let result = serde_json::from_slice::<Result<Reply, Error>>(&bytes)
            .map_err(|_| Error::BadFrame)?;
        authorized()?;
        let reply = result?;
        match (&job.input.operation, &reply) {
            (Operation::Ask(_), Reply::Member(_)) | (Operation::Explain { .. }, Reply::Honey(_)) => {}
            (Operation::Wire { .. }, Reply::Wire { value, .. })
                if value["workspace"] == job.input.workspace && value["release"] == job.input.release => {}
            _ => return Err(Error::BadFrame),
        }
        Ok(reply)
    }

    fn exchange(
        self,
        bytes: Vec<u8>,
        authorized: &dyn Fn() -> Result<(), Error>,
    ) -> Result<Vec<u8>, Error> {
        require_verified_reader()?;
        let written = AtomicBool::new(false);
        let request_complete = &written;
        thread::scope(move |scope| {
            // Move the guard INSIDE the scope. Even on unwind the job closes
            // before scoped threads are joined, releasing a blocked WriteFile.
            let mut child = self.0;
            let mut input = File::from(child.input.take().ok_or(Error::Forbidden)?);
            let (waiting, requests) = mpsc::channel();
            let (permit, allowed) = mpsc::channel();
            let writer = thread::Builder::new().name("triai-reader-input".into())
                .spawn_scoped(scope, move || {
                    for block in bytes.chunks(BLOCK) {
                        waiting.send(()).map_err(|_| Error::Cancelled)?;
                        allowed.recv().map_err(|_| Error::Cancelled)?;
                        input.write_all(block).map_err(|_| Error::Internal)?;
                    }
                    // Publish completion before closing the only writer so a
                    // reply triggered by EOF cannot race ahead of the flag.
                    request_complete.store(true, Ordering::Release);
                    drop(input);
                    Ok::<_, Error>(())
                }).map_err(|_| Error::Internal)?;
            let result = supervise(&mut child, requests, &permit, request_complete, authorized);
            drop(permit);
            // Terminate before joining. A reader that never drains stdin must
            // not retain the worker thread or the host's scheduler slot.
            let cleanup = if result.is_err() {
                child.cancel_and_wait().map_err(|_| Error::Internal)
            } else {
                Ok(())
            };
            let write = writer.join().map_err(|_| Error::Internal)?;
            cleanup?;
            let reply = result?;
            write?;
            Ok(reply)
        })
    }
}

fn supervise(
    child: &mut SuspendedReader,
    requests: mpsc::Receiver<()>,
    permit: &mpsc::Sender<()>,
    request_complete: &AtomicBool,
    authorized: &dyn Fn() -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    let mut reply = Vec::new();
    let mut exited = false;
    loop {
        authorized()?;
        if !exited {
            exited = child.process.status()?;
        }
        match drain(&mut child.reply, &mut reply)? {
            ReadState::Progress if request_complete.load(Ordering::Acquire) => continue,
            ReadState::Progress => return Err(Error::BadFrame),
            ReadState::Eof if exited => return Ok(reply),
            ReadState::Empty if exited => return Err(Error::BadFrame),
            _ => {}
        }
        match requests.recv_timeout(POLL) {
            Ok(()) => {
                authorized()?;
                permit.send(()).map_err(|_| Error::Internal)?;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(POLL),
        }
    }
}
