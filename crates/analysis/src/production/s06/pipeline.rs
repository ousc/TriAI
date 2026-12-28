//! Detached S06 contributions. A dispatch is checked in one frozen
//! target, allocation, event and guard context. It may corroborate existing
//! operands, never insert a callback edge or an execution event as a fact.
mod release;
use super::{Collection, agent, incremental::Index, verify};
use crate::{
    composition::{Certificate, Event, Exit, Port, Strength, Trace},
    contract::{Language, Origin},
    production::{
        admission::{Admission, Witness}, archive::{self, Materials, Verifier},
        coverage, dispatch, lifecycle,
        observation::{self, Claim, Condition, Honey, Id, Observation, Producer,
            Proposition, Read, Record, Status, Support},
        offline::Objects, queue::{SliceKey, TaskKey},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    syntax::Parsed, workspace::capture::Capture,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    interpreter::Evaluator, package::{self, History, Nat, Package, Row},
    plan::Plan, workspace::snapshot::Publication,
};

pub const ID: Identity = Identity { scene: Scene::S06, version: Version::new(1, 0, 0) };
const INPUTS: [&str; 3] = ["s06.binding", "s06.transitions", "s06.dispatch"];
const JOIN: &str = "s06.checked";
const INDEX: &str = "s06.target-allocation-event-guards";

fn trigger(input: &str) -> Trigger { Trigger { input: input.into(), index: INDEX.into() } }

pub fn plugin() -> Plugin {
    let set = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect::<BTreeSet<_>>();
    Plugin {
        id: ID, minimum_host_api: ID.version, languages: set(&["arkts", "ArkTS"]),
        conditions: BTreeSet::new(), requires: BTreeSet::new(),
        reads: set(&INPUTS).into_iter().chain(set(&["R18","R24","R25","R26","R27","R28"])).collect(),
        triggers: INPUTS.iter().map(|s| trigger(s)).collect(),
        writes: set(&INPUTS).into_iter().chain(set(&[JOIN, "operand"])).collect(),
        rules: set(&["read", "join", "project"]),
        agent_templates: set(&["s06.transition/1", "s06.interleave/1"]),
        validators: set(&["s06.replay/1", "s06.composition/1"]),
        dependency_keys: set(&["aliases","read_keys","write_keys","comparator","captures",
            "locks","iteration","cancellation","supports","frontend"]),
        acceptance: set(&["19.168"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> { registry.register(plugin()) }

#[derive(Debug)]
pub enum Error {
    Scope, Query, Encoding, Limit, Registry(registry::Error), Agent(agent::Error),
    Syntax(crate::syntax::Error), Replay(verify::Error), Package(package::Error),
    Observation(observation::Error), Archive(archive::Error), Coverage(coverage::Error),
    Dispatch(dispatch::Error<()>),
}

fn enabled(reg: &Registry, target: &registry::Target) -> Result<(), Error> {
    if reg.resolve(ID, target).map_err(Error::Registry)? != &plugin() { return Err(Error::Scope); }
    Ok(())
}

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }
fn encode(value: &impl serde::Serialize) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(value).map_err(|_| Error::Encoding)
}

pub struct Unit {
    manifest: Vec<u8>,
    origin: Origin,
    environment: registry::Target,
    source: Vec<u8>,
    extraction: Collection,
}

impl Unit {
    /// Bind a parsed manifest member before obtaining the dependency index.
    pub fn collect(registry: &Registry, target: &registry::Target, capture: &Capture,
        publication: &Publication, origin: &Origin, parsed: &Parsed) -> Result<Self, Error>
    {
        enabled(registry, target)?;
        let ws = capture.snapshot();
        let slot = origin.slot.as_deref();
        let revision = match slot {
            Some(s) => ws.dependency(s).ok_or(Error::Scope)?,
            None => ws.root(),
        };
        let bytes = capture.source(slot, &origin.path).ok_or(Error::Scope)?;
        if origin.language != Language::ArkTs || origin.workspace_fingerprint != ws.fingerprint()
            || origin.revision != revision.commit || digest(bytes) != origin.digest
            || bytes != parsed.source().as_bytes() { return Err(Error::Scope); }
        Ok(Self {
            manifest: ws.archive(publication).map_err(|_| Error::Scope)?,
            origin: origin.clone(), environment: target.clone(), source: bytes.to_vec(),
            extraction: super::extract(parsed).map_err(Error::Syntax)?,
        })
    }
    pub fn extraction(&self) -> &Collection { &self.extraction }
    pub fn origin(&self) -> &Origin { &self.origin }
    pub fn manifest(&self) -> &[u8] { &self.manifest }
}

/// One entry per actual registration occurrence, not per deduplicated name.
#[derive(serde::Serialize)]
pub struct Coordinates {
    pub site: Nat, pub callback: Nat, pub argument: Nat, pub parameter: Nat,
    pub write: Nat, pub read: Nat, pub object: Nat, pub field: Nat,
    pub input: Nat, pub output: Nat,
    pub write_value: Nat, pub read_value: Nat,
}

pub struct Proof<'a> {
    pub closure: &'a verify::Domain,
    pub witness: &'a Witness,
    /// Each state names a freshly replayed frame; no submitted summary.
    pub frames: BTreeMap<Id, usize>,
    pub selected: Id,
    pub certificate: &'a Certificate<'a>,
    pub port: Port,
    pub trace: &'a Trace,
    pub original: &'a [u8],
}

pub struct Request<'a> {
    pub unit: &'a Unit,
    pub index: &'a Index<'a>,
    pub frame: usize,
    pub base: &'a Package,
    pub target: Nat,
    pub coordinates: &'a [Coordinates],
    pub proof: Option<Proof<'a>>,
}

pub trait Host {
    /// Independently bind parser version, workspace identities, key domains,
    /// callback identities, conditions, state generations and compiler IDs.
    fn approves(&self, request: &Request<'_>) -> bool;
    /// Supply a gap only after deterministic collection is exhausted.
    fn unresolved(&self, request: &Request<'_>) -> Option<agent::Goal>;
    fn slices(&self, task: &TaskKey, roles: &BTreeMap<agent::Role, SliceKey>) -> bool;
    fn callback(&self, event: &Event, span: &super::Span) -> bool;
    /// Match the complete legal schedules and callable contracts, and
    /// decode the certified end state back to the residual listener slots.
    fn residual(&self, domain: &verify::Domain, proof: &Proof<'_>, summary: &verify::Summary) -> bool;
}

pub enum Stage { Collect(&'static str), Investigate(Box<Investigation>), Ready(Box<Draft>) }

pub struct Investigation {
    environment: registry::Target, target: String, goal: agent::Goal,
    coverage: Id, materials: Objects,
}

impl Investigation {
    pub fn coverage(&self) -> Id { self.coverage }
    pub fn goal(&self) -> agent::Goal { self.goal }
    pub fn prepare<'a>(&'a self, registry: &Registry, task: TaskKey,
        roles: &BTreeMap<agent::Role, SliceKey>, model: &'a [u8], host: &impl Host,
    ) -> Result<agent::Job<'a>, Error> {
        enabled(registry, &self.environment)?;
        if task.plugin != ID || task.target != self.target || task.coverage != self.coverage
            || !host.slices(&task, roles) { return Err(Error::Scope); }
        agent::prepare(task, self.goal, roles, &self.materials, model).map_err(Error::Agent)
    }
}

pub struct Draft {
    environment: registry::Target, base: Package, materials: Objects,
    seeds: Vec<Observation>, joint: Observation, roots: Vec<(Row, Observation)>,
    missing: BTreeSet<String>,
}

impl Draft {
    pub fn input(&self) -> Id { self.joint.claim().input }
    pub fn materials(&self) -> &Objects { &self.materials }
    pub fn observations(&self) -> impl Iterator<Item = &Observation> {
        self.seeds.iter().chain([&self.joint]).chain(self.roots.iter().map(|(_, root)| root))
    }
    pub fn projections(&self) -> impl Iterator<Item = (&Row, &Claim)> {
        self.roots.iter().map(|(row, root)| (row, root.claim()))
    }
}

fn corroborate(req: &Request<'_>) -> Result<Option<BTreeSet<Row>>, Error> {
    let plan = Plan::embedded().map_err(|_| Error::Query)?;
    let base = req.base;
    let evaluator = Evaluator::new(&plan, &base.ids, &base.rows, 8_000_000)
        .map_err(|_| Error::Query)?;
    let member = |relation: &str, values: &[&Nat]| {
        let args = std::iter::once(req.target.clone()).chain(values.iter().copied().cloned())
            .collect::<Vec<_>>();
        if args.iter().any(|n| base.ids.binary_search(n).is_err()) { return Err(Error::Scope); }
        evaluator.member(relation, &args).map_err(|_| Error::Query)
    };
    let mut rows = BTreeSet::new();
    let zero = Nat::from(0);
    let one = Nat::from(1);
    for c in req.coordinates {
        if !member("R18", &[&c.site, &c.callback])?
            || !member("R24", &[&c.write, &one, &c.object, &c.field])?
            || !member("R24", &[&c.read, &zero, &c.object, &c.field])?
            || !member("R25", &[&c.write, &c.read, &c.object, &c.field])?
            || !member("R26", &[&c.site, &c.argument, &c.callback, &c.parameter])?
            || !member("R27", &[&c.callback, &c.input, &c.output])?
            || !member("R28", &[&zero, &c.input, &c.output])?
        { return Ok(None); }
        for (op, mode, value) in [(&c.write, &one, &c.write_value), (&c.read, &zero, &c.read_value)] {
            let row = ("operand".to_owned(), vec![op.clone(), mode.clone(), value.clone(), c.field.clone()]);
            if base.rows.binary_search(&row).is_err() { return Ok(None); }
            rows.insert(row);
        }
    }
    Ok(Some(rows))
}

fn observed(claim: Claim, rule: &str, premises: Vec<Id>, positive: Vec<Honey>) -> Result<Observation, Error> {
    let reads = positive.iter().map(|h| Read::Point { object: match h {
        Honey::Source { object, .. } => *object,
        Honey::Report { archive, .. } | Honey::Generated { archive, .. }
            | Honey::Runtime { archive, .. } => *archive,
    }}).collect();
    Observation::new(Record {
        producer: Producer { scene: "S06".into(), version: "1.0.0".into(),
            rule: rule.into(), rule_version: "1".into() },
        claim, premises, positive, reads, status: Status::Observed,
        missing: vec![], negative: vec![],
    }).map_err(Error::Observation)
}

fn report(objects: &mut Objects, bytes: Vec<u8>, scope: &str) -> Honey {
    let archive = digest(&bytes);
    objects.insert(archive, bytes);
    Honey::Report { archive, scope: scope.into() }
}

/// Explicitly invoked for one host-selected dispatch frame. No candidate,
/// unknown exit or unrelated frame may create a language projection.
pub fn produce(registry: &Registry, req: &Request<'_>, host: &impl Host) -> Result<Stage, Error> {
    let unit = req.unit;
    enabled(registry, &unit.environment)?;
    let collection = &unit.extraction;
    if !std::ptr::eq(collection, req.index.extraction()) || !host.approves(req) {
        return Err(Error::Scope);
    }
    let seq = collection.sequences.get(req.frame).ok_or(Error::Scope)?;
    if seq.last.is_some_and(|i| req.index.blocked(i)) {
        return Ok(Stage::Collect("listener prerequisites"));
    }
    let mut materials = Objects::from([(unit.origin.digest, unit.source.clone())]);
    let manifest = digest(&unit.manifest);
    let base = digest(&encode(req.base)?);
    let object = encode(&("s06/1", ID, manifest, unit.origin.digest, &unit.origin.target,
        &unit.origin.slot, &unit.origin.path, &unit.origin.producer, &unit.origin.version,
        &req.target, base, req.frame, &seq.conditions, req.index.dependencies()))?;
    let summary = match req.index.frames().get(req.frame).ok_or(Error::Scope)? {
        Ok(value) => value,
        Err(verify::Error::Open) => {
            let Some(goal) = host.unresolved(req) else { return Ok(Stage::Collect("dispatch semantics")); };
            return Ok(Stage::Investigate(Box::new(Investigation {
                environment: unit.environment.clone(), target: unit.origin.target.clone(),
                goal, coverage: digest(&object), materials,
            })));
        }
        Err(e) => return Err(Error::Replay(*e)),
    };
    let Some(proof) = &req.proof else { return Ok(Stage::Collect("dispatch proof")); };
    let program = proof.certificate.program();
    if program.origin() != &unit.origin || program.manifest() != manifest
        || program.publication().release != req.base.release
        || !proof.closure.roots.contains(&proof.selected)
        || proof.frames.get(&proof.selected) != Some(&req.frame)
    { return Err(Error::Scope); }
    if proof.original.is_empty() || proof.certificate.strength() != Strength::Exact
        || !proof.certificate.candidate().get(&proof.port).is_some_and(|set| set.contains(proof.trace))
    { return Ok(Stage::Collect("finite composition witness")); }
    let mut claimed = BTreeMap::new();
    let mut remaining = 1_000_000usize;
    for (state, frame) in &proof.frames {
        let Ok(value) = req.index.frames().get(*frame).ok_or(Error::Scope)? else {
            return Ok(Stage::Collect("unresolved nested dispatch"));
        };
        remaining = remaining.checked_sub(value.journal.len()).ok_or(Error::Limit)?;
        claimed.insert(*state, value.clone());
    }
    // Host approval above covers the independently expanded legal domain.
    verify::check(proof.closure, &claimed, proof.witness, |domain|
        host.residual(domain, proof, summary))
        .map_err(Error::Replay)?;
    let callbacks: Vec<_> = proof.trace.events.iter()
        .filter(|e| matches!(e, Event::Callback { .. })).collect();
    if callbacks.len() != summary.order.len() || callbacks.iter().zip(&summary.order)
        .any(|(e, span)| !host.callback(e, span)) || !matches!((&summary.exit, proof.port.1),
            (verify::Exit::Threw(_), Exit::Exception(_))
            | (verify::Exit::Exhausted | verify::Exit::ShortCircuit(_), Exit::Normal))
    { return Err(Error::Scope); }
    if req.coordinates.len() != summary.calls.len() {
        return Ok(Stage::Collect("compiler call coordinates"));
    }
    let Some(rows) = corroborate(req)? else { return Ok(Stage::Collect("R18/R24-R28 witnesses")); };
    let links = seq.calls.iter().map(|call| collection.links.get(call.link).ok_or(Error::Scope))
        .collect::<Result<Vec<_>, _>>()?;
    let mut source = vec![report(&mut materials, unit.manifest.clone(), "manifest"),
        report(&mut materials, encode(&(&links, req.coordinates))?, "compiler coordinates")];
    for span in std::iter::once(&summary.site).chain(links.iter().map(|link| &link.write.argument)) {
        if span.is_empty() || unit.source.get(span.clone()).is_none() { return Err(Error::Scope); }
        source.push(Honey::Source { object: unit.origin.digest, revision: unit.origin.revision.clone(),
            start: span.start as u64, end: span.end as u64 });
    }
    let transitions = vec![report(&mut materials, object, "dependencies"),
        report(&mut materials, encode(&summary.journal)?, "listener transitions")];
    let outputs = vec![report(&mut materials, proof.original.to_vec(), "composition"),
        report(&mut materials, encode(&(proof.selected, proof.frames.iter().collect::<Vec<_>>(),
            proof.witness, claimed.iter().collect::<Vec<_>>()))?,
            "ordered dispatch and remaining state")];
    let binding = encode(&("s06/join/1", materials.keys().collect::<Vec<_>>()))?;
    let input = digest(&binding);
    let token = format!("{:x}", Sha256::digest(&binding));
    let claim = |name: &str, arguments| Claim {
        input, predicate: name.into(), arguments, proposition: Proposition::Observation,
        target: unit.origin.target.clone(), context: unit.origin.workspace_fingerprint.clone(),
        conditions: seq.conditions.iter().map(|(key, value)| Condition {
            key: format!("branch/{key}"), value: value.to_string(),
        }).collect(),
    };
    let mut seeds = Vec::new();
    for (name, honey) in INPUTS.iter().zip([source, transitions, outputs]) {
        seeds.push(observed(claim(name, vec![token.clone()]), "read", vec![], honey)?);
    }
    let joint = observed(claim(JOIN, vec![token]), "join", seeds.iter().map(Observation::id).collect(),
        vec![report(&mut materials, binding, "dispatch scope")])?;
    let mut roots = Vec::new();
    for row in rows {
        let root = observed(claim(&row.0, row.1.iter().map(ToString::to_string).collect()),
            "project", vec![joint.id()], vec![Honey::Report { archive: input, scope: "operand".into() }])?;
        roots.push((row, root));
    }
    let missing = collection.unresolved.iter().map(|(span, gap)| format!("{gap:?}/{span:?}")).collect();
    Ok(Stage::Ready(Box::new(Draft { environment: unit.environment.clone(), base: req.base.clone(),
        materials, seeds, joint, roots, missing })))
}
