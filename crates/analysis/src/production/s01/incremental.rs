//! Producer subscriptions for the validated S01 projection. There are two
//! independent jobs per target: relinking must not recompile a source set.
//! The previous index stays usable until the publisher accepts its successor.
use super::{
    actions::{self, Group, Input, Kind, Target, Unit},
    ancestors, join, matches_version, targets::{self, Guard, Targets},
    validation::Review, Resolution, Scan, Source,
};
use crate::production::observation::{Condition, Id, Read};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    File { slot: Option<String>, path: String },
    /// Exact declaration or template byte interval. A whole-file event is
    /// also supported when the producer lacks a narrower change location.
    Span(String, usize, usize),
    Option(String),
    Artifact(String, String),
    Tool(Id),
    Slot(String),
    Candidate(String, String),
}

impl From<&Source> for Key {
    fn from(source: &Source) -> Self {
        Self::Span(source.path.clone(), source.bytes.start, source.bytes.end)
    }
}

fn file(path: &str) -> Key { Key::File { slot: None, path: path.into() } }

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Job {
    target: Target,
    link: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Part {
    keys: BTreeSet<Key>,
    reads: BTreeSet<Read>,
    versions: BTreeSet<(String, String)>,
    producers: BTreeSet<Job>,
    signatures: Vec<Id>,
    unknown_flags: bool,
    active: bool,
    flags: BTreeMap<String, Option<bool>>,
}

pub(super) type Reads = BTreeMap<Job, Part>;

impl Part {
    fn span(&mut self, source: &Source) {
        self.keys.insert(source.into());
        self.keys.insert(file(&source.path));
    }

    fn request(&mut self, resolution: &Resolution, review: &Review) {
        let request = &resolution.request;
        self.span(&request.source);
        for source in &resolution.evidence { self.span(source); }
        for directory in &resolution.searched {
            self.keys.insert(file(&join(directory, "package.json")));
        }
        for dir in ancestors(&resolution.importer) {
            for lock in ["package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml", "yarn.lock"] {
                self.keys.insert(file(&join(dir, lock)));
            }
        }
        self.versions.insert((request.name.clone(), request.constraint.clone()));
        self.reads.insert(Read::Range {
            namespace: "s01/package".into(),
            receiver: format!("./{}", resolution.importer),
            pattern: format!("{}@{}", request.name, request.constraint),
            search: resolution.searched.clone(),
            conditions: Vec::new(),
            hits: resolution.candidates.len() as u64,
        });
        if let Some(selected) = review.selected().iter().find(|b| b.request == request.source) {
            if let Some(slot) = &selected.slot { self.keys.insert(Key::Slot(slot.clone())); }
            for path in [selected.export.clone(), join(&selected.directory, "package.json")] {
                self.keys.insert(Key::File { slot: selected.slot.clone(), path });
            }
            self.reads.insert(Read::Point { object: selected.digest });
            self.signatures.push(Sha256::digest(selected.commit.as_bytes()).into());
        }
    }

    fn guards(&mut self, paths: &[&[Guard]]) -> Vec<Condition> {
        // A prior unrelated branch may split identical continuations. A
        // literal and its exact complementary continuation cancel together.
        let cubes: BTreeSet<BTreeMap<String, bool>> = paths.iter().map(|guards| {
            guards.iter().map(|g| (g.option.clone(), g.required)).collect()
        }).collect();
        let mut common = BTreeMap::new();
        for cube in &cubes {
            for (name, sign) in cube {
                let mut other = cube.clone();
                other.insert(name.clone(), !sign);
                if !cubes.contains(&other) {
                    self.keys.insert(Key::Option(name.clone()));
                    if cubes.iter().all(|path| path.get(name) == Some(sign)) {
                        common.insert(name.clone(), *sign);
                    }
                }
            }
        }
        for guard in paths.iter().flat_map(|g| g.iter()) {
            if self.keys.contains(&Key::Option(guard.option.clone())) { self.span(&guard.source); }
        }
        common.into_iter().map(|(key, sign)| Condition { key, value: sign.to_string() }).collect()
    }
}

fn templates(reads: &mut Reads, targets: &Targets, platform: &str, symbolic: bool) {
    for (name, inputs) in &targets.inputs {
        let target = Target { name: name.clone(), platform: platform.into() };
        let compile = Job { target: target.clone(), link: false };
        let part = reads.entry(compile.clone()).or_default();
        part.unknown_flags = !symbolic;
        if let Some(definitions) = targets.definitions.get(name) {
            for d in definitions { part.span(&d.source); }
            part.guards(&definitions.iter().map(|d| d.guards.as_slice()).collect::<Vec<_>>());
        }
        for (path, alternatives) in inputs {
            part.keys.insert(file(path));
            let mut routes = BTreeMap::new();
            for route in alternatives {
                for source in &route.origin { part.span(source); }
                let identity: Vec<_> = route.origin.iter().map(Key::from).collect();
                routes.entry(identity).or_insert_with(Vec::new).push(route.guards.as_slice());
            }
            for guards in routes.into_values() {
                let conditions = part.guards(&guards);
                part.reads.insert(Read::Range {
                    namespace: "s01/source".into(), receiver: name.clone(), pattern: path.clone(),
                    search: vec![targets.declaration.clone()], conditions,
                    hits: u64::from(alternatives.iter().any(|p| p.captured)),
                });
            }
        }
        let link = reads.entry(Job { target, link: true }).or_default();
        link.producers.insert(compile);
        link.unknown_flags = !symbolic;
        if let Some(links) = targets.links.get(name) {
            let mut routes = BTreeMap::new();
            for edge in links {
                for source in &edge.origin { link.span(source); }
                let identity: Vec<_> = edge.origin.iter().map(Key::from).collect();
                routes.entry(identity).or_insert_with(Vec::new).push(edge.guards.as_slice());
                link.producers.insert(Job {
                    target: Target { name: edge.name.clone(), platform: platform.into() }, link: true,
                });
            }
            for guards in routes.values() { link.guards(guards); }
        }
    }
}

fn dependencies(reads: &mut Reads, review: &Review, scan: &Scan<'_>, cmake: &str) {
    let mut requests = BTreeMap::new();
    for resolution in &scan.resolutions {
        requests.entry(resolution.importer.as_str()).or_insert_with(Vec::new).push(resolution);
    }
    for (job, part) in reads {
        if job.link { continue; }
        let mut roots = BTreeSet::new();
        for key in &part.keys {
            let Key::File { slot: None, path } = key else { continue };
            if path == cmake { continue; }
            if let Some(dir) = ancestors(path).into_iter().skip(1).find(|dir| scan.modules.contains_key(*dir)) {
                roots.insert(dir.to_owned());
            }
        }
        if roots.is_empty() {
            let directory = cmake.rsplit_once('/').map_or("", |v| v.0);
            roots.insert(directory.into());
        }
        let mut done = BTreeSet::new();
        while let Some(dir) = roots.pop_first() {
            if !done.insert(dir.clone()) { continue; }
            part.keys.insert(file(&join(&dir, "package.json")));
            if let Some(group) = requests.get(dir.as_str()) {
                for resolution in group {
                    part.request(resolution, review);
                    roots.extend(resolution.candidates.iter().cloned());
                }
            }
        }
    }
}

pub(super) fn record(
    review: &Review,
    scan: &Scan<'_>,
    targets: &Targets,
    platform: &str,
) -> Result<Reads, actions::Error> {
    let mut reads = Reads::new();
    // Include alternatives skipped under today's flags. If expansion of the
    // opposite arm is unsupported, any flag change must reopen this directory.
    let all = targets::expand(scan.frozen, &targets.declaration, &BTreeMap::new());
    templates(&mut reads, all.as_ref().unwrap_or(targets), platform, all.is_ok());
    for action in review.build().actions.values() {
        let job = Job {
            target: Target { name: action.target.clone(), platform: action.platform.clone() },
            link: action.kind == Kind::Link,
        };
        let part = reads.entry(job).or_default();
        part.keys.insert(Key::Tool(action.tool));
        part.reads.insert(Read::Point { object: action.tool });
        // Global action sequence numbers are evidence locations, not part
        // of the semantic recipe. A prior unrelated insertion may shift them.
        let mut recipe = Sha256::new();
        let encode = |data: Result<Vec<u8>, serde_json::Error>| data.map_err(|_| actions::Error::Syntax);
        recipe.update(encode(serde_json::to_vec(&(
            action.kind, action.tool, &action.argv, action.exit, &action.outputs,
        )))?);
        for input in &action.inputs {
            match input {
                Input::Source { slot, path, digest } => {
                    part.keys.insert(Key::File { slot: slot.clone(), path: path.clone() });
                    if let Some(slot) = slot { part.keys.insert(Key::Slot(slot.clone())); }
                    part.reads.insert(Read::Point { object: *digest });
                    recipe.update(encode(serde_json::to_vec(input))?);
                }
                Input::Generated { order, artifact } => {
                    let origin = &review.build().actions[order];
                    part.producers.insert(Job {
                        target: Target { name: origin.target.clone(), platform: origin.platform.clone() },
                        link: origin.kind == Kind::Link,
                    });
                    part.keys.insert(Key::Artifact(origin.platform.clone(), artifact.path.clone()));
                    part.reads.insert(Read::Point { object: artifact.digest });
                    recipe.update(encode(serde_json::to_vec(&("generated", &origin.target, origin.kind, artifact)))?);
                }
                Input::External { artifact } => {
                    part.keys.insert(Key::Artifact(action.platform.clone(), artifact.path.clone()));
                    part.reads.insert(Read::Point { object: artifact.digest });
                    recipe.update(encode(serde_json::to_vec(input))?);
                }
            }
        }
        for artifact in &action.outputs {
            part.keys.insert(Key::Artifact(action.platform.clone(), artifact.path.clone()));
        }
        part.signatures.push(recipe.finalize().into());
    }
    dependencies(&mut reads, review, scan, &targets.declaration);
    for (job, part) in &mut reads {
        part.active = targets.inputs.contains_key(&job.target.name) || !part.signatures.is_empty();
        for key in &part.keys {
            if let Key::Option(name) = key {
                part.flags.insert(name.clone(), targets.flags.get(name).copied());
            }
        }
        if part.unknown_flags {
            part.flags.extend(targets.flags.iter().map(|(k, v)| (k.clone(), Some(*v))));
        }
    }
    Ok(reads)
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub compile: BTreeSet<Target>,
    pub link: BTreeSet<Target>,
    /// S04 and S07 must revisit linked artifacts even with identical source.
    pub rebind: BTreeSet<Target>,
    pub withdrawn: BTreeSet<Target>,
}

#[derive(Default)]
struct Reverse {
    keys: BTreeMap<Key, BTreeSet<Job>>,
    consumers: BTreeMap<Job, BTreeSet<Job>>,
    versions: BTreeMap<String, BTreeMap<String, BTreeSet<Job>>>,
    unknown: BTreeSet<Job>,
}

impl Reverse {
    fn build(reads: &Reads) -> Self {
        let mut index = Self::default();
        for (job, part) in reads {
            for key in &part.keys {
                index.keys.entry(key.clone()).or_default().insert(job.clone());
            }
            for producer in &part.producers {
                index.consumers.entry(producer.clone()).or_default().insert(job.clone());
            }
            for (name, version) in &part.versions {
                index.versions.entry(name.clone()).or_default().entry(version.clone())
                    .or_default().insert(job.clone());
            }
            if part.unknown_flags { index.unknown.insert(job.clone()); }
        }
        index
    }

    fn direct(&self, changes: &[Key]) -> BTreeSet<Job> {
        let mut jobs = BTreeSet::new();
        for change in changes {
            if let Some(hits) = self.keys.get(change) { jobs.extend(hits.iter().cloned()); }
            match change {
                Key::Span(path, start, end) => {
                    // Edits usually cover only a subrange of a template.
                    // A zero-width insertion at either boundary may change it.
                    let first = Key::Span(path.clone(), 0, 0);
                    let last = Key::Span(path.clone(), *end, usize::MAX);
                    for (key, hits) in self.keys.range(first..=last) {
                        if let Key::Span(_, left, right) = key {
                            let overlap = if start == end {
                                left <= start && start <= right
                            } else {
                                left < end && start < right
                            };
                            if overlap { jobs.extend(hits.iter().cloned()); }
                        }
                    }
                }
                Key::Candidate(name, version) => {
                    if let Some(ranges) = self.versions.get(name) {
                        for (constraint, dependents) in ranges {
                            if matches_version(constraint, version) != Some(false) {
                                jobs.extend(dependents.iter().cloned());
                            }
                        }
                    }
                }
                Key::Option(_) => jobs.extend(self.unknown.iter().cloned()),
                _ => {}
            }
        }
        jobs
    }
}

fn propagate(mut pending: BTreeSet<Job>, indexes: &[&Reverse]) -> Work {
    let mut work = Work::default();
    while let Some(job) = pending.pop_first() {
        let fresh = if job.link {
            work.rebind.insert(job.target.clone());
            work.link.insert(job.target.clone())
        } else {
            work.compile.insert(job.target.clone())
        };
        if !fresh { continue; }
        for index in indexes {
            if let Some(users) = index.consumers.get(&job) {
                pending.extend(users.iter().cloned());
            }
        }
    }
    work
}

pub struct Index<'a> {
    review: &'a Review,
    reverse: Reverse,
    closure: BTreeMap<Target, BTreeSet<Target>>,
}

