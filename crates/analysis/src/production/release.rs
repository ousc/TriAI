//! One unpublished production round. Only the catalog's guarded commit moves
//! Head. A previous package supplies identity history, never fallback rows.
use super::{
    admission::Admission, archive, dispatch, observation::{Id, Observation, Status, Support},
    offline, proposal, queue, recheck, registry::Identity, s01::pipeline, s02::pipeline::fields,
};
use crate::workspace::{boot, frozen::Entry};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use triai_core::{package::{self, History, ObjectId, Package}, session::Target};

#[derive(Debug)]
pub enum Error {
    Intake(boot::Error<()>),
    Dispatch(dispatch::Error<()>),
    Queue(queue::Error),
    Archive(archive::Error),
    Offline(offline::Error),
    Build(pipeline::Error),
    Language(fields::Error),
    Package(package::Error),
    InvalidInput,
    Revoked,
    Interrupted,
    Encoding,
}

pub struct Candidate {
    target: Target,
    rules: String,
    package: Package,
    bytes: Vec<u8>,
    input: Id,
    digest: Id,
}

impl Candidate {
    pub fn target(&self) -> &Target { &self.target }
    pub fn rules(&self) -> &str { &self.rules }
    pub fn package(&self) -> &Package { &self.package }
    pub fn bytes(&self) -> &[u8] { &self.bytes }
    pub fn input(&self) -> Id { self.input }
    pub fn digest(&self) -> Id { self.digest }
}

const PREFIX: &str = "triai-production/1/";

fn produced_by(obs: &Observation, id: Identity) -> bool {
    let producer = &obs.record().producer;
    let version = id.version;
    producer.scene == id.scene.as_str()
        && producer.version == format!("{}.{}.{}", version.major, version.minor, version.patch)
}

#[derive(Default, serde::Serialize)]
struct Log {
    implementations: Vec<(Identity, Id)>,
    mounts: Vec<(String, Option<String>, Option<String>)>,
    intake: Vec<(usize, Vec<u8>, String)>,
    unresolved: Vec<(Id, String)>,
    attempts: Vec<(Id, Id)>,
    blocked: Vec<(u32, Id, Identity, String, Vec<Id>, String)>,
    #[serde(skip)]
    objects: offline::Objects,
}

fn finish(
    history: &History, gate: &Admission<'_>, target: Target, rules: String,
    mut package: Package, log: Log,
) -> Result<Candidate, Error> {
    if target.generation == 0 || target.fingerprint.trim().is_empty() || rules.trim().is_empty()
        || package.objects.iter().any(|(id, _)| matches!(id, ObjectId::Name(n) if n.starts_with(PREFIX)))
    { return Err(Error::InvalidInput); }
    super::source_inventory::attach(&mut package).map_err(Error::Package)?;
    let metadata = serde_json::to_vec(&(PREFIX, &package.release, &package.parent,
        target.generation, &target.fingerprint, &rules, gate.input, &log)).map_err(|_| Error::Encoding)?;
    package.objects.push((ObjectId::Name(format!("{PREFIX}log/{:x}", Sha256::digest(&metadata))), metadata));
    for (id, bytes) in log.objects {
        let hash = Sha256::digest(&bytes);
        if Id::from(hash) != id { return Err(Error::InvalidInput); }
        package.objects.push((ObjectId::Name(format!("{PREFIX}task/{hash:x}")), bytes));
    }
    package.objects.sort_unstable_by(|a,b| a.0.cmp(&b.0));
    let bytes = serde_json::to_vec(&package).map_err(|_| Error::Encoding)?;
    let checked = gate.preview(history, &bytes).map_err(Error::Package)?;
    if checked != package { return Err(Error::InvalidInput); }
    Ok(Candidate { target, rules, package, digest: Sha256::digest(&bytes).into(), input: gate.input, bytes })
}

/// The host must supply a completed positive round. Each independent source
/// must replay to one actual support in this round, not just a matching row.
pub fn seal(
    history: &History, gate: &Admission<'_>, target: Target, rules: String,
    package: Package, frozen: &dispatch::Frozen,
) -> Result<Candidate, Error> {
    checked(history, gate, target, rules, package, frozen, Log::default())
}

pub enum Build<'a> {
    Waiting(pipeline::Stage<'a>),
    Admitted(Candidate),
}

