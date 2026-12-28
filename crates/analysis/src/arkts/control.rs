use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::Error,
};
use triai_core::package::Nat;

pub fn project(
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
    target: Nat,
    file: Nat,
) -> Result<Report, Error> {
    crate::control::project(Language::ArkTs, archive, source, sidecar, target, file)
}

// Only the control portion is consumed here. Other SDK observations in the
// authenticated native report include modules, identifiers and calls.
#[derive(serde::Deserialize)]
struct Native {
    format: String,
    invocation: [u8; 32],
    input: String,
    sdk: Option<String>,
    control: Graph,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Graph {
    target: Nat,
    file: Nat,
    sidecar: [u8; 32],
    complete: bool,
    raw: String,
    evidence: Vec<Location>,
    gaps: Vec<Gap>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    id: Nat,
    lo: usize,
    hi: usize,
    syntax: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Gap {
    id: Nat,
    reason: String,
}

/// This is the publication path: Pinned authenticates both the collection
/// (including the actual lowered graph) and the sidecar/local dictionary.
pub(crate) fn project_native(
    archive: &Archive, source: &str, sidecar: &[u8], native: &[u8], target: Nat, file: Nat,
) -> Result<Report, Error> {
    use sha2::{Digest, Sha256};
    use std::collections::{BTreeMap, BTreeSet};

    if sidecar.len() > 32 * 1024 * 1024 || native.len() > 128 * 1024 * 1024 {
        return Err(Error::InvalidBytes);
    }
    let sdk: Native = serde_json::from_slice(native).map_err(|_| Error::InvalidBytes)?;
    let graph = sdk.control;
    if sdk.format != "triai-arkts-program/1" || sdk.invocation != archive.invocation.fingerprint()
        || sdk.input != format!("sha256:{:x}", Sha256::digest(source.as_bytes()))
        || archive.invocation.sdk != sdk.sdk
        || graph.target != target || graph.file != file || file == target
        || graph.sidecar != <[u8; 32]>::from(Sha256::digest(sidecar)) {
        return Err(Error::Stale);
    }
    if graph.raw.is_empty() || graph.raw.len() > 32 * 1024 * 1024 || graph.raw.len() % 2 != 0
        || !graph.raw.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || graph.evidence.is_empty() || graph.evidence.len() > 65536 {
        return Err(Error::InvalidBytes);
    }
    let mut locations = BTreeMap::new();
    for location in graph.evidence {
        if location.lo >= location.hi || location.hi > graph.raw.len() / 2
            || location.id == target || location.id == file
            || locations.insert(location.id, location.syntax).is_some() {
            return Err(Error::Inconsistent);
        }
    }
    let mut suspended = BTreeSet::new();
    for record in graph.gaps {
        if graph.complete || record.reason != "async" || !suspended.insert(record.id) {
            return Err(Error::Inconsistent);
        }
    }
    let mut out = project(archive, source, sidecar, target, file)?;
    let mut roles = BTreeMap::new();
    let mut falling = BTreeSet::new();
    let mut adjacent = BTreeSet::new();
    let mut spans = BTreeMap::new();
    let mut exit = None;
    for ((table, args), range) in &out.facts {
        match table.as_str() {
            "rangeAt" => { spans.insert(args[0].clone(), range.clone()); }
            "tokenRole" => { roles.insert(args[0].clone(), args[1].clone()); }
            "fallsThrough" => { falling.insert(args[0].clone()); }
            "adjacentStmt" => { adjacent.insert(args[0].clone()); }
            "exitOf" => { exit = Some(args[1].clone()); }
            _ => {}
        }
        if matches!(table.as_str(), "adjacentStmt" | "branchArm" | "jumpTo" | "raises" | "handler")
            && suspended.contains(&args[0]) {
            return Err(Error::Inconsistent);
        }
    }
    let exit = exit.ok_or(Error::Inconsistent)?;
    if !roles.keys().eq(locations.keys()) || !spans.keys().eq(locations.keys()) {
        return Err(Error::Inconsistent);
    }
    for (op, role) in &roles {
        let range = &spans[op];
        if falling.contains(role) != adjacent.contains(op)
            || locations[op].is_none() != (*op == exit)
            || (*op == exit && (!range.is_empty() || range.start != source.len()))
            || (*op != exit && range.is_empty()) {
            return Err(Error::Inconsistent);
        }
    }
    let mut gaps = BTreeSet::new();
    for id in suspended {
        let span = spans.get(&id).ok_or(Error::Inconsistent)?;
        gaps.insert((span.start, span.end));
    }
    let actual: BTreeSet<_> = out.diagnostics.iter().skip(archive.gaps.len())
        .map(|d| (d.span.start, d.span.end)).collect();
    if gaps != actual { return Err(Error::Inconsistent); }
    // R23 has a negative path premise. Missing continuations must never
    // establish post-dominance through an artificially truncated graph.
    if !graph.complete {
        out.facts.retain(|((name, _), _)| name != "exitOf");
        crate::projection::gap(&mut out, &(0..source.len()), "incomplete ETS control graph");
    }
    Ok(out)
}
