//! One independently approved replay installation per input and generation.
//! Only the installation supplies the grammar handles and the review store.
//! A lock digest coming from the proposed package is never an approval.
use super::{Fields, Id, Policy, Request, intake};
use super::super::project::installed::{Host, Installed as Reviewer};
use crate::{compiler::delivery::Pinned, workspace::frozen::Strategy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, sync::atomic::{AtomicBool, Ordering}};

pub const FORMAT: &str = "triai-s02-replay/1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub format: String,
    pub input: Id,
    pub parent: Option<String>,
    pub implementations: (Id, Id),
    pub request: Id,
    pub tools: Id,
    pub frontend: Id,
    pub projection: Id,
}

#[derive(Debug)]
pub enum Error { Invalid, Denied, Missing }

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

fn seal(value: &impl Serialize) -> Result<Id, Error> {
    serde_json::to_vec(value).map(|raw| digest(&raw)).map_err(|_| Error::Invalid)
}

/// Pin actual material bytes, including unselected entries of the supplied
/// object store. The frozen tree identity covers files, modes and externals.
pub fn request_digest(req: &Request<'_>) -> Result<Id, Error> {
    let root = &req.workspace.root;
    let snapshot = req.workspace.capture.snapshot();
    let publication = snapshot.archive(req.publication).map_err(|_| Error::Invalid)?;
    let trace = digest(req.trace.ok_or(Error::Missing)?);
    if !root.failures.is_empty() || root.revision.as_ref() != Some(snapshot.root())
        || root.entry.mount != snapshot.inputs().root || req.domain.snapshot != snapshot.fingerprint()
        || req.domain.report != trace || req.domain.inventory.is_none()
        || !req.domain.unresolved.is_empty() || req.objects.iter().any(|(id, bytes)| *id != digest(bytes))
    { return Err(Error::Invalid); }
    let entry = &root.entry;
    let strategy = match &entry.strategy {
        Strategy::ReadOnly => ("read", None),
        Strategy::Copy => ("copy", None),
        Strategy::Mirror { upstream } => ("mirror", upstream.as_ref()),
    };
    let tree = (root.content_id().ok_or(Error::Missing)?, &entry.address, &entry.role,
        strategy, &entry.scope, entry.submodules.iter().collect::<Vec<_>>());
    let env = req.environment;
    seal(&("s02/replay-input/1", digest(&publication), tree, req.domain, trace,
        req.objects.keys().collect::<Vec<_>>(), &env.language, &env.conditions, &env.capabilities,
        req.root_module, req.module_targets, req.script_tool, req.limits))
}

/// Actual handles are installation-owned. Include the pinned grammar sources
/// and the full ordered arguments, external versions and coverage contract.
pub fn tools_digest(tools: &[intake::Tool]) -> Result<Id, Error> {
    if tools.is_empty() { return Err(Error::Missing); }
    let mut pins = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for tool in tools {
        let env = &tool.environment;
        let manifest = &tool.manifest;
        let grammar = intake::grammar_lock(tool.language);
        if tool.digest == [0;32] || !identities.insert((tool.digest, grammar)) {
            return Err(Error::Invalid);
        }
        pins.insert(seal(&(tool.digest, grammar, &env.language, &env.conditions, &env.capabilities,
            &tool.producer, &tool.version, &manifest.toolchain, &manifest.options,
            &manifest.arguments, &manifest.external, &manifest.producer, &manifest.requested,
            &manifest.covered))?);
    }
    seal(&("s02/replay-tools/1", pins))
}

type Grant = dyn Fn(Id, Id) -> bool + Send + Sync;

pub struct Installed {
    approval: Approval,
    lock: Id,
    snapshot: String,
    runs: BTreeMap<Id, intake::Run>,
    tools: Vec<intake::Tool>,
    reviewer: Box<dyn Host>,
    authorized: Box<Grant>,
    revoked: AtomicBool,
}

impl Installed {
    /// authorized must query the current independent grant for (input, lock)
    /// without blocking, including when called under the final writer guard.
    pub fn open(raw: &[u8], approved: Id, frontend_lock: &[u8], tools: Vec<intake::Tool>,
        reviewer: Box<dyn Host>, authorized: Box<Grant>) -> Result<Self, Error>
    {
        if digest(raw) != approved { return Err(Error::Invalid); }
        let approval: Approval = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
        let input = approval.input;
        if !authorized(input, approved) { return Err(Error::Denied); }
        if approval.format != FORMAT || input == [0;32] || approval.implementations.0 == [0;32]
            || approval.implementations.1 == [0;32] || approval.frontend != digest(frontend_lock)
            || approval.tools != tools_digest(&tools)? || approval.projection == [0;32]
        { return Err(Error::Invalid); }
        let frontend: intake::Approval = serde_json::from_slice(frontend_lock).map_err(|_| Error::Invalid)?;
        if frontend.input != input || frontend.runs.is_empty() { return Err(Error::Invalid); }
        let mut runs = BTreeMap::new();
        let mut orders = BTreeSet::new();
        for run in frontend.runs {
            if run.receipts.is_empty() || !orders.insert(run.order) || runs.insert(run.action, run).is_some() {
                return Err(Error::Invalid);
            }
        }
        let replay = Self { approval, lock: approved, snapshot: frontend.snapshot, runs,
            tools, reviewer, authorized, revoked: AtomicBool::new(false) };
        if !replay.live(input) { return Err(Error::Denied); }
        Ok(replay)
    }