/// Direct production path for the installed S01 pipeline. Only the exact
/// pinned root, capture, action inventory and trace can reach Draft::admit.
/// Missing materials return the real collector/solver request to the host.
pub fn prepare_s01<'a>(
    host: &boot::Host<'_>, history: &History, request: &pipeline::Request<'a>,
    implementation: Id, rules: String, authority: &dyn super::admission::Authority,
) -> Result<Build<'a>, Error> {
    if !(host.authorized)() { return Err(Error::Revoked); }
    let stage = pipeline::produce(host.plugins, history, request).map_err(Error::Build)?;
    if !(host.authorized)() { return Err(Error::Revoked); }
    let pipeline::Stage::Ready(draft) = stage else { return Ok(Build::Waiting(stage)) };
    let gate = Admission { input: draft.input(), authority };
    let (package, run) = draft.admit(host.plugins, history, &gate, implementation)
        .map_err(Error::Build)?;
    if package.release != request.publication.release || !run.conflicts.is_empty()
        || !package.sources.iter().eq(run.reports.keys())
    { return Err(Error::InvalidInput); }
    let pin = &request.publication.target;
    let target = Target { generation: pin.generation, fingerprint: pin.fingerprint.clone() };
    let log = Log { implementations: vec![(run.pin.contract.id, implementation)], ..Log::default() };
    let candidate = finish(history, &gate, target, rules, package, log)?;
    if !(host.authorized)() { return Err(Error::Revoked); }
    Ok(Build::Admitted(candidate))
}

/// Commit neither scene separately. The producer supplies symbolic, checked
/// language fields, never a pre-numbered package or a Pending analysis.
pub struct LanguageBatch {
    pub build_implementation: Id,
    pub language_implementation: Id,
    pub fields: Vec<fields::Fields>,
    pub budget: usize,
}

pub fn prepare_s02<'a>(
    host: &boot::Host<'_>, history: &History, request: &pipeline::Request<'a>,
    batch: LanguageBatch, rules: String, authority: &dyn super::admission::Authority,
) -> Result<Build<'a>, Error> {
    if !(host.authorized)() { return Err(Error::Revoked); }
    if batch.fields.is_empty() || batch.budget == 0 || batch.build_implementation == [0; 32]
        || batch.language_implementation == [0; 32]
    { return Err(Error::InvalidInput); }
    let stage = pipeline::produce_with_language(host.plugins, history, request, &batch.fields)
        .map_err(Error::Build)?;
    if !(host.authorized)() { return Err(Error::Revoked); }
    let pipeline::Stage::Ready(draft) = stage else { return Ok(Build::Waiting(stage)) };
    let gate = Admission { input: draft.input(), authority };
    let (base, build) = draft.admit(host.plugins, history, &gate, batch.build_implementation)
        .map_err(Error::Build)?;
    if base.release != request.publication.release || !build.conflicts.is_empty()
        || !base.sources.iter().eq(build.reports.keys())
    { return Err(Error::InvalidInput); }
    if !(host.authorized)() { return Err(Error::Revoked); }
    let items = fields::Contribution::bind_group(batch.fields, history, &base)
        .map_err(Error::Language)?;
    let (package, language) = fields::Contribution::admit_group(
        &items, host.plugins, history, &gate, batch.language_implementation, batch.budget,
    ).map_err(Error::Language)?;
    if !(host.authorized)() { return Err(Error::Revoked); }
    let sources: std::collections::BTreeSet<_> =
        build.reports.keys().chain(language.reports.keys()).collect();
    if !language.conflicts.is_empty() || language.reports.is_empty()
        || package.release != base.release || package.dictionary != base.dictionary
        || !package.sources.iter().eq(sources.into_iter())
    { return Err(Error::InvalidInput); }
    let pin = &request.publication.target;
    let target = Target { generation: pin.generation, fingerprint: pin.fingerprint.clone() };
    let log = Log { implementations: vec![
        (build.pin.contract.id, batch.build_implementation),
        (language.pin.contract.id, batch.language_implementation),
    ], ..Log::default() };
    let candidate = finish(history, &gate, target, rules, package, log)?;
    if !(host.authorized)() { return Err(Error::Revoked); }
    Ok(Build::Admitted(candidate))
}

pub struct Program {
    pub units: BTreeMap<Id, dispatch::Unit>,
    pub plans: Vec<dispatch::Plan>,
}

/// Prepared by the host, not part of the model answer. A task slice borrows
/// only the authorized interval. Subject, verification cost and use site are
/// fixed before requesting the conversion.
pub struct Site<'a> {
    pub request: offline::Request<'a>,
    pub slices: Vec<proposal::Slice<'a>>,
    pub candidate: &'a Observation,
    pub requires_decision: bool,
    pub cost: u64,
}

