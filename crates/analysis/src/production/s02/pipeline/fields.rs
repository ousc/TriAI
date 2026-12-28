//! Independent language observations only. A model proposal, an S02 Pending
//! and an incremental summary are deliberately not inputs to this module.
use super::{Collected, ID, plugin};
use crate::{
    compiler::{Archive, delivery::{Kind, Pinned, Sidecar}},
    contract::{self, Language, Owner},
    production::{
        admission::Admission, archive::{self, Materials}, coverage, lifecycle,
        observation::{Claim, Condition, Honey, Id, Observation, Producer, Proposition, Read, Record, Status},
        registry::{Registry, Target},
    },
    publish::{Capture, Key, Value},
    workspace::{capture::{Capture as Workspace, File}, manifest::Manifest},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use triai_core::{
    incremental::Footprint, interpreter::Evaluator, package::{History, Nat, Package, Row, identity_key},
    plan::Plan,
};

fn relations() -> Vec<String> { (7..=28).map(|n| format!("R{n:02}")).collect() }

pub(super) fn tables() -> BTreeSet<String> {
    let names = relations();
    let Ok(reads) = Footprint::from_atoms(names.iter().map(String::as_str)) else {
        return BTreeSet::new();
    };
    reads.tables().iter().filter(|name| contract::owner(name) == Some(Owner::Language))
        .map(|s| s.to_string()).collect()
}

#[derive(Debug)]
pub enum Error {
    Scope, Incomplete, Projection, Identity, Source, Admission, Limit, Query,
}

pub struct Source<'a> {
    pub workspace: &'a Workspace,
    pub manifest: &'a Manifest,
    pub file: &'a File,
}

pub struct Fields {
    input: Id,
    action: Id,
    environment: Target,
    target: Key,
    unit: Key,
    platform: String,
    conditions: Vec<Condition>,
    file: Key,
    blob: Key,
    revision: String,
    snapshot: String,
    support: BTreeMap<Id, Vec<u8>>,
    source: Capture,
}

struct Lexical<'a>(&'a contract::Report);
impl contract::Analyzer for Lexical<'_> {
    fn analyze(&self, _: &contract::Input<'_>) -> contract::Report {
        contract::Report {
            facts: self.0.facts.clone(), covered: self.0.covered.clone(),
            diagnostics: self.0.diagnostics.clone(),
        }
    }
}

