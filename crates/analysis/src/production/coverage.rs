//! One immutable scan per scene, frozen input and validation domain.
//! Scan coverage is independent of how many candidates a scanner emitted.
use super::observation::{Claim, Id, Observation, Status, Support};
use super::registry::Identity;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Open,
    /// Exhaustive set of eligible input units, supplied by the host.
    Closed(BTreeSet<Id>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    Success,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    OutsideScope,
    ConflictingScan,
    WrongIdentity,
    MissingReason,
}

#[derive(Debug)]
pub struct Coverage {
    scene: Identity,
    version: String,
    input: Id,
    domain: Id,
    scope: Scope,
    scans: BTreeMap<Id, Scan>,
    observations: BTreeSet<Id>,
    candidates: BTreeSet<Claim>,
    verified: BTreeMap<Claim, BTreeSet<Id>>,
    pending: BTreeMap<(Claim, String), BTreeSet<Id>>,
    accepted: BTreeMap<Id, Claim>,
    withdrawn: BTreeMap<Id, BTreeSet<String>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Summary<'a> {
    pub scene: Identity,
    pub input: Id,
    pub domain: Id,
    pub scope: &'a Scope,
    pub successful: usize,
    pub failed: usize,
    pub scan_fraction: Option<(usize, NonZeroUsize)>,
    pub direct: usize,
    pub candidates: usize,
    pub verified: usize,
    pub pending: &'a BTreeMap<(Claim, String), BTreeSet<Id>>,
    pub withdrawn: &'a BTreeMap<Id, BTreeSet<String>>,
}

impl Coverage {
    pub fn new(scene: Identity, input: Id, domain: Id, scope: Scope) -> Self {
        let v = scene.version;
        Self {
            scene, input, domain, scope,
            version: format!("{}.{}.{}", v.major, v.minor, v.patch),
            scans: BTreeMap::new(),
            observations: BTreeSet::new(),
            candidates: BTreeSet::new(),
            verified: BTreeMap::new(),
            pending: BTreeMap::new(),
            accepted: BTreeMap::new(),
            withdrawn: BTreeMap::new(),
        }
    }

    pub fn scan(&mut self, unit: Id, result: Scan) -> Result<(), Error> {
        if matches!(&self.scope, Scope::Closed(keys) if !keys.contains(&unit)) {
            return Err(Error::OutsideScope);
        }
        if matches!(&result, Scan::Failed(reason) if reason.trim().is_empty()) {
            return Err(Error::MissingReason);
        }
        if self.scans.get(&unit).is_some_and(|prior| prior != &result) {
            return Err(Error::ConflictingScan);
        }
        self.scans.insert(unit, result);
        Ok(())
    }

    pub fn record(&mut self, domain: Id, obs: &Observation) -> Result<(), Error> {
        let r = obs.record();
        if domain != self.domain || r.claim.input != self.input
            || r.producer.scene != self.scene.scene.as_str() || r.producer.version != self.version
        {
            return Err(Error::WrongIdentity);
        }
        match &r.status {
            Status::Observed => { self.observations.insert(obs.id()); }
            Status::Candidate => { self.candidates.insert(r.claim.clone()); }
            _ => {}
        }
        if !self.withdrawn.contains_key(&obs.id()) {
            for reason in Self::reasons(obs) {
                self.pending.entry(reason).or_default().insert(obs.id());
            }
        }
        Ok(())
    }

    fn reasons(obs: &Observation) -> impl Iterator<Item = (Claim, String)> + '_ {
        let record = obs.record();
        let unknown = match &record.status {
            Status::Unknown { reason } => Some(reason),
            _ => None,
        };
        record.missing.iter().chain(unknown).map(move |item| (record.claim.clone(), item.clone()))
    }

    pub fn accept(&mut self, domain: Id, proof: &Support) -> Result<(), Error> {
        let obs = proof.observation();
        self.record(domain, obs)?;
        if !self.withdrawn.contains_key(&obs.id()) {
            // Distinct inherited guards give distinct conditional conclusions.
            let mut effective = obs.claim().clone();
            effective.conditions = proof.conditions().to_vec();
            if self.accepted.get(&obs.id()).is_some_and(|prior| prior != &effective) {
                return Err(Error::WrongIdentity);
            }
            self.accepted.insert(obs.id(), effective.clone());
            self.verified.entry(effective).or_default().insert(obs.id());
        }
        Ok(())
    }

    // Tombstones also apply when a replay encounters the withdrawal first.
    pub fn withdraw(&mut self, domain: Id, obs: &Observation, reason: &str) -> Result<(), Error> {
        if reason.trim().is_empty() { return Err(Error::MissingReason); }
        self.record(domain, obs)?;
        self.withdrawn.entry(obs.id()).or_default().insert(reason.to_owned());
        for reason in Self::reasons(obs) {
            if let Some(ids) = self.pending.get_mut(&reason) {
                ids.remove(&obs.id());
                if ids.is_empty() { self.pending.remove(&reason); }
            }
        }
        if let Some(claim) = self.accepted.remove(&obs.id()) {
            if let Some(ids) = self.verified.get_mut(&claim) {
                ids.remove(&obs.id());
                if ids.is_empty() { self.verified.remove(&claim); }
            }
        }
        Ok(())
    }

    pub fn summary(&self) -> Summary<'_> {
        let successful = self.scans.values().filter(|s| matches!(s, Scan::Success)).count();
        Summary {
            scene: self.scene, input: self.input, domain: self.domain, scope: &self.scope,
            successful, failed: self.scans.len() - successful,
            scan_fraction: match &self.scope {
                Scope::Open => None,
                Scope::Closed(keys) => NonZeroUsize::new(keys.len()).map(|n| (successful, n)),
            },
            direct: self.observations.len(),
            candidates: self.candidates.len(),
            verified: self.verified.len(),
            pending: &self.pending,
            withdrawn: &self.withdrawn,
        }
    }
}
