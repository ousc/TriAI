//! Incremental visibility over two independently checked snapshots. The
//! candidate cache contains immutable IDs and byte fragments, never authority
//! to reuse an earlier verification result.
use super::{
    Cause, Error, EventKey, Fd, Nat, Report, Resource,
    memory::Observation,
    verify::{Basis, Checked},
    visibility::{Access, Candidate, Index, Phase},
};
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Handle {
    pub descriptor: Fd,
    pub opened: EventKey,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Binding {
    pub resource: Resource,
    pub closed: Option<EventKey>,
    pub cause: Cause,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Aliases {
    pub handles: BTreeSet<Handle>,
    pub mappings: BTreeSet<EventKey>,
    pub sent: BTreeSet<(EventKey, usize)>,
}

#[derive(Default)]
struct Dependencies {
    handles: BTreeMap<Handle, Binding>,
    by_resource: BTreeMap<Resource, Aliases>,
    by_event: BTreeMap<EventKey, BTreeSet<Resource>>,
    by_mapping: BTreeMap<EventKey, BTreeSet<Access>>,
    by_access: BTreeMap<EventKey, BTreeSet<Access>>,
    linked: BTreeMap<Access, BTreeSet<Access>>,
}

impl Dependencies {
    fn link(&mut self, event: &EventKey, resource: &Resource) {
        self.by_event.entry(event.clone()).or_default().insert(resource.clone());
    }

    fn mapping(&mut self, event: &EventKey, resource: &Resource) {
        self.link(event, resource);
        self.by_resource.entry(resource.clone()).or_default().mappings.insert(event.clone());
    }

    fn build(checked: &Checked) -> Result<Self, Error> {
        let mut out = Self::default();
        let trace = checked.trace();
        let index = checked.index();
        for ((_, descriptor), entries) in &trace.histories {
            for entry in entries {
                let handle = Handle {descriptor: *descriptor, opened: entry.opened.clone()};
                out.link(&entry.opened, &entry.resource);
                if let Some(end) = &entry.closed { out.link(end, &entry.resource); }
                out.by_resource.entry(entry.resource.clone()).or_default().handles.insert(handle.clone());
                out.handles.insert(handle, Binding {
                    resource: entry.resource.clone(), closed: entry.closed.clone(), cause: entry.cause.clone(),
                });
            }
        }
        for (send, payload) in &trace.sent {
            for (position, (_, resource)) in payload.iter().enumerate() {
                out.link(send, resource);
                out.by_resource.entry(resource.clone()).or_default().sent.insert((send.clone(), position));
            }
        }
        for (event, op) in &trace.memory {
            if let Observation::Map {handle, ..} = op {
                let resource = match handle {
                    Some(fd) => trace.at(&event.instance, *fd, &event.sequence)
                        .ok_or(Error::ConflictingLifetime)?.resource.clone(),
                    None => Resource {origin: event.clone(), ordinal: 0, external: false},
                };
                out.mapping(event, &resource);
            }
        }
        for (access, region) in index.reads().iter().chain(index.writes()) {
            out.mapping(&region.mapping, &region.resource);
            out.by_mapping.entry(region.mapping.clone()).or_default().insert(access.clone());
            out.by_access.entry(access.event.clone()).or_default().insert(access.clone());
        }
        // Only the observed copy links source to destination. A later source
        // mutation is not a live alias of the copied bytes.
        for accesses in out.by_access.values() {
            for read in accesses.iter().filter(|a| index.reads().contains_key(*a)) {
                for write in accesses.iter().filter(|a| index.writes().contains_key(*a)) {
                    if matches!((read.phase, write.phase),
                        (Phase::Read, Phase::Write) | (Phase::SnapshotRead, Phase::SnapshotWrite))
                    {
                        out.linked.entry(read.clone()).or_default().insert(write.clone());
                    }
                }
            }
        }
        Ok(out)
    }

    fn expand(&self, resources: &BTreeSet<Resource>, dirty: &mut BTreeSet<Access>) {
        for resource in resources {
            if let Some(group) = self.by_resource.get(resource) {
                for mapping in &group.mappings {
                    if let Some(accesses) = self.by_mapping.get(mapping) {
                        dirty.extend(accesses.iter().cloned());
                    }
                }
            }
        }
    }
}

pub type Answers = Arc<[Candidate]>;

pub struct State {
    checked: Checked,
    dependencies: Dependencies,
    answers: BTreeMap<Access, Answers>,
}

pub struct Update {
    pub next: State,
    pub resources: BTreeSet<Resource>,
    pub synchronization: BTreeSet<(EventKey, EventKey)>,
    /// Includes removed reads and reads that formerly had zero hits.
    pub affected: BTreeSet<Access>,
    /// Withdraw the old contribution before installing its replacement,
    /// even if a different support now reaches the same candidate.
    pub withdrawn: BTreeMap<Access, Answers>,
    pub revised_origins: BTreeSet<Access>,
}

fn same_report(a: &Report, b: &Report) -> bool {
    a.header() == b.header() && a.excerpt() == b.excerpt()
}

fn same_origins(old: &Checked, new: &Checked, read: &Access) -> bool {
    let a = old.origins(read);
    let b = new.origins(read);
    if a != b { return false; }
    let same = |i: usize| same_report(&old.witnesses()[i], &new.witnesses()[i]);
    a.iter().all(|part| match part.basis {
        Basis::Origin {store, load} => same(store) && same(load),
        Basis::Serial {inventory} => same(inventory),
    })
}

fn changed_events(old: &Checked, new: &Checked) -> BTreeSet<EventKey> {
    let before = old.trace();
    let after = new.trace();
    let mut changed = BTreeSet::new();
    for event in before.positions.values().chain(after.positions.values()) {
        let a = before.sources(event);
        let b = after.sources(event);
        if a.len() != b.len() || !a.iter().zip(b).all(|(x,y)| same_report(x,y)) {
            changed.insert(event.clone());
        }
    }
    for key in before.transfers.keys().chain(after.transfers.keys()) {
        if !before.transfers.get(key).zip(after.transfers.get(key)).is_some_and(|(a,b)| {
            a.send == b.send && same_report(&a.proof, &b.proof)
        }) {
            changed.insert(key.clone());
        }
    }
    changed
}

fn affected_reads(index: &Index, access: &Access, reads: &mut BTreeSet<Access>) {
    if index.reads().contains_key(access) {
        reads.insert(access.clone());
    } else if let Some(region) = index.writes().get(access) {
        reads.extend(index.overlapping_reads(region).into_iter().cloned());
    }
}

impl State {
    pub fn new(checked: Checked) -> Result<Self, Error> {
        let dependencies = Dependencies::build(&checked)?;
        let mut answers = BTreeMap::new();
        for read in checked.index().reads().keys() {
            answers.insert(read.clone(), Arc::from(checked.index().candidates(read)?));
        }
        Ok(Self {checked, dependencies, answers})
    }

    pub fn checked(&self) -> &Checked { &self.checked }
    pub fn bindings(&self) -> &BTreeMap<Handle, Binding> { &self.dependencies.handles }
    pub fn aliases(&self) -> &BTreeMap<Resource, Aliases> { &self.dependencies.by_resource }
    pub fn answers(&self) -> &BTreeMap<Access, Answers> { &self.answers }

    /// Explicit full comparison for the host's audit path. Ordinary updates
    /// never perform this extra pass, including after a no-op revision.
    pub fn agrees_with_full(&self) -> Result<bool, Error> {
        let index = self.checked.index();
        if !index.reads().keys().eq(self.answers.keys()) { return Ok(false); }
        for (read, entries) in &self.answers {
            if index.candidates(read)?.as_slice() != entries.as_ref() { return Ok(false); }
        }
        Ok(true)
    }

    /// The old release is never mutated. The new verification inventory is
    /// replaced wholesale, while only changed visibility joins are evaluated.
    pub fn update(&self, checked: Checked) -> Result<Update, Error> {
        let dependencies = Dependencies::build(&checked)?;
        let old = self.checked.index();
        let new = checked.index();
        let both = [(&self.dependencies, old), (&dependencies, new)];
        let changed = changed_events(&self.checked, &checked);
        let mut resources = BTreeSet::new();
        let mut dirty = BTreeSet::new();
        for (deps, _) in both {
            for event in &changed {
                if let Some(keys) = deps.by_event.get(event) { resources.extend(keys.iter().cloned()); }
                if let Some(keys) = deps.by_access.get(event) { dirty.extend(keys.iter().cloned()); }
            }
            for (handle, binding) in &deps.handles {
                if self.dependencies.handles.get(handle) != dependencies.handles.get(handle) {
                    resources.insert(binding.resource.clone());
                }
            }
        }
        for (deps, _) in both { deps.expand(&resources, &mut dirty); }
        let synchronization = old.synchronization().symmetric_difference(new.synchronization())
            .cloned().collect();
        let mut reordered = BTreeSet::new();
        for (before, after) in [(old, new), (new, old)] {
            for (access, region) in before.reads().iter().chain(before.writes()) {
                let replacement = after.reads().get(access).or_else(|| after.writes().get(access));
                if replacement != Some(region) || self.checked.page_size() != checked.page_size() {
                    dirty.insert(access.clone());
                } else if !before.same_order(after, &access.event) {
                    affected_reads(before, access, &mut reordered);
                }
            }
        }
        let mut forced = BTreeSet::new();
        for access in &dirty {
            // Both sides matter: moving a write away withdraws the old hit,
            // and moving it onto an earlier miss installs a new one.
            affected_reads(old, access, &mut forced);
            affected_reads(new, access, &mut forced);
        }
        let revised_origins: BTreeSet<_> = old.reads().keys().chain(new.reads().keys())
            .filter(|read| !same_origins(&self.checked, &checked, read)).cloned().collect();
        forced.extend(revised_origins.iter().cloned());
        let mut queue: VecDeque<_> = forced.union(&reordered).cloned().collect();
        let mut affected = BTreeSet::new();
        let mut answers = self.answers.clone();
        let mut withdrawn = BTreeMap::new();
        while let Some(read) = queue.pop_front() {
            if affected.contains(&read) { continue; }
            let current: Option<Answers> = if new.reads().contains_key(&read) {
                Some(Arc::from(new.candidates(&read)?))
            } else { None };
            // A changed clock can include unrelated locks. If no visibility
            // result changed, share the previous allocation and contribution.
            if !forced.contains(&read) && answers.get(&read) == current.as_ref() { continue; }
            affected.insert(read.clone());
            if let Some(entries) = answers.remove(&read) { withdrawn.insert(read.clone(), entries); }
            if let Some(entries) = current { answers.insert(read.clone(), entries); }
            for (deps, index) in both {
                for write in deps.linked.get(&read).into_iter().flatten() {
                    for downstream in index.overlapping_reads(&index.writes()[write]) {
                        if affected.contains(downstream) || forced.contains(downstream) { continue; }
                        // Do not propagate through a copy that the downstream
                        // read could not see in either version.
                        let visible = self.answers.get(downstream).is_some_and(|entries|
                            entries.iter().any(|c| &c.write == write));
                        if visible || index.candidates(downstream)?.iter().any(|c| &c.write == write) {
                            forced.insert(downstream.clone());
                            queue.push_back(downstream.clone());
                        }
                    }
                }
            }
        }
        let next = State {checked, dependencies, answers};
        Ok(Update {next, resources, synchronization, affected, withdrawn, revised_origins})
    }
}
