//! Producer-local invalidation over an immutable capture. The syntax producer
//! records potential declaration lookups only. It never certifies a semantic
//! match. A refreshed producer's entire old contribution is replaced.
use super::{Baseline, Failure, Producer, Source, Unit, check};
use crate::{
    publish::{self, Fact, Value},
    refresh::{Address, Footprint, Pattern, Search, Subscribers},
    workspace::capture::Capture,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    incremental::{Patch, impact::{Input, Manifest}},
    package::{Nat, Package, Source as Evidence},
};

/// Scope is exactly this builder's branch and its approved mounts. Syntax
/// alone cannot prove a narrower receiver, language boundary or guard.
pub(super) fn syntax(source: &Source<'_>, facts: &[Fact]) -> Result<Footprint, Failure> {
    let mut declarations = BTreeSet::new();
    let mut names = BTreeSet::new();
    for fact in facts.iter().filter(|f| f.name == "rangeAt") {
        let Some(Value::Id((kind, key))) = fact.values.first() else { return Err(Failure::Build) };
        if kind != "occurrence" { return Err(Failure::Build); }
        let [path, blob, local]: [String; 3] = serde_json::from_str(key).map_err(|_| Failure::Build)?;
        let [_, start, end, role, _]: [String; 5] = serde_json::from_str(&local).map_err(|_| Failure::Build)?;
        if path != source.unit.id || blob != source.blob.1
            || start != fact.span.start.to_string() || end != fact.span.end.to_string()
        { return Err(Failure::Build); }
        let bytes = source.bytes.get(fact.span.clone()).filter(|b| !b.is_empty()).ok_or(Failure::Build)?;
        match role.as_str() {
            "decl" => { declarations.insert(bytes); }
            "ref" => { names.insert(bytes); }
            "call" => {}
            _ => return Err(Failure::Build),
        }
    }
    // Reserved local domain for conservative lexical lookup. These labels
    // are not dictionary IDs and never enter the published relation tables.
    let zero = Nat::default();
    Ok(Footprint {
        reads: names.into_iter().map(|name| Search {
            domain: zero.clone(), namespace: zero.clone(), receiver: None,
            pattern: Pattern::Exact(name.to_vec()), order: Vec::new(), conditions: BTreeSet::new(),
        }).collect(),
        exports: declarations.into_iter().map(|name| Address {
            domain: zero.clone(), scope: zero.clone(), namespace: zero.clone(),
            receiver: None, name: name.to_vec(), conditions: BTreeSet::new(),
        }).collect(),
    })
}

pub(super) fn context(capture: &Capture) -> Result<String, Failure> {
    let inputs = capture.snapshot().inputs();
    // Adapter version includes the grammar pin for the built-in Languages.
    // The workspace producer, coverage and selection are distinct inputs.
    let context = serde_json::to_vec(&(
        &inputs.workspace, &inputs.root, &inputs.producer, &inputs.coverage,
        &inputs.dependencies, &inputs.configuration,
    )).map_err(|_| Failure::Invalid)?;
    Ok(format!("{:x}", Sha256::digest(context)))
}

pub(super) fn fingerprint(
    producer: &dyn Producer, source: &Source<'_>, version: &str, manifest: &mut Manifest,
) -> Result<(), Failure> {
    if let Some(extra) = producer.analysis_inputs(source)? {
        if extra.bytes != <[u8; 32]>::from(Sha256::digest(source.bytes))
            || extra.grammar.trim().is_empty() || extra.compiler.trim().is_empty()
        { return Err(Failure::Invalid); }
        let encoded = serde_json::to_vec(&(
            version, extra.bytes, extra.grammar, extra.compiler, extra.options, extra.dependencies,
        )).map_err(|_| Failure::Invalid)?;
        manifest.insert((Input::Applicability, "analysis".into()), format!("{:x}", Sha256::digest(encoded)));
    }
    Ok(())
}

pub(super) type Traces = BTreeMap<String, Footprint>;

