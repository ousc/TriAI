//! Directed comparison of two pinned captures. These are internal migration
//! hints, never review decisions or replacements for the R50 feature rule.
pub mod replay;
pub mod impact;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;

use crate::{
    compiler::bridge::Accepted,
    contract::Language,
    evolution::{self, Content},
    workspace::capture::{Capture, File},
};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::{
    package::{identity_key, Nat},
    workspace::{Mount, Revision, Snapshot, snapshot::Publication},
};

pub type DigestId = [u8; 32];
pub type Slot = Option<String>;

pub struct Unit<'a> {
    pub compiler: &'a Accepted,
    pub evolution: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entity {
    pub file: File,
    pub id: Nat,
}

pub struct Side<'a> {
    pub capture: &'a Capture,
    pub publication: &'a Publication,
    pub rules: DigestId,
    pub units: BTreeMap<File, Unit<'a>>,
    /// Only resolved uses, with their enclosing declaration and proof.
    pub references: BTreeMap<Entity, (Entity, Entity, DigestId)>,
}

pub type Pair = (Entity, Entity);
pub type Continuity = BTreeMap<Pair, DigestId>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Content,
    Location,
    Selection,
    Environment,
    Rules,
    Evidence,
}

#[derive(Debug)]
pub struct Binding<'a> {
    pub mount: &'a Mount,
    pub revision: &'a Revision,
}

#[derive(Debug)]
pub struct Revisions<'a> {
    pub before: Option<Binding<'a>>,
    pub after: Option<Binding<'a>>,
    pub changes: BTreeSet<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Basis {
    Identity(DigestId),
    Signature,
    Body,
    Scope,
    Children(Vec<Nat>),
    /// The old endpoint identifies a verified pair in the continuity map.
    Neighbor(Entity),
}

#[derive(Debug, Clone)]
pub struct Origin {
    pub span: Range<usize>,
    pub sidecar: DigestId,
    pub reference: Option<(Entity, DigestId)>,
}

#[derive(Debug, Default)]
pub struct Alignment {
    pub sources: BTreeMap<Basis, (Vec<Origin>, Vec<Origin>)>,
    pub changes: BTreeSet<Change>,
}

#[derive(Debug)]
pub struct Comparison<'a> {
    pub baseline: &'a Publication,
    pub target: &'a Publication,
    pub revisions: BTreeMap<Slot, Revisions<'a>>,
    pub changes: BTreeSet<Change>,
    pub continuous: BTreeMap<Pair, Alignment>,
    pub candidates: BTreeMap<Pair, Alignment>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Snapshot,
    Source,
    Projection,
    Reference,
    Identity,
}

fn binding<'a>(snapshot: &'a Snapshot, slot: Option<&str>) -> Option<Binding<'a>> {
    let inputs = snapshot.inputs();
    Some(match slot {
        None => Binding { mount: &inputs.root, revision: snapshot.root() },
        Some(key) => Binding {
            mount: inputs.dependencies.get(key)?,
            revision: snapshot.dependency(key)?,
        },
    })
}

fn revisions<'a>(old: &'a Snapshot, new: &'a Snapshot) -> BTreeMap<Slot, Revisions<'a>> {
    let mut slots = BTreeSet::from([None]);
    for snapshot in [old, new] {
        slots.extend(snapshot.inputs().dependencies.keys().cloned().map(Some));
    }
    slots.into_iter().map(|slot| {
        let before = binding(old, slot.as_deref());
        let after = binding(new, slot.as_deref());
        let mut changes = BTreeSet::new();
        if let (Some(a), Some(b)) = (&before, &after) {
            if a.mount != b.mount || a.revision.commit != b.revision.commit {
                changes.insert(Change::Selection);
            }
            if a.revision.tree != b.revision.tree || a.revision.changes != b.revision.changes {
                changes.insert(Change::Content);
            }
        } else {
            changes.insert(Change::Selection);
        }
        (slot, Revisions { before, after, changes })
    }).collect()
}

// Feature ids are interned across this comparison only. No release-local
// occurrence id is interpreted as an identity across releases.
type Key = (Basis, Nat);
struct Decl {
    language: Language,
    kind: Nat,
    name: Origin,
    spelling: Vec<u8>,
    keys: BTreeMap<Key, Vec<Origin>>,
}

impl Decl {
    fn body(&self) -> Option<&Range<usize>> {
        self.keys.iter().find_map(|((basis, _), origins)| {
            (*basis == Basis::Body).then(|| &origins[0].span)
        })
    }
}

