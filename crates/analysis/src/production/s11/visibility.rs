//! Candidate writes, not reads-from proofs. A numeric process sequence can
//! order descriptor updates without establishing inter-thread visibility.
use super::{Error, EventKey, Nat, Report, Resource, memory::{Memory, Region}};
use serde::Deserialize;
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, ops::Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Read,
    SnapshotRead,
    SnapshotWrite,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub event: EventKey,
    pub phase: Phase,
    pub segment: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Candidate {
    pub write: Access,
    /// Byte fragments remaining after proven intervening writes.
    pub bytes: Vec<Range<u64>>,
    /// False also includes unknown order. Never infer an observed data race
    /// or a confirmed read from this bit.
    pub ordered_before_read: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Timeline {
    run: Nat,
    instance: Nat,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    sequence: Nat,
    attempt: Nat,
    /// Host identity of a thread incarnation, not a reusable numeric TID.
    thread: Nat,
    action: Action,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Access,
    Publish(Token),
    Consume(Token),
}

/// A lock epoch identifies an actual handoff, not just a lock address.
/// Fence pairs require the atomic communication carrying the synchronization.
#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Token {
    Lock { generation: Nat, epoch: Nat },
    Fence { atomic: Nat, modification: Nat },
    Signal { channel: Nat, delivery: Nat },
}

type Thread = (Nat, Nat);
type Clock = BTreeMap<Thread, Nat>;

#[derive(Default)]
struct Order {
    edges: BTreeSet<(EventKey, EventKey)>,
    threads: BTreeMap<EventKey, Thread>,
    clocks: BTreeMap<EventKey, Clock>,
    missing: BTreeSet<EventKey>,
}

impl Order {
    fn build(memory: &Memory<'_>, reports: &[Report]) -> Result<Self, Error> {
        let trace = memory.trace;
        let mut order = Self::default();
        let mut positions = BTreeSet::new();
        let mut streams = BTreeMap::<Thread, BTreeMap<Nat, EventKey>>::new();
        let mut published = BTreeMap::new();
        let mut consumed = Vec::new();
        for report in reports {
            let timeline: Timeline = report.declaration().map_err(|_| Error::InvalidTrace)?;
            let first = trace.positions.range((timeline.instance.clone(), Nat::default())..)
                .next().map(|(_, e)| e).filter(|e| e.instance == timeline.instance)
                .ok_or(Error::Context)?;
            let source = trace.sources(first).first().ok_or(Error::Context)?.header();
            if timeline.run != first.run || source.deployment != report.header().deployment
                || source.build != report.header().build
            {
                return Err(Error::Context);
            }
            for step in timeline.steps {
                let event = EventKey {
                    run: timeline.run.clone(), instance: timeline.instance.clone(),
                    sequence: step.sequence, attempt: step.attempt,
                };
                let position = (event.instance.clone(), event.sequence.clone());
                if !positions.insert(position.clone()) { return Err(Error::Context); }
                if matches!(&step.action, Action::Access) {
                    if !memory.operations.contains_key(&event) { return Err(Error::Context); }
                } else if trace.positions.contains_key(&position) {
                    return Err(Error::Context);
                }
                let thread = (event.instance.clone(), step.thread);
                streams.entry(thread.clone()).or_default().insert(event.sequence.clone(), event.clone());
                order.threads.insert(event.clone(), thread);
                match step.action {
                    Action::Access => {}
                    Action::Publish(token) => {
                        if published.insert(token, event).is_some() { return Err(Error::Context); }
                    }
                    Action::Consume(token) => consumed.push((token, event)),
                }
            }
        }
        let mut edges = BTreeSet::new();
        for stream in streams.values() {
            edges.extend(stream.values().cloned().zip(stream.values().skip(1).cloned()));
        }
        let mut locks = BTreeSet::new();
        for (token, target) in consumed {
            if let Some(source) = published.get(&token) {
                if matches!(token, Token::Lock {..}) && !locks.insert(source) {
                    return Err(Error::Context);
                }
                edges.insert((source.clone(), target));
            } else {
                order.missing.insert(target);
            }
        }
        order.missing.extend(memory.operations.keys().filter(|k| !order.threads.contains_key(*k)).cloned());
        let mut next = BTreeMap::<_, Vec<_>>::new();
        let mut pending: BTreeMap<_, usize> = order.threads.keys().cloned().map(|k| (k, 0)).collect();
        order.edges = edges;
        for (a, b) in order.edges.iter().cloned() {
            *pending.get_mut(&b).ok_or(Error::Context)? += 1;
            next.entry(a).or_default().push(b);
        }
        let mut ready: VecDeque<_> = pending.iter().filter(|(_, n)| **n == 0)
            .map(|(k, _)| k.clone()).collect();
        let mut count = 0;
        while let Some(event) = ready.pop_front() {
            count += 1;
            let mut clock = order.clocks.remove(&event).unwrap_or_default();
            clock.insert(order.threads[&event].clone(), event.sequence.clone());
            for target in next.remove(&event).unwrap_or_default() {
                let merged = order.clocks.entry(target.clone()).or_default();
                for (thread, time) in &clock {
                    let current = merged.entry(thread.clone()).or_default();
                    if *current < *time { *current = time.clone(); }
                }
                let degree = pending.get_mut(&target).ok_or(Error::Context)?;
                *degree -= 1;
                if *degree == 0 { ready.push_back(target); }
            }
            if memory.operations.contains_key(&event) { order.clocks.insert(event, clock); }
        }
        if count != pending.len() { return Err(Error::Context); }
        Ok(order)
    }

