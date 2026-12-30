//! A derived, release-local view. Names are the exact spellings in the
//! archived bytes. Do not use equal spellings to infer bindings or scopes.
use super::{
    EmptyFiles, EvidenceVerifier, Failure, NAME, Nat, ObjectId, Package, Role, SyntaxVerifier, Witness,
    identity_key, package,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum SymbolRole {
    Declaration,
    /// Site and its full byte range. The reference itself has a separate
    /// occurrence and range, including for qualified or nested calls.
    UnresolvedCall { site: Nat, start: usize, end: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Symbol {
    pub file: Nat,
    pub occurrence: Nat,
    pub spelling: String,
    pub start: usize,
    pub end: usize,
    pub role: SymbolRole,
}

// Only used inside symbols(). The provisional syntax witnesses must also
// match an exhaustive replay below, in both directions, before any name
// escapes. Never expose this adapter as an archive verifier.
pub(super) struct Inventory<'a> {
    pub(super) allowed: &'a dyn Fn(&str) -> bool,
    pub(super) producer: String,
}

impl EvidenceVerifier for Inventory<'_> {
    fn source(&self, p: &Package, s: &package::Source, excerpt: &[u8]) -> bool {
        if s.4 == self.producer {
            return matches!(s.0.0.as_str(), "rangeAt" | "tokenRole" | "calleeName");
        }
        super::super::inventory::verify(p, s, excerpt, self.allowed)
    }

    fn approval(&self, _: &Package, _: &package::Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}

impl SyntaxVerifier {
    /// Read an approved syntax release, including files with no occurrences.
    /// All paths must be permitted. Only the installed grammar runs; no Git,
    /// SDK, project script, declaration package or network lookup is involved.
    pub fn symbols(&self, p: &Package) -> Result<Vec<Symbol>, Failure> {
        self.indexed(p, None)
    }

    pub(in crate::workspace) fn indexed(&self, p: &Package, empty: Option<&EmptyFiles>)
        -> Result<Vec<Symbol>, Failure>
    {
        if !(self.authorized)() { return Err(Failure::Unauthorized); }
        let result = self.symbol_index(p, empty);
        if !(self.authorized)() { return Err(Failure::Unauthorized); }
        result.ok_or(Failure::Build)
    }

    fn symbol_index(&self, p: &Package, empty: Option<&EmptyFiles>) -> Option<Vec<Symbol>> {
        let verifier = Inventory { allowed: &|tag|self.allowed.contains_key(tag)||self.documents.contains(tag),
            producer: identity_key(&[NAME, self.tool.digest()]) };
        // The unique inventory witness checks the release, object digests,
        // slot-qualified paths and one-to-one dictionary before parser reuse.
        if p.sources.iter().filter(|s| s.0.0 == "validTarget").count() != 1 {
            return None;
        }
        p.verify_evidence(&verifier).ok()?;
        let mut expected = BTreeSet::new();
        for source in p.sources.iter().filter(|s| s.4 == verifier.producer) {
            if !expected.insert(source) { return None; }
        }
        let mut occurrences = BTreeMap::new();
        let mut paths = BTreeMap::new();
        let mut blobs = BTreeMap::new();
        for (id, kind, key) in &p.dictionary {
            match kind.as_str() {
                "occurrence" => { occurrences.insert(key.as_str(), id); }
                "path" => { paths.insert(id, key); }
                "blob" => { blobs.insert(id, key); }
                _ => {}
            }
        }
        let objects: BTreeMap<_, _> = p.objects.iter().map(|(id, bytes)| (id, bytes)).collect();
        let mut result = Vec::new();
        for (_, fields) in p.rows.iter().filter(|r| r.0 == "fileIn") {
            if !(self.authorized)() { return None; }
            let [_, file, path, blob] = fields.as_slice() else { return None };
            let [tag]: [String; 1] = serde_json::from_str(paths.get(path)?).ok()?;
            if self.documents.contains(&tag){continue}
            let language = *self.allowed.get(&tag)?;
            let key = *blobs.get(blob)?;
            if let Some(empty) = empty {
                if empty.0.lock().ok()?.get(&tag) == Some(key) { continue; }
            }
            let [digest]: [String; 1] = serde_json::from_str(key).ok()?;
            let object = ObjectId::Number(blob.clone());
            let bytes = *objects.get(&object)?;
            let witnesses = self.observations(language, bytes, digest)?;
            let lookup = |local: &str| {
                let key = identity_key(&[tag.as_str(), key.as_str(), local]);
                occurrences.get(key.as_str()).copied().cloned()
            };
            let mut calls = BTreeMap::new();
            let mut names = BTreeMap::new();
            for w @ Witness { site, role, lo, hi } in witnesses.iter() {
                let position = lookup(site)?;
                let row = match role {
                    Role::Range => ("rangeAt".to_owned(),
                        vec![position, file.clone(), lo.clone(), hi.clone()]),
                    Role::Call => {
                        calls.insert(site.as_str(), (position.clone(), offsets(w)?));
                        ("tokenRole".to_owned(), vec![position, 3.into()])
                    }
                    Role::Callee(reference) => {
                        if names.insert(reference.as_str(), site.as_str()).is_some() { return None; }
                        ("calleeName".to_owned(), vec![position, lookup(reference)?])
                    }
                };
                if !expected.remove(&(row, object.clone(), lo.clone(), hi.clone(), verifier.producer.clone())) {
                    return None;
                }
            }
            for w in witnesses.iter().filter(|w| matches!(w.role, Role::Range)) {
                let (start, end) = offsets(w)?;
                let [_, _, _, kind, _]: [String; 5] = serde_json::from_str(&w.site).ok()?;
                let role = match kind.as_str() {
                    "decl" => SymbolRole::Declaration,
                    "ref" => {
                        let call = names.remove(w.site.as_str())?;
                        let (site, (start, end)) = calls.remove(call)?;
                        SymbolRole::UnresolvedCall { site, start, end }
                    }
                    "call" => continue,
                    _ => return None,
                };
                let spelling = std::str::from_utf8(bytes.get(start..end)?).ok()?.to_owned();
                result.push(Symbol { file: file.clone(), occurrence: lookup(&w.site)?,
                    spelling, start, end, role });
            }
            if !calls.is_empty() || !names.is_empty() { return None; }
        }
        if !expected.is_empty() { return None; }
        result.sort_by(|a, b| (&a.file, a.start, a.end, &a.occurrence)
            .cmp(&(&b.file, b.start, b.end, &b.occurrence)));
        Some(result)
    }
}

fn offsets(witness: &Witness) -> Option<(usize, usize)> {
    Some((usize::try_from(&witness.lo.0).ok()?, usize::try_from(&witness.hi.0).ok()?))
}
