//! A verified attribution is scoped to one observed byte range, never to
//! every use of a handle or to every read overlapping a candidate write.
use super::{
    Error, EventKey, Kind, Report, Resource, Trace, Transfer,
    memory::{self, Memory, Region},
    visibility::{Access, Index, Phase},
};
use crate::production::observation::Id;
use serde::Deserialize;
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, ops::Range};

pub struct Inputs {
    pub reports: Vec<Report>,
    pub transfers: Vec<Transfer>,
    pub page_size: u64,
    pub timelines: Vec<Report>,
    pub witnesses: Vec<Report>,
}

/// The importer binds every observation to the frozen build and run.
/// Origin labels require actual per-byte shadow tracking, never hashes of
/// stored values. A serial witness requires an independent observation of
/// the *memory* order and complete writer inventory, not log arrival order.
pub trait Authority {
    fn trace(&self, reports: &[Report], transfers: &[Transfer]) -> bool;
    fn geometry(&self, trace: &Trace, page_size: u64) -> bool;
    fn timeline(&self, memory: &Memory<'_>, reports: &[Report]) -> bool;
    fn witness(&self, memory: &Memory<'_>, index: &Index, report: &Report) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Basis {
    /// Indices in Checked::witnesses.
    Origin { store: usize, load: usize },
    Serial { inventory: usize },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Attribution {
    pub write: Access,
    pub bytes: Range<u64>,
    pub basis: Basis,
}

pub struct Checked {
    trace: Trace,
    page_size: u64,
    index: Index,
    witnesses: Vec<Report>,
    /// Missing reads and uncovered fragments remain unknown. Use the
    /// visibility index separately for possible, unconfirmed alternatives.
    origins: BTreeMap<Access, Vec<Attribution>>,
}

impl Checked {
    pub fn trace(&self) -> &Trace { &self.trace }
    pub fn page_size(&self) -> u64 { self.page_size }
    pub fn index(&self) -> &Index { &self.index }
    pub fn witnesses(&self) -> &[Report] { &self.witnesses }

    pub fn origins(&self, read: &Access) -> &[Attribution] {
        self.origins.get(read).map_or(&[], Vec::as_slice)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Segment {
    bytes: Range<u64>,
    token: Id,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Label {
    Store { access: Access, mapping: EventKey, resource: Resource, bytes: Range<u64>, token: Id },
    Load { access: Access, mapping: EventKey, resource: Resource, segments: Vec<Segment> },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Semantics { SequentiallyConsistent }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Serial {
    semantics: Semantics,
    read: Access,
    mapping: EventKey,
    resource: Resource,
    bytes: Range<u64>,
    complete: bool,
    dropped: u64,
    /// One load and all overlapping stores, including those after the load.
    order: Vec<Access>,
}

fn contains(outer: &Range<u64>, inner: &Range<u64>) -> bool {
    !inner.is_empty() && outer.start <= inner.start && inner.end <= outer.end
}

fn context(
    trace: &Trace, report: &Report, access: &Access, region: &Region,
    mapping: &EventKey, resource: &Resource,
) -> Result<(), Error> {
    let sources = trace.sources(&access.event);
    let header = report.header();
    if sources.is_empty() || &region.mapping != mapping || &region.resource != resource
        || sources.iter().any(|source| {
            let h = source.header();
            h.deployment != header.deployment || h.build != header.build
                || h.producer == header.producer
        })
    {
        return Err(Error::Context);
    }
    Ok(())
}

type Step = (EventKey, Phase);
type Edges = BTreeSet<(Step, Step)>;

// Multiple individually plausible serial observations may disagree on the
// order of two stores. Validate their union with the original synchronization
// graph, including intermediate lock and fence steps without memory accesses.
fn consistent(index: &Index, mut edges: Edges) -> bool {
    if edges.is_empty() { return true; }
    for (a, b) in index.synchronization() {
        edges.insert(((a.clone(), Phase::Write), (b.clone(), Phase::Read)));
    }
    let events: BTreeSet<_> = edges.iter()
        .flat_map(|(a,b)| [a.0.clone(), b.0.clone()]).collect();
    for event in events {
        use Phase::*;
        for (a, b) in [(Read, SnapshotRead), (SnapshotRead, SnapshotWrite), (SnapshotWrite, Write)] {
            edges.insert(((event.clone(), a), (event.clone(), b)));
        }
    }
    let mut incoming = BTreeMap::<Step, usize>::new();
    let mut next = BTreeMap::<Step, Vec<Step>>::new();
    for (a,b) in edges {
        incoming.entry(a.clone()).or_default();
        *incoming.entry(b.clone()).or_default() += 1;
        next.entry(a).or_default().push(b);
    }
    let mut ready: VecDeque<_> = incoming.iter().filter(|(_, n)| **n == 0)
        .map(|(k, _)| k.clone()).collect();
    while let Some(step) = ready.pop_front() {
        incoming.remove(&step);
        for target in next.remove(&step).unwrap_or_default() {
            let Some(n) = incoming.get_mut(&target) else { return false };
            *n -= 1;
            if *n == 0 { ready.push_back(target); }
        }
    }
    incoming.is_empty()
}

/// Require the serial witness to include the entire competition set. This
/// includes overshadowed stores, not just the survivors of candidate lookup.
fn serial(
    trace: &Trace, index: &Index, report: &Report, ordinal: usize, edges: &mut Edges,
) -> Result<(Access, Vec<Attribution>), Error> {
    let observed: Serial = serde_json::from_slice(report.excerpt()).map_err(|_| Error::InvalidTrace)?;
    let Semantics::SequentiallyConsistent = observed.semantics;
    let read = observed.read;
    let region = index.reads().get(&read).ok_or(Error::Context)?;
    context(trace, report, &read, region, &observed.mapping, &observed.resource)?;
    if !observed.complete || observed.dropped != 0 || observed.bytes != region.bytes
        || read.phase != Phase::Read || region.resource.external
    {
        return Err(Error::Context);
    }
    let mut expected: BTreeSet<_> = index.overlapping_writes(region).into_iter().cloned().collect();
    expected.insert(read.clone());
    if expected.len() != observed.order.len() { return Err(Error::Context); }
    let mut read_at = None;
    let mut previous = None;
    for (i, current) in observed.order.iter().enumerate() {
        if !expected.remove(current) { return Err(Error::Context); }
        let step = (current.event.clone(), current.phase);
        if let Some(prior) = previous.replace(step.clone()) {
            edges.insert((prior, step));
        }
        if current == &read { read_at = Some(i); }
    }
    let mut uncovered = Vec::from([observed.bytes]);
    let mut out = Vec::new();
    for write in observed.order[..read_at.ok_or(Error::Context)?].iter().rev() {
        if uncovered.is_empty() { break; }
        let stored = &index.writes().get(write).ok_or(Error::Context)?.bytes;
        let mut next = Vec::new();
        for part in uncovered {
            let overlap = part.start.max(stored.start)..part.end.min(stored.end);
            if overlap.is_empty() {
                next.push(part);
                continue;
            }
            if part.start < overlap.start { next.push(part.start..overlap.start); }
            if overlap.end < part.end { next.push(overlap.end..part.end); }
            out.push(Attribution {
                write: write.clone(), bytes: overlap, basis: Basis::Serial {inventory: ordinal},
            });
        }
        uncovered = next;
    }
    Ok((read, out))
}

/// Reconstruct the handle graph and replay every mapping transition from
/// the original excerpts. A supplied Memory, Index or Agent interval cannot
/// bypass descriptor lifetimes, overflow checks, protections or unmapping.
pub fn check(input: Inputs, authority: &impl Authority) -> Result<Checked, Error> {
    let Inputs {reports, transfers, page_size, timelines, witnesses} = input;
    let trace = super::collect(reports, transfers, |r, t| authority.trace(r, t))?;
    let memory = memory::project(&trace, page_size, |t, p| authority.geometry(t, p))?;
    let index = Index::new(&memory, timelines, |m, r| authority.timeline(m, r))?;
    let mut tokens = BTreeMap::new();
    let mut stored = BTreeSet::new();
    let mut loads = BTreeMap::new();
    let mut origins = BTreeMap::new();
    let mut edges = Edges::new();
    for (ordinal, report) in witnesses.iter().enumerate() {
        if !authority.witness(&memory, &index, report) { return Err(Error::Unauthorized); }
        match &report.header().kind {
            Kind::Coverage => {
                let (read, parts) = serial(&trace, &index, report, ordinal, &mut edges)?;
                if origins.insert(read, parts).is_some() { return Err(Error::Context); }
            }
            Kind::Declaration => match report.declaration::<Label>().map_err(|_| Error::InvalidTrace)? {
                Label::Store {access, mapping, resource, bytes, token} => {
                    let region = index.writes().get(&access).ok_or(Error::Context)?;
                    context(&trace, report, &access, region, &mapping, &resource)?;
                    if token == [0; 32] || access.phase != Phase::Write || bytes != region.bytes
                        || !stored.insert(access.clone()) || tokens.insert(token, (access, ordinal)).is_some()
                    {
                        return Err(Error::Context);
                    }
                }
                Label::Load {access, mapping, resource, mut segments} => {
                    let region = index.reads().get(&access).ok_or(Error::Context)?;
                    context(&trace, report, &access, region, &mapping, &resource)?;
                    segments.sort_by_key(|s| s.bytes.start);
                    if access.phase != Phase::Read || segments.is_empty()
                        || segments.iter().any(|s| !contains(&region.bytes, &s.bytes))
                        || segments.windows(2).any(|pair| pair[0].bytes.end > pair[1].bytes.start)
                        || loads.insert(access, (segments, ordinal)).is_some()
                    {
                        return Err(Error::Context);
                    }
                }
            },
            Kind::Event(_) => return Err(Error::Context),
        }
    }
    if !consistent(&index, edges) { return Err(Error::Context); }
    for (read, (segments, load)) in loads {
        let possible = index.candidates(&read)?;
        let mut matched = Vec::new();
        for Segment {bytes, token} in segments {
            let (write, store) = tokens.get(&token).ok_or(Error::Context)?;
            // A label cannot restore an already overwritten byte or link
            // another resource generation with the same numeric descriptor.
            if !possible.iter().any(|c| &c.write == write && c.bytes.iter().any(|r| contains(r, &bytes))) {
                return Err(Error::Context);
            }
            if let Some(serial) = origins.get(&read) {
                if !serial.iter().any(|part| &part.write == write && contains(&part.bytes, &bytes)) {
                    return Err(Error::Context);
                }
            }
            matched.push(Attribution {
                write: write.clone(), bytes, basis: Basis::Origin {store: *store, load},
            });
        }
        origins.entry(read).or_insert(matched);
    }
    for entries in origins.values_mut() { entries.sort_by_key(|a| a.bytes.start); }
    Ok(Checked {trace, page_size, index, witnesses, origins})
}
