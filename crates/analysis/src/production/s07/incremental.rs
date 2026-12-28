//! S07 support groups over independently checked runs. The host supplies
//! fine-grained factory reads from analysis, never from an agent response.
use super::{Id, Selection, registration::dispatch::Construction, verify::{self, Checked, Inputs}};
use crate::{production::observation::{Condition, Read}, runtime::{EventKey, Report}};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
use triai_core::package::Nat;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Job {
    Select(Id, usize),
    Initialize(EventKey),
    Registry(Id, String),
    Instance(EventKey),
    Link(EventKey),
    Dispatch(EventKey),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum Port { Return, Effect(Id) }

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct Output {
    pub factory: Id,
    pub port: Port,
}

#[derive(Clone, Debug, Default)]
pub struct Summaries {
    /// Per-construction read set. A return is implicit on a successful
    /// construction. Effects are keyed by the resource actually inspected.
    pub reads: BTreeMap<EventKey, BTreeSet<Port>>,
    pub values: BTreeMap<Output, Id>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Order,
    Directory(String),
    Path(String),
    Descriptor(String),
    Option(String),
    /// An inactive CMake branch can have no retained declaration path.
    UnknownOption,
    Artifact(Id),
    Initializer(Id),
    Registration(Id, String),
    Factory(Output),
    Extension(Id, usize),
    Event(EventKey),
    Declaration(Id),
    Parent(Job),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Source {
    pub digest: Id,
    pub producer: String,
    pub version: String,
    pub build: Nat,
    pub deployment: Nat,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub keys: BTreeSet<Key>,
    pub reads: BTreeSet<Read>,
    pub events: BTreeMap<EventKey, Source>,
    pub declarations: BTreeSet<Source>,
    /// Missing output stays an open dependency, not an empty summary.
    pub outputs: BTreeMap<Output, Option<Id>>,
    pub selected: Option<bool>,
}

impl Group {
    fn artifact(&mut self, id: Id) {
        self.keys.insert(Key::Artifact(id));
        self.reads.insert(Read::Point { object: id });
    }

    fn event(&mut self, sources: &BTreeMap<EventKey, Source>, event: &EventKey) {
        self.keys.insert(Key::Event(event.clone()));
        self.events.insert(event.clone(), sources[event].clone());
    }

    fn declaration(&mut self, source: &Source) {
        self.keys.insert(Key::Declaration(source.digest));
        self.declarations.insert(source.clone());
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    target: Id,
    groups: BTreeMap<Job, Arc<Group>>,
    reverse: Arc<BTreeMap<Key, BTreeSet<Job>>>,
}

#[derive(Debug)]
pub struct Update {
    pub next: Index,
    pub affected: BTreeSet<Job>,
    pub removed: BTreeSet<Job>,
}

fn sources<'a>(reports: impl Iterator<Item = &'a Report>) -> Vec<Source> {
    // Multiple excerpts commonly share one archived trace.
    let mut hashes = BTreeMap::new();
    reports.map(|report| {
        let h = report.header();
        let data = report.raw();
        let digest = *hashes.entry((data.as_ptr(), data.len()))
            .or_insert_with(|| Id::from(Sha256::digest(data)));
        Source {
            digest, producer: h.producer.clone(), version: h.version.clone(),
            build: h.build.clone(), deployment: h.deployment.clone(), start: h.lo, end: h.hi,
        }
    }).collect()
}

impl Index {
    pub fn groups(&self) -> &BTreeMap<Job, Arc<Group>> { &self.groups }

    fn put(&mut self, job: Job, group: Group) {
        for key in &group.keys {
            Arc::make_mut(&mut self.reverse).entry(key.clone()).or_default().insert(job.clone());
        }
        self.groups.insert(job, Arc::new(group));
    }

    fn propagate(&self, seeds: BTreeSet<Job>) -> BTreeSet<Job> {
        let mut seen = seeds;
        let mut queue: Vec<_> = seen.iter().cloned().collect();
        while let Some(current) = queue.pop() {
            for child in self.reverse.get(&Key::Parent(current)).into_iter().flatten() {
                if seen.insert(child.clone()) { queue.push(child.clone()); }
            }
        }
        seen
    }

    /// Call before collection. Directory watchers may report a whole
    /// directory; exact file events also reach previously absent paths.
    pub fn plan(&self, changes: &BTreeSet<Key>) -> BTreeSet<Job> {
        let mut seeds: BTreeSet<_> = changes.iter().filter_map(|k| self.reverse.get(k))
            .flatten().cloned().collect();
        if changes.iter().any(|k| matches!(k, Key::Option(_))) {
            seeds.extend(self.reverse.get(&Key::UnknownOption).into_iter().flatten().cloned());
        }
        self.propagate(seeds)
    }

    pub(super) fn project(input: &Inputs<'_, '_>, checked: &Checked, summaries: &Summaries) -> Self {
        let mut out = Self { target: input.target.id, ..Self::default() };
        let replay = &checked.replay;
        let events: BTreeMap<_, _> = replay.reports.keys().cloned()
            .zip(sources(replay.reports.values())).collect();
        let declarations = sources(checked.declarations.iter());
        let manifest = match input.frozen.files.get(input.cmake.as_bytes()) {
            Some(crate::workspace::frozen::Item::File { bytes, .. }) => Some(Id::from(Sha256::digest(bytes))),
            _ => None,
        };
        for opening in &checked.discovery.openings {
            let mut g = Group::default();
            g.artifact(opening.site.module);
            g.keys.insert(Key::Descriptor(input.cmake.into()));
            if let Some(id) = manifest { g.artifact(id); }
            if !opening.request.starts_with('/') { g.keys.insert(Key::Order); }
            for path in &opening.searched {
                g.keys.insert(Key::Path(path.clone()));
                if let Some((dir, _)) = path.rsplit_once('/') {
                    g.keys.insert(Key::Directory(if dir.is_empty() { "/".into() } else { dir.into() }));
                }
                if let Some(image) = input.layout.images.get(path) {
                    g.keys.insert(Key::Descriptor(image.cmake_target.clone()));
                }
            }
            let mut conditions = Vec::new();
            if let Some(decl) = &opening.declaration {
                for origin in &decl.origin { g.keys.insert(Key::Descriptor(origin.path.clone())); }
                for guard in &decl.guards {
                    g.keys.insert(Key::Option(guard.option.clone()));
                    conditions.push(Condition { key: guard.option.clone(), value: guard.required.to_string() });
                }
            } else {
                g.keys.insert(Key::UnknownOption);
            }
            if let Some(image) = opening.image { g.artifact(image); }
            g.selected = match opening.selection {
                Selection::Selected => Some(true),
                Selection::Disabled | Selection::Missing => Some(false),
                Selection::Undeclared | Selection::Conditional => None,
            };
            g.reads.insert(Read::Range {
                namespace: "s07/loader".into(), receiver: input.cmake.into(),
                pattern: opening.request.clone(), search: opening.searched.clone(),
                conditions, hits: u64::from(opening.image.is_some()),
            });
            out.put(Job::Select(opening.site.module, opening.site.bytes.start), g);
        }
        for (load, info) in &replay.loads {
            let mut g = Group::default();
            g.artifact(info.image);
            g.keys.insert(Key::Initializer(info.image));
            g.keys.insert(Key::Parent(Job::Select(info.caller, info.offset)));
            for event in &info.events { g.event(&events, event); }
            out.put(Job::Initialize(load.clone()), g);
        }
        for ((registry, key), list) in &replay.current {
            let mut g = Group::default();
            g.keys.insert(Key::Registration(*registry, key.clone()));
            for factory in list {
                g.keys.insert(Key::Parent(Job::Initialize(factory.load.clone())));
                g.event(&events, &factory.operation);
                g.artifact(factory.package);
            }
            out.put(Job::Registry(*registry, key.clone()), g);
        }
        for (event, attempt) in &replay.extensions.attempts {
            let mut g = Group::default();
            g.keys.insert(Key::Parent(Job::Initialize(attempt.load.clone())));
            g.keys.insert(Key::Registration(attempt.registry, attempt.key.clone()));
            g.artifact(attempt.package);
            g.event(&events, &attempt.registration);
            g.event(&events, event);
            let mut ports = summaries.reads.get(event).cloned().unwrap_or_default();
            if matches!(attempt.outcome, Construction::Returned { .. } | Construction::Failed) {
                ports.insert(Port::Return);
            }
            for port in ports {
                let output = Output { factory: attempt.factory, port };
                g.keys.insert(Key::Factory(output.clone()));
                g.outputs.insert(output.clone(), summaries.values.get(&output).copied());
            }
            out.put(Job::Instance(event.clone()), g);
        }
        for (event, link) in &checked.links {
            let mut g = Group::default();
            g.keys.insert(Key::Parent(Job::Initialize(link.loaded.clone())));
            g.artifact(link.caller);
            g.artifact(link.implementation.0);
            g.event(&events, event);
            g.declaration(&declarations[link.mapping]);
            out.put(Job::Link(event.clone()), g);
        }
        for (event, call) in &checked.executions {
            let mut g = Group::default();
            let invocation = &replay.extensions.invocations[event];
            g.keys.insert(Key::Parent(Job::Instance(call.constructed.clone())));
            g.keys.insert(Key::Extension(invocation.slot.caller, invocation.offset));
            g.artifact(invocation.slot.caller);
            g.artifact(call.implementation.0);
            for key in [&call.binding, event] { g.event(&events, key); }
            if let Some((exit, _)) = &invocation.exit { g.event(&events, exit); }
            g.declaration(&declarations[call.registry_report]);
            g.declaration(&declarations[call.interface_report]);
            out.put(Job::Dispatch(event.clone()), g);
        }
        out
    }

    /// Initial collection or a fresh independently validated structural
    /// change. Retain both graphs until all old and new dependants are known.
    pub fn collect(
        input: &Inputs<'_, '_>, summaries: &Summaries, authorize: impl FnMut(&Report) -> bool,
    ) -> Result<(Self, Checked), verify::Error> {
        let checked = verify::check(input, authorize)?;
        Ok((Self::project(input, &checked, summaries), checked))
    }

    pub fn replace(&self, mut next: Index) -> Update {
        let removed: BTreeSet<_> = self.groups.keys().filter(|k| !next.groups.contains_key(*k))
            .cloned().collect();
        let mut changed = removed.clone();
        for (job, group) in &mut next.groups {
            if self.target == next.target && self.groups.get(job) == Some(&*group) {
                *group = Arc::clone(&self.groups[job]);
            } else {
                changed.insert(job.clone());
            }
        }
        let affected = next.propagate(self.propagate(changed));
        Update { next, affected, removed }
    }

    /// Same checked structural inputs and read sets. Only a changed return
    /// or a consumed effect fans out. Never re-use this path for changed
    /// image identities, altered read sets, or new loader observations.
    pub fn outputs(&self, changes: &BTreeMap<Output, Option<Id>>) -> Update {
        let mut next = self.clone();
        let mut changed = BTreeSet::new();
        for (output, value) in changes {
            for job in self.reverse.get(&Key::Factory(output.clone())).into_iter().flatten() {
                if self.groups[job].outputs.get(output) == Some(value) { continue; }
                Arc::make_mut(next.groups.get_mut(job).expect("indexed consumer"))
                    .outputs.insert(output.clone(), *value);
                changed.insert(job.clone());
            }
        }
        Update { next, affected: self.propagate(changed), removed: BTreeSet::new() }
    }
}
