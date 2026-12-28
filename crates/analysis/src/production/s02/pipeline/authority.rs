//! Open-world S01/S02 replay. Build the reference side before examining any
//! proposed package. No constructor accepts proposed rows, proofs or fields.
pub mod installed;
use super::{fields::{Contribution, Fields}, intake};
use crate::production::{
    admission::{Admission, Authority, Expansion, Purpose, Scope},
    archive::{Materials, Verifier},
    observation::{Claim, Honey, Id, Observation, Proposition, Read, Record, Status, Support},
    registry::Registry,
    s01::pipeline::{self as build, Request, Stage},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};
use triai_core::package::{History, Identity, Nat, ObjectId, Package, Row, Source};

/// Installed independently of the proposed reports. Validate the workspace,
/// trace, domain, tools, approvals and release against the host's frozen pins.
/// Reproject only archived observations and independently approved dictionaries.
/// live must include those same grants and their generation throughout replay.
pub trait Policy: Send + Sync {
    fn permits(&self, request: &Request<'_>, input: Id, parent: Option<&str>,
        implementations: (Id, Id)) -> bool;
    fn live(&self, input: Id) -> bool;
    fn reproject(&self, request: &Request<'_>, batch: &intake::Batch) -> Option<Vec<Fields>>;
}

pub struct Sources<'a> {
    pub registry: &'a Registry,
    pub history: &'a History,
    pub tools: &'a [intake::Tool],
    pub frontend: &'a dyn intake::Host,
    pub implementations: (Id, Id),
    pub budget: usize,
}

#[derive(Debug)]
pub enum Error {
    Denied, Missing, Binding, Intake(intake::Error), Build(build::Error), Language(super::fields::Error),
}

struct Expected {
    ids: Vec<Nat>,
    sources: Vec<Source>,
    objects: BTreeMap<ObjectId, Id>,
}

pub struct Replay<'a> {
    policy: &'a dyn Policy,
    revoked: AtomicBool,
    input: Id,
    release: String,
    parent: Option<String>,
    dictionary: Vec<Identity>,
    scopes: BTreeMap<Claim, Scope>,
    rows: BTreeMap<Row, Claim>,
    expected: Option<Expected>,
}