    fn before(&self, a: &Access, b: &Access) -> bool {
        if a.event == b.event { return a.phase < b.phase; }
        self.threads.get(&a.event)
            .and_then(|thread| self.clocks.get(&b.event)?.get(thread))
            .is_some_and(|last| *last >= a.event.sequence)
    }
}

struct Entry {
    access: Access,
    range: Range<u64>,
    max_end: u64,
}

// Median-layout interval tree, independently keyed by immutable origin.
// Subtree maxima avoid scanning every old write below a query start.
fn augment(items: &mut [Entry]) -> u64 {
    if items.is_empty() { return 0; }
    let (left, rest) = items.split_at_mut(items.len() / 2);
    let (root, right) = rest.split_at_mut(1);
    let high = root[0].range.end.max(augment(left)).max(augment(right));
    root[0].max_end = high;
    high
}

fn intersect<'a>(items: &'a [Entry], bytes: &Range<u64>, hits: &mut Vec<&'a Entry>) {
    if items.is_empty() || bytes.is_empty() { return; }
    let mid = items.len() / 2;
    let root = &items[mid];
    if root.max_end <= bytes.start { return; }
    intersect(&items[..mid], bytes, hits);
    if root.range.start >= bytes.end { return; }
    if bytes.start < root.range.end { hits.push(root); }
    intersect(&items[mid + 1..], bytes, hits);
}

#[derive(Default)]
struct Intervals {
    entries: BTreeMap<Resource, Vec<Entry>>,
    regions: BTreeMap<Access, Region>,
}

impl Intervals {
    fn add(&mut self, event: &EventKey, phase: Phase, regions: impl Iterator<Item = Region>) {
        for (segment, region) in regions.enumerate() {
            if region.bytes.is_empty() { continue; }
            let access = Access {event: event.clone(), phase, segment};
            self.entries.entry(region.resource.clone()).or_default().push(Entry {
                access: access.clone(), range: region.bytes.clone(), max_end: 0,
            });
            self.regions.insert(access, region);
        }
    }

    fn finish(&mut self) {
        for entries in self.entries.values_mut() {
            entries.sort_by_key(|e| e.range.start);
            augment(entries);
        }
    }

