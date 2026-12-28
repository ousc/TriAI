//! S01 cold intake and detached publication. The coordinator owns grants,
//! enabled plugins, input pins, admission and the final compare-and-swap.
mod rows;
use super::{actions, incremental, targets::{self, script}, validation::{self, Domain, Review}};
use crate::{
    git::repository,
    production::{
        admission::Admission, archive::{self, Materials, Verifier}, coverage, dispatch,
        lifecycle, observation::{self, Claim, Condition, Honey, Id, Observation, Producer,
            Proposition, Read, Record, Status, Support},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    workspace::{capture::Capture, frozen::{self, Entry, Frozen}},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{self, History, Package, Row},
    workspace::{Inputs, snapshot::Publication},
};

const INPUTS: [&str; 3] = ["s01.requests", "s01.templates", "s01.actions"];
const JOINT: &str = "s01.effective";
const TABLES: &[&str] = &[
    "refAt", "treeOf", "requires", "packageRepo", "picked", "parentAt", "fileIn",
    "byteSize", "rangeAt", "validTarget", "targetUnit", "memberOf", "buildPath",
    "requiresFlag", "optionAt", "rootModule", "exposed",
];
const VERSION: Version = Version::new(1, 0, 0);
const ID: Identity = Identity { scene: Scene::S01, version: VERSION };

fn trigger(input: &str) -> Trigger {
    Trigger { input: input.into(), index: "s01.scope".into() }
}

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    Plugin {
        id: ID, minimum_host_api: VERSION,
        languages: set(&["cmake", "C", "C++", "c", "cpp", "cangjie", "arkts"]),
        conditions: BTreeSet::new(), requires: BTreeSet::new(),
        reads: set(&INPUTS), triggers: INPUTS.iter().map(|name| trigger(name)).collect(),
        writes: set(&INPUTS).into_iter().chain(set(TABLES)).chain([JOINT.into()]).collect(),
        rules: set(&["read", "join", "project"]),
        agent_templates: set(&["s01.script/1"]), validators: set(&["s01.validation/1"]),
        dependency_keys: set(&["request", "version", "template", "flag", "path", "tool", "artifact"]),
        acceptance: set(&["18.118"]),
    }
}

/// Registration does not grant permission to enable the plugin.
pub fn register(registry: &mut Registry) -> Result<(), registry::Error> {
    registry.register(plugin())
}

#[derive(Debug)]
pub enum Error {
    Binding,
    Encoding,
    Registry(registry::Error),
    Package(package::Error),
    Observation(observation::Error),
    Archive(archive::Error),
    Coverage(coverage::Error),
    Dispatch(dispatch::Error<()>),
    Declaration(targets::Error),
    Action(actions::Error),
    Limit,
}

pub struct Workspace {
    pub capture: Capture,
    pub root: Frozen,
}

impl Workspace {
    /// Registry holds the independent repository grants. Only the declared
    /// mount selectors are resolved. Recheck against capture after discovery.
    pub fn open(git: &repository::Registry, inputs: Inputs, entry: &Entry) -> Result<Self, Error> {
        if entry.mount != inputs.root { return Err(Error::Binding); }
        let snapshot = inputs.resolve(|mount| git.resolve(mount).ok()).map_err(|_| Error::Binding)?;
        let root = frozen::freeze(git, std::slice::from_ref(entry)).pop().ok_or(Error::Binding)?;
        if root.revision.as_ref() != Some(snapshot.root()) { return Err(Error::Binding); }
        let capture = Capture::from_snapshot(git, snapshot).map_err(|_| Error::Binding)?;
        Ok(Self { capture, root })
    }
}

pub struct Request<'a> {
    pub workspace: &'a Workspace,
    pub publication: &'a Publication,
    pub domain: &'a Domain,
    pub trace: Option<&'a [u8]>,
    pub objects: &'a BTreeMap<Id, Vec<u8>>,
    pub environment: &'a registry::Target,
    pub root_module: &'a str,
    /// Pinned resolver locations to qualified CMake target names. No implicit
    /// name matching between two unrelated package systems.
    pub module_targets: &'a BTreeMap<String, String>,
    pub script_tool: Option<Id>,
    pub limits: &'a BTreeMap<String, BTreeSet<String>>,
}