impl<'a> Replay<'a> {
    pub fn rebuild(sources: Sources<'_>, request: &Request<'_>, policy: &'a dyn Policy)
        -> Result<Self, Error>
    {
        let Sources { registry, history, tools, frontend, implementations, budget } = sources;
        if budget == 0 || implementations.0 == [0;32] || implementations.1 == [0;32] {
            return Err(Error::Binding);
        }
        let inputs = request.workspace.capture.snapshot().inputs();
        if inputs.producer == super::recipe::PRODUCER {
            let pin = inputs.coverage.as_slice().try_into().map_err(|_| Error::Binding)?;
            if !super::recipe::matches(inputs, tools, implementations, pin) {
                return Err(Error::Binding);
            }
        }
        let Stage::Ready(first) = build::produce(registry, history, request).map_err(Error::Build)?
            else { return Err(Error::Missing); };
        let input = first.input();
        let allowed = || policy.live(input) && frontend.live(input)
            && policy.permits(request, input, history.head(), implementations);
        if !allowed() { return Err(Error::Denied); }
        let workspace = &request.workspace.capture;
        let batch = intake::plan(registry, workspace, None, &first, &[], tools, frontend)
            .and_then(|plan| plan.run()).map_err(Error::Intake)?;
        if !allowed() { return Err(Error::Denied); }
        if batch.input != input || !batch.gaps.is_empty() || batch.collected.is_empty() {
            return Err(Error::Missing);
        }
        let fields = policy.reproject(request, &batch).ok_or(Error::Missing)?;
        if !allowed() { return Err(Error::Denied); }
        if !batch.covers_sources(workspace, &fields) { return Err(Error::Binding); }
        drop(batch);
        drop(first);
        let Stage::Ready(draft) = build::produce_with_language(registry, history, request, &fields)
            .map_err(Error::Build)? else { return Err(Error::Missing); };
        if draft.input() != input || !allowed() { return Err(Error::Denied); }
        let mut replay = Self {
            policy, revoked: AtomicBool::new(false), input,
            release: request.publication.release.clone(),
            parent: history.head().map(str::to_owned),
            dictionary: draft.dictionary().to_vec(),
            scopes: BTreeMap::new(), rows: BTreeMap::new(), expected: None,
        };
        for obs in draft.observations() {
            let claim = obs.claim();
            let row = if obs.record().producer.rule == "project" {
                let args = claim.arguments.iter().map(|s| serde_json::from_str::<Nat>(s))
                    .collect::<Result<Vec<_>,_>>().map_err(|_| Error::Binding)?;
                let row = (claim.predicate.clone(), args);
                if draft.mapping(&row) != Some(claim) { return Err(Error::Binding); }
                Some(row)
            } else { None };
            replay.insert(obs, row)?;
        }
        let (base, build_run) = draft.admit(registry, history, &replay.gate(), implementations.0)
            .map_err(Error::Build)?;
        if !build_run.conflicts.is_empty() || !base.sources.iter().eq(build_run.reports.keys())
            || !base.rows.iter().eq(replay.rows.keys())
        { return Err(Error::Binding); }
        drop(build_run);
        drop(draft);
        let items = Contribution::bind_group(fields, history, &base).map_err(Error::Language)?;
        for item in &items {
            for (row, obs) in item.observations() {
                replay.insert(obs, Some(row.clone()))?;
            }
        }
        // Recheck S01 target membership and R05 against the detached base,
        // including the same joint dictionary used by the actual writer.
        let (package, run) = Contribution::admit_group(&items, registry, history, &replay.gate(),
            implementations.1, budget).map_err(Error::Language)?;
        if !allowed() || !replay.active() { return Err(Error::Denied); }
        if !run.conflicts.is_empty() || run.reports.is_empty()
            || !package.rows.iter().eq(replay.rows.keys()) || package.dictionary != replay.dictionary
            || !package.approvals.is_empty()
        { return Err(Error::Binding); }
        replay.expected = Some(Expected {
            ids: package.ids, sources: package.sources,
            objects: package.objects.into_iter().map(|(key, bytes)| (key, Sha256::digest(bytes).into())).collect(),
        });
        Ok(replay)
    }

    fn active(&self) -> bool {
        if !self.policy.live(self.input) { self.revoked.store(true, Ordering::Release); }
        !self.revoked.load(Ordering::Acquire)
    }

    fn insert(&mut self, node: &Observation, row: Option<Row>) -> Result<(), Error> {
        let r = node.record();
        if r.claim.input != self.input || r.claim.proposition != Proposition::Observation
            || r.status != Status::Observed || !r.negative.is_empty() || !r.missing.is_empty()
            || r.positive.is_empty() || !matches!(r.producer.scene.as_str(), "S01" | "S02")
        { return Err(Error::Binding); }
        if let Some(row) = row {
            if r.producer.rule != "project" || row.0 != r.claim.predicate
                || !row.1.iter().map(ToString::to_string).eq(r.claim.arguments.iter().cloned())
                || self.rows.insert(row, r.claim.clone()).is_some_and(|other| other != r.claim)
            { return Err(Error::Binding); }
        }
        let scope = self.scopes.entry(r.claim.clone()).or_insert_with(|| Scope {
            closed: false, observations: Vec::new(),
        });
        if !scope.observations.contains(node) { scope.observations.push(node.clone()); }
        Ok(())
    }

    pub fn gate(&self) -> Admission<'_> { Admission { input: self.input, authority: self } }

    fn bound(&self, package: &Package) -> bool {
        self.active() && package.schema == "triai/1" && package.release == self.release && package.parent == self.parent
            && package.dictionary == self.dictionary && package.approvals.is_empty()
    }

    /// After ordinary package admission, check that no projected rows or
    /// alternative sources were dropped. The writer appends its own log;
    /// its policy and commit authorization remain with the writer.
    pub fn matches(&self, package: &Package) -> bool {
        let Some(expected) = &self.expected else { return false; };
        if !self.bound(package) || package.ids != expected.ids || package.sources != expected.sources
            || !package.rows.iter().eq(self.rows.keys())
        { return false; }
        let mut seen = BTreeSet::new();
        let mut log = false;
        for (key, bytes) in &package.objects {
            if !seen.insert(key) { return false; }
            let hash = Sha256::digest(bytes);
            if let Some(digest) = expected.objects.get(key) {
                if Id::from(hash) != *digest { return false; }
            } else if !log && matches!(key, ObjectId::Name(name)
                if name == &format!("triai-production/1/log/{hash:x}"))
            { log = true; } else { return false; }
        }
        seen.len() == expected.objects.len() + usize::from(log) && self.active()
    }
}

impl Authority for Replay<'_> {
    fn mapping(&self, package: &Package, row: &Row) -> Option<(Claim, Purpose)> {
        if !self.bound(package) || package.rows.binary_search(row).is_err() { return None; }
        Some((self.rows.get(row)?.clone(), Purpose::Observation))
    }

    fn purpose(&self, claim: &Claim) -> Option<Purpose> {
        self.scope(claim).map(|_| Purpose::Observation)
    }

    fn scope(&self, claim: &Claim) -> Option<&Scope> {
        if !self.active() { return None; }
        self.scopes.get(claim)
    }

    fn expansion(&self, _: &Claim) -> Option<&Expansion> { None }
}

impl Verifier for Replay<'_> {
    fn verify(&self, record: &Record, premises: &[Support], materials: &Materials<'_>) -> bool {
        let Some(scope) = self.scope(&record.claim) else { return false; };
        if !scope.observations.iter().any(|obs| obs.record() == record)
            || premises.len() != record.premises.len() { return false; }
        let mut required = BTreeSet::new();
        for premise in premises {
            let node = premise.observation();
            if !required.insert(node.id()) || !self.scope(node.claim())
                .is_some_and(|s| s.observations.contains(node)) { return false; }
        }
        if !required.iter().eq(&record.premises) { return false; }
        let mut ids = BTreeSet::new();
        for read in &record.reads {
            let Read::Point { object } = read else { return false; };
            ids.insert(*object);
        }
        for honey in &record.positive {
            match honey {
                Honey::Source { object, start, end, .. } => {
                    if materials.get(object).is_none_or(|b| start >= end || *end > b.len() as u64) {
                        return false;
                    }
                    ids.insert(*object);
                }
                Honey::Report { archive, .. } => { ids.insert(*archive); }
                _ => return false,
            }
        }
        ids.iter().eq(materials.keys()) && materials.iter()
            .all(|(id, bytes)| Id::from(Sha256::digest(*bytes)) == *id) && self.active()
    }

    fn projects(&self, support: &Support, row: &Row) -> bool {
        let obs = support.observation();
        obs.record().producer.rule == "project" && self.rows.get(row) == Some(obs.claim())
            && self.scope(obs.claim()).is_some_and(|s| s.observations.contains(obs))
    }
}
