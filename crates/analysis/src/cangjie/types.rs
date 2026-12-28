//! Cangjie compiler type events. Dispatch authenticates the original compiler
//! collection, sidecar and identity dictionary separately. The symbol-table
//! dump alone has no resolved types. Never decode a type from its spelling.
use crate::{
    compiler::{Archive, Invocation, delivery::{self, Kind, Observed, Pinned, Sidecar}},
    contract::{Language, Report},
    projection::{Error, begin, gap, read},
    publish::Key,
    types::{TypeEvent, checked::{self, Anchors, Events, span}},
};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::Nat;

fn anchors(archive: &Archive, records: &Events, source: &str) -> Result<Anchors, Error> {
    let mut a = Anchors::default();
    for symbol in &archive.report.symbols {
        let pos = (symbol.span.start, symbol.span.end);
        if symbol.resolved_type.as_deref().is_some_and(|s| !s.trim().is_empty() && !s.contains('\0')) {
            if !a.resolved.insert(pos) { a.unresolved.insert(pos); }
        } else {
            a.unresolved.insert(pos);
        }
    }
    for r in records {
        if source.get(r.span.clone()).is_none_or(|v| v.trim().is_empty()) {
            return Err(Error::InvalidSpan);
        }
        if matches!(r.event, TypeEvent::Unresolved) { a.unresolved.insert(span(r)); }
    }
    a.resolved.retain(|p| !a.unresolved.contains(p));
    let mut by_id = BTreeMap::new();
    let mut by_position = BTreeMap::new();
    let mut blocked = BTreeSet::new();
    for r in records {
        let pos = span(r);
        let id = match &r.event {
            TypeEvent::Declaration { id, .. } | TypeEvent::Variable(id) => id,
            _ => continue,
        };
        if a.unresolved.contains(&pos) {
            blocked.insert(id.clone());
            continue;
        }
        if by_id.insert(id, pos).is_some_and(|old| old != pos) { return Err(Error::Inconsistent); }
        if a.resolved.contains(&pos) && by_position.insert(pos, id).is_some_and(|old| old != id) {
            return Err(Error::Inconsistent);
        }
        match &r.event {
            TypeEvent::Declaration { sealed, .. } if a.resolved.contains(&pos) => {
                if a.declarations.insert(id.clone(), *sealed).is_some_and(|old| old != *sealed) {
                    return Err(Error::Inconsistent);
                }
            }
            TypeEvent::Variable(_) => {
                a.variables.insert(id.clone());
                if a.resolved.contains(&pos) { a.named.insert(id.clone()); }
            }
            _ => {}
        }
    }
    for id in blocked {
        a.declarations.remove(&id);
        a.variables.remove(&id);
        a.named.remove(&id);
    }
    Ok(a)
}

pub fn project(archive: &Archive, source: &str, sidecar: &[u8]) -> Result<Report, Error> {
    let records = read::<TypeEvent>(Language::Cangjie, archive, source, sidecar)?;
    let mut out = begin(archive);
    let a = anchors(archive, &records, source)?;
    if a.resolved.is_empty() || records.is_empty() {
        gap(&mut out, &(0..source.len()), "Cangjie resolved type export unavailable");
        return Ok(out);
    }
    checked::project(&a, &records, &mut out)?;
    Ok(out)
}

#[derive(serde::Deserialize)]
struct Collection {
    format: String,
    invocation: [u8; 32],
    frontend_sha256: String,
    debug_types: Option<DebugTypes>,
    semantic_types: Option<SemanticTypes>,
}

#[derive(serde::Deserialize)]
struct SemanticTypes {
    sidecar: [u8; 32],
    keys: [u8; 32],
}

#[derive(serde::Deserialize)]
struct DebugTypes {
    sha256: String,
    sidecar: [u8; 32],
    keys: [u8; 32],
}

/// Source identities are resolved by the release coordinator, so a type
/// declaration and its ordinary lexical declaration get exactly the same
/// dictionary entry. A missing or ambiguous anchor aborts this delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Site { Decl, Ref, Annotation, Base, Substitution, Intrinsic, Access, Literal }