impl Collected {
    /// The dictionary is the independent host crosswalk, not an SDK assignment.
    /// Lexical declarations, references and parent scopes do not close lookup.
    pub fn lexical_fields(
        &self, source: Source<'_>, dictionary: &BTreeMap<Nat, Key>,
        authorize: impl FnOnce(&Self, &File, &BTreeMap<Nat, Key>) -> bool,
    ) -> Result<Fields, Error> {
        let file = source.file;
        let syntax = self.package.syntax.get(file).ok_or(Error::Incomplete)?;
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let call = &accepted.archive().invocation;
        let bytes = source.workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Source)?;
        if !authorize(self, file, dictionary) || self.missing.contains(file)
            || dictionary.values().collect::<BTreeSet<_>>().len() != dictionary.len()
        { return Err(Error::Scope); }
        let pinned = Pinned::open(source.workspace, file, source.manifest,
            self.scope.language, &call.producer, &call.version).map_err(|_| Error::Scope)?;
        let checked = contract::Input {
            workspace: source.workspace.snapshot(), slot: file.slot.as_deref(),
            target: &call.target, language: self.scope.language, path: &file.path, bytes,
            producer: &call.producer, version: &call.version,
        }.run(&Lexical(&syntax.lexical)).map_err(|_| Error::Projection)?;
        let capture = Capture::language(&checked, &self.scope.snapshot, &call.target,
            bytes.to_vec(), dictionary).map_err(|_| Error::Identity)?;
        let mut records = pinned.observations(accepted).map_err(|_| Error::Projection)?;
        records.push(capture);
        let mut fields = self.fields(file, records)?;
        let crosswalk = serde_json::to_vec(&(
            "s02/lexical/1", self.package.fingerprint, call.fingerprint(),
            dictionary.iter().collect::<Vec<_>>(),
        )).map_err(|_| Error::Identity)?;
        fields.support.insert(Sha256::digest(&crosswalk).into(), crosswalk);
        if dictionary.get(&syntax.file) != Some(&fields.file) { return Err(Error::Identity); }
        Ok(fields)
    }

    /// Re-project the actual authenticated sidecar and dictionary. Retain the
    /// collection receipt, native report, normalized export and sidecar bytes.
    pub fn native_fields(
        &self, source: Source<'_>, sidecar: Sidecar<'_>, grammar: Option<tree_sitter::Language>,
        authorize: impl FnOnce(&Archive, &Sidecar<'_>) -> bool,
    ) -> Result<Fields, Error> {
        let file = source.file;
        if self.missing.contains(file)
            || sidecar.dictionary.values().collect::<BTreeSet<_>>().len() != sidecar.dictionary.len()
        { return Err(Error::Incomplete); }
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let call = &accepted.archive().invocation;
        let mut pinned = Pinned::open(source.workspace, file, source.manifest,
            self.scope.language, &call.producer, &call.version).map_err(|_| Error::Scope)?;
        if self.scope.language == Language::ArkTs && matches!(&sidecar.kind, Kind::Imports) {
            pinned = pinned.with_arkts(grammar.ok_or(Error::Incomplete)?).map_err(|_| Error::Scope)?;
        }
        let control = matches!(&sidecar.kind, Kind::Control { .. });
        let delivery = pinned.project(accepted, sidecar, authorize).map_err(|_| Error::Projection)?;
        if !delivery.checked.report().diagnostics.is_empty() { return Err(Error::Incomplete); }
        if control { return self.control_fields(file, delivery.captures); }
        self.fields(file, delivery.captures)
    }

    // The control projector has verified a single synthetic exit. Its three
    // facts share one empty anchor. No other producer can use that anchor.
    pub(super) fn control_fields(&self, file: &File, captures: Vec<Capture>) -> Result<Fields, Error> {
        let fields = self.collect_fields(file, captures)?;
        let mut empty = fields.source.facts.iter().filter(|f| f.span.is_empty());
        if let Some(first) = empty.next() {
            let mut anchors = BTreeMap::new();
            for fact in std::iter::once(first).chain(empty) {
                if fact.span != first.span || anchors.insert(fact.name.as_str(), fact.values.as_slice()).is_some() {
                    return Err(Error::Source);
                }
            }
            let Some([Value::Id(_), Value::Id(exit)]) = anchors.get("exitOf").copied()
                else { return Err(Error::Source); };
            if anchors.len() != 3 || fields.support.len() < 2
                || !matches!(anchors.get("rangeAt").copied(),
                    Some([Value::Id(op), Value::Id(file), Value::Scalar(lo), Value::Scalar(hi)])
                        if op == exit && file == &fields.file && lo == hi
                            && *lo == Nat::from(first.span.start as u64))
                || !matches!(anchors.get("tokenRole").copied(),
                    Some([Value::Id(op), _]) if op == exit)
            { return Err(Error::Source); }
        }
        Ok(fields)
    }

    pub(super) fn fields(&self, file: &File, captures: Vec<Capture>) -> Result<Fields, Error> {
        let fields = self.collect_fields(file, captures)?;
        if fields.source.facts.iter().any(|f| f.span.is_empty()) { return Err(Error::Source); }
        Ok(fields)
    }

    fn collect_fields(&self, file: &File, captures: Vec<Capture>) -> Result<Fields, Error> {
        let scope = &self.scope;
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let call = &accepted.archive().invocation;
        let mut support = BTreeMap::from([(scope.action, self.action.clone())]);
        let mut source = None;
        for capture in captures {
            let id: Id = Sha256::digest(&capture.bytes).into();
            if capture.object.0 == "blob" {
                if id != call.source_digest { return Err(Error::Source); }
                if !capture.facts.is_empty() && source.replace(capture).is_some() {
                    return Err(Error::Projection);
                }
            } else {
                support.insert(id, capture.bytes);
            }
        }
        let source = source.ok_or(Error::Incomplete)?;
        let tag = serde_json::to_string(&(&file.slot, &file.path)).map_err(|_| Error::Identity)?;
        let target = &scope.group.target;
        Ok(Fields {
            target: ("target".into(), identity_key(&[&scope.snapshot, &target.platform, &target.name])),
            unit: ("unit".into(), identity_key(&[&scope.snapshot, &target.name, &self.order.to_string()])),
            platform: target.platform.clone(), conditions: self.conditions.clone(),
            file: ("file".into(), identity_key(&[&tag, &source.object.1])),
            blob: source.object.clone(), input: scope.upstream, action: scope.action,
            revision: scope.revisions.get(file).ok_or(Error::Source)?.clone(),
            environment: self.environment.clone(), snapshot: scope.snapshot.clone(), source, support,
        })
    }
}

