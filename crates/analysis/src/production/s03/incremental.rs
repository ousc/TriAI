//! S03 action dependencies and origin replacement. Structural identities
//! belong to an individual capture; only an independently checked semantic
//! projection is eligible for downstream reuse across captures.
use super::{Collection, Error, Id, digest, label, origins::{Mapping, NodeKey}, rebind::Bound,
    verify::Ledger};
use crate::production::offline::Objects;
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
use triai_core::package::Nat;

/// Stable call identity is assigned by the host. A trace order only
/// identifies a step within one capture and is never a cross-run join key.
pub struct Subscription {
    pub call: Id,
    pub templates: BTreeSet<String>,
    /// Include negative probes and the ordered candidate list in each digest.
    pub directories: BTreeMap<String, Id>,
    /// Additional generator-to-generator dependencies from the build DAG.
    pub predecessors: BTreeSet<u64>,
    /// Canonical verified projection including all semantic inputs, scope,
    /// target, conditional bindings and externally visible behavior.
    pub semantic: Option<Vec<u8>>,
}

pub struct Manifest {
    pub rule: Id,
    pub pins: Id,
    pub calls: BTreeMap<u64, Subscription>,
    /// Complete current resource inventory, not the old action's read list.
    pub resources: BTreeMap<String, Id>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Read {
    Generator(String),
    Version(String, String),
    Argument(Id, usize),
    Object(Id),
    Resource(String),
    Template(String),
    Directory(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub id: Nat,
    pub scope: Nat,
    pub declaration: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contribution {
    pub unit: NodeKey,
    pub mappings: Vec<Mapping>,
    pub occurrences: BTreeMap<NodeKey, Occurrence>,
}

#[derive(PartialEq, Eq)]
struct Entry {
    dependencies: BTreeSet<Id>,
    reads: BTreeMap<Read, Option<Id>>,
    output: Id,
    contribution: Option<Contribution>,
    semantic: Option<Arc<[u8]>>,
}

pub struct Index {
    rule: Id,
    pins: Id,
    order: Vec<Id>,
    entries: BTreeMap<Id, Entry>,
    subscribers: BTreeMap<Read, BTreeSet<Id>>,
    users: BTreeMap<Id, BTreeSet<Id>>,
    declarations: BTreeMap<Nat, BTreeSet<NodeKey>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Remove this group's occurrences AND all its old mapping edges.
    Withdraw(Id),
    /// Install the replacement group after all withdrawals have completed.
    Install(Id),
}

pub struct Update {
    pub next: Index,
    pub edits: Vec<Edit>,
    /// Declarations with no remaining supporting generation action.
    pub removed: BTreeSet<Nat>,
    /// Only the semantic computation is reused; provenance is never copied.
    pub reused: BTreeSet<Id>,
    pub recalculate: Vec<Id>,
}

fn material<'a>(objects: &'a Objects, id: Id, checked: &mut BTreeSet<Id>)
    -> Result<Option<&'a [u8]>, Error>
{
    let Some(bytes) = objects.get(&id) else { return Ok(None) };
    if checked.insert(id) && digest(bytes) != id { return Err(Error::Content); }
    Ok(Some(bytes))
}

impl Index {
    pub fn contribution(&self, call: &Id) -> Option<&Contribution> {
        self.entries.get(call)?.contribution.as_ref()
    }
    pub fn supports(&self, declaration: &Nat) -> Option<&BTreeSet<NodeKey>> {
        self.declarations.get(declaration)
    }
    pub fn semantic(&self, call: &Id) -> Option<&[u8]> {
        self.entries.get(call)?.semantic.as_deref()
    }
    pub fn order(&self) -> &[Id] { &self.order }

    /// The host checks stable action identities, complete probe inventory,
    /// current input pins and semantic projections against the bound units.
    pub fn build(collection: &Collection, stages: &[&Bound<'_>], manifest: &Manifest,
        objects: &Objects, authorize: impl FnOnce(&Collection, &[&Bound<'_>], &Manifest) -> bool)
        -> Result<Self, Error>
    {
        if !authorize(collection, stages, manifest) { return Err(Error::Unauthorized); }
        if !collection.steps.keys().eq(manifest.calls.keys()) { return Err(Error::Order); }
        let mut out = Self {
            rule: manifest.rule, pins: manifest.pins, order: Vec::new(), entries: BTreeMap::new(),
            subscribers: BTreeMap::new(), users: BTreeMap::new(), declarations: BTreeMap::new(),
        };
        let mut checked = BTreeSet::new();
        let mut outputs = BTreeMap::new();
        for step in collection.steps() {
            let action = &step.action;
            let slot = &manifest.calls[&action.order];
            if out.entries.contains_key(&slot.call) { return Err(Error::Order); }
            let mut reads = BTreeMap::new();
            let mut dependencies = BTreeSet::new();
            let mut live = action.reads.is_some() && action.arguments.is_some();
            reads.insert(Read::Object(action.digest), Some(action.digest));
            reads.insert(Read::Generator(action.generator.clone()), Some(digest(action.version.as_bytes())));
            reads.insert(Read::Version(action.generator.clone(), action.version.clone()), None);
            let arguments = action.arguments.as_deref().unwrap_or_default();
            for (position, site) in std::iter::once(&action.call).chain(arguments).enumerate() {
                let object = if let Some(parent) = site.parent {
                    dependencies.insert(manifest.calls.get(&parent).ok_or(Error::Parent)?.call);
                    collection.steps.get(&parent).ok_or(Error::Parent)?.action.digest
                } else { collection.compiler.source_digest };
                let bytes = material(objects, object, &mut checked)?;
                let value = bytes.and_then(|data| data.get(site.span.clone())).map(digest);
                live &= value.is_some();
                reads.insert(Read::Object(object), Some(object));
                if position != 0 { reads.insert(Read::Argument(slot.call, position - 1), value); }
            }
            for parent in &slot.predecessors {
                if *parent >= action.order { return Err(Error::Order); }
                dependencies.insert(manifest.calls.get(parent).ok_or(Error::Parent)?.call);
            }
            for &dependency in &dependencies {
                let prior = out.entries.get(&dependency).ok_or(Error::Parent)?;
                live &= prior.contribution.is_some();
                out.users.entry(dependency).or_default().insert(slot.call);
            }
            for read in action.reads.iter().flatten() {
                let current = manifest.resources.get(&read.key).copied();
                reads.insert(Read::Resource(read.key.clone()), current);
                live &= current == read.digest;
                if let Some(id) = current {
                    live &= material(objects, id, &mut checked)?.is_some();
                    reads.insert(Read::Object(id), Some(id));
                } else { live = false; }
            }
            for key in &slot.templates {
                let current = manifest.resources.get(key).copied();
                reads.insert(Read::Template(key.clone()), current);
                live &= current.is_some() && reads.get(&Read::Resource(key.clone())) == Some(&current);
            }
            for (directory, fingerprint) in &slot.directories {
                if !label(directory) { return Err(Error::Source); }
                reads.insert(Read::Directory(directory.clone()), Some(*fingerprint));
            }
            for key in reads.keys() {
                out.subscribers.entry(key.clone()).or_default().insert(slot.call);
            }
            let raw = material(objects, action.digest, &mut checked)?;
            let contribution = if let Some(bytes) = raw.filter(|_| live) {
                if let std::collections::btree_map::Entry::Vacant(entry) = outputs.entry(action.digest) {
                    let text = std::str::from_utf8(bytes).map_err(|_| Error::Content)?;
                    entry.insert(collection.checked_output(text)?);
                }
                let node = outputs[&action.digest].node(action.order, action.emitted.clone(), "unit")?;
                let mappings = action.mappings.iter().map(|&i|
                    collection.origins().mapping(i).cloned().ok_or(Error::Mapping))
                    .collect::<Result<_, _>>()?;
                Some(Contribution { unit: node.key, mappings, occurrences: BTreeMap::new() })
            } else { None };
            let semantic = contribution.as_ref().and(slot.semantic.as_deref())
                .filter(|bytes| !bytes.is_empty()).map(Arc::<[u8]>::from);
            out.order.push(slot.call);
            out.entries.insert(slot.call, Entry { dependencies, reads, output: action.digest,
                contribution, semantic });
        }
        for bound in stages {
            for (id, item) in &bound.generated {
                for origin in &item.origins {
                    let order = origin.key.order;
                    let step = collection.steps.get(&order).ok_or(Error::Order)?;
                    if !std::ptr::eq(step, origin.action) { return Err(Error::Source); }
                    let slot = manifest.calls[&order].call;
                    let entry = out.entries.get_mut(&slot).ok_or(Error::Order)?;
                    let Some(group) = entry.contribution.as_mut() else { continue };
                    let start = step.action.emitted.start;
                    let range = start.checked_add(origin.key.start).ok_or(Error::Range)?
                        ..start.checked_add(origin.key.end).ok_or(Error::Range)?;
                    let verified = outputs[&step.action.digest].node(order, range, &origin.key.role)?;
                    if verified.key != origin.key { return Err(Error::Source); }
                    let occurrence = Occurrence { id: id.clone(), scope: item.scope.clone(),
                        declaration: item.declaration };
                    if group.occurrences.insert(origin.key.clone(), occurrence).is_some() {
                        return Err(Error::Mapping);
                    }
                    if item.declaration {
                        out.declarations.entry(id.clone()).or_default().insert(origin.key.clone());
                    }
                }
            }
        }
        Ok(out)
    }

    fn propagate(&self, seeds: &BTreeSet<Id>) -> BTreeSet<Id> {
        let mut affected = seeds.clone();
        for call in &self.order {
            if affected.contains(call) {
                affected.extend(self.users.get(call).into_iter().flatten().copied());
            }
        }
        affected
    }

    /// Plan replay in generation order, including transitive consumers.
    pub fn affected(&self, changed: &BTreeSet<Read>) -> Vec<Id> {
        let seeds = changed.iter().filter_map(|key| self.subscribers.get(key))
            .flatten().copied().collect();
        let affected = self.propagate(&seeds);
        self.order.iter().copied().filter(|key| affected.contains(key)).collect()
    }

    /// Compare full inventories so deleting the last template or changing a
    /// previously empty directory does not depend on a positive hit.
    pub fn advance(&self, mut next: Self, ledger: &Ledger) -> Update {
        let eligible = self.rule == next.rule && ledger.certificate(&self.pins).is_some()
            && ledger.certificate(&next.pins).is_some();
        let changed = self.entries.keys().chain(next.entries.keys()).copied()
            .filter(|key| self.rule != next.rule || self.entries.get(key) != next.entries.get(key))
            .collect();
        let mut dirty = self.propagate(&changed);
        dirty.extend(next.propagate(&changed));
        let mut edits = Vec::new();
        for key in self.order.iter().rev() {
            if dirty.contains(key) && self.contribution(key).is_some() {
                edits.push(Edit::Withdraw(*key));
            }
        }
        let mut recalculate = Vec::new();
        let mut reused = BTreeSet::new();
        for key in &next.order {
            let entry = next.entries.get_mut(key).expect("index order contains only installed calls");
            if entry.contribution.is_none() { continue; }
            if dirty.contains(key) { edits.push(Edit::Install(*key)); }
            if eligible {
                if let Some(old) = self.entries.get(key).and_then(|e| e.semantic.as_ref()) {
                    if entry.semantic.as_ref() == Some(old) {
                        entry.semantic = Some(Arc::clone(old));
                        reused.insert(*key);
                        continue;
                    }
                }
            }
            recalculate.push(*key);
        }
        let removed = self.declarations.keys().filter(|id| !next.declarations.contains_key(*id))
            .cloned().collect();
        Update { next, edits, removed, reused, recalculate }
    }
}
