//! S12 conditional routing. A scheduler declaration provides individual
//! lifetimes and broker filters in ONE clock domain, never paired endpoints.
//! Selection does not certify enqueue, consumption, ownership or side effects.
use super::{Collection, Consumer, Id, OptionValue, Report, Send, Subscription, Task, valid};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error { Unauthorized, InvalidSchedule, DuplicateSite, Limit }

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub start: u64,
    /// Exclusive. None means no scheduled expiry in this declaration.
    pub end: Option<u64>,
}

impl Window {
    fn intersect(self, other: Self) -> Option<Self> {
        let start = self.start.max(other.start);
        let end = self.end.into_iter().chain(other.end).min();
        if end.is_some_and(|e| e <= start) { None } else { Some(Self { start, end }) }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Timing {
    pub site: Id,
    pub window: Window,
    pub delay: u64,
    /// Effective cancellation, not merely a request to cancel.
    pub cancelled_at: Option<u64>,
}

impl Timing {
    fn valid(&self) -> bool {
        self.window.start.checked_add(self.delay).is_some()
            && self.window.end.is_none_or(|e| self.window.start <= e)
    }

    fn active(&self) -> Option<Window> {
        let start = self.window.start.checked_add(self.delay)?;
        self.window.intersect(Window { start, end: self.cancelled_at })
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lease {
    pub timing: Timing,
    /// Exact equality constraints installed at the broker. A named source
    /// filter needs a matching filter identity before it can be resolved.
    pub filter: Option<String>,
    pub key: Option<String>,
    pub partition: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    clock: String,
    submissions: Vec<Timing>,
    subscriptions: Vec<Lease>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Pending {
    SubmissionWindow,
    SubscriptionWindow,
    Pattern,
    Filter,
    Key,
    Partition,
    ConsumerEntry,
}

#[derive(Debug)]
pub struct Local<'a> {
    pub task: &'a Task,
    pub timing: Option<&'a Timing>,
    pub eligible: Option<Window>,
}

#[derive(Debug)]
pub struct Candidate<'a> {
    pub consumer: &'a Consumer,
    pub subscription: &'a Subscription,
    pub lease: Option<&'a Lease>,
    /// Intersection of known constraints; consult pending before using it.
    pub eligible: Option<Window>,
    pub pending: BTreeSet<Pending>,
}

/// Independent groups receive independent copies. Inside a group the keys
/// are competing consumer identities; multiple matching subscriptions on one
/// consumer are alternative reasons, not extra deliveries.
pub type Competition<'a> = BTreeMap<Id, Vec<Candidate<'a>>>;

#[derive(Debug)]
pub struct Routes<'a> {
    pub send: &'a Send,
    pub timing: Option<&'a Timing>,
    pub groups: BTreeMap<String, Competition<'a>>,
}

pub struct Scheduler {
    report: Report,
    clock: String,
    submissions: BTreeMap<Id, Timing>,
    leases: BTreeMap<Id, Lease>,
}

// Deliberately bounded regex subset: anchored literal prefixes, exact
// literals and optional trailing .*. Flags, alternation and user programs
// are unresolved, not rejected as nonmatching.
pub(super) fn matches_topic(subscription: &Subscription, value: &str) -> Option<bool> {
    let raw = &subscription.topic.value;
    if !subscription.pattern { return Some(raw == value); }
    let pattern = raw.strip_prefix("/^")?.strip_suffix('/')?;
    let exact = pattern.ends_with('$');
    let pattern = pattern.strip_suffix('$').unwrap_or(pattern);
    let rest = pattern.strip_suffix(".*");
    let mut chars = rest.unwrap_or(pattern).chars();
    let mut literal = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next()? {
                escaped @ ('.' | '-' | '/' | '_') => literal.push(escaped),
                _ => return None,
            },
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => literal.push(ch),
            _ => return None,
        }
    }
    Some(if exact && rest.is_none() { value == literal } else { value.starts_with(&literal) })
}

fn filters(send: &Send, sub: &Subscription, lease: Option<&Lease>, pending: &mut BTreeSet<Pending>) -> bool {
    match (&sub.filter, lease.and_then(|l| l.filter.as_deref())) {
        (OptionValue::Absent, None) => {}
        (OptionValue::Literal(text), Some(name)) if text.value == name
            && lease.is_some_and(|l| l.key.is_some() || l.partition.is_some()) => {}
        _ => { pending.insert(Pending::Filter); }
    }
    if let Some(key) = lease.and_then(|l| l.key.as_ref()) {
        match &send.key {
            OptionValue::Literal(text) if &text.value != key => return false,
            OptionValue::Literal(_) => {}
            OptionValue::Absent => return false,
            OptionValue::Dynamic(_) => { pending.insert(Pending::Key); }
        }
    }
    if let Some(partition) = lease.and_then(|l| l.partition) {
        let known = match &send.partition {
            OptionValue::Literal(text) => text.value.parse::<u32>().ok(),
            _ => None,
        };
        match known {
            Some(value) if value != partition => return false,
            Some(_) => {}
            None => { pending.insert(Pending::Partition); }
        }
    }
    true
}