pub enum Stage<'a> {
    Collect(&'static str),
    Propose(Box<script::Task<'a>>),
    Incomplete(Box<Review>),
    Ready(Box<Draft>),
}

pub struct Draft {
    review: Review,
    package: Package,
    environment: registry::Target,
    seeds: Vec<Observation>,
    joint: Observation,
    roots: BTreeMap<Row, Observation>,
    materials: BTreeMap<Id, Vec<u8>>,
}

/// The host can inspect the complete proposed catalogue before independently
/// accepting any observation. Nothing in the catalogue implements Authority.
impl Draft {
    pub fn review(&self) -> &Review { &self.review }
    pub fn observations(&self) -> impl Iterator<Item = &Observation> {
        self.seeds.iter().chain([&self.joint]).chain(self.roots.values())
    }

    pub fn mapping(&self, row: &Row) -> Option<&Claim> {
        self.roots.get(row).map(Observation::claim)
    }

    pub fn input(&self) -> Id { self.joint.claim().input }
    pub fn dictionary(&self) -> &[package::Identity] { &self.package.dictionary }

    pub fn index(&self) -> incremental::Index<'_> { incremental::Index::new(&self.review) }
}

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

fn observed(
    claim: Claim, rule: &str, premises: Vec<Id>, positive: Vec<Honey>,
) -> Result<Observation, Error> {
    let reads = positive.iter().map(|h| Read::Point { object: match h {
        Honey::Report { archive, .. } | Honey::Generated { archive, .. } |
        Honey::Runtime { archive, .. } => *archive,
        Honey::Source { object, .. } => *object,
    }}).collect();
    Observation::new(Record {
        producer: Producer { scene: "S01".into(), version: "1.0.0".into(),
            rule: rule.into(), rule_version: "1".into() },
        claim, status: Status::Observed, premises, reads, positive,
        missing: Vec::new(), negative: Vec::new(),
    }).map_err(Error::Observation)
}

pub fn produce<'a>(
    registry: &Registry, history: &History, req: &Request<'a>,
) -> Result<Stage<'a>, Error> {
    produce_with_language(registry, history, req, &[])
}

