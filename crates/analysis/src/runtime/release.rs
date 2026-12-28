//! Detached runtime publication. The host pins the manifest independently
//! of the collectors. It names original objects and adapters, never rows.
//! A new publication replays each adapter and joins approved local IDs to
//! the canonical dictionary. No collector may supply language annotations.
use super::{Kind, Report, events::Events};
use crate::{
    contract::{Owner, owner},
    publish::{Key, Policy},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
use triai_core::{
    package::{Approval, Error, EvidenceVerifier, History, Identity, Nat, ObjectId, Package,
        Row, Source, identity_key},
    workspace::{Snapshot, snapshot::Publication},
};

pub type DigestId = [u8; 32];
type Result<T> = std::result::Result<T, Error>;
pub const FORMAT: &str = "triai-runtime/1";
const PREFIX: &str = "triai-runtime/1/";
const RESERVED: &str = "~runtime-";
const BAD: Error = Error::BadSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Adapter {
    Routes, Fields, Rpc, Ipc, Regions, Abi, Event, Causality, Window,
}

/// From the trusted release coordinator. The version and producer family
/// must additionally match publish::Policy. A certificate issuer has a
/// separate grant for each inventory it may attest.
#[derive(Clone)]
pub struct Grant {
    pub manifest: DigestId,
    pub deployment: Nat,
    pub permissions: BTreeSet<(String, Adapter)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Original {
    /// Raw producer header, preserved byte-for-byte together with its object.
    pub header: Vec<u8>,
    pub object: DigestId,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub adapter: Adapter,
    pub report: Original,
    pub event: Option<Nat>,
    pub proof: Option<Original>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub base: DigestId,
    pub release: String,
    pub deployment: Nat,
    pub runs: BTreeSet<String>,
    /// Report-local number -> (kind, canonical identity). Existing identities
    /// can be referenced; new runtime-only IDs are allocated after static IDs.
    pub dictionary: Vec<Identity>,
    pub reports: Vec<Entry>,
}

fn digest(bytes: &[u8]) -> DigestId { Sha256::digest(bytes).into() }
fn object(label: &str, id: &DigestId) -> ObjectId {
    let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
    ObjectId::Name(format!("{PREFIX}{label}/{hex}"))
}
fn runtime(id: &ObjectId) -> bool {
    matches!(id, ObjectId::Name(name) if name.starts_with(PREFIX))
}
fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| BAD)
}
pub fn base_digest(p: &Package) -> Result<DigestId> { Ok(digest(&encode(p)?)) }

pub struct Batch {
    grant: Grant,
    manifest: Manifest,
    raw: Vec<u8>,
    objects: BTreeMap<DigestId, Arc<[u8]>>,
}

impl Batch {
    /// Missing originals, unlisted originals and checksum aliases fail before
    /// issuing an identity. Permissions and versions are rechecked at attach.
    pub fn open(grant: &Grant, raw: &[u8], objects: BTreeMap<DigestId, Arc<[u8]>>) -> Result<Self> {
        if raw.len() > 8*1024*1024 || digest(raw) != grant.manifest { return Err(BAD); }
        let manifest: Manifest = serde_json::from_slice(raw).map_err(|_| BAD)?;
        if manifest.format != FORMAT || manifest.deployment != grant.deployment
            || manifest.reports.is_empty() || manifest.reports.len() > 16384
        { return Err(BAD); }
        let mut expected = BTreeSet::new();
        for e in &manifest.reports {
            if (e.adapter == Adapter::Event) != e.event.is_some()
                || (e.proof.is_some() && !matches!(e.adapter, Adapter::Causality | Adapter::Window))
            { return Err(BAD); }
            expected.insert(e.report.object);
            if let Some(proof) = &e.proof { expected.insert(proof.object); }
        }
        if !objects.keys().eq(expected.iter()) { return Err(BAD); }
        let mut left = 128*1024*1024usize;
        for (id, bytes) in &objects {
            left = left.checked_sub(bytes.len()).ok_or(BAD)?;
            if digest(bytes) != *id { return Err(BAD); }
        }
        Ok(Self { grant: grant.clone(), manifest, raw: raw.to_vec(), objects })
    }

