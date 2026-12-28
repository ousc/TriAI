//! One host-owned production round. The runner enforces the reserved execution
//! units as a hard limit. Model output cannot set priorities or renew budgets.
use super::{observation::Id, registry::Identity};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SliceKey {
    pub object: Id,
    pub start: u64,
    pub end: u64,
    pub digest: Id,
}

impl SliceKey {
    pub fn from_bytes(object: Id, start: u64, bytes: &[u8]) -> Result<Self, Error> {
        let length = u64::try_from(bytes.len()).map_err(|_| Error::InvalidSlice)?;
        let end = start.checked_add(length).ok_or(Error::InvalidSlice)?;
        if start == end {
            return Err(Error::InvalidSlice);
        }
        Ok(Self { object, start, end, digest: Sha256::digest(bytes).into() })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskKey {
    pub plugin: Identity,
    pub rule: String,
    pub rule_version: String,
    pub target: String,
    /// Digest of the host's canonical proposition including its conditions.
    pub proposition: Id,
    /// This order is also the ordinal table passed to proposal::parse.
    pub slices: Vec<SliceKey>,
    pub coverage: Id,
    pub input: Id,
    pub counterexamples: BTreeSet<Id>,
}

impl TaskKey {
    /// Normalize before assigning ordinals. A received or archived key must
    /// already be canonical: never silently rebind a response to new ordinals.
    pub fn canonical(mut self) -> Result<Self, Error> {
        self.slices.sort_unstable();
        self.slices.dedup();
        self.validate()?;
        Ok(self)
    }

    pub fn validate(&self) -> Result<(), Error> {
        for key in [&self.rule, &self.rule_version, &self.target] {
            if key.is_empty() || key.trim() != key || key.chars().any(char::is_control) {
                return Err(Error::InvalidKey);
            }
        }
        if self.slices.iter().any(|s| s.start >= s.end)
            || self.slices.windows(2).any(|pair| {
                let position = |s: &SliceKey| (s.object, s.start, s.end);
                position(&pair[0]) >= position(&pair[1])
            })
        {
            return Err(Error::InvalidSlice);
        }
        Ok(())
    }

    pub fn digest(&self) -> Result<Id, Error> {
        self.validate()?;
        let bytes = serde_json::to_vec(&("triai-production-task/1", self))
            .map_err(|_| Error::InvalidKey)?;
        Ok(Sha256::digest(bytes).into())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidKey,
    InvalidSlice,
    InvalidCost,
    NotDispatched,
    NotCandidate,
    NoNewEvidence,
    SliceBudget,
    CandidateBudget,
    VerificationBudget,
    RuntimeBudget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budget {
    pub slice_bytes: u64,
    pub candidates: u64,
    pub verifications: u64,
    pub runtime: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Job {
    pub key: TaskKey,
    /// If nonempty the only allowed dispatch is collection, never an Agent.
    pub missing: BTreeSet<Id>,
    pub unlocks: BTreeSet<Id>,
    pub estimated_cost: u64,
    pub runtime_limit: u64,
}

type Priority = (bool, Reverse<usize>, u64, Id);

impl Job {
    fn priority(&self, id: Id) -> Priority {
        (self.missing.is_empty(), Reverse(self.unlocks.len()), self.estimated_cost, id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Dispatch {
    Collect(Job),
    Propose(Job),
}

/// Host-attested changes only. Reordering slices, adjusting a priority or
/// replenishing the budget cannot create a new attempt.
pub enum Change {
    Material { input: Id, coverage: Id, added: Vec<SliceKey> },
    Counterexample(Id),
    Rule { plugin: Identity, version: String, input: Id },
}

#[derive(Debug)]
pub struct Queue {
    remaining: Budget,
    pending: BTreeMap<Id, Job>,
    order: BTreeSet<Priority>,
    /// A terminal refusal also consumes the key. Keep collection and proposal
    /// identities separate from the set of attempts actually allowed to verify.
    seen: BTreeSet<Id>,
    dispatched: BTreeSet<Id>,
    proposals: BTreeSet<Id>,
    candidates: BTreeSet<(Id, Id)>,
    verified: BTreeSet<(Id, Id, Id)>,
}

impl Queue {
    pub fn new(budget: Budget) -> Self {
        Self {
            remaining: budget,
            pending: BTreeMap::new(),
            order: BTreeSet::new(),
            seen: BTreeSet::new(),
            dispatched: BTreeSet::new(),
            proposals: BTreeSet::new(),
            candidates: BTreeSet::new(),
            verified: BTreeSet::new(),
        }
    }

    pub fn remaining(&self) -> Budget {
        self.remaining
    }

    /// Merge concurrent requests before dispatch. Missing dependencies take
    /// precedence even when another consumer requested a conversion first.
    pub fn enqueue(&mut self, job: Job) -> Result<bool, Error> {
        let id = job.key.digest()?;
        if job.runtime_limit == 0 {
            return Err(Error::InvalidCost);
        }
        if job.missing.is_empty() && job.key.slices.is_empty() {
            return Err(Error::InvalidSlice);
        }
        if self.seen.contains(&id) {
            return Ok(false);
        }
        if let Some(old) = self.pending.get_mut(&id) {
            self.order.remove(&old.priority(id));
            old.missing.extend(job.missing);
            old.unlocks.extend(job.unlocks);
            old.estimated_cost = old.estimated_cost.max(job.estimated_cost);
            old.runtime_limit = old.runtime_limit.min(job.runtime_limit);
            self.order.insert(old.priority(id));
            return Ok(false);
        }
        self.order.insert(job.priority(id));
        self.pending.insert(id, job);
        Ok(true)
    }

    /// The caller records the refused task as unresolved and can continue
    /// with smaller jobs. Check both limits before charging either one.
    pub fn pop(&mut self) -> Option<Result<Dispatch, (TaskKey, Error)>> {
        let (_, _, _, id) = self.order.pop_first()?;
        let job = self.pending.remove(&id)?;
        self.seen.insert(id);
        let Some(bytes) = job.key.slices.iter().try_fold(self.remaining.slice_bytes,
            |left, s| left.checked_sub(s.end - s.start)) else {
            return Some(Err((job.key, Error::SliceBudget)));
        };
        let Some(time) = self.remaining.runtime.checked_sub(job.runtime_limit) else {
            return Some(Err((job.key, Error::RuntimeBudget)));
        };
        self.remaining.slice_bytes = bytes;
        self.remaining.runtime = time;
        self.dispatched.insert(id);
        if job.missing.is_empty() {
            self.proposals.insert(id);
            Some(Ok(Dispatch::Propose(job)))
        } else {
            Some(Ok(Dispatch::Collect(job)))
        }
    }

    /// Consume the previous dispatch with its updated dependency frontier.
    /// Only the change below may alter the immutable task identity.
    pub fn reopen(&mut self, mut job: Job, change: Change) -> Result<bool, Error> {
        if !self.dispatched.contains(&job.key.digest()?) {
            return Err(Error::NotDispatched);
        }
        let key = &mut job.key;
        match change {
            Change::Material { input, coverage, added } => {
                if input == key.input || !added.iter().any(|s| key.slices.binary_search(s).is_err()) {
                    return Err(Error::NoNewEvidence);
                }
                key.input = input;
                key.coverage = coverage;
                key.slices.extend(added);
                job.key = job.key.canonical()?;
            }
            Change::Counterexample(id) => {
                if !self.proposals.contains(&key.digest()?) || !key.counterexamples.insert(id) {
                    return Err(Error::NoNewEvidence);
                }
            }
            Change::Rule { plugin, version, input } => {
                if plugin.scene != key.plugin.scene
                    || (plugin == key.plugin && version == key.rule_version)
                {
                    return Err(Error::NoNewEvidence);
                }
                key.plugin = plugin;
                key.rule_version = version;
                key.input = input;
            }
        }
        self.enqueue(job)
    }

    /// Candidate identity is the host-normalized conversion, not response bytes.
    pub fn candidate(&mut self, task: &TaskKey, candidate: Id) -> Result<bool, Error> {
        let id = task.digest()?;
        if !self.proposals.contains(&id) {
            return Err(Error::NotDispatched);
        }
        if self.candidates.contains(&(id, candidate)) {
            return Ok(false);
        }
        self.remaining.candidates = self.remaining.candidates.checked_sub(1)
            .ok_or(Error::CandidateBudget)?;
        self.candidates.insert((id, candidate));
        Ok(true)
    }

    /// Reserve one independent host recheck before calling the verifier.
    /// Reusing a conversion at a different site still requires a new check.
    pub fn verify(&mut self, task: &TaskKey, candidate: Id, site: Id, cost: u64)
        -> Result<bool, Error>
    {
        let id = task.digest()?;
        if !self.candidates.contains(&(id, candidate)) {
            return Err(Error::NotCandidate);
        }
        if self.verified.contains(&(id, candidate, site)) {
            return Ok(false);
        }
        if cost == 0 {
            return Err(Error::InvalidCost);
        }
        let checks = self.remaining.verifications.checked_sub(1).ok_or(Error::VerificationBudget)?;
        let time = self.remaining.runtime.checked_sub(cost).ok_or(Error::RuntimeBudget)?;
        self.remaining.verifications = checks;
        self.remaining.runtime = time;
        self.verified.insert((id, candidate, site));
        Ok(true)
    }
}
