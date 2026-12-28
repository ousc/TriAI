//! One request, one response, then EOF. Only WindowsReader (issued after
//! READY) can start an exchange. There is no independent raw pipe API.
use super::{Process, SuspendedReader};
use crate::{
    protocol::Error,
    reader::{
        Job, MAX_TRANSFER, Operation, Reply, map_store,
        windows::{WindowsReader, available, local},
    },
};
use std::{
    fs::File,
    io::{Read, Write},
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
    Storage::FileSystem::FlushFileBuffers,
    System::Threading::{GetExitCodeProcess, WaitForSingleObject},
};

const BLOCK: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(3);

impl Process {
    pub(super) fn exit_code(&mut self) -> Result<Option<u32>, Error> {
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

// The synchronous reply pipe has exactly one host reader. Only issue a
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
        let trace = |message: &str| {
            if option_env!("TRIAI_READER_PROBE") == Some("1") {
                eprintln!("Windows reader: {message}");
            }
        };
        Self::verify_installed_pair().map_err(|_| Error::Forbidden)?;
        // Stay inside the worker's own five-second idle cutoff so an
        // unresponsive pipe cannot pass merely by timing out in the child.
        let deadline = Instant::now() + Duration::from_secs(5);
        // SAFETY: exclusive process creation is required by the caller above.
        let WindowsReader(mut child) = unsafe { crate::reader::windows::start_windows_reader(|| Ok(())) }
            .inspect_err(|_| trace("restricted startup did not finish"))?;
        child.verify_running().inspect_err(|_| trace("running identity changed after READY"))
            .map_err(|_| Error::Forbidden)?;
        if available(child.reply.as_raw_handle()).ok() != Some(0) {
            trace("unexpected response or closed pipe before input EOF");
            return Err(Error::BadFrame);
        }
        drop(child.input.take().ok_or(Error::Forbidden)?);
        trace("input EOF sent");
        loop {
            if Instant::now() >= deadline {
                trace("timeout awaiting empty-input refusal");
                child.cancel_and_wait().map_err(|_| Error::Internal)?;
                return Err(Error::Timeout);
            }
            match child.process.exit_code().inspect_err(|_| trace("refusal status unavailable"))? {
                None => thread::sleep(POLL),
                Some(77) => break,
                Some(code) => {
                    if option_env!("TRIAI_READER_PROBE") == Some("1") {
                        eprintln!("Windows reader: unexpected refusal status {code:#010x}");
                    }
                    return Err(Error::Forbidden);
                }
            }
        }
        // No response bytes, surviving writer, or host-forced termination.
        match available(child.reply.as_raw_handle()) {
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32)
                && Instant::now() < deadline => {
                    trace("empty input refused with 77 and output EOF");
                    Ok(())
                }
            _ => {
                trace("exit 77 without timely output EOF");
                Err(Error::BadFrame)
            }
        }
    }

    // A handshaken process is single-use and cannot substitute a different
    // image, acquire replay access or override platform admission.
    pub(in crate::reader) fn run(
        self,
        installed_worker: &std::path::Path,
        job: Job<'_>,
        grant: &Grant,
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<Reply, Error> {
        if !self.0.local {
            return Err(Error::Forbidden);
        }
        local::production()?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let authorized = || {
            check()?;
            job.lease.revision(grant).map_err(map_store)?;
            if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
        };
        authorized()?;
        local::permitted(&job.input)?;
        self.0.image.identity.check_path(installed_worker).map_err(|_| Error::Forbidden)?;
        self.0.verify_running().map_err(|_| Error::Forbidden)?;
        let request = crate::reader::request::encode(&job.input, &authorized)?;
        self.0.verify_running().map_err(|_| Error::Forbidden)?;
        if available(self.0.reply.as_raw_handle()).ok() != Some(0) {
            return Err(Error::BadFrame);
        }
        authorized()?;
        let bytes = self.exchange(request, &authorized)?;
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
        authorized()?;
        Ok(reply)
    }

    fn exchange(
        self,
        bytes: Vec<u8>,
        authorized: &dyn Fn() -> Result<(), Error>,
    ) -> Result<Vec<u8>, Error> {
        authorized()?;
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
                    // SAFETY: the server owns this sole directional writer.
                    // Wait for the named-pipe client to consume every byte
                    // before closing. The supervisor kills a stalled reader.
                    if unsafe { FlushFileBuffers(input.as_raw_handle()) } == 0 {
                        return Err(Error::Internal);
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
                child.verify_running().map_err(|_| Error::Forbidden)?;
                authorized()?;
                permit.send(()).map_err(|_| Error::Internal)?;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(POLL),
        }
    }
}
