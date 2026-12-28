//! A private service. A worker exclusively owns the synchronous
//! pipe for one exchange. Cancellation retires the pipe, never a Tauri thread.
use super::*;
use std::{
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, RawHandle},
    sync::{TryLockError, atomic::AtomicBool, mpsc},
    thread,
    time::Instant,
};

const POLL: Duration = Duration::from_millis(20);
const START: Duration = Duration::from_secs(5);
const READ: Duration = Duration::from_secs(30);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CancelSynchronousIo(thread: RawHandle) -> i32;
}

fn bounded<T: Send + 'static>(
    active: impl Fn() -> Reply<()>,
    work: impl FnOnce(&AtomicBool) -> Reply<T> + Send + 'static,
) -> Reply<T> {
    active()?;
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let worker = thread::Builder::new().name("triai-desktop-pipe".into()).spawn(move || {
        let _ = tx.send(work(&cancelled));
    }).map_err(|_| OFFLINE)?;
    loop {
        if let Err(reason) = active() {
            stop.store(true, Ordering::Release);
            // A first cancellation can arrive just before ReadFile starts.
            // The handle belongs to a dedicated thread and cannot be reused
            // for another request. Never hand its stream back to the window.
            let end = Instant::now() + Duration::from_millis(250);
            while !worker.is_finished() && Instant::now() < end {
                // SAFETY: the JoinHandle owns this live thread handle.
                unsafe { CancelSynchronousIo(worker.as_raw_handle()); }
                thread::sleep(Duration::from_millis(5));
            }
            return Err(reason);
        }
        match rx.recv_timeout(POLL) {
            Ok(result) => {
                active()?;
                return result;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(OFFLINE),
        }
    }
}

fn live(stop: &AtomicBool) -> Reply<()> {
    if stop.load(Ordering::Acquire) { Err("CANCELLED") } else { Ok(()) }
}

// A frame can span several ReadFile/WriteFile calls. A partial completion
// racing with CancelSynchronousIo must not admit the next part of the frame.
struct Pipe<'a> {
    file: &'a mut std::fs::File,
    stop: &'a AtomicBool,
}

impl Pipe<'_> {
    fn check(&self) -> io::Result<()> {
        // read_exact/write_all retry Interrupted, so use a terminal error.
        live(self.stop).map_err(|_| io::ErrorKind::ConnectionAborted.into())
    }
}

impl Read for Pipe<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.file.read(bytes)
    }
}

impl Write for Pipe<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.check()?;
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.check()?;
        self.file.flush()
    }
}

impl Channel {
    fn attach(root: &std::path::Path, workspace: &str, stop: &AtomicBool,
              #[cfg(installed_bootstrap)] owner: Option<activation::Owner>) -> Reply<Self> {
        live(stop)?;
        // Instance checks the fixed local drive, all directory components,
        // directory and pipe ownership, and the server process SID.
        let mut socket = Instance::connect(root).map_err(|error| match error.kind() {
            std::io::ErrorKind::PermissionDenied => DENIED,
            _ => OFFLINE,
        })?.into_stream();
        #[cfg(installed_bootstrap)]
        if let Some(owner) = owner {
            use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
            let mut pid = 0;
            // SAFETY: the authenticated pipe is open and pid is a writable DWORD.
            let ok = unsafe { GetNamedPipeServerProcessId(socket.as_raw_handle(), &mut pid) };
            // Check after connect and before sending any data, including
            // during reattachment after cancellation or transport failure.
            if ok == 0 || pid == 0 || activation::live_pid(&owner)? != pid {
                return Err(DENIED);
            }
        }
        let mut pipe = Pipe { file: &mut socket, stop };
        write_frame(&mut pipe, &Hello { protocol: VERSION, max_frame: MAX_FRAME }, 256)
            .map_err(|_| OFFLINE)?;
        let hello: Hello = read_frame(&mut pipe, 256).map_err(|_| OFFLINE)?;
        if hello.max_frame > MAX_FRAME { return Err("BAD_PROTOCOL"); }
        let limit = hello.negotiate(true).map_err(|_| "BAD_PROTOCOL")?.max_frame;
        let mut channel = Self { socket, limit };
        let request = Request {
            id: "18446744073709551614".into(), op: "context".into(), args: json!({"workspace":workspace}),
        };
        let response = channel.exchange(&request, stop)?;
        let result = &response["result"];
        if result["workspace"] != workspace || result["rule_version"] != "triai/1"
            || result["release"].as_str().is_none_or(|r| r.len() > 255
                || r.trim().is_empty() || r.chars().any(char::is_control))
            || !context_ids(result)
        {
            return Err(DENIED);
        }
        Ok(channel)
    }

