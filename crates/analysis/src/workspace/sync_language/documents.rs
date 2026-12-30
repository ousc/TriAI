//! Markdown is an explicit, separate grant. No lexical hit in this module
//! issues a semantic row, a coverage certificate or a human decision.
use super::{Capture, Failure, File, Nat, ObjectId, Package, Sha256, Digest, file_id};
use crate::{
    documents::markdown,
    git::repository::Registry,
    workspace::{sync::Plan, sync_build::{Builder, Delta}},
};
use pulldown_cmark::{Event, Options, Parser, Tag};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{package::History, workspace::{Snapshot, Target, snapshot::Publication}};

mod links;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) format: String,
    pub(crate) release: String,
    snapshot: String,
    syntax: String,
    // Canonical slot/path -> (commit, original SHA-256).
    pub(crate) revisions: BTreeMap<String, (String, String)>,
}

fn digest(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

fn check(cancelled: &dyn Fn() -> bool) -> Result<(), Failure> {
    if cancelled() { Err(Failure::Cancelled) } else { Ok(()) }
}

fn snapshot(package: &Package, publication: &Publication) -> Result<Snapshot, Failure> {
    let mut anchors = package.sources.iter().filter(|s| s.0.0 == "validTarget");
    let (_, object, _, _, _) = anchors.next().ok_or(Failure::Build)?;
    if package.release != publication.release || anchors.next().is_some() {
        return Err(Failure::Build);
    }
    let mut found = package.objects.iter().filter(|(id, _)| id == object);
    let (_, raw) = found.next().ok_or(Failure::Build)?;
    if found.next().is_some() { return Err(Failure::Build); }
    Snapshot::restore(raw, publication).map_err(|_| Failure::Build)
}

fn commit<'a>(snapshot: &'a Snapshot, file: &File) -> Result<&'a str, Failure> {
    let revision = match &file.slot {
        Some(slot) => snapshot.dependency(slot).ok_or(Failure::Unauthorized)?,
        None => snapshot.root(),
    };
    if !revision.changes.is_empty() { return Err(Failure::Invalid); }
    let name = std::str::from_utf8(&file.path).map_err(|_| Failure::Invalid)?;
    if !name.ends_with(".md") || !links::safe(name) { return Err(Failure::Invalid); }
    Ok(&revision.commit)
}

fn syntax(package: &Package) -> Result<String, Failure> {
    let mut objects = BTreeMap::new();
    for (id, bytes) in &package.objects {
        if matches!(id, ObjectId::Number(_)) && objects.insert(id, digest(bytes)).is_some() {
            return Err(Failure::Build);
        }
    }
    serde_json::to_vec(&(&package.dictionary, &package.sources, objects.into_iter().collect::<Vec<_>>()))
        .map(|b| digest(&b)).map_err(|_| Failure::Build)
}

fn charge(total: &mut usize, bytes: &[u8]) -> Result<(), Failure> {
    if bytes.len() > 4 * 1024 * 1024 { return Err(Failure::Invalid); }
    *total = total.checked_add(bytes.len()).filter(|n| *n <= 32 * 1024 * 1024)
        .ok_or(Failure::Invalid)?;
    Ok(())
}

pub(in crate::workspace) fn attach(
    package: &mut Package, publication: &Publication, registry: &Registry,
    files: &[File], cancelled: &dyn Fn() -> bool,
) -> Result<Index, Failure> {
    attach_with(package,publication,registry,files,cancelled,crate::production::source_inventory::attach)
}

