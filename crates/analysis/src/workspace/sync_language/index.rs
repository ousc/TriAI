//! Release-local source relationships. All inputs are archived syntax and
//! immutable source bytes. A resolved name is not a scope certificate.
use super::{Failure, File, Nat, ObjectId, Package, Symbol, SymbolRole, SyntaxVerifier,
    identity_key, language, symbols::Inventory};
use crate::{
    git::repository::Registry,
    production::s02::pipeline::{ID, source_semantics::{self, Call, Index}},
    workspace::{sync::Plan, sync_build::{Builder, Delta}},
};
use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
use triai_core::{package::History, workspace::snapshot::Publication};

type Group = (Option<String>, bool);
type Files<'a> = BTreeMap<Nat, (File, &'a [u8], &'a str)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceIndex {
    pub release: String,
    pub snapshot: String,
    pub symbols: Vec<Symbol>,
    pub links: Index,
    // Never reuse caller-editable output. A private entry covers a complete
    // slot and language, including empty files and unsuccessful lookups.
    groups: BTreeMap<Group, ([u8; 32], Arc<Index>)>,
}

impl Serialize for SourceIndex {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Nat is an arbitrary-precision JSON number, not a JSON map key.
        ("triai-source-index/1", ID, &self.release, &self.snapshot, &self.symbols,
            self.links.calls.iter().collect::<Vec<_>>(),
            self.links.functions.iter().collect::<Vec<_>>()).serialize(serializer)
    }
}

pub struct SourceUpdate {
    pub package: Package,
    pub delta: Delta,
    pub index: SourceIndex,
}

fn check(cancelled: &dyn Fn() -> bool) -> Result<(), Failure> {
    if cancelled() { Err(Failure::Cancelled) } else { Ok(()) }
}

fn hash(value: &impl Serialize) -> Result<[u8; 32], Failure> {
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, value).map_err(|_| Failure::Build)?;
    Ok(digest.finalize().into())
}

fn manifest(p: &Package) -> Option<(&[u8], Publication)> {
    let mut targets = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let (_, object, _, _, _) = targets.next()?;
    if targets.next().is_some() { return None; }
    let bytes = p.objects.iter().find(|(key, _)| key == object)?.1.as_slice();
    #[derive(serde::Deserialize)]
    struct Header { publication: Publication }
    let header: Header = serde_json::from_slice(bytes).ok()?;
    Some((bytes, header.publication))
}

fn files(p: &Package) -> Option<Files<'_>> {
    let keys: BTreeMap<_, _> = p.dictionary.iter().map(|(id, _, key)| (id, key)).collect();
    let objects: BTreeMap<_, _> = p.objects.iter().map(|(id, bytes)| (id, bytes)).collect();
    let mut files = Files::new();
    for (_, args) in p.rows.iter().filter(|r| r.0 == "fileIn") {
        let [_, id, path, blob] = args.as_slice() else { return None };
        let [tag]: [String; 1] = serde_json::from_str(keys.get(path)?).ok()?;
        let (slot, path) = serde_json::from_str(&tag).ok()?;
        let file = File { slot, path };
        if super::document(&file){continue}
        language(&file)?;
        let bytes = objects.get(&ObjectId::Number(blob.clone()))?.as_slice();
        let digest = keys.get(blob)?.as_str();
        if files.insert(id.clone(), (file, bytes, digest)).is_some() { return None; }
    }
    Some(files)
}

impl SourceIndex {
    pub fn sha256(&self) -> Result<String, Failure> {
        let mut digest = Sha256::new();
        serde_json::to_writer(&mut digest, self).map_err(|_| Failure::Build)?;
        Ok(format!("{:x}", digest.finalize()))
    }

    /// Only use a preapproved package digest from the installation's current
    /// read grant. A digest supplied by a repository or requester has no
    /// authority. Fresh builds use the pinned grammar verifier instead.
    pub fn from_approved(p: &Package, approved_sha256: &str, cancelled: &dyn Fn() -> bool)
        -> Result<Self, Failure>
    {
        check(cancelled)?;
        let mut digest = Sha256::new();
        serde_json::to_writer(&mut digest, p).map_err(|_| Failure::Build)?;
        if format!("{:x}", digest.finalize()) != approved_sha256 {
            return Err(Failure::Unauthorized);
        }
        check(cancelled)?;
        let symbols = approved_symbols(p, cancelled);
        check(cancelled)?;
        Self::derive(p, symbols.ok_or(Failure::Build)?, None, cancelled)
    }