/// Host adapters own the installed plugins, isolated collectors and rule
/// projections. None of these hooks is decoded from the repository list.
pub trait Producer: dispatch::Host + recheck::Verifier {
    fn ingest(&self, plugin: Identity, slot: usize, tree: &crate::workspace::frozen::Frozen,
        batch: &boot::Batch, ordinals: &[usize], input: Id) -> Result<Vec<Support>, Error>;
    fn program(&self, intake: &boot::Round, input: Id) -> Result<Program, Error>;
    fn jobs(&self, state: &dispatch::Frozen) -> Result<Vec<queue::Job>, Error>;
    fn collect(&self, job: &queue::Job) -> Result<Vec<Support>, Error>;
    fn site(&self, job: &queue::Job) -> Result<Site<'_>, Error>;
    fn propose(&self, job: &queue::Job, site: &Site<'_>) -> Result<Option<Vec<u8>>, Error>;
    fn reports(&self) -> &offline::Objects;
    fn project(&self, state: &dispatch::Frozen, history: &History) -> Result<Package, Error>;
}

fn attempt(
    job: &queue::Job, state: &dispatch::Frozen, producer: &impl Producer,
    queue: &mut queue::Queue, log: &mut Log, input: Id,
) -> Result<Option<Support>, Error> {
    let task = &job.key;
    let id = task.digest().map_err(Error::Queue)?;
    let site = producer.site(job)?;
    let candidate = site.candidate;
    if candidate.claim().input != input || candidate.claim().target != task.target
        || !produced_by(candidate, task.plugin) || candidate.record().status != Status::Candidate
        || site.cost == 0 || site.request.input.is_empty() || site.request.template.is_empty()
        || site.request.model.is_empty()
        || candidate.record().producer.rule != task.rule
        || candidate.record().producer.rule_version != task.rule_version
        || site.request.digest() != task.input || task.slices.len() != site.slices.len()
    { return Err(Error::InvalidInput); }
    for (key, slice) in task.slices.iter().zip(&site.slices) {
        if queue::SliceKey::from_bytes(key.object, slice.start, slice.bytes)
            .map_err(Error::Queue)? != *key { return Err(Error::InvalidInput); }
    }
    let mut outcomes = Vec::new();
    let response = producer.propose(job, &site)?;
    if let Some(raw) = &response
        && let Ok(proposal) = proposal::parse(task.plugin.scene.as_str(), &site.slices, raw)
    {
        let reservation = queue.candidate(task, task.proposition).and_then(|_| {
            queue.verify(task, task.proposition, candidate.id(), site.cost)
        });
        match reservation {
            Ok(true) => {
                let premises = candidate.record().premises.iter()
                    .map(|id| state.supports.get(id).cloned().ok_or(Error::InvalidInput))
                    .collect::<Result<Vec<_>, _>>()?;
                outcomes.push(recheck::check(&proposal, recheck::UseSite {
                    candidate, originals: &site.slices, premises: &premises,
                    requires_decision: site.requires_decision,
                }, producer));
            }
            Err(e @ (queue::Error::CandidateBudget | queue::Error::VerificationBudget
                | queue::Error::RuntimeBudget)) => log.unresolved.push((id, format!("{e:?}"))),
            Err(e) => return Err(Error::Queue(e)),
            Ok(false) => return Err(Error::InvalidInput),
        }
    } else {
        log.unresolved.push((id, if response.is_none() { "missing response" } else { "malformed response" }.into()));
    }
    let frozen = offline::freeze_with_reports(task, site.request, &site.slices,
        &[offline::Attempt { response: response.as_deref(), outcomes: &outcomes }],
        producer.reports()).map_err(Error::Offline)?;
    offline::replay(frozen.version, &frozen.objects).map_err(Error::Offline)?;
    log.attempts.push((id, frozen.version));
    log.objects.extend(frozen.objects);
    for outcome in &outcomes {
        let feedback = outcome.feedback();
        if let Some(report) = feedback.counterexample()
            && !task.counterexamples.contains(&report)
        {
            queue.reopen(job.clone(), queue::Change::Counterexample(report)).map_err(Error::Queue)?;
        }
        if outcome.support().is_none() {
            log.unresolved.push((id, feedback.detail));
        }
    }
    Ok(outcomes.first().and_then(recheck::Outcome::support).cloned())
}

/// Start from live, granted entries and a fresh queue. No previous supports
/// are read implicitly. A changed frontier runs another full positive round.
/// Cancellation and fuel exhaustion interrupt staging, never publish a prefix.
pub fn prepare(
    host: &boot::Host<'_>, entries: &[Entry], history: &History, gate: &Admission<'_>,
    target: Target, rules: String, producer: &impl Producer, budget: queue::Budget,
    mut charge: impl FnMut() -> Result<(), ()>,
) -> Result<Candidate, Error> {
    let mut seeds = BTreeMap::new();
    let intake = boot::start(host, entries, |plugin, slot, tree, batch, ordinals| {
        for seed in producer.ingest(plugin, slot, tree, batch, ordinals, gate.input)? {
            if !produced_by(seed.observation(), plugin) {
                return Err(Error::InvalidInput);
            }
            seeds.insert(seed.observation().id(), seed);
        }
        Ok(())
    }).map_err(|e| match e {
        boot::Error::Delivery(error) => error,
        boot::Error::Empty => Error::Intake(boot::Error::Empty),
        boot::Error::Revoked => Error::Revoked,
        boot::Error::Limit => Error::Intake(boot::Error::Limit),
    })?;
    let mut log = Log::default();
    for (slot, (tree, batch)) in intake.frozen.iter().zip(&intake.batches).enumerate() {
        log.mounts.push((tree.entry.mount.repository.clone(),
            tree.revision.as_ref().map(|r| r.commit.clone()), tree.content_id().map(str::to_owned)));
        for (scope, failure) in &tree.failures {
            log.intake.push((slot, Vec::new(), format!("{scope:?}: {failure:?}")));
        }
        for (path, reasons) in &batch.gaps {
            for reason in reasons {
                log.intake.push((slot, path.clone(), format!("{reason:?}")));
            }
        }
    }
    let program = producer.program(&intake, gate.input)?;
    let mut queue = queue::Queue::new(budget);
    let mut checkpoint = || {
        if !(host.authorized)() { return Err(()); }
        charge()
    };
    let settled = loop {
        let state = dispatch::run(host.plugins, gate.input, &program.units, &program.plans,
            seeds.values().cloned(), producer, &mut checkpoint).map_err(Error::Dispatch)?;
        for job in producer.jobs(&state)? {
            checkpoint().map_err(|_| Error::Interrupted)?;
            if !program.units.values().any(|u| u.target == job.key.target
                && host.plugins.resolve(job.key.plugin, &u.environment)
                    .is_ok_and(|p| p.rules.contains(&job.key.rule)))
            { return Err(Error::InvalidInput); }
            queue.enqueue(job).map_err(Error::Queue)?;
        }
        let mut changed = false;
        while let Some(next) = queue.pop() {
            checkpoint().map_err(|_| Error::Interrupted)?;
            let fresh = match next {
                Err((task, e)) => {
                    log.unresolved.push((task.digest().map_err(Error::Queue)?, format!("{e:?}")));
                    continue;
                }
                Ok(queue::Dispatch::Collect(job)) => {
                    let results = producer.collect(&job)?;
                    if results.iter().any(|s| s.observation().claim().input != gate.input) {
                        return Err(Error::InvalidInput);
                    }
                    if results.iter().all(|s| state.supports.contains_key(&s.observation().id())) {
                        log.unresolved.push((job.key.digest().map_err(Error::Queue)?, "missing material".into()));
                    }
                    results
                }
                Ok(queue::Dispatch::Propose(job)) =>
                    attempt(&job, &state, producer, &mut queue, &mut log, gate.input)?
                        .into_iter().collect(),
            };
            for support in fresh {
                let id = support.observation().id();
                if !state.supports.contains_key(&id) && seeds.insert(id, support).is_none() {
                    changed = true;
                }
            }
        }
        if !changed { break state; }
    };
    if !(host.authorized)() { return Err(Error::Revoked); }
    let package = producer.project(&settled, history)?;
    let candidate = checked(history, gate, target, rules, package, &settled, log)?;
    if !(host.authorized)() { return Err(Error::Revoked); }
    Ok(candidate)
}

fn checked(
    history: &History, gate: &Admission<'_>, target: Target, rules: String,
    package: Package, frozen: &dispatch::Frozen, mut log: Log,
) -> Result<Candidate, Error> {
    for (id, support) in &frozen.supports {
        if support.observation().id() != *id || support.observation().claim().input != gate.input {
            return Err(Error::InvalidInput);
        }
    }
    let objects: BTreeMap<_, _> = package.objects.iter().map(|(id, b)| (id, b.as_slice())).collect();
    for source in &package.sources {
        let bytes = objects.get(&source.1).ok_or(Error::InvalidInput)?;
        let root = archive::replay(source, bytes, gate).map_err(Error::Archive)?;
        let current = frozen.supports.get(&root.observation().id()).ok_or(Error::InvalidInput)?;
        if current.conditions() != root.conditions() { return Err(Error::InvalidInput); }
    }
    for ((task, ids), reason) in &frozen.pending {
        log.blocked.push((task.phase, task.unit, task.plugin, task.rule.clone(), ids.clone(),
            format!("{reason:?}")));
    }
    finish(history, gate, target, rules, package, log)
}