    fn decode(&self, policy: &Policy, spec: &Original, adapter: Adapter, family: Owner)
        -> Result<Report> {
        let report = Report::decode(&spec.header, self.objects.get(&spec.object).ok_or(BAD)?.clone())
            .map_err(|_| BAD)?;
        let h = report.header();
        let (version, owner) = policy.versions.get(&h.producer).ok_or(BAD)?;
        if &h.version != version || *owner != family || h.deployment != self.grant.deployment
            || !self.grant.permissions.contains(&(h.producer.clone(), adapter))
            || (family == Owner::Certificate && h.kind != Kind::Coverage)
        { return Err(BAD); }
        Ok(report)
    }

    pub fn attach(&self, history: &History, policy: &Policy, base: &Package) -> Result<Package> {
        if base.release != self.manifest.release || base_digest(base)? != self.manifest.base
            || base.objects.iter().any(|(id,_)| runtime(id))
            || base.dictionary.iter().any(|(_,kind,_)| kind.starts_with(RESERVED))
            || !base.approvals.is_empty()
            || base.rows.iter().any(|(name,_)| matches!(owner(name), Some(Owner::Runtime))
                || matches!(name.as_str(), "closedGroup" | "fullCapture"))
        { return Err(BAD); }
        history.preview(&encode(base)?, None)?;
        let mut p = base.clone();
        let mut events = Events::default();
        let mut runs = BTreeSet::new();
        let mut projected = Vec::new();
        let mut left = 128*1024*1024usize;
        for e in &self.manifest.reports {
            let r = self.decode(policy, &e.report, e.adapter, Owner::Runtime)?;
            left = left.checked_sub(r.excerpt().len()).ok_or(BAD)?;
            if let Some(event) = &e.event {
                let Kind::Event(key) = &r.header().kind else { return Err(BAD) };
                runs.insert(key.run.clone());
                let rows = events.insert(event.clone(), r.clone()).map_err(|_| BAD)?;
                projected.push((e.report.object, r, rows));
            } else if e.adapter == Adapter::Window || e.adapter == Adapter::Causality {
                // A window may report zero events. Its run remains part of
                // the publication even when absence is independently proved.
                #[derive(Deserialize)]
                struct Run { run: Nat }
                #[derive(Deserialize)]
                struct Capture { window: Run }
                let input = if e.adapter == Adapter::Window {
                    r.declaration::<Capture>().map_err(|_| BAD)?.window
                } else {
                    r.declaration::<Run>().map_err(|_| BAD)?
                };
                runs.insert(input.run);
            }
        }
        let run_names = self.names(&runs)?;
        if run_names != self.manifest.runs { return Err(BAD); }
        if !run_names.is_empty() { replace_runs(&mut p, &BTreeSet::new(), &run_names)?; }
        let ids = self.allocate(history, &mut p)?;
        self.declarations(policy, &p, &ids, &events, &mut projected, &mut left)?;
        let mut sources = BTreeSet::from_iter(p.sources);
        for (hash, report, rows) in projected {
            let family = policy.versions.get(&report.header().producer).ok_or(BAD)?.1;
            for mut row in rows {
                if owner(&row.0) != Some(family) { return Err(BAD); }
                translate(&mut row, &ids)?;
                sources.insert(report.source(row, object("object", &hash)));
            }
        }
        p.objects.push((object("manifest", &self.grant.manifest), self.raw.clone()));
        for (id, bytes) in &self.objects {
            p.objects.push((object("object", id), bytes.to_vec()));
        }
        p.objects.sort_unstable_by(|a,b| a.0.cmp(&b.0));
        p.sources = sources.into_iter().collect();
        normalize(&mut p);
        history.preview(&encode(&p)?, None)
    }

