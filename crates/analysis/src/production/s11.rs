//! Linux descriptor lifetimes from archived strace syscall excerpts. One
//! instance identifies a particular shared descriptor table incarnation,
//! never a reusable OS PID. Handles and resource origins have different lives.
pub mod memory;
pub mod visibility;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;
use crate::runtime::{EventIndex, EventKey, Kind, Report};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use triai_core::package::Nat;

type Fd = u32;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Context,
    InvalidTrace,
    Unsupported,
    InvalidTransfer,
    ConflictingLifetime,
}

/// A delivery record independent of the textual descriptor numbers.
/// The host must validate the transport, message identity and ordering.
pub struct Transfer {
    pub send: EventKey,
    pub receive: EventKey,
    pub proof: Report,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub origin: EventKey,
    pub ordinal: usize,
    /// An observation-local root. Different external roots may still alias.
    pub external: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    Create,
    External,
    Copy { from: Fd, opened: EventKey },
    Receive { send: EventKey, position: usize },
}

#[derive(Debug)]
pub struct Lifetime {
    /// The opening event is the generation key of this local handle.
    pub opened: EventKey,
    pub closed: Option<EventKey>,
    pub resource: Resource,
    pub cause: Cause,
}

#[derive(Default)]
pub struct Trace {
    sources: EventIndex,
    histories: BTreeMap<(Nat, Fd), Vec<Lifetime>>,
    memory: Vec<(EventKey, memory::Observation)>,
    positions: BTreeMap<(Nat, Nat), EventKey>,
    last: BTreeMap<Nat, Nat>,
    /// Resources in transit survive close/reuse of the sending handles.
    pub sent: BTreeMap<EventKey, Vec<(Fd, Resource)>>,
    pub transfers: BTreeMap<EventKey, Transfer>,
    pub unresolved: BTreeSet<EventKey>,
}

enum Action {
    Memory(memory::Observation),
    Open(Fd, bool),
    Copy(Fd, Fd, bool),
    Close(Fd),
    Send(Vec<Fd>),
    Receive(Vec<Fd>),
}

fn fd(s: &str) -> Result<Fd, Error> {
    let s = s.trim();
    if !s.bytes().all(|b| b.is_ascii_digit()) { return Err(Error::InvalidTrace); }
    s.parse::<Fd>().ok().filter(|v| *v <= i32::MAX as u32).ok_or(Error::InvalidTrace)
}

// Exclude quoted payloads before examining control messages. Even a valid
// looking SCM_RIGHTS header inside iov_base is just application data.
fn unquoted(s: &str) -> Result<String, Error> {
    let mut out = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in s.chars() {
        if escaped { escaped = false; }
        else if quoted && c == '\\' { escaped = true; }
        else if c == '"' { quoted = !quoted; out.push('"'); }
        else if !quoted { out.push(c); }
    }
    if quoted || out.contains("...") { return Err(Error::Unsupported); }
    Ok(out)
}

fn rights(args: &str) -> Result<Vec<Fd>, Error> {
    let args = unquoted(args)?;
    if args.contains("MSG_CTRUNC") || args.contains("MSG_PEEK")
        || args.matches("msg_control=").count() != 1
        || args.matches("cmsg_level=").count() != 1
    {
        return Err(Error::Unsupported);
    }
    let (_, control) = args.split_once("msg_control=[{").ok_or(Error::Unsupported)?;
    let (_, data) = control.split_once("cmsg_level=SOL_SOCKET, cmsg_type=SCM_RIGHTS, cmsg_data=[")
        .ok_or(Error::Unsupported)?;
    let (list, _) = data.split_once("]}]").ok_or(Error::InvalidTrace)?;
    let handles = list.split(',').map(fd).collect::<Result<Vec<_>, _>>()?;
    if handles.is_empty() || handles.len() > 253 { return Err(Error::InvalidTrace); }
    Ok(handles)
}