pub(super) fn refresh(
    producer: &mut dyn Producer,
    capture: &Capture,
    units: &[Unit],
    outputs: &mut [publish::Capture],
    baseline: Option<&Baseline>,
    mut pending: BTreeSet<String>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Traces, BTreeSet<String>), Failure> {
    let positions: BTreeMap<_, _> = units.iter().enumerate().map(|(i, u)| (u.id.as_str(), i)).collect();
    let empty = Traces::new();
    let old = baseline.map_or(&empty, |b| &b.traces);
    let subscribers = Subscribers::new(old);
    let mut current = Traces::new();
    let mut refreshed = BTreeSet::new();
    let mut propagated = BTreeSet::new();
    for unit in units {
        if !old.contains_key(&unit.id) { pending.insert(unit.id.clone()); }
    }
    // All invocations see the same full frozen inputs, not their predecessor's
    // provisional facts. Each consumer needs at most one rerun in this pass.
    while let Some(id) = pending.pop_first() {
        check(cancelled)?;
        if !refreshed.insert(id.clone()) { continue; }
        let mut changed = BTreeSet::new();
        if let Some(previous) = old.get(&id) {
            changed.extend(previous.exports.iter().cloned());
        }
        if let Some(&index) = positions.get(id.as_str()) {
            let out = &mut outputs[index];
            let source = Source {
                unit: &units[index], capture, blob: out.object.clone(), bytes: &out.bytes,
            };
            let facts = producer.facts(source.clone(), cancelled)?;
            check(cancelled)?;
            let trace = producer.footprint(&source, &facts)?;
            if !trace.valid() { return Err(Failure::Invalid); }
            changed.extend(trace.exports.iter().cloned());
            current.insert(id, trace);
            out.facts = facts;
        }
        // Deletion runs this same path with only the old side. A matching
        // name can keep its spelling while its provider or contract changes.
        changed.retain(|address| propagated.insert(address.clone()));
        subscribers.invalidate(&changed, &mut pending, || check(cancelled))?;
    }
    for (unit, out) in units.iter().zip(outputs) {
        if refreshed.contains(&unit.id) { continue; }
        check(cancelled)?;
        out.facts = baseline.and_then(|b| b.facts.get(&unit.id)).ok_or(Failure::Build)?.clone();
        current.insert(unit.id.clone(), old.get(&unit.id).ok_or(Failure::Build)?.clone());
    }
    Ok((current, refreshed))
}

/// Detached change inventory; never evidence that this candidate was promoted.
/// A cold build reports the full insert set with no comparable base release.
#[derive(Debug)]
pub struct Delta {
    pub base: Option<String>,
    pub recomputed: BTreeSet<String>,
    pub withdrawn: BTreeSet<String>,
    pub removed_sources: Vec<Evidence>,
    pub added_sources: Vec<Evidence>,
    pub patch: Patch,
}

pub(super) fn delta(
    previous: Option<&Baseline>, package: &Package, traces: &Traces, mut recomputed: BTreeSet<String>,
) -> Result<Delta, Failure> {
    let old: BTreeSet<_> = previous.into_iter().flat_map(|b| &b.sources).collect();
    let new: BTreeSet<_> = package.sources.iter().collect();
    let before: BTreeSet<_> = old.iter().map(|s| &s.0).collect();
    let after: BTreeSet<_> = new.iter().map(|s| &s.0).collect();
    if !after.iter().copied().eq(package.rows.iter()) { return Err(Failure::Build); }
    let withdrawn = previous.into_iter().flat_map(|b| b.traces.keys())
        .filter(|id| !traces.contains_key(*id)).cloned().collect();
    recomputed.retain(|id| traces.contains_key(id));
    Ok(Delta {
        base: previous.map(|b| b.release.clone()), recomputed, withdrawn,
        removed_sources: old.difference(&new).copied().cloned().collect(),
        added_sources: new.difference(&old).copied().cloned().collect(),
        patch: Patch {
            ids: package.ids.clone(), remove: before.difference(&after).copied().cloned().collect(),
            insert: after.difference(&before).copied().cloned().collect(),
        },
    })
}
