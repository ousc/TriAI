use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::{Error, read},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::Nat;

/// Shared projection for trusted compiler records. Publication also requires
/// the independently pinned SDK receipt in project_native.
pub fn project(archive: &Archive, source: &str, sidecar: &[u8]) -> Result<Report, Error> {
    crate::flow::project(Language::ArkTs, archive, source, sidecar)
}

#[derive(Deserialize)]
struct Native {
    format: String,
    invocation: [u8; 32],
    input: String,
    sdk: Option<String>,
    calls: Vec<Call>,
    control: Control,
    flow: Flow,
}

#[derive(Deserialize)]
struct Call {
    span: Range<usize>,
    gap: Option<String>,
    declaration: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Control {
    target: Nat,
    file: Nat,
    complete: bool,
    raw: String,
    evidence: Vec<Location>,
    gaps: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Location {
    id: Nat,
    lo: usize,
    hi: usize,
    syntax: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flow {
    target: Nat,
    file: Nat,
    sidecar: [u8; 32],
    complete: bool,
    anchors: Vec<Option<Anchor>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    op: Nat,
    syntax: u32,
    role: Nat,
    proof: Option<Proof>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    kind: String,
    lo: usize,
    hi: usize,
}

// The shared decoder validates the entire record and rejects extra fields.
// This view checks the ETS-specific joins without extending the wire format.
#[derive(Deserialize)]
enum Observation {
    Allocate { object: Nat, origin: Nat, singleton: bool },
    Copy { op: Nat },
    Read { op: Nat },
    Write { op: Nat, unconditional: bool },
    Expression { op: Nat, role: Nat, inputs: Vec<Nat>, pure: bool },
    Input { method: Nat, value: Nat },
    Output { method: Nat, value: Nat },
    Return { site: Nat, slot: Nat },
    Unknown,
}

pub(crate) fn project_native(
    archive: &Archive, source: &str, sidecar: &[u8], native: &[u8],
) -> Result<Report, Error> {
    if sidecar.len() > 32 * 1024 * 1024 || native.len() > 128 * 1024 * 1024 {
        return Err(Error::InvalidBytes);
    }
    let sdk: Native = serde_json::from_slice(native).map_err(|_| Error::InvalidBytes)?;
    let graph = sdk.control;
    let flow = sdk.flow;
    if sdk.format != "triai-arkts-program/1" || sdk.invocation != archive.invocation.fingerprint()
        || sdk.input != format!("sha256:{:x}", Sha256::digest(source.as_bytes()))
        || archive.invocation.sdk != sdk.sdk
        || flow.target != graph.target || flow.file != graph.file || graph.file == graph.target
        || flow.sidecar != <[u8; 32]>::from(Sha256::digest(sidecar))
    {
        return Err(Error::Stale);
    }
    if graph.raw.is_empty() || graph.raw.len() > 32 * 1024 * 1024 || graph.raw.len() % 2 != 0
        || !graph.raw.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || graph.evidence.is_empty() || graph.evidence.len() > 65536
        || flow.anchors.is_empty() || flow.anchors.len() > 262144
    {
        return Err(Error::InvalidBytes);
    }
    let size = graph.raw.len() / 2;
    let mut nodes = BTreeMap::new();
    for loc in graph.evidence {
        if loc.lo >= loc.hi || loc.hi > size || loc.id == graph.file || loc.id == graph.target
            || nodes.insert(loc.id, loc.syntax).is_some()
        {
            return Err(Error::Inconsistent);
        }
    }
    let mut calls = BTreeSet::new();
    for c in sdk.calls {
        if c.gap.is_none() && c.declaration.is_some()
            && !calls.insert((c.span.start, c.span.end))
        {
            return Err(Error::Inconsistent);
        }
    }
    let records = read::<Observation>(Language::ArkTs, archive, source, sidecar)?;
    let missing = records.iter().any(|r| matches!(r.event, Observation::Unknown));
    if records.len() != flow.anchors.len() || flow.complete == missing
        || (flow.complete && (!graph.complete || !graph.gaps.is_empty()))
    {
        return Err(Error::Inconsistent);
    }
    let mut operations = BTreeSet::new();
    let symbols: BTreeSet<_> = archive.report.symbols.iter()
        .map(|s| (s.span.start, s.span.end)).collect();
    let mut objects = BTreeSet::new();
    let mut parameters = BTreeSet::new();
    let mut sites = BTreeSet::new();
    let mut slots = BTreeSet::new();
    for (record, anchor) in records.into_iter().zip(flow.anchors) {
        use Observation::*;
        let range = record.span;
        if range.is_empty() && !matches!(record.event, Unknown) {
            return Err(Error::InvalidSpan);
        }
        let proof = match &record.event {
            Unknown if anchor.is_none() => continue,
            Input { method, value } if anchor.is_none() && method != value
                && parameters.insert(value.clone())
                && symbols.contains(&(range.start, range.end)) => continue,
            Return { site, slot } if anchor.is_none()
                && calls.remove(&(range.start, range.end))
                && sites.insert(site.clone()) && slots.insert(slot.clone()) => continue,
            Allocate { object, origin, singleton } if object != origin && objects.insert(object.clone()) =>
                singleton.then_some("singleton"),
            Output { method, value } if method != value => None,
            Copy { op } | Read { op } if anchor.as_ref().is_some_and(|a| a.op == *op) => None,
            Write { op, unconditional } if anchor.as_ref().is_some_and(|a| a.op == *op) =>
                unconditional.then_some("unconditional"),
            Expression { op, role, inputs, pure: true } if inputs.len() == 2
                && !inputs.contains(op) && anchor.as_ref().is_some_and(|a| a.op == *op && a.role == *role) =>
                Some("pure"),
            _ => return Err(Error::Inconsistent),
        };
        let anchor = anchor.ok_or(Error::Inconsistent)?;
        if nodes.get(&anchor.op) != Some(&Some(anchor.syntax)) || !operations.insert(anchor.op)
            || anchor.proof.as_ref().map(|p| p.kind.as_str()) != proof
            || anchor.proof.is_some_and(|p| p.lo >= p.hi || p.hi > size)
        {
            return Err(Error::Inconsistent);
        }
    }
    if !sites.is_disjoint(&slots) || !parameters.is_disjoint(&slots)
        || flow.complete && !calls.is_empty()
    {
        return Err(Error::Inconsistent);
    }
    project(archive, source, sidecar)
}
