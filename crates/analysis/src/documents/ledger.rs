//! A review manifest is supplied by the authenticated workspace, never
//! reconstructed from the rows that it is meant to verify.
use super::{ReviewInput, approvals::archived, verifier::Ledger};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{Error, Nat, ObjectId, Package, identity_key},
    workspace::{Snapshot, snapshot::Publication},
};

/// External keys are typed dictionary entries. Do not convert a string
/// resembling a decimal ID into an internal ID or invent missing entries.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(pub String, pub String);

pub struct Binding {
    pub task: Key,
    pub fragment: Key,
    pub claim: Key,
    pub item: Key,
    pub snapshot: Key,
    pub input: ObjectId,
    pub response: ObjectId,
    pub decision: ObjectId,
}

pub struct Dictionary(BTreeMap<Key, Nat>);

impl Dictionary {
    pub fn new(package: &Package) -> Result<Self, Error> {
        let mut by_key = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for (id, kind, key) in &package.dictionary {
            if !ids.insert(id) || by_key.insert(Key(kind.clone(), key.clone()), id.clone()).is_some() {
                return Err(Error::BadPackage);
            }
        }
        Ok(Self(by_key))
    }

    pub fn bind(&self, b: &Binding) -> Result<ReviewInput, Error> {
        let lookup = |k: &Key| self.0.get(k).cloned().ok_or(Error::BadSource);
        Ok(ReviewInput {
            snapshot: lookup(&b.snapshot)?,
            fragment: lookup(&b.fragment)?,
            claim: lookup(&b.claim)?,
            item: lookup(&b.item)?,
            approval: (lookup(&b.task)?, b.input.clone(), b.response.clone(), b.decision.clone()),
        })
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Ledger {
    /// Bind exact decision bytes (including withdrawal parent), proposal
    /// originals and certificate issuer. Ordering of independent jobs is not
    /// significant. Parent release and workspace are in the outer snapshot.
    pub fn manifest(&self, p: &Package) -> Result<String, Error> {
        let mut approvals = BTreeSet::new();
        let mut records = BTreeMap::new();
        for r in &self.reviews {
            let (task, input, response, decision) = &r.approval;
            let key = (&r.snapshot, &r.item);
            let value = (&r.fragment, &r.claim, task, input, response, decision,
                hash(archived(p, input)?), hash(archived(p, response)?), hash(archived(p, decision)?));
            if records.insert(key, value).is_some() || !approvals.insert(&r.approval) {
                return Err(Error::BadSource);
            }
        }
        if p.approvals.len() != approvals.len() || !p.approvals.iter().all(|a| approvals.contains(a)) {
            return Err(Error::BadSource);
        }
        let mut scopes = BTreeMap::new();
        for c in &self.certificates {
            let key = (&c.scope.snapshot, &c.scope.fragment, &c.scope.claim);
            let value = (&c.issued_in, &c.tasks, &c.producer, &c.issuer, &c.object,
                hash(archived(p, &c.object)?));
            if scopes.insert(key, value).is_some() { return Err(Error::BadSource); }
        }
        if records.is_empty() && scopes.is_empty() { return Ok("empty/1".into()); }
        let raw = serde_json::to_vec(&("triai-review-ledger/1", &p.release, &p.parent,
            records.into_iter().collect::<Vec<_>>(), scopes.into_iter().collect::<Vec<_>>()))
            .map_err(|_| Error::BadSource)?;
        Ok(format!("review/1/{}", hash(&raw)))
    }

    pub fn bind_publication(&self, p: &Package, publication: &Publication) -> Result<Publication, Error> {
        if p.release != publication.release { return Err(Error::BadSource); }
        let mut bound = publication.clone();
        bound.review_manifest = self.manifest(p)?;
        Ok(bound)
    }

    /// Non-workspace releases have their own verifier. For inventory-backed
    /// packages replay every anchor and reject a conflicting publication.
    pub(super) fn check_inventory(&self, p: &Package) -> Result<(), Error> {
        let origin = identity_key(&["inventory", "1"]);
        let mut manifest = None;
        for ((table, _), object, start, end, producer) in &p.sources {
            if table != "validTarget" || producer != &origin { continue; }
            let raw = archived(p, object)?;
            if *start != Nat::default() || *end != Nat::from(raw.len() as u64) {
                return Err(Error::BadSource);
            }
            let json: serde_json::Value = serde_json::from_slice(raw).map_err(|_| Error::BadSource)?;
            let publication: Publication = serde_json::from_value(json["publication"].clone())
                .map_err(|_| Error::BadSource)?;
            Snapshot::restore(raw, &publication).map_err(|_| Error::BadSource)?;
            if self.bind_publication(p, &publication)? != publication
                || manifest.is_some_and(|previous| previous != object)
            { return Err(Error::BadSource); }
            manifest = Some(object);
        }
        Ok(())
    }
}

use super::{approvals::{self, Authority}, verifier::Reviewed};
use triai_core::package::{EvidenceVerifier, History};

/// Resolve a complete authenticated queue batch in the staged dictionary.
/// The package holds original task and response bytes plus the signed
/// decisions. No task identifier is recovered by parsing a display label.
impl Ledger {
    pub fn from_bindings(
        staged: &Package, bindings: &[Binding], certificates: Vec<super::verifier::Certificate>,
    ) -> Result<Self, Error> {
        let dictionary = Dictionary::new(staged)?;
        let reviews = bindings.iter().map(|b| dictionary.bind(b)).collect::<Result<Vec<_>, _>>()?;
        Ok(Self { reviews, certificates })
    }

    /// Private staging only: replace one empty publication binding, never
    /// rewrite a published revision. History::preview rechecks allocations.
    fn seal_inventory(&self, p: &mut Package) -> Result<Publication, Error> {
        self.rebind_inventory(p, false)
    }

    fn rebind_inventory(&self, p: &mut Package, restore: bool) -> Result<Publication, Error> {
        let tag = identity_key(&["inventory", "1"]);
        let mut anchors = p.sources.iter().filter(|s| s.0.0 == "validTarget");
        let anchor = anchors.next().ok_or(Error::BadSource)?;
        if anchor.4 != tag || anchors.next().is_some() { return Err(Error::BadSource); }
        let object = anchor.1.clone();
        let ObjectId::Number(id) = &object else { return Err(Error::BadSource) };
        let raw = archived(p, &object)?;
        let old_len = Nat::from(raw.len() as u64);
        let json: serde_json::Value = serde_json::from_slice(raw).map_err(|_| Error::BadSource)?;
        let original: Publication = serde_json::from_value(json["publication"].clone())
            .map_err(|_| Error::BadSource)?;
        let snapshot = Snapshot::restore(raw, &original).map_err(|_| Error::BadSource)?;
        let mut publication = self.bind_publication(p, &original)?;
        if restore {
            if publication != original { return Err(Error::BadSource); }
            publication.review_manifest = "empty/1".into();
        } else if original.review_manifest != "empty/1" {
            return Err(Error::BadSource);
        }
        let bytes = snapshot.archive(&publication).map_err(|_| Error::BadSource)?;
        let old_key = identity_key(&[hash(raw)]);
        let (_, kind, key) = p.dictionary.iter_mut().find(|(n, _, _)| n == id)
            .ok_or(Error::BadSource)?;
        if kind != "manifest" || *key != old_key { return Err(Error::BadSource); }
        *key = identity_key(&[hash(&bytes)]);
        for (_, source, lo, hi, origin) in &mut p.sources {
            if source != &object { continue; }
            if *origin != tag || *lo != Nat::default() || *hi != old_len {
                return Err(Error::BadSource);
            }
            *hi = Nat::from(bytes.len() as u64);
        }
        p.objects.iter_mut().find(|(key, _)| key == &object)
            .ok_or(Error::BadSource)?.1 = bytes;
        Ok(publication)
    }

    /// Replay the original inventory against its strict source verifier.
    /// Only the reviewed package, never this temporary view, is publishable.
    pub(super) fn verify_anchor<V: EvidenceVerifier>(
        &self, p: &Package, sources: &V,
    ) -> Result<bool, Error> {
        let mut base = p.clone();
        self.rebind_inventory(&mut base, true)?;
        let anchor = base.sources.iter().find(|s| s.0.0 == "validTarget")
            .ok_or(Error::BadSource)?;
        Ok(sources.source(&base, anchor, archived(&base, &anchor.1)?))
    }

    /// One path for initial builds and incremental children. The authority
    /// provides the entire ordered ancestry, including empty review ledgers.
    /// Staging does not mutate the catalog or confer write authority.
    pub fn prepare<V: EvidenceVerifier>(
        &self,
        mut staged: Package,
        ancestry: &[(&[u8], &Ledger)],
        sources: V,
        authority: &dyn Authority,
    ) -> Result<(Package, Publication, Reviewed<V>), Error> {
        let mut history = History::default();
        let mut parent = None;
        for (raw, _) in ancestry {
            parent = Some(history.accept(raw)?);
        }
        if staged.parent.as_deref() != history.head() { return Err(Error::StaleParent); }
        if staged.rows.iter().any(|(table, _)| matches!(table.as_str(), "published" | "rejected"))
            || !staged.approvals.is_empty()
        { return Err(Error::BadSource); }
        staged.approvals = self.reviews.iter().map(|r| r.approval.clone()).collect();
        staged.approvals.sort();
        let publication = self.seal_inventory(&mut staged)?;
        // Validate the complete candidate ledger before deriving decisions.
        // No unchecked source may supply an extra conclusion or a certificate.
        let projected = approvals::project(&staged, parent.as_ref(), &self.reviews, authority)?;
        staged.rows.extend(projected.iter().map(|s| s.0.clone()));
        staged.sources.extend(projected);
        staged.rows.sort();
        staged.sources.sort();
        let bytes = serde_json::to_vec(&staged).map_err(|_| Error::BadPackage)?;
        let mut chain = ancestry.to_vec();
        chain.push((bytes.as_slice(), self));
        let verified = Reviewed::replay(sources, authority, chain)?;
        let package = history.preview(&bytes, Some(&verified))?;
        Ok((package, publication, verified))
    }
}

impl<V: EvidenceVerifier> Reviewed<V> {
    /// Restore Markdown from the independently pinned pre-review package.
    /// Reversing the inventory binding is not sufficient: an unrelated
    /// package could name the same release but contain other source files.
    pub fn restore_documents(
        &self, reviewed: &Package, ledger: &Ledger,
        original: &Package, pin: &str, files: &[crate::workspace::capture::File],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::workspace::sync_language::documents::Index, Error> {
        if cancelled() || !self.matches(reviewed)
            || original.release != reviewed.release || original.parent != reviewed.parent
            || !original.approvals.is_empty()
        { return Err(Error::BadSource); }
        reviewed.verify_evidence(self)?;
        let mut restored = reviewed.clone();
        let publication = ledger.rebind_inventory(&mut restored, true)?;
        let rows: BTreeSet<_> = restored.rows.iter().collect();
        let sources: BTreeSet<_> = restored.sources.iter().collect();
        let dictionary: BTreeSet<_> = restored.dictionary.iter().collect();
        let objects: BTreeMap<_,_> = restored.objects.iter().map(|(k,v)| (k,v)).collect();
        if !original.rows.iter().all(|row| rows.contains(row))
            || !original.sources.iter().all(|s| sources.contains(s))
            || !original.dictionary.iter().all(|d| dictionary.contains(d))
            || !original.objects.iter().all(|(k,v)| objects.get(k).copied()==Some(v))
            || restored.sources.iter().any(|s| {
                (s.4==identity_key(&["inventory","1"]) || matches!(s.0.0.as_str(),
                    "rangeAt" | "tokenRole" | "calleeName"))
                    && original.sources.binary_search(s).is_err()
            })
        { return Err(Error::BadSource); }
        crate::workspace::sync_language::documents::Index::restore(
            original, &publication, pin, files, cancelled,
        ).map_err(|_| Error::BadSource)
    }
}