/// One completed syscall, memory operation or access per excerpt. Do not
/// parse process prefixes, split/resumed lines or -y annotations by guessing
/// where descriptor numbers end.
fn parse(bytes: &[u8]) -> Result<Action, Error> {
    let line = std::str::from_utf8(bytes).map_err(|_| Error::InvalidTrace)?.trim();
    if line.contains(['\r', '\n']) { return Err(Error::InvalidTrace); }
    if line.starts_with('{') || ["L ", "S ", "M "].iter().any(|p| line.starts_with(*p)) {
        return memory::access(line).map(Action::Memory);
    }
    let (name, tail) = line.split_once('(').ok_or(Error::InvalidTrace)?;
    let (args, result) = tail.rsplit_once(')').ok_or(Error::InvalidTrace)?;
    let result = result.trim().strip_prefix('=').ok_or(Error::InvalidTrace)?.trim();
    let mut parts = args.split(',').map(str::trim);
    let first = parts.next().ok_or(Error::InvalidTrace)?;
    Ok(match name {
        "mmap" | "munmap" | "mprotect" | "memcpy" | "memmove" =>
            Action::Memory(memory::native(name, args, result)?),
        "memfd_create" | "open" | "openat" | "openat2" | "creat" => {
            let text = unquoted(args)?;
            let path = if matches!(name, "openat" | "openat2") {
                text.split_once(',').ok_or(Error::InvalidTrace)?.1.trim_start()
            } else { text.trim_start() };
            if !path.starts_with("\"\",") { return Err(Error::Unsupported); }
            Action::Open(fd(result)?, name != "memfd_create")
        }
        "close" if result == "0" && parts.next().is_none() => Action::Close(fd(first)?),
        "dup" if parts.next().is_none() => Action::Copy(fd(first)?, fd(result)?, false),
        "dup2" | "dup3" => {
            let from = fd(first)?;
            let to = fd(parts.next().ok_or(Error::InvalidTrace)?)?;
            let flags = parts.next();
            if to != fd(result)? || (name == "dup3" && from == to)
                || (name == "dup2" && flags.is_some())
                || (name == "dup3" && !matches!(flags, Some("O_CLOEXEC" | "0")))
                || parts.next().is_some()
            {
                return Err(Error::InvalidTrace);
            }
            Action::Copy(from, to, true)
        }
        "fcntl" | "fcntl64" if matches!(parts.next(), Some("F_DUPFD" | "F_DUPFD_CLOEXEC")) => {
            let to = fd(result)?;
            if to < fd(parts.next().ok_or(Error::InvalidTrace)?)? { return Err(Error::InvalidTrace); }
            Action::Copy(fd(first)?, to, false)
        }
        "sendmsg" | "recvmsg" => {
            let channel = fd(first)?;
            if result.parse::<u64>().ok().is_none_or(|n| n == 0) { return Err(Error::Unsupported); }
            let handles = rights(args)?;
            if name == "recvmsg" && handles.contains(&channel) { return Err(Error::InvalidTrace); }
            if name == "sendmsg" { Action::Send(handles) } else { Action::Receive(handles) }
        }
        _ => return Err(Error::Unsupported),
    })
}

impl Trace {
    pub fn sources(&self, event: &EventKey) -> &[Report] { self.sources.sources(event) }

    pub fn history(&self, instance: &Nat, fd: Fd) -> &[Lifetime] {
        self.histories.get(&(instance.clone(), fd)).map_or(&[], Vec::as_slice)
    }

    /// State just after this sequence position, bounded by the trace window.
    pub fn at(&self, instance: &Nat, fd: Fd, sequence: &Nat) -> Option<&Lifetime> {
        if sequence > self.last.get(instance)? { return None; }
        let entries = self.history(instance, fd);
        let end = entries.partition_point(|e| &e.opened.sequence <= sequence);
        let entry = entries.get(end.checked_sub(1)?)?;
        entry.closed.as_ref().is_none_or(|e| sequence < &e.sequence).then_some(entry)
    }

    fn close(&mut self, key: &EventKey, fd: Fd) -> bool {
        let Some(entry) = self.histories.get_mut(&(key.instance.clone(), fd))
            .and_then(|list| list.last_mut()).filter(|e| e.closed.is_none())
        else { return false };
        entry.closed = Some(key.clone());
        true
    }

    fn open(&mut self, key: &EventKey, fd: Fd, resource: Resource, cause: Cause) -> Result<(), Error> {
        let entries = self.histories.entry((key.instance.clone(), fd)).or_default();
        if entries.last().is_some_and(|e| e.closed.is_none()) {
            return Err(Error::ConflictingLifetime);
        }
        entries.push(Lifetime { opened: key.clone(), closed: None, resource, cause });
        Ok(())
    }

    fn existing(&mut self, key: &EventKey, fd: Fd, ordinal: usize) -> Result<&Lifetime, Error> {
        // A successful duplication or send proves a live descriptor at this
        // instant. It says nothing about any earlier state before observation.
        if self.history(&key.instance, fd).is_empty() {
            self.unresolved.insert(key.clone());
            self.open(key, fd, Resource {origin: key.clone(), ordinal, external: true}, Cause::External)?;
        }
        self.history(&key.instance, fd).last().filter(|e| e.closed.is_none())
            .ok_or(Error::ConflictingLifetime)
    }

