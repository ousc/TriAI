//! Update a directed comparison without inheriting decisions across pairs.
//! The new inventory includes misses. Both retired and newly created edges
//! participate in invalidation, but only current proofs can supply results.
use super::{
    Comparison, DigestId as Id,
    impact::{self, Point, Reader},
    verify::{self, Error, Input, Mapping, Review, Usage, Verdict, Witness},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::atomic::{AtomicBool, Ordering},
};
use triai_core::{
    incremental::join::Proof, interpreter::RequestError,
    package::{Nat, Source}, workspace::Target,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Digest of the occurrence set, location, lexical and scope reads
    /// (including misses), and compiler constraints of this exact use.
    pub lookup: Id,
    /// Potential input keys, including absent ones watched by a lookup.
    pub roots: BTreeSet<Id>,
}

pub struct Update<'a> {
    pub pair: &'a Comparison<'a>,
    pub facts: &'a impact::Report<'a>,
    pub input: &'a Input<'a>,
    pub bindings: BTreeMap<Usage, Binding>,
}

pub trait Host: verify::Host {
    /// Authenticate the complete dependency bindings, including negative
    /// reads, dictionary identities and analysis versions, before reuse.
    fn dependencies(&self, update: &Update<'_>) -> bool;
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Dependency {
    Pair,
    Old(Nat),
    New(Nat),
    Use(Nat),
    Occurrences(Nat),
    Contract(Nat),
    Evidence(Nat),
    Impact(Id),
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Versions {
    baseline: (String, Target),
    target: (String, Target),
    change: Nat,
    snapshots: (Nat, Nat),
}

#[derive(Clone, Eq, PartialEq)]
struct Selection {
    binding: Binding,
    choices: BTreeSet<Nat>,
    coverage: Option<Id>,
}

#[derive(Eq, PartialEq)]
enum Reason {
    Proof(Proof, usize),
    Read(Id),
}

#[derive(Default, Eq, PartialEq)]
struct Tree(BTreeMap<Id, BTreeMap<Reader, Reason>>);

impl Tree {
    fn capture(paths: &impact::Paths<'_>) -> Self {
        let mut tree = Self::default();
        let parents = paths.parents.iter().map(|(&id, step)| (Reader::Derived(id), step));
        let points = paths.points.iter().map(|(&point, step)| (Reader::Point(point), step));
        for (reader, step) in parents.chain(points) {
            let reason = match step.reason {
                impact::Reason::Premise { proof, position } => Reason::Proof(proof.clone(), position),
                impact::Reason::Read(id) => Reason::Read(id),
            };
            tree.0.entry(step.input).or_default().insert(reader, reason);
        }
        tree
    }

    fn closure(&self, root: Id, signal: &AtomicBool) -> Result<BTreeSet<Point>, Error> {
        let mut pending = vec![root];
        let mut visited = BTreeSet::new();
        let mut points = BTreeSet::new();
        while let Some(key) = pending.pop() {
            check(signal)?;
            if !visited.insert(key) { continue; }
            if let Some(edges) = self.0.get(&key) {
                for reader in edges.keys() {
                    match reader {
                        Reader::Derived(next) => pending.push(*next),
                        Reader::Point(point) => { points.insert(*point); }
                    }
                }
            }
        }
        Ok(points)
    }
}

#[derive(Eq, PartialEq)]
struct Paths {
    delta: impact::Delta,
    old: Tree,
    new: Tree,
    withdrawn: BTreeSet<Id>,
}

#[derive(Default)]
struct Index {
    watches: BTreeMap<Dependency, BTreeSet<Usage>>,
    component: BTreeMap<Usage, BTreeSet<Dependency>>,
    selections: BTreeMap<Usage, Selection>,
    records: BTreeMap<Dependency, BTreeSet<(Source, Id)>>,
    paths: BTreeMap<Id, Paths>,
}

#[derive(Clone, Debug)]
pub struct ResultAtUse {
    pub review: Review,
    pub contract: Option<(Verdict, BTreeSet<Witness>)>,
    /// Multiple independent origins of a point remain distinct. Only
    /// potential reachability is cached, never a runtime failure verdict.
    pub points: BTreeMap<Point, BTreeSet<Id>>,
}

pub struct State {
    versions: Versions,
    index: Index,
    results: BTreeMap<Usage, ResultAtUse>,
}

impl State {
    pub fn results(&self) -> &BTreeMap<Usage, ResultAtUse> { &self.results }
    pub fn subscriptions(&self) -> &BTreeMap<Dependency, BTreeSet<Usage>> { &self.index.watches }
}

pub struct Refresh {
    pub current: State,
    pub reset: bool,
    pub affected: BTreeSet<Usage>,
    pub withdrawn: BTreeMap<Usage, Nat>,
    pub retired: BTreeSet<Usage>,
}

fn check(signal: &AtomicBool) -> Result<(), Error> {
    if signal.load(Ordering::Relaxed) {
        return Err(Error::Query(RequestError::Cancelled));
    }
    Ok(())
}

fn capture(update: &Update<'_>, signal: &AtomicBool) -> Result<Index, Error> {
    use Dependency::*;
    let input = update.input;
    if !update.bindings.keys().eq(input.uses.keys()) { return Err(Error::Scope); }
    let mut index = Index::default();
    let mut edges = BTreeMap::<Nat, BTreeSet<Nat>>::new();
    let mut evidence = BTreeMap::<Dependency, BTreeSet<Nat>>::new();
    let mut objects = BTreeMap::new();
    for (key, data) in &input.archive.objects {
        check(signal)?;
        objects.insert(key, Id::from(Sha256::digest(data)));
    }
    for source in &input.archive.sources {
        check(signal)?;
        let (name, args) = &source.0;
        let key = match (name.as_str(), args.as_slice()) {
            ("judgement", [ev, a, left, b, right, _])
                if a == &input.baseline && b == &input.target => {
                edges.entry(left.clone()).or_default().insert(right.clone());
                let key = Old(left.clone());
                evidence.entry(key.clone()).or_default().insert(ev.clone());
                key
            }
            ("migrationAdvice", [ev, change, site, _, _]) if change == &input.change => {
                let key = Use(site.clone());
                evidence.entry(key.clone()).or_default().insert(ev.clone());
                key
            }
            ("envelope", [ev, ..]) => Evidence(ev.clone()),
            ("preCase" | "postCase" | "completeDomain", [id, ..]) => Contract(id.clone()),
            ("declKind" | "occurrenceKey" | "completeScope", [snap, id, ..]) => {
                if name == "declKind" {
                    if snap == &input.baseline { Old(id.clone()) } else { New(id.clone()) }
                } else { Occurrences(id.clone()) }
            }
            ("rangeAt" | "lexical" | "spelling", [site, ..]) => Use(site.clone()),
            ("asOf" | "manifestAt" | "baseline" | "proposed" | "completeOccurrenceMap", _) => Pair,
            _ => continue,
        };
        let digest = *objects.get(&source.1).ok_or(Error::Archive)?;
        index.records.entry(key).or_default().insert((source.clone(), digest));
    }
    for (usage, scope) in &input.uses {
        check(signal)?;
        let binding = &update.bindings[usage];
        index.selections.insert(usage.clone(), Selection {
            binding: binding.clone(), choices: scope.candidates.clone(), coverage: scope.coverage,
        });
        let mut watch = |key: Dependency| {
            if matches!(&key, Old(_) | New(_) | Use(_)) {
                index.component.entry(usage.clone()).or_default().insert(key.clone());
            }
            index.watches.entry(key).or_default().insert(usage.clone());
        };
        watch(Pair);
        let decl = &usage.declaration;
        // R49 can concern either a declaration or its occurrence. Track
        // occurrence edges separately even when the declaration stays put.
        for key in [Old(decl.clone()), Old(usage.occurrence.clone()), Use(usage.occurrence.clone())] {
            for id in evidence.get(&key).into_iter().flatten() { watch(Evidence(id.clone())); }
            watch(key);
        }
        watch(Occurrences(usage.occurrence.clone()));
        for dest in edges.get(&usage.occurrence).into_iter().flatten() {
            watch(New(dest.clone()));
            watch(Occurrences(dest.clone()));
        }
        watch(Contract(decl.clone()));
        for dest in scope.candidates.iter().chain(edges.get(decl).into_iter().flatten()) {
            watch(New(dest.clone()));
            watch(Contract(dest.clone()));
        }
        for &root in &binding.roots { watch(Impact(root)); }
    }
    for (&root, path) in &update.facts.impacts {
        check(signal)?;
        if index.watches.contains_key(&Impact(root)) {
            index.paths.insert(root, Paths {
                delta: path.change, old: Tree::capture(&path.before), new: Tree::capture(&path.after),
                withdrawn: path.invalidated.clone(),
            });
        }
    }
    Ok(index)
}

fn affected(old: &Index, new: &Index, signal: &AtomicBool) -> Result<BTreeSet<Usage>, Error> {
    let mut dirty = BTreeSet::new();
    for index in [old, new] {
        for usage in index.selections.keys() {
            if old.selections.get(usage) != new.selections.get(usage) {
                dirty.insert(usage.clone());
            }
        }
        for (key, readers) in &index.watches {
            check(signal)?;
            let changed = match key {
                Dependency::Impact(id) => old.paths.get(id) != new.paths.get(id),
                _ => old.records.get(key) != new.records.get(key),
            };
            if changed { dirty.extend(readers.iter().cloned()); }
        }
    }
    // A removed bridge can split a component, an inserted one can join
    // two. Traverse the union once, expanding each shared vertex only once.
    let mut pending: VecDeque<_> = dirty.iter().cloned().collect();
    let mut expanded = BTreeSet::new();
    while let Some(usage) = pending.pop_front() {
        check(signal)?;
        for index in [old, new] {
            for key in index.component.get(&usage).into_iter().flatten() {
                if !expanded.insert(key.clone()) { continue; }
                for graph in [old, new] {
                    for neighbor in graph.watches.get(key).into_iter().flatten() {
                        if dirty.insert(neighbor.clone()) { pending.push_back(neighbor.clone()); }
                    }
                }
            }
        }
    }
    Ok(dirty)
}

/// Build a replacement off to the side. Failure or cancellation cannot
/// modify the previous state. The host publishes only the complete result.
pub fn refresh(
    prior: Option<&State>, update: &Update<'_>, host: &impl Host, budget: usize, signal: &AtomicBool,
) -> Result<Refresh, Error> {
    check(signal)?;
    if !host.dependencies(update) { return Err(Error::Unauthorized); }
    let pair = update.pair;
    let input = update.input;
    let versions = Versions {
        baseline: (pair.baseline.release.clone(), pair.baseline.target.clone()),
        target: (pair.target.release.clone(), pair.target.target.clone()),
        change: input.change.clone(), snapshots: (input.baseline.clone(), input.target.clone()),
    };
    let index = capture(update, signal)?;
    let reuse = prior.filter(|state| state.versions == versions);
    let affected = match reuse {
        Some(state) => affected(&state.index, &index, signal)?,
        None => input.uses.keys().cloned().collect(),
    };
    let audit = verify::subset(pair, update.facts, input, host, budget, signal,
        |usage| affected.contains(usage))?;
    let mut results = BTreeMap::new();
    let mut closures = BTreeMap::<Id, BTreeSet<Point>>::new();
    for (usage, binding) in &update.bindings {
        check(signal)?;
        if !affected.contains(usage) {
            let previous = reuse.and_then(|p| p.results.get(usage)).ok_or(Error::Inconsistent)?;
            results.insert(usage.clone(), previous.clone());
            continue;
        }
        let review = audit.uses.get(usage).ok_or(Error::Inconsistent)?.clone();
        let contract = if let Mapping::Confirmed(dest) = &review.mapping {
            let key = (usage.declaration.clone(), dest.clone());
            let checked = audit.contracts.get(&key).ok_or(Error::Inconsistent)?;
            Some((checked.verdict.clone(), checked.witnesses.clone()))
        } else {
            None
        };
        let mut points = BTreeMap::<Point, BTreeSet<Id>>::new();
        for &root in &binding.roots {
            let Some(path) = index.paths.get(&root) else { continue };
            if let std::collections::btree_map::Entry::Vacant(entry) = closures.entry(root) {
                let mut reached = path.old.closure(root, signal)?;
                reached.extend(path.new.closure(root, signal)?);
                entry.insert(reached);
            }
            for &point in &closures[&root] {
                points.entry(point).or_default().insert(root);
            }
        }
        results.insert(usage.clone(), ResultAtUse { review, contract, points });
    }
    let mut withdrawn = BTreeMap::new();
    let mut retired = BTreeSet::new();
    if let Some(previous) = prior {
        for (usage, result) in &previous.results {
            let next = reuse.and_then(|_| results.get(usage));
            if next.is_none() { retired.insert(usage.clone()); }
            if let Mapping::Confirmed(dest) = &result.review.mapping {
                if next.is_none_or(|r| r.review.mapping != result.review.mapping) {
                    withdrawn.insert(usage.clone(), dest.clone());
                }
            }
        }
    }
    check(signal)?;
    Ok(Refresh {
        current: State { versions, index, results }, reset: reuse.is_none(),
        affected, withdrawn, retired,
    })
}