fn attach_with(
    package: &mut Package, publication: &Publication, registry: &Registry,
    files: &[File], cancelled: &dyn Fn() -> bool,
    produce: impl FnOnce(&mut Package)->Result<(),triai_core::package::Error>,
) -> Result<Index, Failure> {
    check(cancelled)?;
    use crate::production::source_inventory as inv;
    if files.len() > 4096 || package.objects.iter().any(|(k, _)| matches!(k, ObjectId::Name(_))&&!inv::indexed(k)) {
        return Err(Failure::Invalid);
    }
    let capture = Capture::from_snapshot(registry, snapshot(package, publication)?)
        .map_err(|e| match e {
            crate::workspace::capture::Error::Repository(_) => Failure::Unauthorized,
            _ => Failure::Build,
        })?;
    let mut manifest = Manifest {
        format: "markdown/1".into(), release: package.release.clone(),
        snapshot: capture.snapshot().fingerprint(), syntax: syntax(package)?,
        revisions: BTreeMap::new(),
    };
    let mut originals = BTreeMap::new();
    let mut total = 0;
    for file in files {
        check(cancelled)?;
        let revision = commit(capture.snapshot(), file)?;
        let bytes = capture.source(file.slot.as_deref(), &file.path).ok_or(Failure::Missing)?;
        charge(&mut total, bytes)?;
        let hash = digest(bytes);
        if manifest.revisions.insert(file_id(file)?, (revision.into(), hash.clone())).is_some() {
            return Err(Failure::Invalid);
        }
        originals.entry(ObjectId::Name(hash)).or_insert_with(|| bytes.to_vec());
    }
    drop(capture);
    let raw = serde_json::to_vec(&manifest).map_err(|_| Failure::Build)?;
    let pin = digest(&raw);
    if originals.insert(ObjectId::Name(pin.clone()), raw).is_some() { return Err(Failure::Build); }
    inv::read(package).map_err(|_| Failure::Build)?;
    package.objects.retain(|(k,_)|!inv::indexed(k));
    package.objects.push((ObjectId::Name("document-grant/1".into()),pin.as_bytes().to_vec()));
    package.objects.extend(originals);
    check(cancelled)?;
    produce(package).map_err(|_|Failure::Build)?;
    package.objects.sort_by(|a,b| a.0.cmp(&b.0));
    Index::restore(package, publication, &pin, files, cancelled)
}

/// Byte location in a pinned index. Equal text in different files remains distinct.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub file: File,
    pub digest: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Query {
    Symbol(Option<String>, String),
    Anchor(File, String),
    Unknown(String),
}

pub struct Index {
    pin: String,
    manifest: Manifest,
    fragments: BTreeSet<Place>,
    reads: BTreeMap<Place, (Place, Query)>,
    subscribers: BTreeMap<Query, BTreeSet<Place>>,
    hits: BTreeMap<Query, BTreeSet<Place>>,
    reverse: BTreeMap<Place, Query>,
}

impl Index {
    pub fn pin(&self) -> &str { &self.pin }
    pub fn fragments(&self) -> &BTreeSet<Place> { &self.fragments }
    /// Link/inline-code span -> containing fragment and subscribed lookup.
    pub fn references(&self) -> &BTreeMap<Place, (Place, Query)> { &self.reads }
    pub fn candidates(&self, query: &Query) -> impl Iterator<Item=&Place> {
        self.hits.get(query).into_iter().flatten()
    }
    pub fn readers(&self, query: &Query) -> impl Iterator<Item=&Place> {
        self.subscribers.get(query).into_iter().flatten()
    }
    pub fn referring_to(&self, target: &Place) -> impl Iterator<Item=&Place> {
        self.reverse.get(target).and_then(|q| self.subscribers.get(q)).into_iter().flatten()
    }
    pub fn revision(&self, file: &File) -> Option<&str> {
        self.manifest.revisions.get(&file_id(file).ok()?).map(|(revision, _)| revision.as_str())
    }