impl<'a> Index<'a> {
    pub fn new(review: &'a Review) -> Self {
        let mut closure = BTreeMap::new();
        for (job, part) in &review.reads {
            if !job.link || !part.active { continue; }
            closure.insert(job.target.clone(), review.build().public_dependencies(&job.target));
        }
        Self { review, reverse: Reverse::build(&review.reads), closure }
    }

    pub fn subscriptions(&self, target: &Target, link: bool) -> Option<&BTreeSet<Read>> {
        self.review.reads.get(&Job { target: target.clone(), link }).map(|part| &part.reads)
    }

    pub fn public_dependencies(&self, target: &Target) -> Option<&BTreeSet<Target>> {
        self.closure.get(target)
    }

    /// Always read action positions from this revision, even if a semantic
    /// recipe was reused after an unrelated action renumbered the trace.
    pub fn units(&self, group: &Group) -> Option<&[Unit]> {
        self.review.build().units.get(group).map(Vec::as_slice)
    }

    pub fn plan(&self, changes: &[Key]) -> Work {
        propagate(self.reverse.direct(changes), &[&self.reverse])
    }

    /// Prepare a successor without mutating the prior publication. Diffs of
    /// independently rechecked actions catch late or omitted notifications.
    /// Admission still requires the successor's validation and a parent CAS.
    pub fn advance<'b>(
        &self, parent: (&str, Id), next: &'b Review, changes: &[Key],
    ) -> Option<(Index<'b>, Work)> {
        let before = self.review.build();
        if parent != (before.snapshot.as_str(), before.report) { return None; }
        let reverse = Reverse::build(&next.reads);
        let mut dirty = self.reverse.direct(changes);
        dirty.extend(reverse.direct(changes));
        for job in self.review.reads.keys().chain(next.reads.keys()) {
            if self.review.reads.get(job) != next.reads.get(job)
                || (job.link && before.exports.get(&job.target) != next.build().exports.get(&job.target))
            {
                dirty.insert(job.clone());
            }
        }
        let mut work = propagate(dirty, &[&self.reverse, &reverse]);
        let mut closure = self.closure.clone();
        for target in &work.link {
            if next.reads.get(&Job { target: target.clone(), link: true }).is_some_and(|part| part.active) {
                closure.insert(target.clone(), next.build().public_dependencies(target));
            } else if closure.remove(target).is_some() {
                work.withdrawn.insert(target.clone());
            }
        }
        Some((Index { review: next, reverse, closure }, work))
    }
}