type Decls = BTreeMap<Entity, Decl>;

fn collect(side: &Side<'_>, intern: &mut BTreeMap<Content, Nat>) -> Result<Decls, Error> {
    let snapshot = side.capture.snapshot();
    let fingerprint = &side.publication.target.fingerprint;
    let mut result = Decls::new();
    let mut uses = BTreeMap::new();
    for (file, unit) in &side.units {
        let slot = file.slot.as_deref();
        let rev = binding(snapshot, slot).ok_or(Error::Snapshot)?.revision;
        let bytes = side.capture.source(slot, &file.path).ok_or(Error::Source)?;
        let text = std::str::from_utf8(bytes).map_err(|_| Error::Source)?;
        let archive = unit.compiler.archive();
        let tag = match archive.language {
            Language::ArkTs => "arkts",
            Language::Cangjie => "cangjie",
        };
        let path = serde_json::to_string(&file.path).map_err(|_| Error::Source)?;
        let expected = identity_key(&[tag, slot.unwrap_or(""), &rev.commit, &rev.tree, &path]);
        if archive.invocation.source_key != expected
            || &archive.invocation.workspace_fingerprint != fingerprint {
            return Err(Error::Source);
        }
        let generation = Nat::from(side.publication.target.generation);
        let report = evolution::from_export(archive, text, unit.evolution, &generation, |value| {
            let next = Nat::from(intern.len() as u64);
            intern.entry(value).or_insert(next).clone()
        }).map_err(|_| Error::Projection)?;
        let sidecar = Sha256::digest(unit.evolution).into();
        let mut names = BTreeMap::new();
        for ((relation, args), span) in report.facts {
            let entity = |id: &Nat| Entity { file: file.clone(), id: id.clone() };
            let origin = Origin { span, sidecar, reference: None };
            match (relation.as_str(), args.as_slice()) {
                ("declKind", [_, id, kind]) => {
                    let key = entity(id);
                    names.insert(origin.span.start, key.clone());
                    result.insert(key, Decl {
                        language: archive.language,
                        kind: kind.clone(),
                        spelling: bytes[origin.span.clone()].to_vec(),
                        name: origin,
                        keys: BTreeMap::new(),
                    });
                }
                ("feature", [id, part, value]) => {
                    let basis = if *part == Nat::from(0) { Basis::Signature }
                        else if *part == Nat::from(1) { Basis::Body }
                        else { Basis::Scope };
                    result.get_mut(&entity(id)).ok_or(Error::Projection)?
                        .keys.insert((basis, value.clone()), vec![origin]);
                }
                ("occurrenceKey", [_, id]) => { uses.insert(entity(id), origin); }
                _ => return Err(Error::Projection),
            }
        }
        // Ordered nested kinds survive renames and edits within child bodies.
        for owner in names.values() {
            let Some(body) = result[owner].body() else { continue };
            let mut kinds = Vec::new();
            let mut spans = Vec::new();
            for (_, nested) in names.range(body.clone()) {
                let child = &result[nested];
                if child.name.span.end <= body.end {
                    kinds.push(child.kind.clone());
                    spans.push(child.name.clone());
                }
            }
            if !kinds.is_empty() {
                result.get_mut(owner).ok_or(Error::Projection)?
                    .keys.insert((Basis::Children(kinds), Nat::from(0)), spans);
            }
        }
    }
    for (site, (owner, endpoint, proof)) in &side.references {
        let mut origin = uses.remove(site).ok_or(Error::Reference)?;
        let body = result.get(owner).and_then(Decl::body).ok_or(Error::Reference)?;
        if site.file != owner.file || origin.span.start < body.start
            || origin.span.end > body.end || !result.contains_key(endpoint) {
            return Err(Error::Reference);
        }
        origin.reference = Some((site.clone(), *proof));
        result.get_mut(owner).ok_or(Error::Reference)?.keys
            .entry((Basis::Neighbor(endpoint.clone()), Nat::from(0)))
            .or_default().push(origin);
    }
    Ok(result)
}

fn classify(pair: &Pair, a: &Decl, b: &Decl, alignment: &mut Alignment) {
    if pair.0.file != pair.1.file || a.name.span != b.name.span {
        alignment.changes.insert(Change::Location);
    }
    let content = |key: &&Key| matches!(key.0, Basis::Signature | Basis::Body);
    if a.spelling != b.spelling || a.keys.keys().filter(content).ne(b.keys.keys().filter(content)) {
        alignment.changes.insert(Change::Content);
    }
    if a.name.sidecar != b.name.sidecar {
        alignment.changes.insert(Change::Evidence);
    }
}