    pub fn runs(&self) -> &BTreeSet<String> { &self.manifest.runs }

    fn names(&self, runs: &BTreeSet<Nat>) -> Result<BTreeSet<String>> {
        let mut names = BTreeSet::new();
        for (n,kind,key) in &self.manifest.dictionary {
            if !runs.contains(n) { continue; }
            let [name]: [String;1] = serde_json::from_str(key).map_err(|_| BAD)?;
            if kind != "~runtime-run" || name.trim().is_empty() || !names.insert(name) {
                return Err(BAD);
            }
        }
        if names.len() != runs.len() { return Err(BAD); }
        Ok(names)
    }

    fn allocate(&self, history: &History, p: &mut Package) -> Result<BTreeMap<Nat,Nat>> {
        let mut keys: BTreeSet<Key> = p.dictionary.iter()
            .map(|(_,k,v)| (k.clone(),v.clone())).collect();
        let mut local = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for (n,k,v) in &self.manifest.dictionary {
            let key = (k.clone(),v.clone());
            if (!k.starts_with(RESERVED) && !keys.contains(&key))
                || !seen.insert(key.clone()) || local.insert(n.clone(),key.clone()).is_some()
            { return Err(BAD); }
            keys.insert(key);
        }
        let dictionary = history.allocate(keys)?;
        let assigned: BTreeMap<_,_> = dictionary.iter().map(|(n,k,v)| ((k.clone(),v.clone()),n)).collect();
        if p.dictionary.iter().any(|(n,k,v)| assigned.get(&(k.clone(),v.clone())).copied() != Some(n)) {
            return Err(BAD);
        }
        let mut ids = BTreeMap::new();
        for (n,key) in local { ids.insert(n, (*assigned.get(&key).ok_or(BAD)?).clone()); }
        p.dictionary = dictionary;
        Ok(ids)
    }

    fn declarations(&self, policy: &Policy, p: &Package, ids: &BTreeMap<Nat,Nat>,
        events: &Events, projected: &mut Vec<(DigestId, Report, Vec<Row>)>, left: &mut usize)
        -> Result<()> {
        let mut causal = BTreeSet::new();
        let mut windows = BTreeSet::new();
        for e in &self.manifest.reports {
            if e.adapter == Adapter::Event { continue; }
            let r = self.decode(policy, &e.report, e.adapter, Owner::Runtime)?;
            let proof = e.proof.as_ref().map(|spec|
                self.decode(policy, spec, e.adapter, Owner::Certificate)).transpose()?;
            for report in std::iter::once(&r).chain(proof.iter()) {
                *left = left.checked_sub(report.excerpt().len()).ok_or(BAD)?;
            }
            let mut certs = Vec::new();
            let rows = match e.adapter {
                Adapter::Routes => super::routes::project(&r).map_err(|_| BAD)?,
                Adapter::Fields => {
                    let mut endpoints = Vec::new();
                    for item in self.manifest.reports.iter().filter(|e| e.adapter == Adapter::Rpc) {
                        let rpc = self.decode(policy, &item.report, Adapter::Rpc, Owner::Runtime)?;
                        if rpc.header().build == r.header().build {
                            *left = left.checked_sub(rpc.excerpt().len()).ok_or(BAD)?;
                            endpoints.push(super::rpc::project(&rpc).map_err(|_| BAD)?);
                        }
                    }
                    super::fields::wire::verify_projection(&r,p,ids,&endpoints).map_err(|_| BAD)?
                }
                Adapter::Regions => super::regions::project(&r).map_err(|_| BAD)?,
                Adapter::Abi => super::abi::project(&r).map_err(|_| BAD)?,
                Adapter::Rpc | Adapter::Ipc => {
                    let mut binding = if e.adapter == Adapter::Rpc { super::rpc::project(&r) }
                        else { super::ipc::project(&r) }.map_err(|_| BAD)?;
                    translate(&mut binding.annotation, ids)?;
                    if p.rows.binary_search(&binding.annotation).is_err() { return Err(BAD); }
                    if e.adapter == Adapter::Rpc {
                        super::rpc::verify_projection(&r,p,ids,&binding.annotation).map_err(|_| BAD)?;
                    }
                    binding.protocol
                }
                Adapter::Causality => {
                    #[derive(Deserialize)]
                    struct Run { run: Nat }
                    let run = r.declaration::<Run>().map_err(|_| BAD)?.run;
                    if !causal.insert(run) { return Err(BAD); }
                    let result = super::causality::project(events,&r,proof.as_ref(),
                        |issuer| proof.as_ref().is_some_and(|q| std::ptr::eq(q,issuer)))
                        .map_err(|_| BAD)?;
                    certs = result.certificates;
                    result.runtime
                }
                Adapter::Window => {
                    #[derive(Deserialize)]
                    struct Window { snapshot: Nat, run: Nat, scope: Nat, key: Nat }
                    #[derive(Deserialize)]
                    struct Input { window: Window }
                    let w = r.declaration::<Input>().map_err(|_| BAD)?.window;
                    if !windows.insert((w.snapshot,w.run,w.scope,w.key)) { return Err(BAD); }
                    let mut capture = super::coverage::Capture::default();
                    capture.replace(events,&r,proof.as_ref(),
                        |issuer| proof.as_ref().is_some_and(|q| std::ptr::eq(q,issuer)))
                        .map_err(|_| BAD)?;
                    certs.extend(capture.certificate().cloned());
                    capture.runtime().to_vec()
                }
                Adapter::Event => return Err(BAD),
            };
            projected.push((e.report.object,r,rows));
            if let (Some(spec),Some(proof)) = (&e.proof,proof) {
                projected.push((spec.object,proof,certs));
            }
        }
        Ok(())
    }
}