    pub(in crate::workspace) fn derive(p: &Package, symbols: Vec<Symbol>, previous: Option<&Self>,
        cancelled: &dyn Fn() -> bool) -> Result<Self, Failure>
    {
        check(cancelled)?;
        let (_, publication) = manifest(p).ok_or(Failure::Build)?;
        if p.release != publication.release { return Err(Failure::Build); }
        let files = files(p).ok_or(Failure::Build)?;
        let mut partitions = BTreeMap::<Group, BTreeMap<Nat, (&File, &[u8])>>::new();
        let mut names = BTreeMap::<Group, Vec<Symbol>>::new();
        let group = |file: &File| (file.slot.clone(), file.path.ends_with(b".ets"));
        for (id, (file, bytes, _)) in &files {
            partitions.entry(group(file)).or_default().insert(id.clone(), (file, *bytes));
        }
        for symbol in &symbols {
            let (file, _, _) = files.get(&symbol.file).ok_or(Failure::Build)?;
            names.entry(group(file)).or_default().push(symbol.clone());
        }
        let mut links = Index::default();
        let mut groups = BTreeMap::new();
        for (key, inputs) in partitions {
            check(cancelled)?;
            let local = names.remove(&key).unwrap_or_default();
            let fingerprints = inputs.iter().map(|(id, (file, _))|
                (id, &file.path, files[id].2)).collect::<Vec<_>>();
            let pin = hash(&("source-group/1", ID, &key, fingerprints, &local))?;
            let old = previous.and_then(|prior| prior.groups.get(&key));
            let index = match old {
                Some((prior, result)) if prior == &pin => result.clone(),
                _ => Arc::new(resolve_group(&inputs, &local, cancelled)?),
            };
            validate(&local, &index)?;
            links.calls.extend(index.calls.clone());
            links.functions.extend(index.functions.clone());
            groups.insert(key, (pin, index));
        }
        check(cancelled)?;
        Ok(Self { release: p.release.clone(), snapshot: publication.target.fingerprint,
            symbols, links, groups })
    }
}

// The grammar identifies occurrences by role and both endpoints, whereas the
// static resolver requires one anchor per starting byte. Keep overlapping
// files in the inventory (removing a file could manufacture a unique match),
// but withhold their anchors from the restricted parser.
fn resolve_group(
    inputs: &BTreeMap<Nat, (&File, &[u8])>,
    local: &[Symbol],
    cancelled: &dyn Fn() -> bool,
) -> Result<Index, Failure> {
    // Both symbol readers sort by (file, start, end, occurrence), and
    // partitioning preserves this order. No second full anchor map is needed.
    let mut ambiguous = BTreeSet::new();
    for pair in local.windows(2) {
        check(cancelled)?;
        if pair[0].file == pair[1].file && pair[0].start == pair[1].start {
            ambiguous.insert(&pair[0].file);
        }
    }
    if ambiguous.is_empty() {
        return source_semantics::resolve(inputs, local, cancelled);
    }
    let usable = local.iter().filter(|s| !ambiguous.contains(&s.file)).cloned().collect::<Vec<_>>();
    let mut index = source_semantics::resolve(inputs, &usable, cancelled)?;
    for symbol in local.iter().filter(|s| ambiguous.contains(&s.file)) {
        check(cancelled)?;
        let SymbolRole::UnresolvedCall { site, .. } = &symbol.role else { continue };
        let call = Call {
            owner: None, reference: symbol.occurrence.clone(), target: None,
            candidates: BTreeSet::new(), reason: Some("ambiguous-anchor".into()),
            arguments: Vec::new(), returned: false, previous_site: None,
        };
        if index.calls.insert(site.clone(), call).is_some() { return Err(Failure::Build); }
    }
    Ok(index)
}