pub struct Contribution {
    fields: Fields,
    base: Arc<Package>,
    rows: Vec<(Row, Observation)>,
    target: Nat,
    file: Nat,
}

impl super::intake::Batch {
    /// Require a delivery for every source of every action, including repeated
    /// compilation of the same path. This checks provenance, not completeness
    /// of a compiler's knowledge about each file.
    pub fn covers_sources(&self, workspace: &Workspace, fields: &[Fields]) -> bool {
        if !self.gaps.is_empty() || fields.is_empty() { return false; }
        let snapshot = workspace.snapshot().fingerprint();
        let mut expected = BTreeSet::new();
        for (group, units) in &self.collected {
            for (order, unit) in units {
                let scope = unit.scope();
                if &scope.group != group || unit.order != *order || scope.upstream != self.input
                    || scope.snapshot != snapshot || !unit.recollect().is_empty()
                    || scope.revisions.is_empty()
                { return false; }
                for file in scope.revisions.keys() {
                    let Some(bytes) = workspace.source(file.slot.as_deref(), &file.path) else {
                        return false;
                    };
                    let Ok(tag) = serde_json::to_string(&(&file.slot, &file.path)) else {
                        return false;
                    };
                    let blob = identity_key(&[format!("{:x}", Sha256::digest(bytes))]);
                    let key = identity_key(&[&tag, &blob]);
                    expected.insert((scope.action, key));
                }
            }
        }
        fields.iter().all(|f| f.input == self.input && f.snapshot == snapshot && f.file.0 == "file")
            && fields.iter().map(|f| (f.action, f.file.1.clone())).collect::<BTreeSet<_>>() == expected
    }
}

impl Fields {
    pub(super) fn retain_material(&mut self, bytes: Vec<u8>) {
        self.support.insert(Sha256::digest(&bytes).into(), bytes);
    }

    pub(crate) fn input(&self) -> Id { self.input }
    pub(crate) fn environment(&self) -> &Target { &self.environment }

    /// Include these keys in the host's joint allocation before numbering
    /// any scene. Never shift S01 IDs after its reports were generated.
    pub fn keys(&self) -> BTreeSet<Key> {
        let mut keys = BTreeSet::from([
            self.file.clone(), self.blob.clone(), self.target.clone(), self.unit.clone()
        ]);
        for fact in &self.source.facts {
            for value in &fact.values {
                if let Value::Id(key) = value { keys.insert(key.clone()); }
            }
        }
        keys
    }

    pub fn bind(self, history: &History, base: &Package) -> Result<Contribution, Error> {
        Contribution::bind_group(vec![self], history, base)?.pop().ok_or(Error::Incomplete)
    }