/// Parent roles share the same local identity as correlation roles. Do not
/// translate sizes, generations, offsets, observation values or stage codes.
fn translate(row: &mut Row, ids: &BTreeMap<Nat,Nat>) -> Result<()> {
    for (i,value) in row.1.iter_mut().enumerate() {
        let scalar = match row.0.as_str() {
            "readRegion" | "writeRegion" => (2..=4).contains(&i),
            "eventRow" => i == 2 || i == 4,
            "gateValue" | "protocolTag" | "regionOwner" => i == 2,
            "fieldSlot" => i == 1,
            "observation" => i >= 3,
            _ => false,
        };
        if !scalar { *value = ids.get(value).ok_or(BAD)?.clone(); }
    }
    Ok(())
}

fn normalize(p: &mut Package) {
    p.sources.sort_unstable();
    p.rows = p.sources.iter().map(|s| s.0.clone()).collect();
    p.rows.dedup();
    p.ids = (0..=4).map(Nat::from).chain(p.dictionary.iter().map(|i| i.0.clone()))
        .chain(p.rows.iter().flat_map(|r| r.1.iter().cloned())).collect::<BTreeSet<_>>()
        .into_iter().collect();
}

/// Rewrite only the canonical workspace inventory, preserving its target,
/// revisions and non-run metadata. Non-workspace packages use Manifest.runs.
fn replace_runs(p: &mut Package, previous: &BTreeSet<String>, next: &BTreeSet<String>) -> Result<()> {
    let mut targets = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let Some(first) = targets.next() else { return Ok(()) };
    if targets.next().is_some() || first.4 != identity_key(&["inventory","1"]) { return Err(BAD); }
    let object = first.1.clone();
    let ObjectId::Number(id) = &object else { return Err(BAD) };
    let (_,bytes) = p.objects.iter_mut().find(|(k,_)| k == &object).ok_or(BAD)?;
    #[derive(Deserialize)]
    struct Inventory { publication: Publication }
    let mut publication = serde_json::from_slice::<Inventory>(bytes).map_err(|_| BAD)?.publication;
    if publication.release != p.release || &publication.runs != previous { return Err(BAD); }
    let snapshot = Snapshot::restore(bytes,&publication).map_err(|_| BAD)?;
    publication.runs = next.clone();
    let updated = snapshot.archive(&publication).map_err(|_| BAD)?;
    let key = |b: &[u8]| identity_key(&[format!("{:x}",Sha256::digest(b))]);
    let (_,kind,old) = p.dictionary.iter_mut().find(|(n,_,_)| n == id).ok_or(BAD)?;
    if kind != "manifest" || *old != key(bytes) { return Err(BAD); }
    *old = key(&updated);
    for (_,k,lo,hi,producer) in &mut p.sources {
        if k != &object { continue; }
        if *producer != identity_key(&["inventory","1"]) || *lo != Nat::from(0)
            || *hi != Nat::from(bytes.len() as u64) { return Err(BAD); }
        *hi = Nat::from(updated.len() as u64);
    }
    *bytes = updated;
    Ok(())
}

