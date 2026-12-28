//! Scene contribution for a frozen repository round. Reuse S02's allocated
//! identities. Only add independent proof to rows in that language package.
use super::{Collection, Id, agent, collect, digest, incremental, origins::{NodeKey, Precision},
    rebind, verify};
use crate::{
    contract::Language,
    production::{admission::Admission, archive::{self, Materials}, coverage, lifecycle,
        observation::{Claim, Condition, Honey, Observation, Producer, Proposition, Read, Record, Status},
        queue::TaskKey, registry::{Identity, Plugin, Registry, Scene, Target, Trigger, Version}},
    workspace::boot::{Batch, KeyAt},
};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{interpreter::Evaluator, package::{History, Nat, Package, Row}, plan::Plan};

pub const ID: Identity = Identity { scene: Scene::S03, version: Version::new(1, 0, 0) };
const RELATIONS: [&str; 10] = ["R04","R05","R07","R08","R09","R10","R11","R12","R13","R14"];
const INPUTS: [&str; 3] = ["s03.action", "s03.origin", "s03.binding"];

pub fn plugin() -> Plugin {
    let names = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let reads = names(&INPUTS).into_iter().chain(names(&RELATIONS)).chain(["file".into()]).collect();
    let triggers = INPUTS.into_iter().chain(["file"]).map(|s| Trigger {
        input: s.into(), index: if s == "file" { "workspace.source" } else { "s03.node" }.into(),
    }).collect();
    Plugin {
        id: ID, minimum_host_api: ID.version, languages: names(&["cangjie","arkts"]),
        requires: BTreeSet::new(), conditions: BTreeSet::new(), reads, triggers,
        writes: names(&["s03.action","s03.origin","s03.binding","s03.checked","lexical","rangeAt"]),
        rules: names(&["read","join","project","mapping"]),
        dependency_keys: names(&["generator","version","argument","object","resource","template","directory"]),
        agent_templates: names(&["s03.mapping/1"]), validators: names(&["s03.replay/1","s03.rebind/1"]),
        acceptance: names(&["19.138"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), crate::production::registry::Error> {
    registry.register(plugin())
}

/// S02 allocation crosswalk for one occurrence in one generated unit.
/// Optional queries must touch that very occurrence or scope.
pub struct Coordinates {
    pub file: Nat,
    pub occurrence: Nat,
    pub scope: Nat,
    pub queries: BTreeSet<Row>,
}

pub struct Request<'a> {
    pub input: Id,
    pub environment: &'a Target,
    pub batch: &'a Batch,
    pub ordinal: usize,
    pub pins: &'a verify::Pins,
    pub run: &'a verify::Run,
    pub manifest: &'a incremental::Manifest,
    pub language: &'a Package,
    pub target: &'a Nat,
    pub coordinates: &'a BTreeMap<NodeKey, Coordinates>,
}

pub trait Host: verify::Host {
    /// Bind the mount, path, target, activated guards, subscriptions, public
    /// allocation and package to this host-selected inventory and round.
    fn permits(&self, request: &Request<'_>) -> bool;
    fn subscriptions(&self, collection: &Collection, stages: &[&rebind::Bound<'_>],
        manifest: &incremental::Manifest) -> bool;
    /// The host has exhausted deterministic collection for this exact gap.
    fn exhausted(&self, request: &Request<'_>, task: &TaskKey, node: &NodeKey,
        branches: &[agent::Branch]) -> bool;
}

#[derive(Debug)]
pub enum Error { Scope, Input, Drift, Query, Proof, Limit, Agent(agent::Error) }

#[derive(Debug)]
pub enum Missing {
    Materials(Vec<super::Gap>), Replay(Id), Binding, Resource(Id),
    Coordinate(NodeKey), Mapping(NodeKey), Relation(NodeKey, Row),
}

pub enum Stage {
    Collect(Missing),
    Ready(Box<Draft>),
}

fn intake(registry: &Registry, req: &Request<'_>, host: &impl Host) -> Result<Collection, Error> {
    let run = req.run;
    let file = req.batch.added.get(req.ordinal).ok_or(Error::Scope)?;
    let archive = run.accepted.archive();
    let language = match archive.language { Language::Cangjie => "cangjie", Language::ArkTs => "arkts" };
    if registry.resolve(ID, req.environment).ok() != Some(&plugin())
        || language != req.environment.language
        || !req.batch.subscribers.get(&ID).is_some_and(|v| v.contains(&req.ordinal))
        || file.key != KeyAt::Object(archive.invocation.source_digest)
        || file.trigger.input != "file" || file.trigger.index != "workspace.source"
        || file.span != (0..run.source.len()) || req.manifest.pins != req.pins.identity()
        || req.pins.invocation != archive.invocation.fingerprint()
        || run.environment != req.pins.environment || run.tools != req.pins.tools
        || run.search != req.pins.search || !host.permits(req) || !host.authentic(req.pins, run, 0)
    { return Err(Error::Scope); }
    let objects = run.objects.iter().map(|(&id, bytes)| (id, bytes.as_slice())).collect();
    collect(&run.accepted, &run.source, (!run.trace.is_empty()).then_some(run.trace.as_slice()),
        &objects, |invocation, report, trace| invocation == req.pins.invocation
            && report == digest(&archive.raw) && trace == digest(&run.trace)).map_err(|_| Error::Input)
}

/// No replay certificate or publication bypass. A proposal is only a lead
/// for a new authenticated collection, never a patch to a source map.
pub fn propose<'a>(
    registry: &Registry, req: &Request<'a>, task: TaskKey, focus: agent::Focus,
    model: &'a [u8], host: &impl Host,
) -> Result<agent::Job<'a>, Error> {
    let collection = intake(registry, req, host)?;
    if task.plugin != ID || task.target != collection.target || task.coverage != req.input
        || task.rule != "mapping" || task.rule_version != "1"
        || collection.gaps.iter().any(|g| !matches!(g, super::Gap::MissingAnchor(_)))
    { return Err(Error::Scope); }
    let auth = task.clone();
    agent::prepare(task, &collection, focus, &req.run.objects, model,
        |node, _, branches| host.exhausted(req, &auth, node, branches)).map_err(Error::Agent)
}

struct Proof {
    group: Id,
    nodes: Vec<Observation>,
    rows: Vec<(Row, Observation)>,
}

pub struct Draft {
    input: Id,
    environment: Target,
    pins: Id,
    executions: [Id; 3],
    package: Package,
    index: incremental::Index,
    materials: BTreeMap<Id, Vec<u8>>,
    proofs: Vec<Proof>,
}

pub fn produce(
    registry: &Registry, req: &Request<'_>, ledger: &verify::Ledger, host: &impl Host,
) -> Result<Stage, Error> {
    let c = intake(registry, req, host)?;
    let pins = req.manifest.pins;
    if ledger.blocked(&pins) { return Err(Error::Drift); }
    if !c.gaps.is_empty() { return Ok(Stage::Collect(Missing::Materials(c.gaps))); }
    let Some(cert) = ledger.certificate(&pins) else { return Ok(Stage::Collect(Missing::Replay(pins))) };
    let run = req.run;
    if !host.closed(req.pins, run) { return Ok(Stage::Collect(Missing::Replay(pins))); }
    if !run.objects.contains_key(&c.source) {
        return Ok(Stage::Collect(Missing::Resource(c.source)));
    }
    let mut stages = Vec::new();
    for stage in host.stages(run) {
        let Ok(bound) = c.rebind(stage.unit, &stage.phase, &stage.outputs, stage.grammar, host)
            else { return Ok(Stage::Collect(Missing::Binding)) };
        stages.push(bound);
    }
    if !ledger.matches(req.pins, run, &stages) { return Err(Error::Drift); }
    let refs: Vec<_> = stages.iter().collect();
    let index = incremental::Index::build(&c, &refs, req.manifest, &run.objects,
        |c, s, m| host.subscriptions(c, s, m)).map_err(|_| Error::Input)?;
    for &call in index.order() {
        if index.contribution(&call).is_none() { return Ok(Stage::Collect(Missing::Resource(call))); }
    }
    let plan = Plan::embedded().map_err(|_| Error::Query)?;
    let evaluator = Evaluator::new(&plan, &req.language.ids, &req.language.rows, 8_000_000)
        .map_err(|_| Error::Query)?;
    let mut draft = Draft {
        environment: req.environment.clone(), input: req.input, package: req.language.clone(),
        index, pins, executions: *cert.executions(), materials: BTreeMap::new(), proofs: Vec::new(),
    };
    let mut receipts = Vec::new();
    for frozen in ledger.attempts(&pins).iter().rev().take(3) {
        for id in [frozen.report, frozen.receipt, frozen.trace] {
            let bytes = ledger.object(&id).ok_or(Error::Input)?;
            draft.materials.entry(id).or_insert_with(|| bytes.to_vec());
            receipts.push(Honey::Report { archive: id, scope: format!("replay/{}", frozen.ordinal) });
        }
    }
    let mut seen = BTreeSet::new();
    for bound in &stages {
        for item in bound.generated.values() {
            if item.origins.is_empty() { return Ok(Stage::Collect(Missing::Binding)); }
            for node in &item.origins {
                let key = &node.key;
                if !seen.insert(key) { return Err(Error::Input); }
                if node.precision != Precision::Mapped {
                    return Ok(Stage::Collect(Missing::Mapping(key.clone())));
                }
                let Some(coords) = req.coordinates.get(key) else {
                    return Ok(Stage::Collect(Missing::Coordinate(key.clone())));
                };
                let action = &node.action.action;
                let start = action.emitted.start.checked_add(key.start).ok_or(Error::Input)?;
                let end = action.emitted.start.checked_add(key.end).ok_or(Error::Input)?;
                let rows = [
                    ("rangeAt".into(), vec![coords.occurrence.clone(), coords.file.clone(),
                        Nat::from(start as u64), Nat::from(end as u64)]),
                    ("lexical".into(), vec![coords.occurrence.clone(), coords.scope.clone(),
                        Nat::from(u64::from(!item.declaration))]),
                ];
                if rows.iter().any(|row| req.language.rows.binary_search(row).is_err()) {
                    return Ok(Stage::Collect(Missing::Coordinate(key.clone())));
                }
                let queries = [
                    ("R04".to_owned(), vec![coords.file.clone(), coords.occurrence.clone()]),
                    ("R05".to_owned(), vec![req.target.clone(), coords.file.clone()]),
                    ("R07".to_owned(), vec![req.target.clone(), coords.scope.clone(), coords.occurrence.clone()]),
                ];
                for query in queries.iter().chain(&coords.queries) {
                    if !queries.contains(query) && (!RELATIONS[3..].contains(&query.0.as_str())
                        || query.1.first() != Some(req.target) || query.1.len() != 3
                        || if query.0 == "R08" { query.1[1] != coords.scope }
                            else { !query.1[1..].contains(&coords.occurrence) })
                    { return Err(Error::Scope); }
                    if !evaluator.member(&query.0, &query.1).map_err(|_| Error::Query)? {
                        return Ok(Stage::Collect(Missing::Relation(key.clone(), query.clone())));
                    }
                }
                let binding = &bound.package.compiler.get(&item.file).ok_or(Error::Input)?.archive().raw;
                let report = digest(binding);
                draft.materials.entry(report).or_insert_with(|| binding.clone());
                let mut honey = vec![Honey::Generated { archive: action.digest,
                    scope: format!("{}..{}", start, end) }];
                for link in &node.mappings {
                    let anchor = link.input.as_ref().ok_or(Error::Input)?;
                    honey.push(Honey::Source { revision: c.compiler.workspace_fingerprint.clone(),
                        object: link.source, start: anchor.start as u64, end: anchor.end as u64 });
                }
                for step in c.ancestry(key.order) {
                    let site = &step.action.call;
                    let object = site.parent.map_or(c.source, |parent| c.steps[&parent].action.digest);
                    honey.push(Honey::Source { revision: c.compiler.workspace_fingerprint.clone(),
                        object, start: site.span.start as u64, end: site.span.end as u64 });
                }
                let group = req.manifest.calls[&key.order].call;
                let binding_info = serde_json::to_vec(&(pins, group, key.order, start, end,
                    bound.package.fingerprint, &queries, &coords.queries)).map_err(|_| Error::Input)?;
                let token = digest(&binding_info);
                draft.materials.insert(token, binding_info);
                let evidence = [receipts.clone(), honey, vec![Honey::Report {
                    archive: report, scope: "rebound-compiler".into(),
                }]];
                draft.proofs.push(proof(&c, req, group, token, evidence, rows)?);
            }
        }
    }
    if seen.len() != req.coordinates.len() { return Err(Error::Scope); }
    for proof in &draft.proofs {
        for read in proof.nodes.iter().flat_map(|o| &o.record().reads) {
            let Read::Point { object } = read else { return Err(Error::Input) };
            if let std::collections::btree_map::Entry::Vacant(entry) = draft.materials.entry(*object) {
                entry.insert(run.objects.get(object).ok_or(Error::Input)?.clone());
            }
        }
    }
    Ok(Stage::Ready(Box::new(draft)))
}

fn proof(c: &Collection, req: &Request<'_>, group: Id, token: Id, evidence: [Vec<Honey>; 3],
    rows: [Row; 2]) -> Result<Proof, Error>
{
    let make = |rule: &str, predicate: &str, arguments: Vec<String>, positive: Vec<Honey>, premises: Vec<Id>| {
        let reads = positive.iter().map(|h| Read::Point { object: match h {
            Honey::Source { object, .. } => *object,
            Honey::Report { archive, .. } | Honey::Generated { archive, .. }
                | Honey::Runtime { archive, .. } => *archive,
        }}).collect();
        let conditions = req.environment.conditions.iter().map(|s| Condition {
            key: s.clone(), value: "true".into(),
        }).collect();
        Observation::new(Record {
            producer: Producer { scene: "S03".into(), version: "1.0.0".into(),
                rule: rule.into(), rule_version: "1".into() },
            claim: Claim { input: req.input, target: c.target.clone(),
                context: c.compiler.workspace_fingerprint.clone(), conditions, arguments,
                proposition: Proposition::Observation, predicate: predicate.into() },
            status: Status::Observed, reads, positive, premises, negative: vec![], missing: vec![],
        }).map_err(|_| Error::Proof)
    };
    let key = token.iter().fold(String::with_capacity(64), |mut key, byte| {
        use std::fmt::Write;
        write!(key, "{byte:02x}").expect("writing to a String");
        key
    });
    let mut nodes = Vec::new();
    for (predicate, evidence) in INPUTS.into_iter().zip(evidence) {
        nodes.push(make("read", predicate, vec![key.clone()], evidence, vec![])?);
    }
    let binding = vec![Honey::Report { archive: token, scope: "coordinates".into() }];
    let joint = make("join", "s03.checked", vec![key], binding.clone(),
        nodes.iter().map(Observation::id).collect())?;
    let mut projected = Vec::new();
    for row in rows {
        let root = make("project", &row.0, row.1.iter().map(ToString::to_string).collect(),
            binding.clone(), vec![joint.id()])?;
        projected.push((row, root));
    }
    nodes.push(joint);
    Ok(Proof { group, nodes, rows: projected })
}

impl Draft {
    pub fn input(&self) -> Id { self.input }
    pub fn index(&self) -> &incremental::Index { &self.index }
    pub fn materials(&self) -> &BTreeMap<Id, Vec<u8>> { &self.materials }
    pub fn observations(&self) -> impl Iterator<Item = &Observation> {
        self.proofs.iter().flat_map(|p| p.nodes.iter().chain(p.rows.iter().map(|(_, n)| n)))
    }
    pub fn projections(&self) -> impl Iterator<Item = (Id, &Row, &Observation)> {
        self.proofs.iter().flat_map(|p| p.rows.iter().map(move |(row, obs)| (p.group, row, obs)))
    }
    pub fn withdraw(&self) -> impl Iterator<Item = incremental::Edit> + '_ {
        self.index.order().iter().rev().copied().map(incremental::Edit::Withdraw)
    }
    pub fn advance(self, previous: &incremental::Index, ledger: &verify::Ledger)
        -> Result<incremental::Update, Error>
    {
        self.check(ledger)?;
        Ok(previous.advance(self.index, ledger))
    }
    fn check(&self, ledger: &verify::Ledger) -> Result<(), Error> {
        if ledger.certificate(&self.pins).map(verify::Certificate::executions) != Some(&self.executions) {
            return Err(Error::Drift);
        }
        Ok(())
    }

    /// Replay every joint proof before modifying a private package copy.
    /// The caller publishes only the completed round, including S02 supports.
    pub fn admit(&self, registry: &Registry, ledger: &verify::Ledger, history: &History,
        gate: &Admission<'_>, implementation: Id) -> Result<(Package, lifecycle::Run), Error>
    {
        self.check(ledger)?;
        if gate.input != self.input || registry.resolve(ID, &self.environment).ok() != Some(&plugin()) {
            return Err(Error::Scope);
        }
        let mut package = self.package.clone();
        let mut reports = BTreeMap::new();
        let mut coverage = coverage::Coverage::new(ID, self.input, self.input, coverage::Scope::Open);
        coverage.scan(self.input, coverage::Scan::Success).map_err(|_| Error::Proof)?;
        let mut budget = 128 * 1024 * 1024usize;
        for proof in &self.proofs {
            let mut bytes = Materials::new();
            let mut nodes = proof.nodes.clone();
            for read in nodes.iter().flat_map(|n| &n.record().reads) {
                let Read::Point { object } = read else { return Err(Error::Input) };
                bytes.insert(*object, self.materials.get(object).ok_or(Error::Input)?.as_slice());
            }
            for (row, root) in &proof.rows {
                nodes.push(root.clone());
                let report = archive::Report::build(row.clone(), root.id(), &nodes, &bytes, gate)
                    .map_err(|_| Error::Proof)?;
                nodes.pop();
                budget = budget.checked_sub(report.bytes().len()).ok_or(Error::Limit)?;
                let support = archive::replay(report.source(), report.bytes(), gate).map_err(|_| Error::Proof)?;
                coverage.accept(self.input, &support).map_err(|_| Error::Proof)?;
                reports.insert(report.source().clone(), report.bytes().to_vec());
                report.attach(&mut package).map_err(|_| Error::Proof)?;
            }
        }
        let raw = serde_json::to_vec(&package).map_err(|_| Error::Input)?;
        let approved = gate.preview(history, &raw).map_err(|_| Error::Proof)?;
        let contract = plugin();
        let rules = contract.rules.iter().map(|r| (r.clone(), "1".into())).collect();
        let pin = lifecycle::Pin { contract, rules, implementation };
        Ok((approved, lifecycle::Run { pin, coverage, reports, conflicts: vec![] }))
    }
}