/// After S02 collects symbolic fields from the reviewed build, recreate the
/// detached draft with a single dictionary before the host approves any row.
/// The contract digest is independent of numeric IDs. A different build or
/// revoked language contract cannot contribute keys to this draft.
pub fn produce_with_language<'a>(
    registry: &Registry, history: &History, req: &Request<'a>,
    fields: &[crate::production::s02::pipeline::fields::Fields],
) -> Result<Stage<'a>, Error> {
    use crate::production::s02::pipeline as language;
    if registry.resolve(ID, req.environment).map_err(Error::Registry)? != &plugin() {
        return Err(Error::Binding);
    }
    let ws = &req.workspace.capture;
    let root = &req.workspace.root;
    let domain = req.domain;
    let manifest = ws.snapshot().archive(req.publication).map_err(|_| Error::Binding)?;
    if domain.snapshot != ws.snapshot().fingerprint() || root.entry.mount != ws.snapshot().inputs().root
        || root.revision.as_ref() != Some(ws.snapshot().root())
    { return Err(Error::Binding); }
    if !root.failures.is_empty() || !root.entry.scope.contains(b"".as_slice()) {
        return Ok(Stage::Collect("repository inventory"));
    }
    let Some(cmake) = ws.source(None, domain.cmake.as_bytes()) else {
        return Ok(Stage::Collect("build declaration"));
    };
    if !domain.unresolved.is_empty() || domain.inventory.is_none() {
        return Ok(Stage::Collect("configuration or action inventory"));
    }
    let Some(raw) = req.trace else { return Ok(Stage::Collect("execution trace")) };
    if digest(raw) != domain.report { return Err(Error::Action(actions::Error::Untrusted)); }
    let tool = req.script_tool.filter(|id| req.objects.get(id).is_some_and(|bytes| digest(bytes) == *id));
    match script::prepare(root, &domain.cmake, &domain.flags, tool, req.limits)
        .map_err(Error::Declaration)?
    {
        script::Request::CollectToolchain => return Ok(Stage::Collect("toolchain")),
        script::Request::Propose(task) => return Ok(Stage::Propose(Box::new(task))),
        script::Request::Resolved => {}
    }
    let review = match validation::verify(ws, root, raw, req.objects, domain) {
        Ok(review) => review,
        Err(actions::Error::Material(id)) if !req.objects.contains_key(&id) => {
            return Ok(Stage::Collect("missing build material"));
        }
        Err(error) => return Err(Error::Action(error)),
    };
    if !review.complete() { return Ok(Stage::Incomplete(Box::new(review))); }
    let contract = serde_json::to_vec(&("s01/input/1", digest(&manifest), digest(cmake),
        domain, req.root_module, req.module_targets, &req.environment.language,
        &req.environment.conditions, &req.environment.capabilities)).map_err(|_| Error::Encoding)?;
    let input = digest(&contract);
    let mut reserved = BTreeSet::new();
    for set in fields {
        if set.input() != input
            || registry.resolve(language::ID, set.environment()).map_err(Error::Registry)?
                != &language::plugin()
        {
            return Err(Error::Binding);
        }
        reserved.extend(set.keys());
    }
    let package = rows::prepare(req, &review, history, manifest.clone(), reserved)?;
    let mut materials = BTreeMap::from([
        (input, contract), (digest(&manifest), manifest.clone()),
        (domain.report, raw.to_vec()), (digest(cmake), cmake.to_vec()),
    ]);
    let claim = |predicate: &str, arguments: Vec<String>| Claim {
        input, target: domain.platform.clone(), context: domain.snapshot.clone(),
        proposition: Proposition::Observation, predicate: predicate.into(), arguments,
        conditions: domain.flags.iter().map(|(k, v)| Condition {
            key: k.clone(), value: v.to_string(),
        }).collect(),
    };
    let group = format!("{:x}", Sha256::digest(&materials[&input]));
    let report = |archive: Id, scope: &str| Honey::Report { archive, scope: scope.into() };
    let mut packages = vec![report(digest(&manifest), "snapshot"), report(input, "contract")];
    for (path, item) in &root.files {
        if matches!(path.rsplit(|b| *b == b'/').next(), Some(b"package.json" | b"package-lock.json")) {
            let frozen::Item::File { bytes, .. } = item else { return Err(Error::Binding) };
            let object = digest(bytes);
            materials.entry(object).or_insert_with(|| bytes.clone());
            packages.push(Honey::Source { revision: ws.snapshot().root().commit.clone(),
                object, start: 0, end: bytes.len() as u64 });
        }
    }
    let seeds = vec![
        observed(claim(INPUTS[0], vec![group.clone()]), "read", vec![], packages)?,
        observed(claim(INPUTS[1], vec![group.clone()]), "read", vec![], vec![Honey::Source {
            revision: ws.snapshot().root().commit.clone(), object: digest(cmake),
            start: 0, end: cmake.len() as u64,
        }])?,
        observed(claim(INPUTS[2], vec![group.clone()]), "read", vec![], vec![report(domain.report, "actions")])?,
    ];
    let joint = observed(claim(JOINT, vec![group]), "join",
        seeds.iter().map(Observation::id).collect(), vec![report(input, "contract")])?;
    let mut roots = BTreeMap::new();
    let mut sources = BTreeMap::new();
    for (row, object, lo, hi, _) in &package.sources {
        sources.entry(row).or_insert_with(Vec::new).push((object, lo, hi));
    }
    let mut object_ids = BTreeMap::new();
    for (object, bytes) in &package.objects {
        let id = digest(bytes);
        object_ids.insert(object, id);
        materials.entry(id).or_insert_with(|| bytes.clone());
    }
    for row in &package.rows {
        if !TABLES.contains(&row.0.as_str()) { return Err(Error::Binding); }
        let mut honey = vec![report(input, "contract")];
        for (object, lo, hi) in sources.remove(row).ok_or(Error::Binding)? {
            let id = *object_ids.get(object).ok_or(Error::Binding)?;
            if lo != hi && row.0 == "rangeAt" {
                honey.push(Honey::Source { revision: ws.snapshot().root().commit.clone(), object: id,
                    start: usize::try_from(&lo.0).map_err(|_| Error::Binding)? as u64,
                    end: usize::try_from(&hi.0).map_err(|_| Error::Binding)? as u64 });
            } else {
                honey.push(report(id, "capture"));
            }
        }
        let out = observed(claim(&row.0, row.1.iter().map(ToString::to_string).collect()),
            "project", vec![joint.id()], honey)?;
        roots.insert(row.clone(), out);
    }
    Ok(Stage::Ready(Box::new(Draft {
        review, package, environment: req.environment.clone(), seeds, joint, roots, materials,
    })))
}

fn materials<'a>(obs: &Observation, all: &'a BTreeMap<Id, Vec<u8>>) -> Materials<'a> {
    obs.record().reads.iter().filter_map(|read| match read {
        Read::Point { object } => Some((*object, all.get(object)?.as_slice())),
        Read::Range { .. } => None,
    }).collect()
}

struct Router<'a> {
    draft: &'a Draft,
    gate: &'a Admission<'a>,
}