/// Reconstruct from the package alone. Compare the *entire* projection, not
/// just submitted rows: deletions, extra sources and substituted objects fail.
fn restore(history: &History, policy: &Policy, grant: &Grant, p: &Package)
    -> Result<(Package, BTreeSet<String>)> {
    let manifest_id = object("manifest", &grant.manifest);
    let objects: BTreeMap<_,_> = p.objects.iter().map(|(id,b)| (id,b.as_slice())).collect();
    if objects.len() != p.objects.len() { return Err(BAD); }
    let raw = *objects.get(&manifest_id).ok_or(BAD)?;
    if raw.len() > 8*1024*1024 || digest(raw) != grant.manifest { return Err(BAD); }
    let manifest: Manifest = serde_json::from_slice(raw).map_err(|_| BAD)?;
    let mut reports = BTreeMap::new();
    let mut left = 128*1024*1024usize;
    for entry in &manifest.reports {
        for source in std::iter::once(&entry.report).chain(entry.proof.iter()) {
            if reports.contains_key(&source.object) { continue; }
            let bytes = *objects.get(&object("object",&source.object)).ok_or(BAD)?;
            left = left.checked_sub(bytes.len()).ok_or(BAD)?;
            reports.insert(source.object, Arc::<[u8]>::from(bytes));
        }
    }
    let batch = Batch::open(grant,raw,reports)?;
    let mut base = p.clone();
    base.objects.retain(|(id,_)| !runtime(id));
    base.sources.retain(|s| !runtime(&s.1));
    base.dictionary.retain(|(_,kind,_)| !kind.starts_with(RESERVED));
    if !batch.runs().is_empty() { replace_runs(&mut base,batch.runs(),&BTreeSet::new())?; }
    normalize(&mut base);
    if batch.attach(history,policy,&base)? != *p { return Err(BAD); }
    Ok((base,manifest.runs))
}

/// Single-package proof of a completed detached replay. Does not authorize
/// any human decision, a different package, or a later policy revision.
pub struct Verified(DigestId);

impl EvidenceVerifier for Verified {
    fn attest_sources(&self, p: &Package) -> Option<bool> {
        Some(base_digest(p).is_ok_and(|id| id == self.0))
    }
    fn source(&self, _: &Package, _: &Source, _: &[u8]) -> bool { false }
    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool { false }
}

pub fn replay(history: &History, policy: &Policy, grant: &Grant, p: &Package,
    static_verifier: &dyn EvidenceVerifier) -> Result<Verified> {
    replay_with(history,policy,grant,p,|base,_| base.verify_evidence(static_verifier))
}

pub(crate) fn replay_with(history: &History, policy: &Policy, grant: &Grant, p: &Package,
    check: impl FnOnce(Package,BTreeSet<String>) -> Result<()>) -> Result<Verified> {
    let (base,runs) = restore(history,policy,grant,p)?;
    check(base,runs)?;
    Ok(Verified(base_digest(p)?))
}
