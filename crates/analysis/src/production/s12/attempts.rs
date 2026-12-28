//! Authorized propagation logs. A carrier records the token actually read
//! and the fresh token written by this operation, never a parent event ID.
//! Missing carriers remain visible. Even a fully resolved observed group
//! needs independent inventory evidence before runtime::causality can close it.
use super::{Id, Nat, Report, Span, valid};
use crate::{
    production::{s06, s08::trace::{Access, Frame, Location, Trace}},
    runtime::{EventIndex, EventKey, Kind},
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Submit, Enqueue, Start, Complete, Fail, Acknowledge, Write,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Channel {
    /// Queue allocation within one process incarnation. The instance is
    /// checked against the header, even for identical source-level sites.
    Local { instance: Nat, queue: Id },
    Broker { cluster: String, namespace: String, topic: String, partition: u32 },
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct Message {
    pub deployment: Nat,
    pub run: Nat,
    pub channel: Channel,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Received {
    attempt: Nat,
    token: Id,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Carrier {
    channel: Channel,
    message: String,
    received: Option<Received>,
    issued: Option<Id>,
    /// Optional instrumentation at this item. No site or key is recovered
    /// from a proposal or another attempt when a trace omits the observation.
    probe: Option<Probe>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Probe {
    pub site: Id,
    pub clock: String,
    pub tick: u64,
    pub key: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Callback {
    file: Vec<u8>,
    revision: String,
    allocation: Span,
    registration: Span,
    dispatch: Span,
    target: Span,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    /// Position in the captured batch, not a protobuf tag or event number.
    item: usize,
    frame: Frame,
    bytes: Span,
    scope: String,
    tag: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    stage: Stage,
    items: Vec<Carrier>,
    callback: Option<Callback>,
    fields: Vec<Field>,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Token {
    message: Message,
    attempt: Nat,
    value: Id,
}

/// Separate ordinals retain repeated messages in a batch and distinct roles
/// played by a single parent. No timestamp or source spelling is a fallback.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Position {
    pub event: EventKey,
    pub item: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Parent {
    Origin,
    Missing,
    Ambiguous,
    Incompatible,
    Observed(Position),
}

#[derive(Debug, Eq, PartialEq)]
pub struct Member {
    pub message: Message,
    pub parent: Parent,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Group {
    pub stage: Stage,
    /// All observed inputs are required, in original order. Never drop a
    /// missing input or replace a failed attempt with a later successful one.
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Error { Unauthorized, NotEvent, Malformed, Conflict, Limit }

pub struct History {
    index: EventIndex,
    records: BTreeMap<EventKey, Record>,
    groups: BTreeMap<EventKey, Group>,
    attempts: BTreeMap<Message, BTreeMap<Nat, Vec<Position>>>,
}

fn accepts(child: Stage, parent: Stage, same_attempt: bool) -> bool {
    use Stage::*;
    match (child, parent) {
        // A new delivery may reuse the original submission token across
        // retries. The producer attempt must still be carried explicitly.
        (Enqueue, Submit) => true,
        (Start, Enqueue) | (Complete | Fail | Write, Start)
        | (Acknowledge, Start | Complete | Write) => same_attempt,
        _ => false,
    }
}

fn message(source: &Report, key: &EventKey, item: &Carrier) -> Result<Message, Error> {
    let compatible = match &item.channel {
        Channel::Local { instance, .. } => *instance == key.instance,
        Channel::Broker { cluster, namespace, topic, .. } =>
            valid(cluster) && valid(namespace) && valid(topic),
    };
    if !compatible || !valid(&item.message) { return Err(Error::Malformed); }
    Ok(Message {
        deployment: source.header().deployment.clone(), run: key.run.clone(),
        channel: item.channel.clone(), message: item.message.clone(),
    })
}

/// Resolve after indexing all reports so delayed observations and arbitrary
/// import order give the same result. Rebuilding removes obsolete supports.
pub fn collect(reports: &[Report], mut authorize: impl FnMut(&Report) -> bool) -> Result<History, Error> {
    let mut history = History {
        index: EventIndex::default(), records: BTreeMap::new(),
        groups: BTreeMap::new(), attempts: BTreeMap::new(),
    };
    let mut issued: BTreeMap<Token, Vec<Position>> = BTreeMap::new();
    let mut instances = BTreeMap::new();
    let mut budget = 64usize * 1024 * 1024;
    for source in reports {
        if !authorize(source) { return Err(Error::Unauthorized); }
        let header = source.header();
        let Kind::Event(key) = &header.kind else { return Err(Error::NotEvent) };
        budget = budget.checked_sub(source.excerpt().len()).ok_or(Error::Limit)?;
        let origin = (&header.build, &header.deployment);
        if instances.insert((&key.run, &key.instance), origin).is_some_and(|old| old != origin) {
            return Err(Error::Conflict);
        }
        if !history.index.insert(source.clone()).map_err(|_| Error::Conflict)? { continue; }
        let record: Record = serde_json::from_slice(source.excerpt()).map_err(|_| Error::Malformed)?;
        if record.items.is_empty() || (record.callback.is_some() && record.stage != Stage::Start)
            || record.fields.iter().any(|f| f.item >= record.items.len() || f.bytes.is_empty()
                || f.tag == 0 || !valid(&f.scope))
        {
            return Err(Error::Malformed);
        }
        let mut members = vec![];
        for (item, carrier) in record.items.iter().enumerate() {
            if record.stage == Stage::Submit && carrier.received.is_some() {
                return Err(Error::Malformed);
            }
            let message = message(source, key, carrier)?;
            let position = Position { event: key.clone(), item };
            if let Some(value) = carrier.issued {
                issued.entry(Token { message: message.clone(), attempt: key.attempt.clone(), value })
                    .or_default().push(position.clone());
            }
            history.attempts.entry(message.clone()).or_default()
                .entry(key.attempt.clone()).or_default().push(position);
            let parent = if record.stage == Stage::Submit { Parent::Origin } else { Parent::Missing };
            members.push(Member { message, parent });
        }
        history.groups.insert(key.clone(), Group { stage: record.stage, members });
        history.records.insert(key.clone(), record);
    }
    for (key, group) in &mut history.groups {
        let record = &history.records[key];
        for (member, item) in group.members.iter_mut().zip(&record.items) {
            let Some(read) = &item.received else { continue };
            let token = Token {
                message: member.message.clone(), attempt: read.attempt.clone(), value: read.token,
            };
            member.parent = match issued.get(&token).map(Vec::as_slice) {
                None => Parent::Missing,
                Some([parent]) => {
                    let prior = history.records[&parent.event].stage;
                    if accepts(record.stage, prior, key.attempt == read.attempt) {
                        Parent::Observed(parent.clone())
                    } else { Parent::Incompatible }
                }
                Some(_) => Parent::Ambiguous,
            };
        }
    }
    for tries in history.attempts.values_mut() {
        for positions in tries.values_mut() {
            positions.sort_by(|a, b| (&a.event, a.item).cmp(&(&b.event, b.item)));
        }
    }
    Ok(history)
}

impl History {
    pub(super) fn probe(&self, item: &Position) -> Option<&Probe> {
        self.records.get(&item.event)?.items.get(item.item)?.probe.as_ref()
    }

    pub fn events(&self) -> &BTreeMap<EventKey, Group> { &self.groups }

    pub fn attempts(&self, message: &Message) -> Option<&BTreeMap<Nat, Vec<Position>>> {
        self.attempts.get(message)
    }

    pub fn sources(&self, event: &EventKey) -> &[Report] { self.index.sources(event) }

    /// Corroborate one observed entry against S06. Equal target spellings or
    /// two feasible paths through the same call do not select a unique link.
    pub fn callback<'a>(&self, event: &EventKey, source: &'a s06::Collection,
        authorize: impl FnOnce(&Report, &s06::Collection) -> bool) -> Option<&'a s06::Link>
    {
        let witness = self.records.get(event)?.callback.as_ref()?;
        if !authorize(self.sources(event).first()?, source)
            || source.version.file != witness.file || source.version.revision != witness.revision
        { return None; }
        let mut links = source.links.iter().filter(|link| {
            link.allocation == witness.allocation && link.write.site == witness.registration
                && link.dispatch == witness.dispatch && link.write.callback.identity == witness.target
        });
        let link = links.next()?;
        links.next().is_none().then_some(link)
    }

    /// Join only the same S08 invocation, side, schema revision, payload,
    /// qualified scope, tag and byte occurrence. Skipped/unknown fields do
    /// not demonstrate data use and never satisfy this association.
    pub fn fields<'a, 's>(&self, position: &Position, trace: &'a Trace<'s>,
        authorize: impl FnOnce(&Report, &Frame) -> bool)
        -> Option<Vec<&'a crate::production::s08::trace::Step<'s>>>
    {
        let record = self.records.get(&position.event)?;
        if position.item >= record.items.len() || !authorize(self.sources(&position.event).first()?, &trace.frame) {
            return None;
        }
        let mut result = vec![];
        let mut seen = BTreeSet::new();
        for field in record.fields.iter().filter(|f| f.item == position.item && f.frame == trace.frame) {
            if !seen.insert((field.bytes.start, field.bytes.end)) { return None; }
            let mut candidates = trace.steps.iter().filter(|step| {
                step.event.bytes == field.bytes
                    && matches!(step.field, Location::Tagged { scope, number, declaration: Some(_), .. }
                        if scope == field.scope && number == field.tag)
                    && matches!(step.event.access, Access::Write { .. } | Access::Read { consumer: Some(_) })
            });
            result.push(candidates.next()?);
            if candidates.next().is_some() { return None; }
        }
        (!result.is_empty()).then_some(result)
    }
}