    /// The caller must still hold the document grant for this release.
    pub fn excerpt<'a>(&self, package: &'a Package, span: &Place) -> Result<&'a [u8], Failure> {
        if package.release != self.manifest.release ||
            !(self.fragments.contains(span) || self.reads.contains_key(span))
        { return Err(Failure::Unauthorized); }
        let object = ObjectId::Name(span.digest.clone());
        let (_, bytes) = package.objects.iter().find(|(id, _)| id == &object).ok_or(Failure::Missing)?;
        if digest(bytes) != span.digest { return Err(Failure::Build); }
        bytes.get(span.start..span.end).ok_or(Failure::Build)
    }

    /// Caller holds the approved pin and the live document grant. Reparse the
    /// archived bytes only. Never follow a Markdown URL or reopen a repository.
    pub fn restore(
        package: &Package, publication: &Publication, pin: &str,
        files: &[File], cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, Failure> {
        check(cancelled)?;
        let frozen = snapshot(package, publication)?;
        let mut objects = BTreeMap::new();
        for (id, bytes) in &package.objects {
            if objects.insert(id, bytes.as_slice()).is_some() { return Err(Failure::Build); }
        }
        let raw = objects.get(&ObjectId::Name(pin.into())).ok_or(Failure::Missing)?;
        if digest(raw) != pin { return Err(Failure::Build); }
        let manifest: Manifest = serde_json::from_slice(raw).map_err(|_| Failure::Build)?;
        let names: BTreeSet<_> = manifest.revisions.values().map(|(_, hash)| hash.as_str())
            .chain(std::iter::once(pin)).collect();
        if package.objects.iter().any(|(id, _)| matches!(id, ObjectId::Name(name) if !names.contains(name.as_str()) && !crate::production::source_inventory::indexed(id) && !(name=="document-grant/1" && objects[id]==pin.as_bytes()))) {
            return Err(Failure::Build);
        }
        if objects.contains_key(&ObjectId::Name("document-grant/1".into())) || objects.keys().any(|id|crate::production::source_inventory::indexed(id)){
            crate::production::source_inventory::read(package).map_err(|_|Failure::Build)?;
        }
        if manifest.format != "markdown/1" || manifest.release != package.release
            || manifest.snapshot != frozen.fingerprint() || manifest.syntax != syntax(package)?
        { return Err(Failure::Build); }
        let allowed: BTreeSet<_> = files.iter().map(file_id).collect::<Result<_, _>>()?;
        if files.len() > 4096 || allowed.len() != files.len() || !allowed.iter().eq(manifest.revisions.keys()) {
            return Err(Failure::Unauthorized);
        }
        let mut index = Self {
            pin: pin.into(), manifest, fragments: BTreeSet::new(), reads: BTreeMap::new(),
            subscribers: BTreeMap::new(), hits: BTreeMap::new(), reverse: BTreeMap::new(),
        };
        let mut total = 0;
        for file in files {
            check(cancelled)?;
            let (revision, hash) = &index.manifest.revisions[&file_id(file)?];
            let bytes = objects.get(&ObjectId::Name(hash.clone())).ok_or(Failure::Missing)?;
            charge(&mut total, bytes)?;
            if revision != commit(&frozen, file)? || digest(bytes) != *hash { return Err(Failure::Build); }
            let hash = hash.clone();
            index.parse(file, &hash, bytes, cancelled)?;
        }
        index.declarations(package, &objects, cancelled)?;
        check(cancelled)?;
        Ok(index)
    }
}

/// Only a recheck queue. Neither a vanished target nor a new candidate
/// constitutes a confirmed contradiction.
pub struct Review {
    pub pending: BTreeSet<Place>,
    pub withdrawn: BTreeSet<Place>,
}

impl Index {
    fn review(&self, previous: &Index) -> Review {
        let mut pending: BTreeSet<_> = self.fragments.difference(&previous.fragments).cloned().collect();
        for (query, readers) in &self.subscribers {
            if self.hits.get(query) != previous.hits.get(query) {
                for span in readers { pending.insert(self.reads[span].0.clone()); }
            }
        }
        Review { pending, withdrawn: previous.fragments.difference(&self.fragments).cloned().collect() }
    }
}

pub struct Update {
    pub package: Package,
    pub delta: Delta,
    pub documents: Index,
    pub review: Review,
}

impl Builder {
    /// Supply the current authorized set on every pass, including an empty set
    /// after removing the last document. Missing authorized files fail closed.
    pub fn build_with_documents(
        &mut self, plan: &Plan, registry: &Registry, history: &History, release: &str,
        files: &[File], previous: Option<&Index>, cancelled: &dyn Fn() -> bool,
    ) -> Result<Update, Failure> {
        match (&plan.previous, previous) {
            (Some(base), Some(old)) if base.release == old.manifest.release
                && base.fingerprint == old.manifest.snapshot => {}
            (None, None) => {}
            _ => return Err(Failure::Cancelled),
        }
        let prior=self.replies.clone();
        let (mut package, delta) = self.build_tracked(plan, registry, history, release, cancelled)?;
        let publication = Publication {
            release: release.into(), review_manifest: "empty/1".into(), runs: Default::default(),
            target: Target { generation: plan.generation, fingerprint: plan.snapshot.fingerprint() },
        };
        let mut next=BTreeMap::new();
        let documents = attach_with(&mut package, &publication, registry, files, cancelled,|p|{
            next=crate::production::source_inventory::produce(p,self.agent.as_mut(),&prior)?;
            Ok(())
        })?;
        let review = match previous {
            Some(old) => documents.review(old),
            None => Review { pending: documents.fragments.clone(), withdrawn: BTreeSet::new() },
        };
        check(cancelled)?;
        self.replies=next;
        Ok(Update { package, delta, documents, review })
    }
}
