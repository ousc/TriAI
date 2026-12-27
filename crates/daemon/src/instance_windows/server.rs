//! The listener and each accepted pipe have independent, permanent stop
//! events. No overlapped server handle escapes as a synchronous File.
use super::*;
use std::{
    io::{Read, Write},
    net::Shutdown,
    ptr::null,
    sync::Arc,
};
use windows_sys::Win32::{
    Foundation::{ERROR_IO_PENDING, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::{ReadFile, WriteFile},
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
    },
};

fn event() -> io::Result<OwnedHandle> {
    // SAFETY: private, non-inheritable, manual-reset event, initially clear.
    let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
    if handle.is_null() { return Err(Error::last_os_error()); }
    // SAFETY: successful CreateEventW transfers one owned handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn signal(stop: &OwnedHandle) -> io::Result<()> {
    // SAFETY: stop stays live throughout the call and is never reset.
    if unsafe { SetEvent(stop.as_raw_handle()) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

fn active(stop: &OwnedHandle) -> io::Result<()> {
    // SAFETY: stop is a valid event borrowed for this poll.
    match unsafe { WaitForSingleObject(stop.as_raw_handle(), 0) } {
        WAIT_TIMEOUT => Ok(()),
        WAIT_OBJECT_0 => Err(ErrorKind::ConnectionAborted.into()),
        _ => Err(Error::last_os_error()),
    }
}

fn millis(timeout: Duration) -> io::Result<u32> {
    let value = timeout.as_nanos().div_ceil(1_000_000);
    if value == 0 || value >= u128::from(u32::MAX) {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(value as u32)
}

enum Operation<'a> {
    Connect,
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}

fn run(file: &File, stop: &OwnedHandle, timeout: Duration, op: Operation<'_>) -> io::Result<usize> {
    let wait = millis(timeout)?;
    let done = event()?;
    active(stop)?;
    let pipe = file.as_raw_handle();
    let events = [stop.as_raw_handle(), done.as_raw_handle()];
    let mut state = OVERLAPPED { hEvent: events[1], ..Default::default() };
    // Retain one raw pointer throughout. Never reborrow the structure
    // while the kernel may be updating the completion fields.
    let pending = &raw mut state;
    let mut count = 0;
    let connecting = matches!(&op, Operation::Connect);
    // SAFETY: each call owns a distinct OVERLAPPED and event. The borrowed
    // buffer, state and both handles stay live until completion below. After
    // IO_PENDING there must be no early return or unwind before the drain.
    let immediate = unsafe {
        match op {
            Operation::Connect => ConnectNamedPipe(pipe, pending),
            Operation::Read(bytes) => ReadFile(pipe, bytes.as_mut_ptr(),
                bytes.len().min(u32::MAX as usize) as u32, null_mut(), pending),
            Operation::Write(bytes) => WriteFile(pipe, bytes.as_ptr(),
                bytes.len().min(u32::MAX as usize) as u32, null_mut(), pending),
        }
    };
    if immediate == 0 {
        let error = Error::last_os_error();
        match error.raw_os_error() {
            Some(code) if connecting && code == ERROR_PIPE_CONNECTED as i32 => {
                // Client opened before ConnectNamedPipe. No outstanding I/O.
                return active(stop).map(|_| 0);
            }
            Some(code) if code == ERROR_IO_PENDING as i32 => {}
            _ => return Err(error),
        }
        // SAFETY: stop takes precedence if both events are signaled.
        let result = unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, wait) };
        if result != WAIT_OBJECT_0 + 1 {
            let cause = match result {
                WAIT_TIMEOUT => Error::from(ErrorKind::TimedOut),
                WAIT_OBJECT_0 => Error::from(ErrorKind::ConnectionAborted),
                _ => Error::last_os_error(),
            };
            // SAFETY: request only this operation's cancellation. Even if
            // CancelIoEx loses a completion race or fails, wait for the final
            // result before releasing the event, OVERLAPPED or buffer.
            unsafe {
                CancelIoEx(pipe, pending);
                GetOverlappedResult(pipe, pending, &mut count, 1);
            }
            return Err(cause);
        }
    }
    // SAFETY: the request completed immediately or its own event fired.
    if unsafe { GetOverlappedResult(pipe, pending, &mut count, 1) } == 0 {
        return Err(Error::last_os_error());
    }
    active(stop)?;
    Ok(count as usize)
}