    fn overlaps(&self, region: &Region) -> Vec<&Entry> {
        let mut hits = Vec::new();
        if let Some(entries) = self.entries.get(&region.resource) {
            intersect(entries, &region.bytes, &mut hits);
        }
        hits
    }
}

pub struct Index {
    reads: Intervals,
    writes: Intervals,
    order: Order,
    witnesses: Vec<Report>,
}

impl Index {
    /// Authenticate the complete thread attribution and synchronization
    /// witness set, including carrier modifications for fence edges. With no
    /// witnesses, only phases within the same instruction are ordered.
    pub fn new(
        memory: &Memory<'_>,
        reports: Vec<Report>,
        verify: impl FnOnce(&Memory<'_>, &[Report]) -> bool,
    ) -> Result<Self, Error> {
        if !verify(memory, &reports) { return Err(Error::Unauthorized); }
        let order = Order::build(memory, &reports)?;
        let mut reads = Intervals::default();
        let mut writes = Intervals::default();
        for (event, op) in &memory.operations {
            reads.add(event, Phase::Read, op.reads.iter().cloned());
            writes.add(event, Phase::Write, op.writes.iter().cloned());
            reads.add(event, Phase::SnapshotRead, op.detached.iter().flat_map(|c| c.source.iter().cloned()));
            writes.add(event, Phase::SnapshotWrite, op.detached.iter().flat_map(|c| c.destination.iter().cloned()));
        }
        reads.finish();
        writes.finish();
        Ok(Self {reads, writes, order, witnesses: reports})
    }

    pub fn reads(&self) -> &BTreeMap<Access, Region> { &self.reads.regions }
    pub fn writes(&self) -> &BTreeMap<Access, Region> { &self.writes.regions }
    pub fn missing_order(&self) -> &BTreeSet<EventKey> { &self.order.missing }
    pub fn witnesses(&self) -> &[Report] { &self.witnesses }

    pub(super) fn synchronization(&self) -> &BTreeSet<(EventKey, EventKey)> {
        &self.order.edges
    }

    /// The outgoing comparisons depend on the thread identity, while
    /// incoming comparisons depend on the entire transitive vector clock.
    pub(super) fn same_order(&self, other: &Self, event: &EventKey) -> bool {
        self.order.threads.get(event) == other.order.threads.get(event)
            && self.order.clocks.get(event) == other.order.clocks.get(event)
    }

    pub(super) fn overlapping_writes(&self, region: &Region) -> Vec<&Access> {
        self.writes.overlaps(region).into_iter().map(|e| &e.access).collect()
    }

    pub fn overlapping_reads(&self, region: &Region) -> Vec<&Access> {
        self.reads.overlaps(region).into_iter().map(|e| &e.access).collect()
    }

    pub fn candidates(&self, read: &Access) -> Result<Vec<Candidate>, Error> {
        let region = self.reads.regions.get(read).ok_or(Error::Context)?;
        let hits = self.writes.overlaps(region);
        let mut out = Vec::new();
        for write in &hits {
            if self.order.before(read, &write.access) { continue; }
            let start = region.bytes.start.max(write.range.start);
            let end = region.bytes.end.min(write.range.end);
            let ordered = self.order.before(&write.access, read);
            let mut cursor = start;
            let mut bytes = Vec::new();
            if ordered {
                // Hits are sorted by start. Subtract only bytes overwritten
                // on a proven write -> intervening write -> read path.
                for later in &hits {
                    if cursor == end || later.range.start >= end { break; }
                    if later.range.end <= cursor || !self.order.before(&write.access, &later.access)
                        || !self.order.before(&later.access, read)
                    {
                        continue;
                    }
                    if later.range.start > cursor { bytes.push(cursor..later.range.start); }
                    cursor = end.min(later.range.end);
                }
            }
            if cursor < end { bytes.push(cursor..end); }
            if !bytes.is_empty() {
                out.push(Candidate {write: write.access.clone(), bytes, ordered_before_read: ordered});
            }
        }
        Ok(out)
    }
}