/// The host authenticates the ordered publication pair, compiler sidecars,
/// shared kind vocabulary, reference proofs and independent identity proofs.
/// Missing observations never certify a deletion.
pub fn compare<'a>(
    old: &Side<'a>,
    new: &Side<'a>,
    proofs: &Continuity,
    authorize: impl FnOnce(&Side<'_>, &Side<'_>, &Continuity) -> bool,
) -> Result<Comparison<'a>, Error> {
    if !authorize(old, new, proofs) {
        return Err(Error::Unauthorized);
    }
    let (a, b) = (old.capture.snapshot(), new.capture.snapshot());
    let (left, right) = (a.inputs(), b.inputs());
    if left.workspace != right.workspace || old.publication.release == new.publication.release {
        return Err(Error::Snapshot);
    }
    a.archive(old.publication).map_err(|_| Error::Snapshot)?;
    b.archive(new.publication).map_err(|_| Error::Snapshot)?;
    let revisions = revisions(a, b);
    let mut changes: BTreeSet<_> = revisions.values()
        .flat_map(|slot| slot.changes.iter().copied()).collect();
    if left.configuration != right.configuration || left.producer != right.producer
        || left.coverage != right.coverage {
        changes.insert(Change::Environment);
    }
    if old.rules != new.rules {
        changes.insert(Change::Rules);
    }
    if old.publication.runs != new.publication.runs
        || old.publication.review_manifest != new.publication.review_manifest
        || old.references != new.references
        || old.units.iter().map(|(k, u)| (k, u.evolution))
            .ne(new.units.iter().map(|(k, u)| (k, u.evolution))) {
        changes.insert(Change::Evidence);
    }
    let mut intern = BTreeMap::new();
    let before = collect(old, &mut intern)?;
    let after = collect(new, &mut intern)?;
    let mut forward = BTreeMap::new();
    let mut bound = BTreeSet::new();
    let mut continuous = BTreeMap::new();
    for (pair, proof) in proofs {
        let from = before.get(&pair.0).ok_or(Error::Identity)?;
        let to = after.get(&pair.1).ok_or(Error::Identity)?;
        if from.language != to.language || from.kind != to.kind
            || forward.insert(pair.0.clone(), pair.1.clone()).is_some()
            || !bound.insert(pair.1.clone()) {
            return Err(Error::Identity);
        }
        let mut alignment = Alignment::default();
        alignment.sources.insert(Basis::Identity(*proof),
            (vec![from.name.clone()], vec![to.name.clone()]));
        classify(pair, from, to, &mut alignment);
        changes.extend(&alignment.changes);
        continuous.insert(pair.clone(), alignment);
    }

    // Index the target by exact components, preserving every split/merge.
    // Scope alone is too broad to propose a migration.
    let mut index = BTreeMap::<&Key, Vec<_>>::new();
    for (id, decl) in &after {
        if bound.contains(id) {
            continue;
        }
        for (key, spans) in &decl.keys {
            if key.0 != Basis::Scope {
                index.entry(key).or_default().push((id, decl, spans));
            }
        }
    }
    let mut candidates = BTreeMap::<Pair, Alignment>::new();
    for (id, decl) in &before {
        if forward.contains_key(id) {
            continue;
        }
        for (key, spans) in &decl.keys {
            let translated;
            let lookup = if let Basis::Neighbor(endpoint) = &key.0 {
                let Some(mapped) = forward.get(endpoint) else { continue };
                translated = (Basis::Neighbor(mapped.clone()), key.1.clone());
                &translated
            } else {
                key
            };
            let Some(hits) = index.get(lookup) else { continue };
            for &(other, target, origins) in hits {
                if decl.language != target.language || decl.kind != target.kind {
                    continue;
                }
                let alignment = candidates.entry((id.clone(), other.clone())).or_default();
                alignment.sources.insert(key.0.clone(), (spans.clone(), origins.clone()));
            }
        }
    }
    for (pair, alignment) in &mut candidates {
        let (from, to) = (&before[&pair.0], &after[&pair.1]);
        classify(pair, from, to, alignment);
        for (key, origins) in &from.keys {
            if key.0 == Basis::Scope {
                if let Some(target) = to.keys.get(key) {
                    alignment.sources.insert(Basis::Scope, (origins.clone(), target.clone()));
                }
            }
        }
    }
    Ok(Comparison {
        baseline: old.publication, target: new.publication, revisions, changes,
        continuous, candidates,
    })
}
