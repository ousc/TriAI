//! The CJC named-import projection spans several source files. Only a fresh
//! projection of a collected action can enter here, never a caller-built Delivery.
use super::{Collected, File, Id, Invocation, Language, Scope, fields::{Error, Fields}};
use crate::{
    cangjie::imports::{Directory, NamedContext, project_named},
    compiler::delivery::{Delivery, Observed, Pinned},
    projection,
    publish::{Capture, Key, Value},
    workspace::manifest::Manifest,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::identity_key;

/// Each dependency has its own S01 action and its own compiler invocation.
/// A map entry is not a permission to read or expose a slot.
pub struct NamedInput<'a> {
    pub context: NamedContext<'a>,
    pub file: &'a File,
    pub native: &'a [u8],
    pub dependencies: &'a BTreeMap<File, (&'a Collected, &'a Manifest)>,
}

pub trait Authority {
    fn collection(&self, scope: &Scope, call: &Invocation, receipt: &[u8]) -> bool;
    fn lookup(&self, scope: &Scope, root: Directory<'_>, path: &str)
        -> Result<Option<Id>, projection::Error>;
    fn projection(&self, scope: &Scope, plan: &[u8]) -> bool;
    /// Check the live grant, selected syntax and associated build materials
    /// independently, including the exact actions, CJO provenance and lock.
    fn materials(&self, caller: &Scope, file: &File, actions: &BTreeMap<File, (Id, &[u8])>,
        syntax: &BTreeMap<File, Capture>, delivery: &Delivery) -> bool;
}

fn file_key(file: &File, blob: &Key) -> Result<Key, Error> {
    let tag = serde_json::to_string(&(&file.slot, &file.path)).map_err(|_| Error::Identity)?;
    Ok(("file".into(), identity_key(&[&tag, &blob.1])))
}

fn owner(capture: &Capture) -> Result<Key, Error> {
    let mut key = None;
    for fact in capture.facts.iter().filter(|f| f.name == "scopeFile") {
        let [Value::Id(_), Value::Id(file)] = fact.values.as_slice() else {
            return Err(Error::Identity);
        };
        if key.replace(file.clone()).is_some_and(|other| other != *file) {
            return Err(Error::Scope);
        }
    }
    key.ok_or(Error::Incomplete)
}

impl Collected {
    /// Submit the entire returned vector together via Contribution::bind_group.
    /// A missing receipt, unresolved alias or absent declaration freezes the
    /// import group. No call resolution or completeness certificate is inferred.
    pub fn named_import_fields(
        &self, input: NamedInput<'_>, host: &impl Authority,
    ) -> Result<Vec<Fields>, Error> {
        let NamedInput { context, file, native, dependencies } = input;
        let scope = &self.scope;
        let workspace = context.workspace;
        let visible = context.visible;
        let manifest = context.manifest;
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let archive = accepted.archive();
        let call = &archive.invocation;
        if scope.language != Language::Cangjie || scope.snapshot != workspace.snapshot().fingerprint()
            || self.missing.contains(file) || !scope.revisions.contains_key(file)
            || call.version != context.version || dependencies.contains_key(file)
        { return Err(Error::Scope); }
        let observed = Observed {
            file, native, source: workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Source)?,
            export: &archive.raw, generated: accepted.generated().clone(),
        };
        let delivery = project_named(context, observed,
            |inv, receipt| inv == call && host.collection(scope, inv, receipt),
            |root, path| host.lookup(scope, root, path),
            |plan| host.projection(scope, plan),
        ).map_err(|_| Error::Projection)?;
        if !delivery.checked.report().diagnostics.is_empty() || delivery.named.calls.is_empty()
            || delivery.named.origins.len() != delivery.named.calls.len()
        { return Err(Error::Incomplete); }

        let mut files = BTreeSet::from([file.clone()]);
        for reference in delivery.named.calls.keys() {
            let route = delivery.named.origins.get(reference).ok_or(Error::Incomplete)?;
            let [local, declaration] = route.as_slice() else { return Err(Error::Scope); };
            if local.file != *file || declaration.file == *file { return Err(Error::Scope); }
            files.insert(declaration.file.clone());
        }
        let mut owners = BTreeMap::new();
        let mut actions = BTreeMap::new();
        for path in files {
            let (run, recipe) = if &path == file { (self, manifest) }
                else { *dependencies.get(&path).ok_or(Error::Incomplete)? };
            let other = &run.scope;
            if other.language != scope.language || other.snapshot != scope.snapshot
                || other.group.target != scope.group.target || other.upstream != scope.upstream
                || run.conditions != self.conditions || other.conditions != scope.conditions
                || !other.revisions.contains_key(&path) || run.missing.contains(&path)
            { return Err(Error::Scope); }
            let evidence = run.package.compiler.get(&path).ok_or(Error::Incomplete)?;
            let inv = &evidence.archive().invocation;
            if inv.target != call.target || inv.version != call.version || inv.producer != call.producer {
                return Err(Error::Scope);
            }
            // Bind even equal source bytes to the exact collection (including
            // the native dump) admitted for this file, not just its invocation.
            let pinned = Pinned::open(workspace, &path, recipe, other.language, &inv.producer, &inv.version)
                .map_err(|_| Error::Scope)?;
            let observations = pinned.observations(evidence).map_err(|_| Error::Projection)?;
            // Invocation, report, authenticated collection receipt, native dump and source.
            if observations.len() != 5 { return Err(Error::Incomplete); }
            for expected in observations {
                if !delivery.captures.iter().any(|c| c.object == expected.object
                    && c.bytes == expected.bytes && c.producer == expected.producer
                    && c.version == expected.version && c.facts.is_empty())
                { return Err(Error::Source); }
            }
            let syntax = visible.get(&path).ok_or(Error::Incomplete)?;
            let key = file_key(&path, &syntax.object)?;
            actions.insert(path.clone(), (other.action, run.action.as_slice()));
            if owners.insert(key, (path, run)).is_some() { return Err(Error::Identity); }
        }
        if !host.materials(scope, file, &actions, visible, &delivery) {
            return Err(Error::Scope);
        }
        // Compiler captures can carry mirrored facts over the whole plan.
        // Keep those as raw support only; use actual source ranges for rows.
        let mut support = BTreeMap::<Id, Vec<u8>>::new();
        let mut budget = 128usize << 20;
        for bytes in delivery.captures.iter().map(|c| &c.bytes)
            .chain(owners.values().map(|(_,run)| &run.action))
        {
            if let std::collections::btree_map::Entry::Vacant(slot) = support.entry(Sha256::digest(bytes).into()) {
                let size = bytes.len().checked_mul(owners.len()).ok_or(Error::Limit)?;
                budget = budget.checked_sub(size).ok_or(Error::Limit)?;
                slot.insert(bytes.clone());
            }
        }
        let mut group = Vec::new();
        for source in delivery.captures.into_iter().filter(|c| c.object.0 == "blob" && !c.facts.is_empty()) {
            let (path, run) = owners.remove(&owner(&source)?).ok_or(Error::Scope)?;
            let syntax = visible.get(&path).ok_or(Error::Incomplete)?;
            if syntax.object != source.object || syntax.bytes != source.bytes { return Err(Error::Source); }
            let source_id: Id = Sha256::digest(&source.bytes).into();
            let mut fields = run.fields(&path, vec![source])?;
            for (id, bytes) in &support {
                if *id != source_id && *id != run.scope.action {
                    fields.retain_material(bytes.clone());
                }
            }
            group.push(fields);
        }
        if !owners.is_empty() { return Err(Error::Incomplete); }
        Ok(group)
    }
}
