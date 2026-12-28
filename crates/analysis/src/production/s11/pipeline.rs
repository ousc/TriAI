//! One detached S11 group per run, resource incarnation, context and guard.
//! Region overlap never synthesizes an event or a reads-from observation.
mod admission;
use super::{Report, Resource, agent, incremental, verify, visibility::{Access, Phase}};
use crate::{
    production::{
        admission::Admission, archive::{self, Materials, Verifier}, coverage, dispatch, lifecycle,
        observation::{Claim, Condition, Honey, Id, Observation, Producer, Proposition, Read, Record, Status, Support},
        offline::Objects, queue::{SliceKey, TaskKey},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    runtime::{Kind, events::Events, regions},
    workspace::{boot, frozen::{Frozen, Item}},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{History, Nat, Package, Row};

pub const ID: Identity = Identity { scene: Scene::S11, version: Version::new(1, 0, 0) };
const PARTS: [&str; 3] = ["s11.lifetime", "s11.mapping", "s11.visibility"];
const JOINT: &str = "s11.resource";
const COLD: [&str; 4] = ["file", "call_site", "reference", "occurrence"];
const TABLES: &[&str] = &["readRegion", "writeRegion", "regionOwner", "inDeployment",
    "eventRow", "eventKey", "instanceBuild", "observation"];

fn trigger(input: &str) -> Trigger {
    let index = if PARTS.contains(&input) { "s11.resource" } else { "workspace.source" };
    Trigger { input: input.into(), index: index.into() }
}

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let reads: BTreeSet<_> = set(&PARTS).into_iter().chain(set(&COLD)).collect();
    Plugin {
        id: ID, minimum_host_api: ID.version,
        languages: set(&["c", "cpp", "C", "C++", "cangjie", "arkts", "unknown"]),
        requires: BTreeSet::new(), conditions: BTreeSet::new(),
        triggers: reads.iter().map(|s| trigger(s)).collect(), reads,
        writes: set(TABLES).into_iter().chain(set(&PARTS)).chain([JOINT.into()]).collect(),
        rules: set(&["read", "join", "project", "generation", "interval"]),
        agent_templates: set(&["s11.generation/1", "s11.interval/1"]),
        validators: set(&["s11.trace/1", "s11.geometry/1", "s11.visibility/1"]),
        dependency_keys: set(&["instance", "handle", "lifetime", "mapping", "resource",
            "generation", "transfer", "interval", "synchronization", "witness"]),
        acceptance: set(&["R33", "R40", "21.217"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> {
    registry.register(plugin())
}

#[derive(Debug)]
pub enum Error {
    Scope,
    Trace(super::Error),
    Registry(registry::Error),
    Agent(agent::Error),
    Dispatch(dispatch::Error<()>),
    Archive(archive::Error),
    Coverage(coverage::Error),
    Limit,
}

pub struct Scope {
    pub input: Id,
    pub target: String,
    pub environment: registry::Target,
    pub context: Nat,
    pub resource: Resource,
    pub object: Nat,
    pub generation: Nat,
    pub conditions: Vec<Condition>,
    /// Host-approved repository entry and exact discovery trigger.
    pub path: Vec<u8>,
    pub digest: Id,
}

pub struct Request {
    pub scope: Scope,
    pub inputs: verify::Inputs,
    /// Independently captured ownership and virtual address inventory.
    pub inventory: Report,
    pub endpoints: BTreeMap<Access, Nat>,
    /// Separate effect reports. No effect is inferred from a candidate.
    pub effects: Vec<(Access, Nat, Report)>,
    pub allocator_gaps: BTreeSet<Access>,
}

pub trait Host: verify::Authority {
    /// Bind the repository, build, run, context, conditions, access-to-endpoint
    /// assignments and independent owner/generation evidence to the input.
    fn authorizes(&self, tree: &Frozen, request: &Request) -> bool;
    fn allows(&self, scope: &Scope, access: &Access, task: &TaskKey,
        sources: &BTreeMap<agent::Role, SliceKey>) -> bool;
}

pub enum Stage {
    Collect(&'static str),
    Ready(Box<Draft>),
}

pub struct Draft {
    scope: Scope,
    state: incremental::State,
    affected: BTreeSet<Access>,
    withdrawn: BTreeSet<Access>,
    gaps: BTreeSet<Access>,
    seeds: Vec<Observation>,
    joint: Observation,
    roots: Vec<(Row, Observation)>,
    materials: BTreeMap<Id, Vec<u8>>,
}

impl Draft {
    pub fn state(&self) -> &incremental::State { &self.state }
    pub fn affected(&self) -> &BTreeSet<Access> { &self.affected }
    pub fn withdrawn(&self) -> &BTreeSet<Access> { &self.withdrawn }
    pub fn observations(&self) -> impl Iterator<Item = &Observation> {
        self.seeds.iter().chain([&self.joint]).chain(self.roots.iter().map(|(_, o)| o))
    }
    pub fn materials(&self) -> &BTreeMap<Id, Vec<u8>> { &self.materials }
    pub fn gaps(&self) -> &BTreeSet<Access> { &self.gaps }
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.roots.iter().map(|(row, _)| row)
    }
    pub fn job<'a>(
        &self, registry: &Registry, access: &Access, task: TaskKey, question: agent::Question,
        sources: &BTreeMap<agent::Role, SliceKey>, objects: &'a Objects, model: &'a [u8],
        host: &impl Host,
    ) -> Result<agent::Job<'a>, Error> {
        let rule = match question { agent::Question::Generation => "generation", agent::Question::Interval => "interval" };
        if registry.resolve(ID, &self.scope.environment).map_err(Error::Registry)? != &plugin()
            || !self.gaps.contains(access) || task.plugin != ID || task.target != self.scope.target
            || task.rule != rule || task.rule_version != "1"
            || !host.allows(&self.scope, access, &task, sources) { return Err(Error::Scope); }
        let job = agent::prepare(task, question, sources, objects, model).map_err(Error::Agent)?;
        if !host.allows(&self.scope, access, job.task(), sources) { return Err(Error::Scope); }
        Ok(job)
    }

    /// Replay never mutates the gap set. Only a new independently admitted
    /// allocation inventory may remove a missing prerequisite.
    pub fn sample(
        &self, registry: &Registry, access: &Access, pending: &agent::Pending<'_>, log: &Report,
        verify: impl FnOnce(&Scope, &Access, &agent::Pending<'_>, &Report) -> bool,
    ) -> Result<agent::Sample, Error> {
        if registry.resolve(ID, &self.scope.environment).map_err(Error::Registry)? != &plugin()
            || !self.gaps.contains(access) || pending.task().plugin != ID
            || pending.task().target != self.scope.target { return Err(Error::Scope); }
        let checked = self.state.checked();
        pending.replay(checked.trace(), checked.index(), access, log,
            |proposal, _, _, read, report| verify(&self.scope, read, proposal, report))
            .map_err(Error::Agent)
    }
}

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

fn evidence(r: &Report, objects: &mut BTreeMap<Id, Vec<u8>>) -> Result<Honey, Error> {
    let archive = digest(r.raw());
    objects.entry(archive).or_insert_with(|| r.raw().to_vec());
    let h = r.header();
    let (kind, key) = match &h.kind {
        Kind::Event(k) => ("event", Some((&k.run, &k.instance, &k.attempt, &k.sequence))),
        Kind::Coverage => ("coverage", None),
        Kind::Declaration => ("declaration", None),
    };
    let scope = serde_json::to_string(&(kind, key, &h.producer, &h.version, &h.build,
        &h.deployment, h.lo, h.hi)).map_err(|_| Error::Scope)?;
    Ok(Honey::Report { archive, scope })
}

fn observed(
    scope: &Scope, predicate: &str, arguments: Vec<String>, rule: &str,
    premises: Vec<Id>, positive: Vec<Honey>,
) -> Result<Observation, Error> {
    let reads = positive.iter().filter_map(|h| match h {
        Honey::Report { archive, .. } => Some(Read::Point { object: *archive }),
        Honey::Source { object, .. } => Some(Read::Point { object: *object }),
        _ => None,
    }).collect();
    Observation::new(Record {
        producer: Producer { scene: "S11".into(), version: "1.0.0".into(),
            rule: rule.into(), rule_version: "1".into() },
        claim: Claim { input: scope.input, proposition: Proposition::Observation,
            predicate: predicate.into(), target: scope.target.clone(), context: scope.context.to_string(),
            arguments, conditions: scope.conditions.clone() },
        status: Status::Observed, premises, missing: Vec::new(), reads, positive, negative: Vec::new(),
    }).map_err(|_| Error::Scope)
}

/// Cold input comes from boot::start; no runtime fact can arise from a file
/// match alone. A pending resource group must replace its prior contribution.
pub fn produce(
    registry: &Registry, tree: &Frozen, batch: &boot::Batch, request: Request,
    prior: Option<&Draft>, host: &impl Host,
) -> Result<Stage, Error> {
    let scope = &request.scope;
    if registry.resolve(ID, &scope.environment).map_err(Error::Registry)? != &plugin()
        || !host.authorizes(tree, &request) || scope.conditions.windows(2).any(|p| p[0].key >= p[1].key)
        || !batch.subscribers.get(&ID).into_iter().flatten()
            .any(|&i| batch.added.get(i).is_some_and(|item| item.path == scope.path)) {
        return Err(Error::Scope);
    }
    let Some(Item::File { bytes, .. }) = tree.files.get(&scope.path) else {
        return Ok(Stage::Collect("source"));
    };
    if scope.digest != digest(bytes) { return Err(Error::Scope); }
    let revision = tree.revision.as_ref().ok_or(Error::Scope)?;
    let source = Honey::Source { revision: revision.commit.clone(), object: scope.digest,
        start: 0, end: bytes.len() as u64 };
    let mut materials = BTreeMap::from([(scope.digest, bytes.clone())]);
    let mut lifetime = vec![source.clone()];
    for r in &request.inputs.reports {
        lifetime.push(evidence(r, &mut materials)?);
    }
    for t in &request.inputs.transfers {
        let Honey::Report { archive, scope } = evidence(&t.proof, &mut materials)?
            else { return Err(Error::Scope) };
        let send = &t.send;
        let recv = &t.receive;
        let scope = serde_json::to_string(&("transfer", scope,
            (&send.run, &send.instance, &send.attempt, &send.sequence),
            (&recv.run, &recv.instance, &recv.attempt, &recv.sequence))).map_err(|_| Error::Scope)?;
        lifetime.push(Honey::Report { archive, scope });
    }
    let inventory = evidence(&request.inventory, &mut materials)?;
    let mut visibility = vec![inventory.clone()];
    for r in request.inputs.timelines.iter().chain(&request.inputs.witnesses) {
        visibility.push(evidence(r, &mut materials)?);
    }
    if request.inputs.reports.is_empty() { return Ok(Stage::Collect("descriptor history")); }
    let checked = verify::check(request.inputs, host).map_err(Error::Trace)?;
    let (state, affected, withdrawn) = if let Some(last) = prior.filter(|d|
        d.scope.target == scope.target && d.scope.context == scope.context
            && d.scope.object == scope.object && d.scope.generation == scope.generation
            && d.scope.resource == scope.resource && d.scope.conditions == scope.conditions) {
        let update = last.state.update(checked).map_err(Error::Trace)?;
        let mut affected = update.affected;
        affected.extend(update.revised_origins);
        (update.next, affected, update.withdrawn.into_keys().collect())
    } else {
        let state = incremental::State::new(checked).map_err(Error::Trace)?;
        let affected = state.answers().keys().cloned().collect();
        let withdrawn = prior.into_iter().flat_map(|d| d.state.answers().keys()).cloned().collect();
        (state, affected, withdrawn)
    };
    let checked = state.checked();
    if checked.trace().unresolved.contains(&scope.resource.origin) {
        return Ok(Stage::Collect("descriptor transfer"));
    }
    let rows: BTreeSet<_> = regions::project(&request.inventory).map_err(|_| Error::Scope)?
        .into_iter().collect();
    let owner = ("regionOwner".to_owned(), vec![scope.context.clone(), scope.object.clone(), scope.generation.clone()]);
    let deploy = ("inDeployment".to_owned(), vec![scope.context.clone(), request.inventory.header().deployment.clone()]);
    if !rows.contains(&owner) || !rows.contains(&deploy) || request.endpoints.is_empty() {
        return Ok(Stage::Collect("owner or endpoints"));
    }
    let mut projections = vec![(owner, inventory.clone()), (deploy, inventory.clone())];
    let mut coordinates = Vec::new();
    for (access, endpoint) in &request.endpoints {
        let (name, regions) = match access.phase {
            Phase::Read => ("readRegion", checked.index().reads()),
            Phase::Write => ("writeRegion", checked.index().writes()),
            _ => return Err(Error::Scope),
        };
        let region = regions.get(access).ok_or(Error::Scope)?;
        let raw = checked.trace().sources(&access.event).first().ok_or(Error::Scope)?;
        if region.resource != scope.resource || access.event.run != scope.resource.origin.run
            || raw.header().deployment != request.inventory.header().deployment
            || region.bytes.is_empty() { return Err(Error::Scope); }
        let row = (name.to_owned(), vec![endpoint.clone(), scope.object.clone(), scope.generation.clone(),
            region.bytes.start.into(), region.bytes.end.into(), scope.context.clone()]);
        if !rows.contains(&row) { return Err(Error::Scope); }
        let e = &access.event;
        let m = &region.mapping;
        coordinates.push(((&e.run, &e.instance, &e.attempt, &e.sequence),
            name, access.segment, endpoint, (&m.run, &m.instance, &m.attempt, &m.sequence),
            region.bytes.start, region.bytes.end));
        projections.push((row, inventory.clone()));
    }
    let mapping = serde_json::to_vec(&("s11.coordinates/1", &scope.path, &scope.digest,
        &scope.context, &scope.object, &scope.generation, coordinates)).map_err(|_| Error::Scope)?;
    let archive = digest(&mapping);
    materials.insert(archive, mapping);
    let coordinates = Honey::Report { archive, scope: "s11.coordinates/1".into() };
    let mut events = Events::default();
    for (access, event, report) in request.effects {
        let origin = checked.trace().sources(&access.event).first().ok_or(Error::Scope)?;
        if !request.endpoints.contains_key(&access) || report.header().kind != Kind::Event(access.event)
            || report.header().build != origin.header().build
            || report.header().deployment != origin.header().deployment { return Err(Error::Scope); }
        let honey = evidence(&report, &mut materials)?;
        for row in events.insert(event, report).map_err(|_| Error::Scope)? {
            if row.0 == "observation" && row.1.get(2) != Some(&scope.object) { continue; }
            projections.push((row, honey.clone()));
        }
    }
    for access in &request.allocator_gaps {
        if !request.endpoints.contains_key(access) || access.phase != Phase::Read {
            return Err(Error::Scope);
        }
        if checked.index().missing_order().contains(&access.event) {
            return Ok(Stage::Collect("synchronization"));
        }
    }
    let key = &scope.resource.origin;
    let group = serde_json::to_string(&(&key.run, &key.instance, &key.attempt, &key.sequence,
        scope.resource.ordinal, scope.resource.external, &scope.object, &scope.generation,
        checked.page_size(), &scope.conditions)).map_err(|_| Error::Scope)?;
    let args = vec![group];
    let mut seeds = Vec::new();
    for (predicate, honey) in PARTS.into_iter().zip([lifetime, vec![inventory, coordinates], visibility]) {
        seeds.push(observed(scope, predicate, args.clone(), "read", vec![], honey)?);
    }
    let joint = observed(scope, JOINT, args, "join",
        seeds.iter().map(Observation::id).collect(), vec![source])?;
    let mut roots = Vec::new();
    for (row, honey) in projections {
        let root = observed(scope, &row.0, row.1.iter().map(ToString::to_string).collect(),
            "project", vec![joint.id()], vec![honey])?;
        roots.push((row, root));
    }
    Ok(Stage::Ready(Box::new(Draft {
        scope: request.scope, state, affected, withdrawn, gaps: request.allocator_gaps,
        seeds, joint, roots, materials,
    })))
}
