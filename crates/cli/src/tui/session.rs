//! A single worker owns the authenticated read connection. A pending request
//! from a retired workspace cannot populate the new view, even on A -> B -> A.
use serde_json::json;
use std::{
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use triai_cli::{client::ClientError, local};
use super::{Menu, jobs};
use triai_daemon::{
    instance::Instance, protocol::{Error, Request, Response},
    repository_sync::{OP, Status}, tui::Client as Management,
};

pub(super) enum Work {
    Open,
    Repository(Request),
    Tasks(Option<jobs::Command>),
}

pub(super) enum Delivery {
    Unbound,
    Open(Status, std::collections::BTreeSet<(String, String)>),
    Repository(Response),
    Tasks(jobs::Panel),
}

// A one-use return channel belongs to the page that submitted this work.
// Closing that page drops the receiver, including during an A -> B -> A switch.
pub(super) type Ticket = (Work, SyncSender<Result<Delivery, Error>>);

impl Work {
    fn execute(
        self, client: &mut Management, workspace: &str, pid: u32, monitor: &mut jobs::Monitor,
    ) -> Result<Delivery, Error> {
        let Some(binding) = client.binding() else { return Ok(Delivery::Unbound) };
        match self {
            Self::Open => {
                let recipes = binding.recipes.clone();
                let repository = binding.repository.clone();
                let req = Request { id: "0".into(), op: OP.into(), args: json!({
                    "workspace":workspace,"repository":repository,"action":"status"
                }) };
                let response = client.call(workspace, pid, &req)?;
                if response.id() != req.id { return Err(Error::BadFrame); }
                match response {
                    Response::Failure { error, .. } => Err(error),
                    Response::Success { result, .. } => {
                        let status: Status = serde_json::from_value(result).map_err(|_| Error::BadFrame)?;
                        if status.workspace != workspace || status.repository != repository {
                            return Err(Error::Forbidden);
                        }
                        Ok(Delivery::Open(status, recipes))
                    }
                }
            }
            Self::Repository(req) => {
                if req.op != OP || req.args["workspace"] != workspace || req.args["repository"] != binding.repository {
                    return Err(Error::Forbidden);
                }
                client.call(workspace, pid, &req).map(Delivery::Repository)
            }
            Self::Tasks(command) => monitor.poll(client, workspace, pid, command).map(Delivery::Tasks),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
    Connecting,
    Reading {
        workspace: String,
        // Display only. Never reuse a successful probe as a command grant.
        management: bool,
        release: String,
        targets: usize,
        snapshots: usize,
        changes: usize,
    },
    // No readable publication. The independent host channel is bound to a
    // repository and may monitor its initial build, not supply read data.
    Monitoring { workspace: String },
    Unpublished,
    Failed(String),
}

impl State {
    pub(super) fn managed_workspace(&self) -> Option<&str> {
        match self {
            Self::Reading { workspace, management: true, .. }
            | Self::Monitoring { workspace } => Some(workspace),
            _ => None,
        }
    }
}

struct Refresh {
    generation: u64,
    workspace: Option<String>,
    ticket: Option<Ticket>,
}

// Hold only a shutdown handle. Never hold the lock during a blocking read,
// including the initial protocol negotiation.
#[derive(Default)]
struct Active {
    retired: u64,
    stream: Option<UnixStream>,
}

impl Active {
    fn attach(&mut self, generation: u64, stream: &UnixStream) -> Result<(), ClientError> {
        if generation <= self.retired {
            return Err(ClientError::Disconnected);
        }
        self.stream = Some(stream.try_clone().map_err(|_| ClientError::Disconnected)?);
        Ok(())
    }

    fn retire(&mut self, generation: u64) {
        self.retired = generation;
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn connect(active: &Mutex<Active>, generation: u64) -> Result<(local::Connection, Option<u32>), ClientError> {
    let root = std::env::var_os("TRIAI_STORE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(ClientError::Offline)?;
    let stream = Instance::connect(root)
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::PermissionDenied => ClientError::Tool(Error::Forbidden),
            _ => ClientError::Offline,
        })?
        .into_stream();
    let timeout = Some(Duration::from_secs(4));
    stream.set_read_timeout(timeout)
        .and_then(|_| stream.set_write_timeout(timeout))
        .map_err(|_| ClientError::Offline)?;
    active.lock().map_err(|_| ClientError::Disconnected)?.attach(generation, &stream)?;
    let peer = triai_daemon::tui::peer_pid(&stream).ok();
    Ok((local::Connection::handshake(stream)?, peer))
}

fn context(connection: &mut local::Connection, workspace: Option<&str>) -> Result<State, ClientError> {
    let args = match workspace {
        Some(id) => json!({"workspace":id}),
        None => json!({}),
    };
    let reply = match local::dispatch(connection, "context", args) {
        Err(ClientError::Tool(Error::NoRelease)) => return Ok(State::Unpublished),
        result => result?,
    };
    let invalid = ClientError::Protocol(Error::BadFrame);
    let field = |key: &str| reply[key].as_str().ok_or(invalid).map(str::to_owned);
    let count = |key: &str| reply[key].as_array().ok_or(invalid).map(Vec::len);
    Ok(State::Reading {
        workspace: field("workspace")?,
        management: false,
        release: field("release")?,
        targets: count("targets")?,
        snapshots: count("snapshots")?,
        changes: count("changes")?,
    })
}

// NO_RELEASE carries no workspace identity. In that case only an explicit
// selection confirmed independently by the host can enable task monitoring.
fn permissions(
    mut state: State,
    requested: Option<&str>,
    check: impl FnOnce(&str) -> Result<(), Error>,
) -> Result<State, ClientError> {
    let workspace = match &state {
        State::Reading { workspace, .. } => workspace.as_str(),
        State::Unpublished => match requested {
            Some(id) => id,
            None => return Ok(state),
        },
        _ => return Ok(state),
    };
    if requested.is_some_and(|id| id != workspace)
        || workspace.is_empty() || workspace.len() > 256 || workspace.trim() != workspace
        || workspace.chars().any(super::unsafe_char)
    {
        return Err(ClientError::Protocol(Error::BadFrame));
    }
    let granted = check(workspace).is_ok();
    if matches!(state, State::Unpublished) && granted {
        return Ok(State::Monitoring { workspace: workspace.to_owned() });
    }
    if let State::Reading { management, .. } = &mut state {
        *management = granted;
    }
    Ok(state)
}

pub(super) struct Session {
    active: Arc<Mutex<Active>>,
    send: SyncSender<Refresh>,
    receive: Receiver<(u64, State)>,
    generation: u64,
    workspace: Option<String>,
    busy: bool,
    due: Instant,
    pub state: State,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.retire();
    }
}

impl Session {
    pub fn new(workspace: Option<String>) -> std::io::Result<Self> {
        let (send, requests) = mpsc::sync_channel::<Refresh>(1);
        let (results, receive) = mpsc::sync_channel(1);
        let active = Arc::new(Mutex::new(Active::default()));
        let worker = Arc::clone(&active);
        thread::Builder::new().name("triai-tui".into()).spawn(move || {
            // Consume the dedicated host descriptor exactly once, never on
            // retry (its number could already belong to a different socket).
            let mut manager = Management::inherited().ok().flatten();
            let mut monitor = jobs::Monitor::default();
            let mut current = None;
            while let Ok(req) = requests.recv() {
                let connection = match current.take() {
                    Some((generation, socket)) if generation == req.generation => Ok(socket),
                    _ => connect(&worker, req.generation),
                };
                let result = connection.and_then(|(mut socket, peer)| {
                    let state = context(&mut socket, req.workspace.as_deref())?;
                    let unpublished = matches!(state, State::Unpublished);
                    let state = permissions(state, req.workspace.as_deref(), |workspace| {
                        let client = manager.as_mut().ok_or(Error::Forbidden)?;
                        let pid = peer.ok_or(Error::Forbidden)?;
                        client.check(workspace, pid)?;
                        if unpublished && client.binding().is_none() {
                            return Err(Error::Forbidden);
                        }
                        if let Some((work, reply)) = req.ticket {
                            if worker.lock().map_err(|_| Error::Cancelled)?.retired >= req.generation {
                                return Err(Error::Cancelled);
                            }
                            let delivery = if unpublished && !matches!(work, Work::Tasks(_)) {
                                Err(Error::NoRelease)
                            } else {
                                work.execute(client, workspace, pid, &mut monitor)
                            };
                            client.check(workspace, pid)?;
                            let _ = reply.send(delivery);
                        }
                        Ok(())
                    })?;
                    if state.managed_workspace().is_none() { monitor.clear(); }
                    current = Some((req.generation, (socket, peer)));
                    Ok(state)
                });
                let state = result.unwrap_or_else(|err| {
                    if matches!(err, ClientError::Tool(Error::Forbidden | Error::Unauthorized)) {
                        monitor.clear();
                    }
                    if let Ok(mut guard) = worker.lock() {
                        guard.stream = None;
                    }
                    State::Failed(err.code())
                });
                if results.send((req.generation, state)).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { active, send, receive, generation: 1, workspace, busy: false,
            due: Instant::now(), state: State::Connecting })
    }

    fn retire(&self) {
        if let Ok(mut guard) = self.active.lock() {
            guard.retire(self.generation);
        }
    }

    pub fn reconnect(&mut self, workspace: Option<String>) {
        self.retire();
        self.generation = self.generation.checked_add(1).expect("session exhausted");
        self.workspace = workspace;
        self.state = State::Connecting;
        self.due = Instant::now();
    }

    pub fn retry(&mut self) {
        self.reconnect(self.workspace.clone());
    }

    #[cfg(test)]
    pub fn refresh(&mut self) -> bool { self.update(&mut Menu::default()) }

    pub fn update(&mut self, menu: &mut Menu) -> bool {
        let mut changed = false;
        if self.busy {
            match self.receive.try_recv() {
                Ok((generation, mut state)) => {
                    self.busy = false;
                    if generation == self.generation {
                        // Pin an implicit selection after first resolution. A
                        // policy change must never silently switch workspaces.
                        if let State::Reading { workspace, .. } = &state {
                            if self.workspace.get_or_insert_with(|| workspace.clone()).as_str() != workspace.as_str() {
                                self.retire();
                                state = State::Failed("BAD_FRAME".into());
                            }
                        }
                        changed = self.state != state;
                        self.state = state;
                        changed |= menu.accept(&self.state);
                        self.due = Instant::now() + Duration::from_secs(2);
                    }
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    self.busy = false;
                    self.state = State::Failed("DISCONNECTED".into());
                    *menu = Menu::default();
                    return true;
                }
            }
        }
        if !matches!(self.state, State::Failed(_)) && (Instant::now() >= self.due || menu.queued()) {
            let req = Refresh { generation: self.generation, workspace: self.workspace.clone(),
                ticket: menu.ticket() };
            if self.send.try_send(req).is_err() {
                self.state = State::Failed("DISCONNECTED".into());
                *menu = Menu::default();
                return true;
            }
            self.busy = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn management_must_be_rechecked_after_every_read() {
        let reading = |management| State::Reading {
            workspace: "a".into(), management, release: "demo".into(),
            targets: 1, snapshots: 0, changes: 0,
        };
        let granted = permissions(reading(false), None, |workspace| {
            assert_eq!(workspace, "a");
            Ok(())
        }).unwrap();
        assert_eq!(granted, reading(true));
        for reason in [Error::Forbidden, Error::Unauthorized, Error::Timeout, Error::BadFrame] {
            let downgraded = permissions(reading(true), Some("a"), |_| Err(reason)).unwrap();
            assert_eq!(downgraded, reading(false));
        }
        assert_eq!(permissions(granted, Some("b"), |_| panic!("foreign probe")),
            Err(ClientError::Protocol(Error::BadFrame)));
        assert_eq!(permissions(State::Unpublished, None, |_| panic!("unresolved probe")),
            Ok(State::Unpublished));
    }

    #[test]
    fn retired_reply_is_discarded_and_denial_stops_retries() {
        let (send, requests) = mpsc::sync_channel(1);
        let (results, receive) = mpsc::sync_channel(1);
        let mut session = Session { active: Arc::default(), send, receive, generation: 1, workspace: Some("a".into()),
            busy: true, due: Instant::now(), state: State::Connecting };
        session.reconnect(Some("b".into()));
        session.reconnect(Some("a".into()));
        results.send((1, State::Reading { workspace: "a".into(), management: true, release: "expired".into(),
            targets: 1, snapshots: 0, changes: 0 })).unwrap();
        session.refresh();
        assert_eq!(session.state, State::Connecting);
        let request = requests.try_recv().unwrap();
        assert_eq!(request.generation, 3);
        results.send((3, State::Failed("FORBIDDEN".into()))).unwrap();
        assert!(session.refresh());
        session.due = Instant::now();
        assert!(!session.refresh());
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn switch_interrupts_handshake_and_rejects_late_registration() {
        use std::io::Read;
        let mut active = Active::default();
        let (socket, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        active.attach(1, &socket).unwrap();
        active.retire(1);
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
        let (fresh, _peer) = UnixStream::pair().unwrap();
        assert_eq!(active.attach(1, &fresh), Err(ClientError::Disconnected));
        active.attach(2, &fresh).unwrap();
    }

    #[test]
    fn implicit_selection_survives_retry_until_explicit_selection() {
        let (send, requests) = mpsc::sync_channel(1);
        let (results, receive) = mpsc::sync_channel(1);
        let mut session = Session { active: Arc::default(), send, receive, generation: 1, workspace: None,
            busy: true, due: Instant::now(), state: State::Connecting };
        let reading = |name: &str| State::Reading { workspace: name.into(), management: false, release: "demo".into(),
            targets: 1, snapshots: 0, changes: 0 };
        results.send((1, reading("a"))).unwrap();
        assert!(session.refresh());
        session.due = Instant::now();
        session.refresh();
        assert_eq!(requests.try_recv().unwrap().workspace.as_deref(), Some("a"));
        results.send((1, reading("b"))).unwrap();
        assert!(session.refresh());
        assert_eq!(session.state, State::Failed("BAD_FRAME".into()));
        session.retry();
        session.refresh();
        assert_eq!(requests.try_recv().unwrap().workspace.as_deref(), Some("a"));
        session.reconnect(None);
        assert_eq!(session.workspace, None);
    }
}