/// Consume the optional debug_types output of the Cangjie collector.
/// Both the build's pinned IR hash and the signed native receipt are required.
/// The second authorization covers the host's mapping into the joint package.
pub fn deliver_llvm(
    pinned: &Pinned<'_>, observed: Observed<'_>, ir: [u8; 32], events: &[u8], keys: &[u8],
    resolve: impl FnMut(Site, Range<usize>) -> Option<Key>,
    collection: impl FnOnce(&Invocation, &[u8]) -> bool,
    authorize: impl FnOnce(&Archive, &Sidecar<'_>) -> bool,
) -> Result<delivery::Delivery, delivery::Error> {
    deliver(pinned, observed, None, Some(ir), events, keys, resolve, |_, _| None, collection, authorize)
}

/// The host pins the augmented cjc binary separately from any optional LLVM
/// evidence. The SDK resolver maps logical name + approved immutable version
/// to a declaration identity, never to the location of a local type use.
pub fn deliver_semantic(
    pinned: &Pinned<'_>, observed: Observed<'_>, frontend: [u8; 32], ir: Option<[u8; 32]>,
    events: &[u8], keys: &[u8],
    resolve: impl FnMut(Site, Range<usize>) -> Option<Key>,
    sdk: impl FnMut(&str, &str) -> Option<Key>,
    collection: impl FnOnce(&Invocation, &[u8]) -> bool,
    authorize: impl FnOnce(&Archive, &Sidecar<'_>) -> bool,
) -> Result<delivery::Delivery, delivery::Error> {
    deliver(pinned, observed, Some(frontend), ir, events, keys, resolve, sdk, collection, authorize)
}

fn deliver(
    pinned: &Pinned<'_>, observed: Observed<'_>, frontend: Option<[u8; 32]>, ir: Option<[u8; 32]>,
    events: &[u8], keys: &[u8],
    mut resolve: impl FnMut(Site, Range<usize>) -> Option<Key>,
    mut sdk: impl FnMut(&str, &str) -> Option<Key>,
    collection: impl FnOnce(&Invocation, &[u8]) -> bool,
    authorize: impl FnOnce(&Archive, &Sidecar<'_>) -> bool,
) -> Result<delivery::Delivery, delivery::Error> {
    use delivery::Error::{MissingInputs, Stale, Unauthorized};
    if observed.native.len() > 128 * 1024 * 1024 || events.len() > 32 * 1024 * 1024
        || keys.len() > 32 * 1024 * 1024 { return Err(MissingInputs); }
    let native = observed.native;
    let source = std::str::from_utf8(observed.source).map_err(|_| Stale)?;
    let accepted = pinned.collect(observed, collection).map_err(|_| Unauthorized)?;
    let archive = accepted.archive();
    let envelope: Collection = serde_json::from_slice(native).map_err(|_| MissingInputs)?;
    let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (event_hash, key_hash) = match (&envelope.semantic_types, frontend, &envelope.debug_types) {
        (Some(s), Some(pin), _) if envelope.frontend_sha256 == hex(pin) => (s.sidecar, s.keys),
        (None, None, Some(d)) => (d.sidecar, d.keys),
        _ => return Err(Stale),
    };
    if archive.language != Language::Cangjie || !archive.report.success
        || envelope.format != "triai-cangjie-frontend/1"
        || envelope.invocation != archive.invocation.fingerprint()
        || envelope.debug_types.as_ref().map(|d| &d.sha256) != ir.map(hex).as_ref()
        || event_hash != <[u8; 32]>::from(Sha256::digest(events))
        || key_hash != <[u8; 32]>::from(Sha256::digest(keys))
    { return Err(Stale); }
    let sites: Vec<(Nat, Site, Range<usize>)> = serde_json::from_slice(keys).map_err(|_| Stale)?;
    let mut dictionary = BTreeMap::new();
    let prefix = ir.map(|hash| format!("llvm-di:{}:!", hex(hash)));
    let semantic = format!("cjc-sema:{}:", envelope.frontend_sha256);
    let mut types = BTreeMap::new();
    for s in &archive.report.symbols {
        types.entry((s.span.start, s.span.end)).and_modify(|v| *v = None)
            .or_insert(s.resolved_type.as_deref());
    }
    for (index, (id, site, area)) in sites.into_iter().enumerate() {
        if id != Nat::from(index as u64 + 256)
            || source.get(area.clone()).is_none_or(|v| v.trim().is_empty())
        { return Err(Stale); }
        if frontend.is_none() && matches!(site, Site::Intrinsic | Site::Literal | Site::Access) {
            return Err(Stale);
        }
        if matches!(site, Site::Decl | Site::Intrinsic) {
            let ty = types.get(&(area.start, area.end)).copied().flatten().ok_or(Stale)?;
            let tag = frontend.and_then(|_| ty.strip_prefix(&semantic));
            if site == Site::Intrinsic {
                let name = tag.ok_or(Stale)?;
                let (kind, token) = name.strip_prefix("cjc.primitive/")
                    .and_then(|s| s.split_once('/')).ok_or(Stale)?;
                if kind.parse::<u32>().map_err(|_| Stale)?.to_string() != kind
                    || source.get(area) != Some(token) { return Err(Stale); }
                let version = archive.invocation.declarations.get(name).ok_or(MissingInputs)?;
                dictionary.insert(id, sdk(name, version).ok_or(MissingInputs)?);
                continue;
            }
            if !matches!(tag, Some("owner" | "receiver"))
                && !prefix.as_ref().is_some_and(|p| ty.starts_with(p)) { return Err(Stale); }
        }
        dictionary.insert(id, resolve(site, area).ok_or(MissingInputs)?);
    }
    pinned.project(&accepted, Sidecar { kind: Kind::Types, raw: events, dictionary: &dictionary }, authorize)
}
