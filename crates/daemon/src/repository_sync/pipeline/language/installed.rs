//! Installation-owned bindings. The producer has no authority to issue
//! pins. A replaced pin needs a new installation, never a reactivated grant.
use super::{Grants, Id, Materials, Plan, Failure, intake, review};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::{Arc, atomic::{AtomicBool, Ordering}}};

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct Selection {
    pub tracking: String,
    pub snapshot: String,
    pub parent: Option<String>,
}

impl Selection {
    pub fn of(plan: &Plan) -> Self {
        Self {
            tracking: plan.id.clone(),
            snapshot: plan.snapshot.fingerprint(),
            parent: plan.previous.as_ref().map(|p| p.release.clone()),
        }
    }
}

pub struct Approval {
    pub selection: Selection,
    pub generation: u64,
    pub input: Id,
    pub lock: Id,
    pub trace: Id,
}

#[derive(Clone)]
pub struct Revocation(Arc<AtomicBool>);
impl Revocation {
    pub fn revoke(&self) { self.0.store(true, Ordering::Release); }
}

type Fetch = dyn Fn(&Plan, &dyn Fn() -> bool) -> Result<Arc<Materials>, Failure> + Send + Sync;
type Observe = dyn Fn(&Plan, &review::Report) -> Result<(), Failure> + Send + Sync;
type Missing = dyn Fn(&Plan, &[intake::Gap]) + Send + Sync;

pub struct Bindings {
    approvals: BTreeMap<Selection, Approval>,
    revoked: Revocation,
    analysis: Box<dyn review::installed::Factory>,
    fetch: Box<Fetch>,
    observe: Box<Observe>,
    missing: Box<Missing>,
}

impl Bindings {
    /// The callbacks belong to the local collector and restricted queue.
    /// Neither is invoked from a catalog transaction.
    pub fn open(approved: Vec<Approval>, analysis: Box<dyn review::installed::Factory>,
        fetch: Box<Fetch>, observe: Box<Observe>, missing: Box<Missing>,
    ) -> Result<(Self, Revocation), Failure> {
        if approved.is_empty() { return Err(Failure::Missing); }
        let mut approvals = BTreeMap::new();
        for pin in approved {
            if pin.generation == 0 || pin.selection.tracking.is_empty()
                || pin.selection.snapshot.is_empty() || pin.input == [0; 32]
                || pin.lock == [0; 32] || pin.trace == [0; 32]
                || approvals.insert(pin.selection.clone(), pin).is_some()
            { return Err(Failure::Invalid); }
        }
        let revoked = Revocation(Arc::new(AtomicBool::new(false)));
        Ok((Self { approvals, revoked: revoked.clone(), analysis, fetch, observe, missing }, revoked))
    }

    fn pin(&self, plan: &Plan) -> Option<&Approval> {
        if self.revoked.0.load(Ordering::Acquire) { return None; }
        self.approvals.get(&Selection::of(plan)).filter(|p| p.generation == plan.generation)
    }
}

impl Grants for Bindings {
    fn live(&self, plan: &Plan) -> bool { self.pin(plan).is_some() }

    fn approved_lock(&self, plan: &Plan, input: Id) -> Option<Id> {
        self.pin(plan).filter(|pin| pin.input == input).map(|pin| pin.lock)
    }

    fn materials(&self, plan: &Plan, live: &dyn Fn() -> bool) -> Result<Arc<Materials>, Failure> {
        let pin = self.pin(plan).ok_or(Failure::Unauthorized)?;
        if !live() { return Err(Failure::Cancelled); }
        let raw = (self.fetch)(plan, live)?;
        if raw.domain.report != pin.trace || Id::from(Sha256::digest(&raw.trace)) != pin.trace
            || Id::from(Sha256::digest(&raw.lock)) != pin.lock
            || raw.domain.snapshot != pin.selection.snapshot || raw.entry.mount != plan.snapshot.inputs().root
        { return Err(Failure::Unauthorized); }
        if !live() || !self.live(plan) { return Err(Failure::Cancelled); }
        Ok(raw)
    }

    fn missing(&self, plan: &Plan, gaps: &[intake::Gap]) {
        if self.live(plan) { (self.missing)(plan, gaps); }
    }

    fn analysis(&self) -> &dyn review::installed::Factory { self.analysis.as_ref() }

    fn diagnostics(&self, plan: &Plan, report: &review::Report) -> Result<(), Failure> {
        if self.approved_lock(plan, report.input()).is_none() { return Err(Failure::Unauthorized); }
        (self.observe)(plan, report)?;
        if !self.live(plan) { return Err(Failure::Cancelled); }
        Ok(())
    }
}