fn validate(symbols: &[Symbol], index: &Index) -> Result<(), Failure> {
    let mut declarations = BTreeMap::new();
    let mut sites = BTreeMap::new();
    for symbol in symbols {
        match &symbol.role {
            SymbolRole::Declaration => { declarations.insert(&symbol.occurrence, &symbol.file); }
            SymbolRole::UnresolvedCall { site, .. } => { sites.insert(site, symbol); }
        }
    }
    if index.calls.len() != sites.len() || index.functions.iter().any(|(id, function)|
        declarations.get(id).copied() != Some(&function.file))
    { return Err(Failure::Build); }
    for (site, call) in &index.calls {
        let symbol = sites.get(site).ok_or(Failure::Build)?;
        if call.reference != symbol.occurrence
            || call.owner.as_ref().is_some_and(|owner| declarations.get(owner).copied() != Some(&symbol.file))
            || call.previous_site.as_ref().is_some_and(|previous|
                previous == site || index.calls.get(previous).is_none_or(|p| p.owner != call.owner || p.returned))
            || call.target.as_ref().is_some_and(|id| index.functions.get(id)
                .is_none_or(|f| f.parameters.len() != call.arguments.len()))
            || call.target.is_none() && !call.arguments.is_empty()
            || call.arguments.iter().any(|arg| arg.start >= arg.end ||
                arg.parameter.is_some_and(|n| call.owner.as_ref().and_then(|id| index.functions.get(id))
                    .is_none_or(|owner| n >= owner.parameters.len())))
            || call.target.is_some() == call.reason.is_some()
            || call.reason.as_ref().is_some_and(|s| s.trim().is_empty())
            || call.target.is_some() && (call.owner.is_none() || !call.candidates.is_empty())
            || call.candidates.iter().chain(call.target.iter()).any(|id| !index.functions.contains_key(id))
        { return Err(Failure::Build); }
    }
    Ok(())
}

impl SyntaxVerifier {
    pub fn index(&self, p: &Package) -> Result<SourceIndex, Failure> {
        let result = SourceIndex::derive(p, self.symbols(p)?, None, &|| !(self.authorized)());
        if !(self.authorized)() { return Err(Failure::Unauthorized); }
        result
    }
}

impl Builder {
    #[allow(clippy::too_many_arguments)]
    pub fn build_with_index(&mut self, plan: &Plan, registry: &Registry, history: &History,
        release: &str, verifier: &SyntaxVerifier, previous: Option<&SourceIndex>,
        cancelled: &dyn Fn() -> bool) -> Result<SourceUpdate, Failure> {
        if previous.is_some_and(|old| plan.previous.as_ref().is_none_or(|base|
            old.release != base.release || old.snapshot != base.fingerprint))
        { return Err(Failure::Cancelled); }
        if !(verifier.authorized)() { return Err(Failure::Unauthorized); }
        let stop = || cancelled() || !(verifier.authorized)();
        let (package, delta) = self.build_tracked(plan, registry, history, release, &stop)?;
        check(&stop)?;
        // The built-in producer already parsed this exact tracked output.
        // Project its provisional anchors without launching another parser.
        // This does not attest a release: the native store independently
        // verifies every source before committing it.
        let symbols = if self.syntax_matches(verifier) {
            let inventory = Inventory {
                producer: identity_key(&[super::NAME, verifier.tool.digest()]),
                allowed: &|tag| verifier.allowed.contains_key(tag)||verifier.documents.contains(tag),
            };
            let projected = symbol_records(&package, &inventory, &stop);
            check(&stop)?;
            projected.ok_or(Failure::Build)?
        } else {
            verifier.symbols(&package)?
        };
        let index = SourceIndex::derive(&package, symbols, previous, &stop)?;
        if index.snapshot != plan.snapshot.fingerprint() { return Err(Failure::Build); }
        check(&stop)?;
        Ok(SourceUpdate { package, delta, index })
    }
}

// Reconstruct exactly the syntax name view from an already authorized archive.
// The producer pin, file and occurrence keys, object, byte range and pairing
// must all agree. This path cannot authorize an untrusted package for import.
fn approved_symbols(p: &Package, cancelled: &dyn Fn() -> bool) -> Option<Vec<Symbol>> {
    let (raw, publication) = manifest(p)?;
    let snapshot = triai_core::workspace::Snapshot::restore(raw, &publication).ok()?;
    let inputs = snapshot.inputs();
    if p.schema != "triai/1" { return None; }
    let producer = if inputs.producer == super::NAME {
        let [profile, grammar]: [String; 2] = serde_json::from_slice(&inputs.configuration).ok()?;
        if profile != "default" || (inputs.coverage.as_slice() != b"tracked-languages/1" && !crate::workspace::capture::structural_profile(&inputs.coverage))
            || inputs.configuration != identity_key(&[&profile, &grammar]).as_bytes()
        { return None; }
        identity_key(&[super::NAME, &grammar])
    } else if inputs.producer == super::TARGET && inputs.coverage.len() == 32 {
        // Scheduled releases bind the full installation in coverage. Their
        // configuration belongs to the target, not to the desktop picker.
        // The approved package pins the producer on every observation.
        let mut sources = p.sources.iter().filter(|s|
            matches!(s.0.0.as_str(), "rangeAt" | "tokenRole" | "calleeName"));
        let pin = &sources.next()?.4;
        if sources.any(|s| &s.4 != pin) { return None; }
        pin.clone()
    } else { return None };
    let [name, grammar]: [String; 2] = serde_json::from_str(&producer).ok()?;
    if name != super::NAME || grammar.len() != 64
        || !grammar.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        || producer != identity_key(&[super::NAME, &grammar])
    { return None; }
    let verifier = Inventory {
        producer,
        allowed: &|tag| {
            serde_json::from_str::<(Option<String>, Vec<u8>)>(tag)
                .is_ok_and(|(_, path)| path.ends_with(b".cj") || path.ends_with(b".ets") || path.ends_with(b".md")
                    || (inputs.producer == super::TARGET || crate::workspace::capture::structural_profile(&inputs.coverage)) && crate::workspace::capture::structural_path(&path))
        },
    };
    symbol_records(p, &verifier, cancelled)
}