impl dispatch::Host for Router<'_> {
    fn routes(&self, claim: &Claim, _: &[Condition]) -> BTreeSet<(Id, String)> {
        if INPUTS.contains(&claim.predicate.as_str()) {
            BTreeSet::from([(self.draft.input(), "s01.scope".into())])
        } else { BTreeSet::new() }
    }

    fn derive(&self, task: &dispatch::Task, ordered: &[&Support]) -> dispatch::Decision {
        if task.plugin != ID || task.unit != self.draft.input()
            || !ordered.iter().map(|s| s.observation().id()).eq(self.draft.seeds.iter().map(Observation::id))
        {
            return dispatch::Decision::NoMatch;
        }
        dispatch::Decision::Proposed(Box::new(self.draft.joint.clone()))
    }

    fn verify(&self, unit: Id, plugin: &Plugin, record: &Record, joint: &[Support]) -> bool {
        let expected = &self.draft.joint;
        unit == self.draft.input() && plugin.id == ID && record == expected.record()
            && self.gate.verify(record, joint, &materials(expected, &self.draft.materials))
    }
}

impl Draft {
    fn dispatch(&self, registry: &Registry, gate: &Admission<'_>) -> Result<dispatch::Frozen, Error> {
        if gate.input != self.input()
            || registry.resolve(ID, &self.environment).map_err(Error::Registry)? != &plugin()
        { return Err(Error::Binding); }
        let scope = self.joint.claim();
        let units = BTreeMap::from([(self.input(), dispatch::Unit {
            target: scope.target.clone(), context: scope.context.clone(),
            environment: self.environment.clone(),
        })]);
        let plan = dispatch::Plan {
            plugin: ID, rule: "join".into(), phase: 0, output: JOINT.into(),
            kind: Proposition::Observation,
            inputs: INPUTS.iter().map(|name| dispatch::Port {
                trigger: trigger(name), kind: Proposition::Observation,
                arguments: vec![dispatch::Argument::Variable(0)],
            }).collect(),
        };
        let mut seeds = Vec::new();
        for obs in &self.seeds {
            let local = materials(obs, &self.materials);
            seeds.push(obs.verify(&[], |r, p| gate.verify(r, p, &local)).map_err(Error::Observation)?);
        }
        let mut fuel = 100_000usize;
        dispatch::run(registry, self.input(), &units, &[plan], seeds, &Router { draft: self, gate },
            || { fuel = fuel.checked_sub(1).ok_or(())?; Ok(()) }).map_err(Error::Dispatch)
    }

    /// Replace every temporary prepare source in the detached package with
    /// a complete joint proof. No individual prerequisite can publish a row.
    pub fn admit(
        &self, registry: &Registry, history: &History, gate: &Admission<'_>, implementation: Id,
    ) -> Result<(Package, lifecycle::Run), Error> {
        let joined = self.dispatch(registry, gate)?;
        if !joined.pending.is_empty() || !joined.supports.contains_key(&self.joint.id()) {
            return Err(Error::Binding);
        }
        let input = self.input();
        // The action inventory closes only one validation check. Neither it
        // nor the number of accepted premises enumerates all source inputs.
        let mut coverage = coverage::Coverage::new(ID, input, input, coverage::Scope::Open);
        for action in self.review.build().actions.values() {
            let key = validation::action_id(action).map_err(Error::Action)?;
            coverage.scan(key, coverage::Scan::Success).map_err(Error::Coverage)?;
        }
        for support in joined.supports.values() {
            coverage.accept(input, support).map_err(Error::Coverage)?;
        }
        let mut package = self.package.clone();
        package.sources.clear();
        let mut reports = BTreeMap::new();
        let mut remaining = 128usize * 1024 * 1024;
        for (row, root) in &self.roots {
            let mut nodes = self.seeds.clone();
            nodes.push(self.joint.clone());
            nodes.push(root.clone());
            let mut bytes = Materials::new();
            for obs in &nodes { bytes.extend(materials(obs, &self.materials)); }
            let proof = archive::Report::build(row.clone(), root.id(), &nodes, &bytes, gate)
                .map_err(Error::Archive)?;
            remaining = remaining.checked_sub(proof.bytes().len()).ok_or(Error::Limit)?;
            let support = archive::replay(proof.source(), proof.bytes(), gate).map_err(Error::Archive)?;
            coverage.accept(input, &support).map_err(Error::Coverage)?;
            reports.insert(proof.source().clone(), proof.bytes().to_vec());
            proof.attach(&mut package).map_err(Error::Archive)?;
        }
        let encoded = serde_json::to_vec(&package).map_err(|_| Error::Encoding)?;
        let checked = gate.preview(history, &encoded).map_err(Error::Package)?;
        let contract = plugin();
        let rules = contract.rules.iter().map(|r| (r.clone(), "1".into())).collect();
        let pin = lifecycle::Pin { contract, rules, implementation };
        Ok((checked, lifecycle::Run { pin, coverage, conflicts: Vec::new(), reports }))
    }
}