pub struct ServerListener {
    instance: Instance,
    stop: OwnedHandle,
}

impl Instance {
    /// Uses the same directory lock, first-instance claim and SID restrictions
    /// as acquire(), without changing the legacy synchronous File contract.
    pub fn acquire_overlapped(root: impl AsRef<Path>) -> io::Result<ServerListener> {
        Ok(ServerListener {
            instance: Self::acquire_mode(root.as_ref(), true)?,
            stop: event()?,
        })
    }
}

impl ServerListener {
    pub fn root(&self) -> &Path { self.instance.root() }
    pub fn endpoint(&self) -> &Path { self.instance.endpoint() }

    pub fn shutdown(&self) -> io::Result<()> { signal(&self.stop) }

    pub fn accept_timeout(&self, timeout: Duration) -> io::Result<ServerPeer> {
        millis(timeout)?;
        active(&self.stop)?;
        let mut slot = self.instance.pending.try_lock().map_err(|_| ErrorKind::WouldBlock)?;
        let result = run(&slot, &self.stop, timeout, Operation::Connect);
        active(&self.stop)?;
        // A timeout can race a successful connection. Replace even on error,
        // keeping the old instance open until the next one owns the name.
        let next = self.instance.location.create_pipe(false, true).inspect_err(|_| {
            let _ = self.shutdown();
        })?;
        let connected = std::mem::replace(&mut *slot, next);
        drop(slot);
        result?;
        let peer = self.instance.location.authenticate(connected, true)?;
        let stop = event()?;
        active(&self.stop)?;
        Ok(ServerPeer { peer, stop })
    }
}

pub struct ServerPeer {
    peer: Peer,
    stop: OwnedHandle,
}

impl ServerPeer {
    pub fn peer(&self) -> &Peer { &self.peer }
    pub fn sid(&self) -> &str { self.peer.sid() }
    pub fn into_stream(self) -> ServerPipe {
        ServerPipe(Arc::new(Shared {
            file: self.peer.into_stream(),
            stop: self.stop,
            read: Mutex::new(Duration::from_secs(35)),
            write: Mutex::new(Duration::from_secs(30)),
        }))
    }
}

struct Shared {
    file: File,
    stop: OwnedHandle,
    read: Mutex<Duration>,
    write: Mutex<Duration>,
}

/// Clone once per direction. The timeout applies to each I/O operation.
/// Shutdown or a failed transfer ends both directions permanently because a
/// partially sent or consumed frame cannot safely be retried on this pipe.
#[derive(Clone)]
pub struct ServerPipe(Arc<Shared>);

impl ServerPipe {
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        if how != Shutdown::Both { return Err(ErrorKind::Unsupported.into()); }
        signal(&self.0.stop)
    }

    fn configure(slot: &Mutex<Duration>, timeout: Option<Duration>) -> io::Result<()> {
        let timeout = timeout.ok_or(ErrorKind::InvalidInput)?;
        millis(timeout)?;
        *slot.try_lock().map_err(|_| ErrorKind::WouldBlock)? = timeout;
        Ok(())
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        Self::configure(&self.0.read, timeout)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        Self::configure(&self.0.write, timeout)
    }

    fn transfer(&self, slot: &Mutex<Duration>, op: Operation<'_>) -> io::Result<usize> {
        let timeout = slot.try_lock().map_err(|_| ErrorKind::WouldBlock)?;
        let result = run(&self.0.file, &self.0.stop, *timeout, op);
        if !matches!(result, Ok(n) if n > 0) {
            let _ = self.shutdown(Shutdown::Both);
        }
        result
    }
}

impl Read for ServerPipe {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() { return Ok(0); }
        self.transfer(&self.0.read, Operation::Read(bytes))
    }
}

impl Write for ServerPipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() { return Ok(0); }
        self.transfer(&self.0.write, Operation::Write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        // No user-space buffer. FlushFileBuffers would block on peer reads.
        active(&self.0.stop)
    }
}