    fn attach(self, base: Arc<Package>, dictionary: &BTreeMap<Key, Nat>,
        inventory: &BTreeSet<(Nat,Nat)>, tables: &BTreeSet<String>) -> Result<Contribution, Error>
    {
        let id = |key: &Key| dictionary.get(key).cloned().ok_or(Error::Identity);
        let target = id(&self.target)?;
        let file = id(&self.file)?;
        let blob = id(&self.blob)?;
        let unit = id(&self.unit)?;
        if base.rows.binary_search(&("targetUnit".into(), vec![target.clone(), unit.clone()])).is_err()
            || base.rows.binary_search(&("memberOf".into(), vec![unit, file.clone()])).is_err()
        { return Err(Error::Scope); }
        if !inventory.contains(&(file.clone(), blob)) { return Err(Error::Scope); }
        let mut rows = Vec::new();
        let source: Id = Sha256::digest(&self.source.bytes).into();
        let mut seen = BTreeSet::new();
        for fact in &self.source.facts {
            if !tables.contains(&fact.name) { continue; }
            if self.source.bytes.get(fact.span.clone()).is_none() {
                return Err(Error::Source);
            }
            let values = fact.values.iter().map(|value| match value {
                Value::Id(key) => id(key),
                Value::Scalar(n) => Ok(n.clone()),
            }).collect::<Result<Vec<_>,_>>()?;
            let start = fact.span.start as u64;
            let end = fact.span.end as u64;
            match fact.name.as_str() {
                "rangeAt" if values.get(1) != Some(&file)
                    || values.get(2) != Some(&Nat::from(start))
                    || values.get(3) != Some(&Nat::from(end)) => return Err(Error::Source),
                "scopeFile" if values.get(1) != Some(&file) => return Err(Error::Scope),
                _ => (),
            }
            let mut positive = Vec::new();
            if start != end {
                positive.push(Honey::Source {
                    revision: self.revision.clone(), object: source, start, end,
                });
            }
            positive.extend(self.support.keys().map(|&archive| Honey::Report {
                archive, scope: if archive == self.action { "compile" } else { "frontend" }.into(),
            }));
            let observation = Observation::new(Record {
                producer: Producer {scene: "S02".into(), version: "1.0.0".into(),
                    rule: "project".into(), rule_version: "1".into()},
                claim: Claim {
                    input: self.input, context: self.snapshot.clone(), target: self.platform.clone(),
                    conditions: self.conditions.clone(),
                    proposition: Proposition::Observation, predicate: fact.name.clone(),
                    arguments: values.iter().map(ToString::to_string).collect(),
                },
                positive, negative: vec![], premises: vec![], missing: vec![],
                status: Status::Observed,
                reads: self.support.keys().copied().chain([source])
                    .map(|object| Read::Point { object }).collect(),
            }).map_err(|_| Error::Source)?;
            if seen.insert(observation.id()) {
                rows.push(((fact.name.clone(), values), observation));
            }
        }
        if rows.is_empty() { return Err(Error::Incomplete); }
        Ok(Contribution {fields: self, base, rows, target, file})
    }
}

impl Contribution {
    pub fn bind_group(fields: Vec<Fields>, history: &History, base: &Package) -> Result<Vec<Contribution>, Error> {
        let first = fields.first().ok_or(Error::Incomplete)?;
        if fields.iter().any(|f| f.input != first.input || f.snapshot != first.snapshot
            || f.platform != first.platform || f.conditions != first.conditions)
        {
            return Err(Error::Scope);
        }
        let identities = history.allocate(base.dictionary.iter()
            .map(|(_,k,v)| (k.clone(),v.clone())).chain(fields.iter().flat_map(Fields::keys)))
            .map_err(|_| Error::Identity)?;
        let dictionary: BTreeMap<_,_> = identities.iter()
            .map(|(n,k,v)| ((k.clone(),v.clone()),n.clone())).collect();
        if base.dictionary.iter().any(|(n,k,v)| dictionary.get(&(k.clone(),v.clone())) != Some(n)) {
            return Err(Error::Identity);
        }
        let inventory = base.rows.iter().filter(|(name,_)| name == "fileIn")
            .filter_map(|(_,args)| Some((args.get(1)?.clone(), args.get(3)?.clone()))).collect();
        let mut extended = base.clone();
        extended.ids.extend(identities.iter().map(|(id,_,_)| id.clone()));
        extended.ids.sort_unstable();
        extended.ids.dedup();
        extended.dictionary = identities;
        let shared = Arc::new(extended);
        let tables = tables();
        fields.into_iter().map(|f| f.attach(shared.clone(), &dictionary, &inventory, &tables)).collect()
    }

    pub fn observations(&self) -> impl Iterator<Item=(&Row,&Observation)> {
        self.rows.iter().map(|(row, obs)| (row, obs))
    }