    fn exchange(&mut self, request: &Request, stop: &AtomicBool) -> Reply<Value> {
        let mut pipe = Pipe { file: &mut self.socket, stop };
        write_frame(&mut pipe, request, self.limit).map_err(|_| OFFLINE)?;
        let response = read_frame(&mut pipe, self.limit).map_err(|_| OFFLINE)?;
        checked(request, response)
    }
}

impl Bridge {
    pub(crate) fn configured(root: Option<PathBuf>, workspace: Option<String>) -> Self {
        let closed = || Self { session: OnceLock::new(), route: Mutex::new(Route::Closed) };
        #[cfg(installed_bootstrap)]
        if root.is_none() && workspace.is_none() {
            return Self { session: OnceLock::new(), route: Mutex::new(Route::Empty) };
        }
        let (Some(root), Some(workspace)) = (root, workspace) else { return closed() };
        if !Self::valid(&root, &workspace) || workspace.len() > 255 || workspace.trim() != workspace {
            return closed();
        }
        let deadline = Instant::now() + START;
        let session = Session::new(root.clone(), workspace.clone());
        let Ok(channel) = bounded(
            || if Instant::now() < deadline { Ok(()) } else { Err("TIMEOUT") },
            move |stop| Channel::attach(&root, &workspace, stop, #[cfg(installed_bootstrap)] None),
        ) else { return closed() };
        // No generation or workspace grant escapes before context succeeds.
        Self::ready(Arc::new(Session { channel: Mutex::new(Some(channel)), ..session }))
    }

    pub(crate) fn prepare_cancel(&self, id: String) -> Reply<impl FnOnce() -> Reply<()> + Send + 'static + use<>> {
        let session = self.active().ok_or(DENIED)?;
        let mut state = session.state.lock().map_err(|_| DENIED)?;
        if state.retired { return Err(DENIED); }
        if let Some(pending) = state.pending.get_mut(&id) { pending.cancelled = true; }
        Ok(|| Ok(()))
    }
}

impl Session {
    fn active_request(&self, id: &str) -> Reply<()> {
        let state = self.state.lock().map_err(|_| DENIED)?;
        let pending = state.pending.get(id).ok_or(DENIED)?;
        if state.retired { return Err(DENIED); }
        if pending.cancelled { return Err("CANCELLED"); }
        if pending.started.ok_or(DENIED)?.elapsed() >= READ { return Err("TIMEOUT"); }
        Ok(())
    }

    pub(super) fn run(&self, req: Request) -> Reply<Value> {
        let id = req.id.clone();
        let result = self.execute(&id, req);
        let mut state = self.state.lock().map_err(|_| DENIED)?;
        if state.retired {
            drop(state);
            self.retire();
            return Err(DENIED);
        }
        let slot = state.pending.remove(&id).ok_or(DENIED)?;
        if slot.cancelled { return Ok(json!({"id":id,"error":"CANCELLED"})); }
        if matches!(result, Err("TIMEOUT")) { return Ok(json!({"id":id,"error":"TIMEOUT"})); }
        result
    }

    fn execute(&self, id: &str, req: Request) -> Reply<Value> {
        let active = || self.active_request(id);
        let mut slot = loop {
            active()?;
            match self.channel.try_lock() {
                Ok(slot) => break slot,
                Err(TryLockError::WouldBlock) => thread::sleep(POLL),
                Err(TryLockError::Poisoned(_)) => return Err(DENIED),
            }
        };
        active()?;
        let current = slot.take();
        if current.is_none() && (req.args.get("cursor").is_some()
            || req.args["request"].get("cursor").is_some() || req.args["subject"].get("honey_id").is_some())
        {
            return Ok(json!({"id":id,"error":"BAD_CURSOR"}));
        }
        let root = self.root.clone();
        let workspace = self.workspace.clone();
        #[cfg(installed_bootstrap)]
        let owner = self.owned.clone();
        let exchange = bounded(active, move |stop| {
            let mut channel = match current {
                Some(channel) => channel,
                None => Channel::attach(&root, &workspace, stop, #[cfg(installed_bootstrap)] owner)?,
            };
            let value = channel.exchange(&req, stop)?;
            Ok((channel, value))
        });
        match exchange {
            Ok((channel, result)) => {
                *slot = Some(channel);
                Ok(result)
            }
            Err("FORBIDDEN" | "UNAUTHORIZED" | "BAD_FRAME" | "BAD_PROTOCOL") => {
                // Retire before releasing the channel lock to the next read.
                self.state.lock().map_err(|_| DENIED)?.retire();
                Err(DENIED)
            }
            Err(error) => Err(error),
        }
    }
}
