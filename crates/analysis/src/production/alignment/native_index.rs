//! Optional private child of engine. The caller holds the host read lease through
//! publication; neither a CLI request nor imported JSON can supply a Grant.
//! Closed S02 static targets are for slice navigation only. They do not certify
//! R18 dispatch, R26 transfers or execution.
use super::{Call, Corpus, Edges, Result, bad, digest, span};
use crate::workspace::sync_language::{SourceIndex, SymbolRole};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use triai_core::{
    package::{Nat, ObjectId, Package},
    workspace::{Snapshot, snapshot::Publication},
};

/// The package digest and publication come from the *current* authorized host
/// selection. The corpus and repository aliases are host-pinned too. Never
/// construct from requester-provided digests, even for an offline archive.
pub struct Grant<'a> {
    pub package: &'a Package,
    pub index: &'a SourceIndex,
    pub publication: &'a Publication,
    pub approved_package_sha256: &'a str,
    pub approved_corpus_sha256: &'a str,
    pub repository_aliases: &'a BTreeMap<String, String>,
    pub active: &'a dyn Fn() -> bool,
}

impl Grant<'_> {
    pub(super) fn check(&self) -> Result<()> {
        if !(self.active)() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}

struct Source {
    unit: usize,
    text: String,
}

fn files(c: &Corpus, g: &Grant<'_>) -> Result<BTreeMap<Nat, Source>> {
    let p = g.package;
    let keys: BTreeMap<_, _> = p
        .dictionary
        .iter()
        .map(|(id, _, value)| (id, value))
        .collect();
    let objects: BTreeMap<_, _> = p.objects.iter().map(|(id, data)| (id, data)).collect();
    let mut targets = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let object = targets.next().ok_or_else(|| bad("missing target"))?;
    let bytes = objects
        .get(&object.1)
        .ok_or_else(|| bad("missing target bytes"))?;
    let snap =
        Snapshot::restore(bytes, g.publication).map_err(|_| bad("invalid target manifest"))?;
    let inputs = snap.inputs();
    if targets.next().is_some()
        || !snap.root().changes.is_empty()
        || inputs
            .dependencies
            .keys()
            .any(|slot| snap.dependency(slot).is_none_or(|r| !r.changes.is_empty()))
    {
        return Err(bad("ambiguous target or uncommitted overlay"));
    }
    let mut result = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (_, args) in p.rows.iter().filter(|row| row.0 == "fileIn") {
        g.check()?;
        let [_, id, path, blob] = args.as_slice() else {
            return Err(bad("fileIn arity"));
        };
        let [tag]: [String; 1] =
            serde_json::from_str(keys.get(path).ok_or_else(|| bad("fileIn path"))?)?;
        let (slot, path): (Option<String>, Vec<u8>) = serde_json::from_str(&tag)?;
        // Current SourceIndex syntax producers accept these two languages.
        // Document inventory and C++ navigation never enter the binding map.
        if !(path.ends_with(b".cj") || path.ends_with(b".ets")) {
            continue;
        }
        let path = String::from_utf8(path).map_err(|_| bad("non-UTF8 syntax path"))?;
        let (mount, revision) = match slot {
            None => (&inputs.root, snap.root()),
            Some(name) => (
                inputs
                    .dependencies
                    .get(&name)
                    .ok_or_else(|| bad("unknown slot"))?,
                snap.dependency(&name)
                    .ok_or_else(|| bad("unknown revision"))?,
            ),
        };
        let repo = g
            .repository_aliases
            .get(&mount.repository)
            .ok_or_else(|| bad("unmapped repository"))?;
        let unit = *c
            .by_name
            .get(&(repo.clone(), path))
            .ok_or_else(|| bad("file outside corpus"))?;
        let record = &c.units[unit];
        let bytes = objects
            .get(&ObjectId::Number(blob.clone()))
            .ok_or_else(|| bad("missing file bytes"))?;
        if !used.insert(unit)
            || record.role != "source"
            || record.file.commit != revision.commit
            || record.file.config.trim().is_empty()
            || record.size != bytes.len()
        {
            return Err(bad("ambiguous or stale source identity"));
        }
        let text = c.read(unit)?;
        if text.as_bytes() != bytes.as_slice()
            || result.insert(id.clone(), Source { unit, text }).is_some()
        {
            return Err(bad("fileIn bytes or duplicate file identity"));
        }
    }
    Ok(result)
}