impl Scheduler {
    pub fn decode(report: &Report, authorize: impl FnOnce(&Report) -> bool) -> Result<Self, Error> {
        if !authorize(report) { return Err(Error::Unauthorized); }
        if report.excerpt().len() > 8 * 1024 * 1024 { return Err(Error::Limit); }
        let schedule: Schedule = report.declaration().map_err(|_| Error::InvalidSchedule)?;
        if !valid(&schedule.clock) { return Err(Error::InvalidSchedule); }
        let mut submissions = BTreeMap::new();
        let mut leases = BTreeMap::new();
        for timing in schedule.submissions {
            if !timing.valid() { return Err(Error::InvalidSchedule); }
            if submissions.insert(timing.site, timing).is_some() { return Err(Error::DuplicateSite); }
        }
        for lease in schedule.subscriptions {
            if !lease.timing.valid() || lease.filter.as_ref().is_some_and(|s| !valid(s)) {
                return Err(Error::InvalidSchedule);
            }
            if submissions.contains_key(&lease.timing.site) || leases.insert(lease.timing.site, lease).is_some() {
                return Err(Error::DuplicateSite);
            }
        }
        Ok(Self { report: report.clone(), clock: schedule.clock, submissions, leases })
    }

    pub fn source(&self) -> &Report { &self.report }
    pub fn clock(&self) -> &str { &self.clock }
    pub(super) fn timing(&self, site: &Id) -> Option<&Timing> { self.submissions.get(site) }
    pub(super) fn lease(&self, site: &Id) -> Option<&Lease> { self.leases.get(site) }

    /// Only the closure submitted to the same local allocation is a task
    /// entry. Broker topic names and other executors cannot supply it.
    pub fn local<'a>(&'a self, owner: &'a Collection, queue: Id) -> Result<Vec<Local<'a>>, Error> {
        if owner.topology.header().deployment != self.report.header().deployment
            || owner.topology.header().build != self.report.header().build
        {
            return Err(Error::Unauthorized);
        }
        let mut tasks = vec![];
        for task in owner.tasks.iter().filter(|t| t.queue_id == queue) {
            let timing = self.submissions.get(&task.id);
            let eligible = timing.and_then(Timing::active);
            if timing.is_some() && eligible.is_none() { continue; }
            tasks.push(Local { task, timing, eligible });
        }
        Ok(tasks)
    }

    /// None means the send itself is outside its allowed lifetime. An empty
    /// groups map says only that these inputs supplied no feasible candidate.
    pub fn routes<'a>(&'a self, send: &'a Send, inputs: &'a [Collection])
        -> Result<Option<Routes<'a>>, Error>
    {
        if send.domain.deployment != self.report.header().deployment {
            return Err(Error::Unauthorized);
        }
        let timing = self.submissions.get(&send.id);
        let window = timing.and_then(Timing::active);
        if timing.is_some() && window.is_none() { return Ok(None); }
        let mut routes = Routes { send, timing, groups: BTreeMap::new() };
        let mut seen = BTreeSet::new();
        for consumer in inputs.iter().flat_map(|input| &input.consumers) {
            if consumer.domain != send.domain { continue; }
            if !seen.insert(consumer.id) { return Err(Error::DuplicateSite); }
            for sub in &consumer.subscriptions {
                let mut pending = BTreeSet::new();
                match matches_topic(sub, &send.topic.value) {
                    Some(false) => continue,
                    None => { pending.insert(Pending::Pattern); }
                    Some(true) => {}
                }
                let lease = self.leases.get(&sub.id);
                let active = lease.and_then(|l| l.timing.active());
                if lease.is_some() && active.is_none() { continue; }
                if timing.is_none() { pending.insert(Pending::SubmissionWindow); }
                if lease.is_none() { pending.insert(Pending::SubscriptionWindow); }
                if consumer.entries.is_empty() { pending.insert(Pending::ConsumerEntry); }
                let eligible = match (window, active) {
                    (Some(a), Some(b)) => match a.intersect(b) {
                        Some(overlap) => Some(overlap),
                        None => continue,
                    },
                    (a, b) => a.or(b),
                };
                if !filters(send, sub, lease, &mut pending) { continue; }
                routes.groups.entry(consumer.group.value.clone()).or_default()
                    .entry(consumer.id).or_default().push(Candidate {
                        consumer, subscription: sub, lease, eligible, pending,
                    });
            }
        }
        Ok(Some(routes))
    }
}