    fn locked(&self, req: &Request<'_>, input: Id) -> bool {
        self.live(input) && req.domain.snapshot == self.snapshot
            && request_digest(req).ok() == Some(self.approval.request) && self.live(input)
    }

    // Recheck the exact per-action collection receipt against a separately
    // pinned frontend lock. A source digest or package name alone cannot bind
    // the native output, generated files, compilation order or declaration set.
    fn receipts(&self, req: &Request<'_>, batch: &intake::Batch) -> Option<()> {
        let mut seen = BTreeSet::new();
        for (group, units) in &batch.collected {
            for (&order, unit) in units {
                if !self.live(batch.input) { return None; }
                let scope = unit.scope();
                let package = unit.package();
                let run = self.runs.get(&scope.action)?;
                let tool = self.tools.iter().find(|t| t.digest == group.tool && t.language == scope.language)?;
                if !seen.insert(scope.action) || scope.upstream != batch.input || scope.group != *group
                    || order != run.order || group.tool != run.tool || scope.snapshot != self.snapshot
                    || scope.conditions != run.conditions || tool.environment.language != run.language
                    || tool.producer != run.producer || tool.version != run.version
                    || intake::grammar_lock(tool.language) != run.grammar || package.fingerprint != run.fingerprint
                    || package.inputs.len() != run.receipts.len() || !unit.recollect().is_empty()
                { return None; }
                let mut receipts = BTreeMap::new();
                for proof in &run.receipts {
                    if receipts.insert(proof.invocation, proof.digest).is_some() { return None; }
                }
                let mut fingerprint = Sha256::new();
                fingerprint.update(b"triai-package-observations/1\0");
                fingerprint.update((run.package.len() as u64).to_be_bytes());
                fingerprint.update(run.package.as_bytes());
                for (file, call) in &package.inputs {
                    let accepted = package.compiler.get(file)?;
                    if call.sdk != run.sdk || &accepted.archive().invocation != call { return None; }
                    let key = call.fingerprint();
                    fingerprint.update(key);
                    let pin = Pinned::open(&req.workspace.capture, file, &tool.manifest,
                        tool.language, &tool.producer, &tool.version).ok()?;
                    let records = pin.observations(accepted).ok()?;
                    let [_, _, receipt, _, _] = records.as_slice() else { return None; };
                    if receipts.remove(&key)? != digest(&receipt.bytes) { return None; }
                }
                if !receipts.is_empty() || Id::from(fingerprint.finalize()) != run.fingerprint { return None; }
            }
        }
        (seen.len() == self.runs.len()).then_some(())
    }
}

impl Policy for Installed {
    fn permits(&self, request: &Request<'_>, input: Id, parent: Option<&str>,
        implementations: (Id, Id)) -> bool {
        self.approval.parent.as_deref() == parent && self.approval.implementations == implementations
            && self.locked(request, input)
    }

    fn live(&self, input: Id) -> bool {
        if self.revoked.load(Ordering::Acquire) || input != self.approval.input { return false; }
        if !(self.authorized)(input, self.lock) || !self.reviewer.live(input, self.approval.projection) {
            self.revoked.store(true, Ordering::Release);
            return false;
        }
        !self.revoked.load(Ordering::Acquire)
    }

    fn reproject(&self, request: &Request<'_>, batch: &intake::Batch) -> Option<Vec<Fields>> {
        if !batch.gaps.is_empty() || !self.locked(request, batch.input) { return None; }
        self.receipts(request, batch)?;
        let workspace = &request.workspace.capture;
        // Opening the review can itself observe a revoked grant. Never
        // resurrect this installation by retrying against a changed store.
        let review = match Reviewer::open(batch, workspace, &self.tools, self.reviewer.as_ref()) {
            Ok(review) if review.digest() == self.approval.projection => review,
            _ => {
                self.revoked.store(true, Ordering::Release);
                return None;
            }
        };
        let live = || {
            if !review.live(batch.input) { self.revoked.store(true, Ordering::Release); }
            self.live(batch.input)
        };
        let fields = batch.project(workspace, &self.tools, &review, &live);
        if !live() { return None; }
        fields.ok()
    }
}
