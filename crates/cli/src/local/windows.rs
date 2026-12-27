//! Each authenticated pipe belongs to one blocking worker. Cancelling its
//! synchronous I/O must never target an unrelated request on a reused SDK thread.
use super::{ClientError, Error, Exchange, Value};
use crate::client::Client;
use std::{
    io::ErrorKind,
    os::windows::io::AsRawHandle,
    path::{Component, PathBuf, Prefix},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use triai_daemon::instance::Instance;
use windows_sys::Win32::{Storage::FileSystem::GetDriveTypeW, System::IO::CancelSynchronousIo};

const LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(25);
const DENIED: ClientError = ClientError::Tool(Error::Forbidden);

fn store() -> Result<PathBuf, ClientError> {
    let path = std::env::var_os("TRIAI_STORE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(ClientError::Offline)?;
    // Reject remote, device and mapped network paths before canonicalization.
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(DENIED);
    };
    let drive = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
        _ => return Err(DENIED),
    };
    let root = [u16::from(drive), 58, 92, 0];
    // SAFETY: root is a terminated drive root. Require DRIVE_FIXED.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
        return Err(DENIED);
    }
    Ok(path)
}

type Reply<T> = Result<T, ClientError>;
type Job = (String, Value, Sender<Reply<Value>>);

pub struct Connection {
    requests: Option<Sender<Job>>,
    worker: JoinHandle<()>,
    stopped: Arc<AtomicBool>,
}

pub fn connect() -> Reply<Connection> {
    let root = store()?;
    let (ready, hello) = mpsc::channel();
    let (requests, jobs) = mpsc::channel::<Job>();
    let stopped = Arc::new(AtomicBool::new(false));
    let cancelled = stopped.clone();
    let worker = thread::Builder::new()
        .name("triai-local-pipe".into())
        .spawn(move || {
            // Instance verifies the directory and pipe owners and the server
            // process SID before we send even the protocol greeting.
            let opened = Instance::connect(root)
                .map_err(|err| match err.kind() {
                    ErrorKind::PermissionDenied => DENIED,
                    _ => ClientError::Offline,
                })
                .and_then(|peer| {
                    if cancelled.load(Ordering::Acquire) {
                        return Err(ClientError::Disconnected);
                    }
                    Client::handshake(peer.into_stream())
                });
            let mut client = match opened {
                Ok(client) => client,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            if ready.send(Ok(())).is_err() {
                return;
            }
            for (op, args, reply) in jobs {
                if cancelled.load(Ordering::Acquire) {
                    break;
                }
                let result = client.call(&op, args);
                let reusable = matches!(&result, Ok(_) | Err(ClientError::Tool(_)));
                if reply.send(result).is_err() || !reusable {
                    break;
                }
            }
        })
        .map_err(|_| ClientError::Offline)?;
    let mut connection = Connection { requests: Some(requests), worker, stopped };
    connection.wait(hello)?;
    Ok(connection)
}

impl Connection {
    pub fn interrupt_handle(&self) -> Reply<impl FnOnce() + Send + 'static> {
        if self.requests.is_none() || self.worker.is_finished() {
            return Err(ClientError::Disconnected);
        }
        let stopped = self.stopped.clone();
        Ok(move || stopped.store(true, Ordering::Release))
    }

    fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        drop(self.requests.take());
        // The first cancellation may race with entry into ReadFile/WriteFile.
        // The thread owns only this connection and cannot accept another job.
        let until = Instant::now() + Duration::from_millis(250);
        while !self.worker.is_finished() && Instant::now() < until {
            // SAFETY: the JoinHandle keeps the dedicated thread handle alive.
            unsafe { CancelSynchronousIo(self.worker.as_raw_handle()); }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait<T>(&mut self, reply: Receiver<Reply<T>>) -> Reply<T> {
        let deadline = Instant::now() + LIMIT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if self.stopped.load(Ordering::Acquire) || remaining.is_zero() {
                let error = if remaining.is_zero() {
                    ClientError::Timeout
                } else {
                    ClientError::Tool(Error::Cancelled)
                };
                self.stop();
                return Err(error);
            }
            match reply.recv_timeout(remaining.min(POLL)) {
                Ok(value) if !self.stopped.load(Ordering::Acquire) && Instant::now() < deadline => {
                    return value;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(ClientError::Disconnected),
            }
        }
    }

    pub fn call(&mut self, op: &str, args: Value) -> Reply<Value> {
        let (reply, pending) = mpsc::channel();
        self.requests.as_ref().ok_or(ClientError::Disconnected)?
            .send((op.to_owned(), args, reply)).map_err(|_| ClientError::Disconnected)?;
        self.wait(pending)
    }
}

impl Exchange for Connection {
    fn send(&mut self, op: &str, args: Value) -> Reply<Value> {
        self.call(op, args)
    }
}