fn checked(text: &str, lo: usize, hi: usize) -> Result<&str> {
    text.get(lo..hi)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("invalid source range"))
}

/// Existing navigation remains unconfirmed. Only a host-approved in-memory
/// index, checked against the immutable package and the corpus, may add edges.
pub(super) fn existing(c: &Corpus, path: &Path, g: &Grant<'_>) -> Result<(Edges, String)> {
    g.check()?;
    if g.approved_corpus_sha256 != c.id
        || g.index.release != g.publication.release
        || g.index.snapshot != g.publication.target.fingerprint
        || g.repository_aliases.values().collect::<BTreeSet<_>>().len()
            != g.repository_aliases.len()
    {
        return Err(bad("unapproved corpus or target"));
    }
    // SourceIndex has public mutable projections. Compare the actual value,
    // not only its self-reported snapshot or a caller-computed checksum.
    let replay =
        SourceIndex::from_approved(g.package, g.approved_package_sha256, &|| !(g.active)())
            .map_err(|_| bad("source index not approved"))?;
    if &replay != g.index {
        return Err(bad("modified source index"));
    }
    drop(replay);
    g.check()?;
    let files = files(c, g)?;
    let idx = g.index;
    let mut declarations = BTreeMap::new();
    for symbol in &idx.symbols {
        let f = files
            .get(&symbol.file)
            .ok_or_else(|| bad("unbound source file"))?;
        if checked(&f.text, symbol.start, symbol.end)? != symbol.spelling {
            return Err(bad("stale symbol span"));
        }
        if matches!(symbol.role, SymbolRole::Declaration)
            && declarations
                .insert(&symbol.occurrence, (symbol, f))
                .is_some()
        {
            return Err(bad("duplicate declaration"));
        }
    }
    let (mut edges, nav) = super::existing(c, path)?;
    let mut coverage = BTreeSet::new();
    for s in &idx.symbols {
        let SymbolRole::UnresolvedCall { site, start, end } = &s.role else {
            continue;
        };
        g.check()?;
        let f = &files[&s.file];
        let call = idx
            .links
            .calls
            .get(site)
            .ok_or_else(|| bad("unmapped call"))?;
        checked(&f.text, *start, *end)?;
        if !coverage.insert(site)
            || s.start < *start
            || s.end > *end
            || call.reference != s.occurrence
        {
            return Err(bad("unbound call occurrence"));
        }
        for arg in &call.arguments {
            if arg.start < *start || arg.end > *end {
                return Err(bad("argument outside call"));
            }
            checked(&f.text, arg.start, arg.end)?;
        }
        for target in call.target.iter().chain(&call.candidates) {
            let &(d, dest) = declarations
                .get(target)
                .ok_or_else(|| bad("unknown target occurrence"))?;
            let callee = &c.units[dest.unit].file;
            if callee.config != c.units[f.unit].file.config {
                return Err(bad("different configurations"));
            }
            let id = format!(
                "s02:{}:{}:{}:{}",
                idx.release, idx.snapshot, site.0, target.0
            );
            edges.entry(f.unit).or_default().push(Call {
                id,
                site: span(&f.text, *start, *end),
                callee: callee.clone(),
                definition: span(&dest.text, d.start, d.end),
                confirmed: call.target.as_ref() == Some(target)
                    && call.reason.is_none()
                    && call.candidates.is_empty(),
            });
        }
    }
    if coverage.len() != idx.links.calls.len() {
        return Err(bad("orphan call"));
    }
    for entries in edges.values_mut() {
        entries.sort_by(|a, b| (a.site.start, &a.id).cmp(&(b.site.start, &b.id)));
        entries.dedup();
    }
    let id = digest(&(
        "native-source-index/1",
        nav,
        &c.id,
        g.approved_package_sha256,
        g.publication,
        g.repository_aliases,
        idx.sha256().map_err(|_| bad("index digest"))?,
    ));
    g.check()?;
    Ok((edges, id))
}
