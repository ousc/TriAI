//! S10: service discovery and conversion, not delivery. A single authorized
//! recorder orders registry and client observations. Its instance is distinct
//! from both the service instance and the client in the event payload.
use crate::runtime::{self, EventIndex, EventKey, Kind, Report};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

pub mod request;
pub mod reply;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Stream,
    Declaration,
    Decode,
    Conflict,
    Invalid,
    Limit,
}

/// IDs use the same release dictionary as runtime::ipc and runtime::rpc.
/// For RPC the canonical service ID identifies the versioned interface.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Interface {
    Ipc { channel: Nat, token: Nat, version: Nat },
    Rpc { service: Nat, version: Nat },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub namespace: String,
    pub name: String,
    pub interface: Interface,
}

/// The authorized declaration association is scoped to an explicit service.
/// A protocol declaration alone has no information about its registry domain.
pub struct Declaration<'a> {
    pub service: Service,
    pub report: &'a Report,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Branch {
    Local { implementation: Nat },
    Remote { transport: Nat },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversion {
    pub discovery: Nat,
    pub handle: Nat,
    /// Actual outcome of the local-interface check, independent of lookup.
    pub local_match: bool,
    pub branch: Branch,
    /// Ordered (condition ID, outcome) pairs from this factory path.
    pub conditions: Vec<(Nat, bool)>,
}

/// Event references are capture sequence numbers in the same run, attempt
/// and recorder instance. A negative lookup records neither instance nor
/// registration. Conversion always requires the exact discovered object.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Register { instance: Nat },
    Unregister { registration: Nat },
    Death { registration: Nat },
    Discover { client: Nat, found: Option<Found> },
    Convert { client: Nat, object: Nat, conversion: Conversion },
    Reconnect { client: Nat, previous: Nat, object: Nat, conversion: Conversion },
    Disconnect { client: Nat, generation: Nat },
    Cache { client: Nat, slot: Nat, generation: Nat },
    Invalidate { client: Nat, slot: Nat, generation: Nat },
    Lookup { client: Nat, slot: Nat, generation: Nat },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Found {
    pub registration: Nat,
    pub instance: Nat,
    pub object: Nat,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub service: Service,
    pub operation: Operation,
}

#[derive(Debug)]
pub struct Binding {
    pub service: Service,
    pub build: Nat,
    pub deployment: Nat,
    pub instance: Nat,
    pub client: Nat,
    pub handle: Nat,
    pub registration: EventKey,
    pub discovery: EventKey,
    pub generation: EventKey,
    pub previous: Option<EventKey>,
    pub ended: Option<EventKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    MissingDeclaration,
    StaleRegistration,
    StaleDiscovery,
    StaleBinding,
    CacheMiss,
}

#[derive(Default)]
pub struct History {
    index: EventIndex,
    suffixes: BTreeMap<Nat, EventIndex>,
    state: State,
    declarations: BTreeMap<(Service, Nat), Vec<Report>>,
    events: BTreeMap<Nat, (EventKey, Event)>,
    bindings: BTreeMap<Nat, Binding>,
    hits: BTreeMap<Nat, Nat>,
    gaps: Vec<(EventKey, Gap)>,
}

impl History {
    pub fn events(&self) -> impl Iterator<Item = &(EventKey, Event)> { self.events.values() }
    pub fn sources(&self, key: &EventKey) -> &[Report] {
        self.suffixes.range(..=key.sequence.clone()).next_back()
            .map_or(&self.index, |(_, index)| index).sources(key)
    }
    pub fn gaps(&self) -> &[(EventKey, Gap)] { &self.gaps }
    pub fn bindings(&self) -> impl Iterator<Item = &Binding> { self.bindings.values() }
    pub fn declarations(&self, service: &Service, instance: &Nat) -> &[Report] {
        self.declarations.get(&(service.clone(), instance.clone())).map_or(&[], Vec::as_slice)
    }
    pub fn conversion(&self, generation: &EventKey) -> Option<&Conversion> {
        let (key, event) = self.events.get(&generation.sequence)?;
        if key != generation || !self.bindings.contains_key(&generation.sequence) { return None; }
        match &event.operation {
            Operation::Convert { conversion, .. } | Operation::Reconnect { conversion, .. } =>
                Some(conversion),
            _ => None,
        }
    }
    /// A historical cache hit never switches to the newest generation.
    pub fn hit(&self, lookup: &EventKey) -> Option<&Binding> {
        let (key, _) = self.events.get(&lookup.sequence)?;
        if key != lookup { return None; }
        self.bindings.get(self.hits.get(&lookup.sequence)?)
    }
}