    pub fn materials(&self) -> Materials<'_> {
        let mut material: Materials<'_> = self.fields.support.iter()
            .map(|(&id,b)| (id,b.as_slice())).collect();
        let source = &self.fields.source.bytes;
        material.insert(Sha256::digest(source).into(), source);
        material
    }

    /// Produce only a detached contribution over an independently admitted
    /// S01 package. Recheck the whole package after adding each proof group.
    /// No coverage certificate, rule answer or scene-wide success is emitted.
    pub fn admit(
        &self, registry: &Registry, history: &History, gate: &Admission<'_>, implementation: Id,
        budget: usize,
    ) -> Result<(Package, lifecycle::Run), Error> {
        Self::admit_group(std::slice::from_ref(self), registry, history, gate, implementation, budget)
    }

    pub fn admit_group(
        items: &[Contribution], registry: &Registry, history: &History, gate: &Admission<'_>,
        implementation: Id, budget: usize,
    ) -> Result<(Package, lifecycle::Run), Error> {
        let first = items.first().ok_or(Error::Incomplete)?;
        let f = &first.fields;
        let contract = plugin();
        if gate.input != f.input || implementation == [0;32] { return Err(Error::Scope); }
        for item in items {
            let other = &item.fields;
            if other.input != f.input || other.snapshot != f.snapshot
                || other.platform != f.platform || other.conditions != f.conditions
                || (!Arc::ptr_eq(&item.base, &first.base) && item.base != first.base)
                || registry.resolve(ID, &other.environment).ok() != Some(&contract)
            { return Err(Error::Scope); }
        }
        let preview = |package: &Package| {
            let bytes = serde_json::to_vec(package).map_err(|_| Error::Source)?;
            gate.preview(history, &bytes).map_err(|_| Error::Admission)
        };
        let mut package = preview(&first.base)?;
        let plan = Plan::embedded().map_err(|_| Error::Query)?;
        let evaluator = Evaluator::new(&plan, &package.ids, &package.rows, budget)
            .map_err(|_| Error::Query)?;
        let mut checked = BTreeSet::new();
        for item in items {
            let pair = [item.target.clone(), item.file.clone()];
            if checked.insert(pair.clone())
                && !evaluator.member("R05", &pair).map_err(|_| Error::Query)?
            { return Err(Error::Scope); }
        }
        drop(evaluator);
        let mut coverage = coverage::Coverage::new(ID, f.input, f.input, coverage::Scope::Open);
        let mut reports = BTreeMap::new();
        let mut remaining = 128usize << 20;
        for (row, _) in items.iter().flat_map(|i| &i.rows) {
            package.rows.push(row.clone());
            package.ids.extend(row.1.iter().cloned());
        }
        package.rows.sort_unstable();
        package.rows.dedup();
        package.ids.sort_unstable();
        package.ids.dedup();
        let mut seen = BTreeSet::new();
        for item in items {
            coverage.scan(item.fields.action, coverage::Scan::Success).map_err(|_| Error::Admission)?;
            let materials = item.materials();
            for (row, node) in &item.rows {
                if !seen.insert((row, node.id())) { continue; }
                let proof = archive::Report::build(row.clone(), node.id(), std::slice::from_ref(node),
                    &materials, gate).map_err(|_| Error::Admission)?;
                remaining = remaining.checked_sub(proof.bytes().len()).ok_or(Error::Limit)?;
                let support = archive::replay(proof.source(), proof.bytes(), gate)
                    .map_err(|_| Error::Admission)?;
                coverage.accept(f.input, &support).map_err(|_| Error::Admission)?;
                if reports.insert(proof.source().clone(), proof.bytes().to_vec()).is_some() {
                    return Err(Error::Admission);
                }
                proof.attach(&mut package).map_err(|_| Error::Admission)?;
            }
        }
        let rules = contract.rules.iter().map(|r| (r.clone(), "1".to_owned())).collect();
        let pin = lifecycle::Pin {contract, implementation, rules};
        Ok((preview(&package)?, lifecycle::Run {pin, coverage, reports, conflicts: vec![]}))
    }
}
