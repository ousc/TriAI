//! Resolve only call keys bound by the same authorized frontend receipt.
//! Primitive identity is supplied by the pinned SDK, never by an LLVM width.
use super::{Function, Key, Links, Nat, joint};
use crate::{
    compiler::{Archive, Invocation, bridge::Accepted, delivery::{Delivery, Error, Kind, Observed, Pinned, Sidecar}},
    contract::Language,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

#[derive(Deserialize)]
struct Envelope {
    format: String,
    invocation: [u8; 32],
    frontend_sha256: String,
    sema_calls: Stamp,
}

#[derive(Deserialize)]
struct Stamp {
    sidecar: [u8; 32],
    keys: [u8; 32],
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role { Method, Formal, Primitive, Reference, Argument, Site }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keys {
    entries: Vec<(Nat, Role, Range<usize>, Option<u32>)>,
    targets: Vec<(Nat, Nat)>,
}

pub struct Dump<'a> {
    pub observed: Observed<'a>,
    pub events: &'a [u8],
    pub keys: &'a [u8],
}

pub struct Calls<'a> {
    accepted: Accepted,
    source: &'a str,
    events: &'a [u8],
    dictionary: BTreeMap<Nat, Key>,
    selected: BTreeMap<Key, Key>,
}

impl Calls<'_> {
    /// Frontend-selected declarations for comparison with R18. No resolved
    /// relation or completeness certificate is added to the Calls projection.
    pub fn selected(&self) -> &BTreeMap<Key, Key> { &self.selected }

    fn sidecar(&self) -> Sidecar<'_> {
        Sidecar { kind: Kind::Calls, raw: self.events, dictionary: &self.dictionary }
    }

    pub fn deliver(&self, pinned: &Pinned<'_>, authorize: impl FnOnce(&Archive, &Sidecar<'_>) -> bool)
        -> Result<Delivery, Error>
    {
        pinned.project(&self.accepted, self.sidecar(), authorize)
    }

    pub fn with_flow(&self, pinned: &Pinned<'_>, function: &Function, ir: &[u8],
        authorize: impl FnMut(&Archive, &Function, &[u8], Option<&Links>, &Sidecar<'_>) -> bool)
        -> Result<joint::Joint, Error>
    {
        joint::deliver(pinned, &self.accepted, self.source, ir, function, self.sidecar(), authorize)
    }
}

pub fn collect<'a>(
    pinned: &Pinned<'_>, dump: Dump<'a>, frontend_sha256: [u8; 32],
    collection: impl FnOnce(&Invocation, &[u8]) -> bool,
    mut resolve: impl FnMut(Role, Range<usize>) -> Option<Key>,
    mut sdk: impl FnMut(&str, &str) -> Option<Key>,
) -> Result<Calls<'a>, Error> {
    let Dump { observed, events, keys } = dump;
    if observed.native.len() > 128 * 1024 * 1024 || events.len() > 32 * 1024 * 1024
        || keys.len() > 32 * 1024 * 1024
    { return Err(Error::MissingInputs); }
    let native = observed.native;
    let source = std::str::from_utf8(observed.source).map_err(|_| Error::Stale)?;
    let accepted = pinned.collect(observed, collection).map_err(|_| Error::Unauthorized)?;
    let archive = accepted.archive();
    let stamp: Envelope = serde_json::from_slice(native).map_err(|_| Error::MissingInputs)?;
    use std::fmt::Write;
    let mut expected = String::with_capacity(64);
    for byte in frontend_sha256 { write!(&mut expected, "{byte:02x}").map_err(|_| Error::Stale)?; }
    if archive.language != Language::Cangjie || !archive.report.success
        || stamp.format != "triai-cangjie-frontend/1"
        || stamp.invocation != archive.invocation.fingerprint() || stamp.frontend_sha256 != expected
        || stamp.sema_calls.sidecar != <[u8; 32]>::from(Sha256::digest(events))
        || stamp.sema_calls.keys != <[u8; 32]>::from(Sha256::digest(keys))
    { return Err(Error::Stale); }
    let Keys { entries, targets } = serde_json::from_slice(keys).map_err(|_| Error::Stale)?;
    let mut dictionary = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut primitives = BTreeSet::new();
    let mut methods = BTreeMap::new();
    let mut references = BTreeMap::new();
    let mut declarations = BTreeMap::new();
    for symbol in &archive.report.symbols {
        *declarations.entry((symbol.span.start, symbol.span.end)).or_insert(0usize) += 1;
    }
    for (index, (id, role, span, kind)) in entries.into_iter().enumerate() {
        if id != Nat::from(index as u64 + 256)
            || source.get(span.clone()).is_none_or(|s| s.trim().is_empty())
            || !seen.insert((role, span.start, span.end))
            || (role == Role::Primitive) != kind.is_some()
            || kind.is_some_and(|k| !primitives.insert(k))
            || (role == Role::Method && declarations.get(&(span.start, span.end)) != Some(&1))
        { return Err(Error::Stale); }
        let key = if let Some(kind) = kind {
            let prefix = format!("cjc.primitive/{kind}/");
            let mut versions = archive.invocation.declarations.range(prefix.clone()..)
                .take_while(|(name, _)| name.starts_with(&prefix));
            let (name, version) = versions.next().ok_or(Error::MissingInputs)?;
            if versions.next().is_some() || name.len() == prefix.len() || version.trim().is_empty() {
                return Err(Error::Stale);
            }
            sdk(name, version)
        } else {
            resolve(role, span.clone())
        }.ok_or(Error::MissingInputs)?;
        if role == Role::Method { methods.insert(id.clone(), span.clone()); }
        if role == Role::Reference { references.insert(id.clone(), span); }
        dictionary.insert(id, key);
    }
    let mut selected = BTreeMap::new();
    for (reference, target) in targets {
        let occurrence = references.remove(&reference).ok_or(Error::Stale)?;
        let declaration = methods.get(&target).ok_or(Error::Stale)?;
        if source[occurrence] != source[declaration.clone()] ||
            selected.insert(dictionary[&reference].clone(), dictionary[&target].clone()).is_some()
        { return Err(Error::Stale); }
    }
    if methods.is_empty() || !references.is_empty() { return Err(Error::MissingInputs); }
    Ok(Calls { accepted, source, events, dictionary, selected })
}