fn valid(service: &Service) -> bool {
    [&service.namespace, &service.name].iter()
        .all(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
}

/// Preserve the original report, only indexing declarations where the
/// independently described receiving endpoint agrees with the descriptor.
fn receiver(decl: &Declaration<'_>) -> Result<Nat, Error> {
    endpoint(decl, runtime::Direction::Receive).map(|(instance, _, _)| instance)
}

fn endpoint(decl: &Declaration<'_>, role: runtime::Direction) -> Result<(Nat, Nat, Vec<Nat>), Error> {
    let binding = match &decl.service.interface {
        Interface::Ipc { .. } => runtime::ipc::project(decl.report),
        Interface::Rpc { .. } => runtime::rpc::project(decl.report),
    }.map_err(|_| Error::Declaration)?;
    let row = |name: &str| binding.protocol.iter().find(|r| r.0 == name)
        .map(|r| r.1.as_slice()).ok_or(Error::Declaration);
    let [_, operation, direction] = row("protocolTag")? else { return Err(Error::Declaration) };
    let declared = row("descriptor")?;
    let endpoint = row("endpointSpec")?;
    let [op, service, _, token, version] = declared else { return Err(Error::Declaration) };
    if direction != &Nat::from(u64::from(role == runtime::Direction::Receive))
        || operation != op || declared.get(1..) != endpoint.get(1..) {
        return Err(Error::Declaration);
    }
    let matches = match &decl.service.interface {
        Interface::Ipc { channel, token: expected, version: v } =>
            channel == service && expected == token && v == version,
        Interface::Rpc { service: expected, version: v } => expected == service && v == version,
    };
    if !matches { return Err(Error::Declaration); }
    Ok((binding.instance.clone(), endpoint[0].clone(), declared.to_vec()))
}

#[derive(Clone, Default)]
struct State {
    active: BTreeMap<Service, Nat>,
    generations: BTreeMap<Nat, Vec<Nat>>,
    objects: BTreeMap<(Service, Nat, Nat), Nat>,
    retired: BTreeSet<Nat>,
    cache: BTreeMap<(Service, Nat, Nat), Nat>,
}

impl State {
    fn end(&mut self, history: &mut History, generation: &Nat, key: &EventKey) {
        let Some(binding) = history.bindings.get_mut(generation) else { return };
        if binding.ended.is_some() { return; }
        binding.ended = Some(key.clone());
        self.retired.insert(binding.discovery.sequence.clone());
        self.objects.remove(&(binding.service.clone(), binding.client.clone(), binding.handle.clone()));
    }

    fn apply(&mut self, h: &mut History, key: &EventKey, event: &Event) -> Result<(), Error> {
        use Operation::*;
        let service = &event.service;
        if !valid(service) { return Err(Error::Invalid); }
        let current = |client: &Nat, generation: &Nat| h.bindings.get(generation)
            .is_some_and(|b| &b.client == client && &b.service == service && b.ended.is_none());
        match &event.operation {
            Register { instance } => {
                if h.declarations(service, instance).is_empty() {
                    h.gaps.push((key.clone(), Gap::MissingDeclaration));
                }
                if let Some(prior) = self.active.insert(service.clone(), key.sequence.clone()) {
                    for generation in self.generations.remove(&prior).unwrap_or_default() {
                        self.end(h, &generation, key);
                    }
                }
            }
            Unregister { registration } | Death { registration } => {
                if self.active.get(service) != Some(registration) {
                    h.gaps.push((key.clone(), Gap::StaleRegistration));
                } else {
                    self.active.remove(service);
                    for generation in self.generations.remove(registration).unwrap_or_default() {
                        self.end(h, &generation, key);
                    }
                }
            }
            Discover { found: Some(found), .. } => {
                if self.active.get(service) != Some(&found.registration)
                    || !matches!(h.events.get(&found.registration),
                        Some((_, Event { operation: Register { instance }, .. })) if *instance == found.instance)
                {
                    h.gaps.push((key.clone(), Gap::StaleRegistration));
                }
            }
            Discover { found: None, .. } => {}
            Convert { client, object, conversion } | Reconnect { client, object, conversion, .. } => {
                let mut guards = BTreeMap::new();
                if conversion.local_match != matches!(conversion.branch, Branch::Local { .. })
                    || conversion.conditions.iter().any(|(id, value)|
                        guards.insert(id, value).is_some_and(|prior| prior != value))
                {
                    return Err(Error::Invalid);
                }
                let Some((discovery, Event { service: domain,
                    operation: Discover { client: peer, found: Some(found) } }))
                    = h.events.get(&conversion.discovery)
                else {
                    h.gaps.push((key.clone(), Gap::StaleDiscovery));
                    return Ok(());
                };
                if domain != service || peer != client || &found.object != object
                    || self.retired.contains(&conversion.discovery)
                    || self.active.get(service) != Some(&found.registration)
                    || found.registration >= discovery.sequence
                {
                    h.gaps.push((key.clone(), Gap::StaleDiscovery));
                    return Ok(());
                }
                let (registered, registration) = h.events.get(&found.registration).ok_or(Error::Stream)?;
                if !matches!(&registration.operation, Register { instance } if *instance == found.instance)
                    || h.declarations(service, &found.instance).is_empty()
                {
                    h.gaps.push((key.clone(), Gap::StaleRegistration));
                    return Ok(());
                }
                let previous = if let Reconnect { previous, .. } = &event.operation {
                    let Some(old) = h.bindings.get(previous).filter(|b|
                        &b.service == service && &b.client == client
                        && b.ended.as_ref().is_some_and(|end| end < discovery))
                    else {
                        h.gaps.push((key.clone(), Gap::StaleBinding));
                        return Ok(());
                    };
                    Some(old.generation.clone())
                } else { None };
                let address = (service.clone(), client.clone(), conversion.handle.clone());
                if self.objects.insert(address, key.sequence.clone()).is_some() {
                    return Err(Error::Conflict);
                }
                let header = h.sources(key).first().ok_or(Error::Stream)?.header();
                let (build, deployment) = (header.build.clone(), header.deployment.clone());
                self.generations.entry(found.registration.clone()).or_default().push(key.sequence.clone());
                h.bindings.insert(key.sequence.clone(), Binding {
                    service: service.clone(), build, deployment,
                    instance: found.instance.clone(), client: client.clone(), handle: conversion.handle.clone(),
                    registration: registered.clone(),
                    discovery: discovery.clone(), generation: key.clone(), previous, ended: None,
                });
            }
            Disconnect { client, generation } => {
                if current(client, generation) { self.end(h, generation, key); }
                else { h.gaps.push((key.clone(), Gap::StaleBinding)); }
            }
            Cache { client, slot, generation } | Invalidate { client, slot, generation }
            | Lookup { client, slot, generation } => {
                let address = (service.clone(), client.clone(), slot.clone());
                if !current(client, generation) {
                    h.gaps.push((key.clone(), Gap::StaleBinding));
                } else if matches!(&event.operation, Cache { .. }) {
                    self.cache.insert(address, generation.clone());
                } else if self.cache.get(&address) != Some(generation) {
                    h.gaps.push((key.clone(), Gap::CacheMiss));
                } else if matches!(&event.operation, Invalidate { .. }) {
                    self.cache.remove(&address);
                } else {
                    h.hits.insert(key.sequence.clone(), generation.clone());
                }
            }
        }
        Ok(())
    }
}

/// The host authenticates the event stream and each declaration's namespace
/// association independently. Run/attempt/recorder boundaries are never
/// crossed. Sequence gaps could hide a revocation and reject the capture.
pub fn collect(
    declarations: &[Declaration<'_>],
    reports: &[Report],
    mut authorize_declaration: impl FnMut(&Service, &Report) -> bool,
    mut authorize_event: impl FnMut(&Report) -> bool,
) -> Result<History, Error> {
    let first = reports.first().ok_or(Error::Stream)?.header();
    let Kind::Event(start) = &first.kind else { return Err(Error::Stream) };
    let mut h = History::default();
    for item in declarations {
        if !valid(&item.service) || !authorize_declaration(&item.service, item.report) {
            return Err(Error::Unauthorized);
        }
        if item.report.header().deployment != first.deployment || item.report.header().build != first.build {
            return Err(Error::Declaration);
        }
        let instance = receiver(item)?;
        h.declarations.entry((item.service.clone(), instance)).or_default().push(item.report.clone());
    }
    let mut keys = BTreeSet::new();
    for report in reports {
        if !authorize_event(report) { return Err(Error::Unauthorized); }
        let header = report.header();
        let Kind::Event(key) = &header.kind else { return Err(Error::Stream) };
        if header.build != first.build || header.deployment != first.deployment
            || key.instance != start.instance || key.attempt != start.attempt || key.run != start.run
        {
            return Err(Error::Stream);
        }
        h.index.insert(report.clone()).map_err(|_| Error::Conflict)?;
        keys.insert(key.clone());
    }
    let mut state = State::default();
    for (prior, key) in keys.iter().zip(keys.iter().skip(1)) {
        if &prior.sequence.0 + 1u32 != key.sequence.0 { return Err(Error::Stream); }
    }
    for key in &keys {
        let report = h.index.sources(key).first().ok_or(Error::Stream)?;
        let event = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Decode)?;
        state.apply(&mut h, key, &event)?;
        h.events.insert(key.sequence.clone(), (key.clone(), event));
    }
    h.state = state;
    Ok(h)
}