    fn apply(&mut self, key: &EventKey, action: Action) -> Result<(), Error> {
        match action {
            Action::Memory(observation) => {
                if let memory::Observation::Map {handle: Some(fd), ..} = &observation {
                    self.existing(key, *fd, 0)?;
                }
                self.memory.push((key.clone(), observation));
            }
            Action::Open(fd, external) => {
                let cause = if external { Cause::External } else { Cause::Create };
                self.open(key, fd, Resource {origin: key.clone(), ordinal: 0, external}, cause)?;
            }
            Action::Close(fd) => {
                if !self.close(key, fd) {
                    if !self.history(&key.instance, fd).is_empty() { return Err(Error::ConflictingLifetime); }
                    self.unresolved.insert(key.clone());
                }
            }
            Action::Copy(from, to, replace) => {
                let source = self.existing(key, from, 0)?;
                if from == to {
                    return if replace { Ok(()) } else { Err(Error::ConflictingLifetime) };
                }
                let resource = source.resource.clone();
                let cause = Cause::Copy {from, opened: source.opened.clone()};
                if replace { self.close(key, to); }
                self.open(key, to, resource, cause)?;
            }
            Action::Send(handles) => {
                let mut payload = Vec::new();
                for (i, fd) in handles.into_iter().enumerate() {
                    payload.push((fd, self.existing(key, fd, i)?.resource.clone()));
                }
                self.sent.insert(key.clone(), payload);
            }
            Action::Receive(handles) => {
                let sender = self.transfers.get(key).map(|link| link.send.clone());
                if sender.is_none() { self.unresolved.insert(key.clone()); }
                for (position, fd) in handles.into_iter().enumerate() {
                    let (resource, cause) = if let Some(send) = &sender {
                        let (_, resource) = self.sent.get(send).and_then(|v| v.get(position))
                            .ok_or(Error::InvalidTransfer)?;
                        (resource.clone(), Cause::Receive {send: send.clone(), position})
                    } else {
                        (Resource {origin: key.clone(), ordinal: position, external: true}, Cause::External)
                    };
                    self.open(key, fd, resource, cause)?;
                }
            }
        }
        Ok(())
    }
}

/// The trusted importer authenticates a complete descriptor-changing stream
/// per instance (including close errors and table replacements as unsupported
/// boundaries) and every transfer against independent archived message records.
/// Never infer cross-process order from timestamps, PIDs or matching FD values.
pub fn collect(
    reports: Vec<Report>,
    transfers: Vec<Transfer>,
    authorize: impl FnOnce(&[Report], &[Transfer]) -> bool,
) -> Result<Trace, Error> {
    if !authorize(&reports, &transfers) { return Err(Error::Unauthorized); }
    let mut trace = Trace::default();
    let mut builds = BTreeMap::new();
    let mut order = BTreeMap::new();
    let mut actions = BTreeMap::new();
    let first = reports.first().ok_or(Error::Context)?;
    let Kind::Event(start) = &first.header().kind else { return Err(Error::Context) };
    let run = start.run.clone();
    let deployment = first.header().deployment.clone();
    for report in reports {
        let header = report.header();
        let Kind::Event(key) = &header.kind else { return Err(Error::Context) };
        let key = key.clone();
        if key.run != run || header.deployment != deployment ||
            builds.insert(key.instance.clone(), header.build.clone()).is_some_and(|b| b != header.build)
        {
            return Err(Error::Context);
        }
        let action = parse(report.excerpt())?;
        if !trace.sources.insert(report).map_err(|_| Error::Context)? { continue; }
        if order.insert((key.instance.clone(), key.sequence.clone()), key.clone()).is_some() {
            return Err(Error::Context);
        }
        actions.insert(key, action);
    }
    // Topologically combine per-instance order with explicit deliveries.
    // A message retains the resource at send time even if the sender closes it.
    let mut edges = BTreeSet::new();
    let mut previous: Option<&EventKey> = None;
    for key in order.values() {
        if let Some(before) = previous && before.instance == key.instance {
            edges.insert((before.clone(), key.clone()));
        }
        previous = Some(key);
        trace.last.insert(key.instance.clone(), key.sequence.clone());
    }
    let mut consumed = BTreeSet::new();
    for transfer in transfers {
        let Transfer {send, receive, proof} = &transfer;
        let (Some(Action::Send(a)), Some(Action::Receive(b))) = (actions.get(send), actions.get(receive))
            else { return Err(Error::InvalidTransfer) };
        let context = match &proof.header().kind {
            Kind::Event(key) => key.run == run && key != send && key != receive,
            Kind::Declaration => true,
            Kind::Coverage => false,
        };
        if !context || a.len() != b.len() || !consumed.insert(send.clone())
            || proof.header().deployment != deployment
            || proof.excerpt() == trace.sources(send)[0].excerpt()
            || proof.excerpt() == trace.sources(receive)[0].excerpt()
            || trace.transfers.insert(receive.clone(), transfer).is_some()
        {
            return Err(Error::InvalidTransfer);
        }
    }
    let mut pending: BTreeMap<_, usize> = actions.keys().cloned().map(|k| (k, 0)).collect();
    let mut next = BTreeMap::<_, Vec<_>>::new();
    for transfer in trace.transfers.values() {
        edges.insert((transfer.send.clone(), transfer.receive.clone()));
    }
    for (from, to) in edges {
        *pending.get_mut(&to).ok_or(Error::Context)? += 1;
        next.entry(from).or_default().push(to);
    }
    let mut ready: VecDeque<_> = pending.iter().filter(|(_, count)| **count == 0)
        .map(|(k, _)| k.clone()).collect();
    while let Some(key) = ready.pop_front() {
        trace.apply(&key, actions.remove(&key).ok_or(Error::Context)?)?;
        for target in next.remove(&key).unwrap_or_default() {
            let count = pending.get_mut(&target).ok_or(Error::Context)?;
            *count -= 1;
            if *count == 0 { ready.push_back(target); }
        }
    }
    if !actions.is_empty() { return Err(Error::InvalidTransfer); }
    trace.positions = order;
    Ok(trace)
}