fn symbol_records(p: &Package, verifier: &Inventory<'_>, cancelled: &dyn Fn() -> bool)
    -> Option<Vec<Symbol>>
{
    manifest(p)?;
    p.verify_evidence(verifier).ok()?;
    let files = files(p)?;
    let identities: BTreeMap<_, _> = p.dictionary.iter()
        .filter(|(_, kind, _)| kind == "occurrence").map(|(id, _, key)| (id, key)).collect();
    let mut ranges = BTreeMap::new();
    let mut sites = BTreeMap::new();
    let mut callees = BTreeMap::new();
    for ((name, args), object, lo, hi, producer) in &p.sources {
        if cancelled() { return None; }
        if producer != &verifier.producer { continue; }
        let start = usize::try_from(&lo.0).ok()?;
        let end = usize::try_from(&hi.0).ok()?;
        if start >= end { return None; }
        let location = (object, start, end);
        match (name.as_str(), args.as_slice()) {
            ("rangeAt", [id, file, from, to]) if from == lo && to == hi => {
                if ranges.insert(id, (file, location)).is_some() { return None; }
            }
            ("tokenRole", [id, n]) if *n == Nat::from(3) => {
                if sites.insert(id, location).is_some() { return None; }
            }
            ("calleeName", [id, reference]) => {
                if callees.insert(reference, (id, location)).is_some() { return None; }
            }
            _ => return None,
        }
    }
    let mut result = Vec::new();
    let mut calls = BTreeSet::new();
    let mut owners = BTreeMap::new();
    for (_, args) in p.rows.iter().filter(|r| r.0 == "fileIn") {
        let [_, file, _, blob] = args.as_slice() else { return None };
        owners.insert(file, blob);
    }
    let mut call_ranges = BTreeSet::new();
    for (&id, &(file, (object, start, end))) in &ranges {
        if cancelled() { return None; }
        let (path, bytes, digest) = files.get(file)?;
        let ObjectId::Number(blob) = object else { return None };
        if owners.get(file).copied() != Some(blob)
        { return None; }
        let tag = super::file_id(path).ok()?;
        let key = *identities.get(id)?;
        let matches = |kind: &str| {
            let local = identity_key(&["1", &start.to_string(), &end.to_string(), kind, "0"]);
            key == &identity_key(&[tag.as_str(), *digest, &local])
        };
        let role = if matches("decl") {
            SymbolRole::Declaration
        } else if matches("call") {
            if !call_ranges.insert(id) || sites.get(id) != Some(&(object, start, end)) { return None; }
            continue;
        } else if matches("ref") {
            let (site, span) = callees.remove(id)?;
            if span != (object, start, end) || !calls.insert(site) { return None; }
            let &(owner, whole @ (_, a, b)) = ranges.get(site)?;
            if owner != file || whole.0 != object || a > start || b < end || sites.get(site) != Some(&whole) {
                return None;
            }
            SymbolRole::UnresolvedCall { site: site.clone(), start: a, end: b }
        } else { return None };
        let spelling = std::str::from_utf8(bytes.get(start..end)?).ok()?.to_owned();
        result.push(Symbol { file: file.clone(), occurrence: id.clone(), spelling, start, end, role });
    }
    if !callees.is_empty() || calls != call_ranges || !calls.iter().copied().eq(sites.keys().copied()) { return None; }
    result.sort_by(|a,b| (&a.file,a.start,a.end,&a.occurrence).cmp(&(&b.file,b.start,b.end,&b.occurrence)));
    Some(result)
}
