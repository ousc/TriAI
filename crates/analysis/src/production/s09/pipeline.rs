//! One approved repository manifest per HTTP deployment. Paths are looked
//! up only inside the fixed capture, never on the host file system.
mod links;
use super::{Error, Id, Input, Result, agent, express, gateway::{self, incremental}, verify};
use crate::{
    production::{
        admission::Admission, archive::{Materials, Verifier}, coverage, lifecycle,
        observation::{Claim, Condition, Honey, Observation, Producer, Proposition, Read, Record, Status},
        queue::{SliceKey, TaskKey},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    runtime::release::Verified,
    workspace::capture::Capture,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, net::SocketAddr};
use triai_core::{package::{Nat, Package, Row}, workspace::snapshot::Publication};

pub const ID: Identity = Identity { scene: Scene::S09, version: Version::new(1,0,0) };
const READS: &[&str] = &["s09.request","s09.gateway","s09.dispatch","R29","R32","R33","R34","R35"];

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    Plugin {
        id: ID, minimum_host_api: ID.version, conditions: BTreeSet::new(),
        languages: set(&["javascript","js","node","esm"]), requires: BTreeSet::new(),
        reads: set(READS),
        triggers: READS.iter().map(|s| Trigger { input: (*s).into(), index:"s09.target-send".into() }).collect(),
        writes: set(&["s09.path"]), rules: set(&["join"]),
        agent_templates: set(&["s09.rewrite/1","s09.route/1"]),
        validators: set(&["s09.replay/1","s09.receipt/1"]),
        dependency_keys: set(&["client","environment","headers","routes","discovery","framework",
            "server","deployment","version","runtime"]),
        acceptance: set(&["21.198"]),
    }
}

pub fn register(registry: &mut Registry) -> std::result::Result<(), registry::Error> {
    registry.register(plugin())
}

fn enabled(registry: &Registry, target: &registry::Target) -> Result<()> {
    if registry.resolve(ID,target).ok() == Some(&plugin()) { Ok(()) } else { Err(Error::Invalid) }
}

fn hash(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }
fn encode(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| Error::Invalid)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File { slot: Option<String>, path: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String, deployment: Id, version: Nat, origin: String, upstream: SocketAddr,
    client: File, environment: File, routes: File, discovery: File, server: File, framework: File,
    // Explicitly scoped effective upstream headers. Duplicate names fail.
    headers: Vec<(String,String)>, complete_headers: bool,
    probes: Vec<File>,
}

/// The host approves the frozen deployment, effective header scope, the
/// dictionary crosswalk per send offset and any unresolved transformations.
/// No repository file can independently enable a host grant.
pub trait Host {
    fn authorizes(&self, request: &Request<'_>, snapshot: &[u8], manifest: &[u8]) -> bool;
    fn gap(&self, input: Id, send: Option<usize>) -> Option<agent::Gap>;
    fn permits(&self, input: Id, task: &TaskKey, roles: &BTreeMap<agent::Role, SliceKey>) -> bool;
}

pub struct Request<'a> {
    pub capture: &'a Capture,
    pub publication: &'a Publication,
    pub environment: &'a registry::Target,
    pub manifest: &'a [u8],
    pub runtime: Option<Runtime<'a>>,
}

pub struct Runtime<'a> {
    pub package: &'a Package,
    pub seal: &'a Verified,
    /// Keys are byte offsets in this exact client object. Numeric identities
    /// are local to the approved runtime manifest, never guessed by spelling.
    pub sends: BTreeMap<usize, Coordinates<'a>>,
}

pub struct Coordinates<'a> {
    pub selection: verify::Selection,
    pub context: Option<Nat>,
    pub fields: BTreeSet<Nat>,
    pub receipt: Option<(Id, &'a [u8])>,
}

pub enum Stage {
    Collect(BTreeSet<String>),
    Ready(Box<Draft>),
}

pub struct Draft {
    environment: registry::Target,
    target: String,
    input: Id,
    deployment: Id,
    objects: BTreeMap<Id,Vec<u8>>,
    refresh: incremental::Refresh,
    groups: BTreeMap<Id,Observation>,
    missing: BTreeSet<String>,
    gaps: Vec<(Option<usize>,agent::Gap)>,
    relations: BTreeMap<Id,BTreeSet<Row>>,
}

impl Draft {
    pub fn input(&self) -> Id { self.input }
    pub fn missing(&self) -> &BTreeSet<String> { &self.missing }
    pub fn gaps(&self) -> &[(Option<usize>,agent::Gap)] { &self.gaps }
    pub fn groups(&self) -> &BTreeMap<Id,Observation> { &self.groups }
    pub fn materials(&self) -> &BTreeMap<Id,Vec<u8>> { &self.objects }
    pub fn changes(&self) -> &incremental::Refresh { &self.refresh }
    /// Existing query members only, never rows for injection into a package.
    pub fn relations(&self) -> &BTreeMap<Id,BTreeSet<Row>> { &self.relations }

    pub fn propose<'a>(&'a self, registry: &Registry, task: TaskKey, send: Option<usize>,
        gap: agent::Gap, roles: &BTreeMap<agent::Role, SliceKey>, model: &'a [u8], host: &impl Host)
        -> std::result::Result<agent::Job<'a>,agent::Error> {
        if enabled(registry,&self.environment).is_err() || !self.missing.is_empty()
            || !self.gaps.contains(&(send,gap)) || task.plugin != ID || task.target != self.target
            || task.coverage != self.input || !host.permits(self.input,&task,roles)
        { return Err(agent::Error::Scope); }
        agent::prepare(task,gap,self.deployment,roles,&self.objects,model)
    }

    /// Release only checked internal supports. The runtime owner retains its
    /// original package and row sources; unpinning S09 removes only this run.
    pub fn admit(&self, registry: &Registry, gate: &Admission<'_>, implementation: Id)
        -> Result<lifecycle::Run> {
        enabled(registry,&self.environment)?;
        if gate.input != self.input { return Err(Error::Invalid); }
        let mut coverage = coverage::Coverage::new(ID,self.input,self.input,coverage::Scope::Open);
        for reason in self.missing.iter().cloned().chain(self.gaps.iter()
            .map(|(send,gap)| format!("transform/{send:?}/{gap:?}"))) {
            coverage.scan(hash(reason.as_bytes()),coverage::Scan::Failed(reason)).map_err(|_|Error::Invalid)?;
        }
        for (key,node) in &self.groups {
            let materials: Materials<'_> = node.record().reads.iter().filter_map(|read| match read {
                Read::Point { object } => Some((*object,self.objects.get(object)?.as_slice())),
                _ => None,
            }).collect();
            let proof = node.verify(&[], |rec,p| gate.verify(rec,p,&materials)).map_err(|_|Error::Invalid)?;
            coverage.scan(*key,coverage::Scan::Success).map_err(|_|Error::Invalid)?;
            coverage.accept(self.input,&proof).map_err(|_|Error::Invalid)?;
        }
        let contract = plugin();
        let rules = contract.rules.iter().map(|s|(s.clone(),"1".into())).collect();
        let pin = lifecycle::Pin { contract, implementation, rules };
        Ok(lifecycle::Run { pin, coverage, conflicts: vec![], reports: BTreeMap::new() })
    }
}

pub fn produce(registry: &Registry, req: &Request<'_>, host: &impl Host, previous: Option<&Draft>)
    -> Result<Stage> {
    enabled(registry,req.environment)?;
    let snapshot = req.capture.snapshot().archive(req.publication).map_err(|_|Error::Invalid)?;
    let Some(raw) = req.capture.source(None,req.manifest) else {
        return Ok(Stage::Collect(BTreeSet::from(["manifest".into()])));
    };
    if raw.len() > 1024*1024 { return Err(Error::Limit); }
    let m: Manifest = serde_json::from_slice(raw).map_err(|_|Error::Invalid)?;
    if m.format != "triai-s09/1" || !host.authorizes(req,&snapshot,raw) { return Err(Error::Invalid); }
    if m.probes.len() > 32 { return Err(Error::Limit); }
    let headers: BTreeMap<_,_> = m.headers.iter().cloned().collect();
    if headers.len() != m.headers.len() { return Err(Error::Invalid); }
    let mut files = Vec::new();
    let mut missing = BTreeSet::new();
    let mut objects = BTreeMap::from([(hash(&snapshot),snapshot.clone()),(hash(raw),raw.to_vec())]);
    let mut left = 16*1024*1024usize;
    for file in [&m.client,&m.environment,&m.routes,&m.discovery,&m.server,&m.framework]
        .into_iter().chain(&m.probes) {
        let Some(bytes) = req.capture.source(file.slot.as_deref(),file.path.as_bytes()) else {
            missing.insert(format!("{:?}/{}",file.slot,file.path));
            continue;
        };
        left = left.checked_sub(bytes.len()).ok_or(Error::Limit)?;
        files.push(bytes);
        objects.entry(hash(bytes)).or_insert_with(||bytes.to_vec());
    }
    if !missing.is_empty() { return Ok(Stage::Collect(missing)); }
    let [client,env,routes,discovery,server,pkg,..] = files.as_slice() else { return Err(Error::Invalid) };
    let plan;
    let runtime = if let Some(r) = &req.runtime {
        if r.package.release != req.publication.release { return Err(Error::Invalid); }
        plan = triai_core::plan::Plan::embedded().map_err(|_|Error::Invalid)?;
        Some(links::Index::open(r,&snapshot,&plan)?)
    } else { None };
    let input = hash(&encode(&("s09/1",hash(&snapshot),req.manifest,hash(raw),
        files.iter().map(|b|hash(b)).collect::<Vec<_>>(),runtime.as_ref().map(|r|r.digest)))?);
    let target = req.publication.target.fingerprint.clone();
    let entry = hash(&encode(&("s09/listener",m.deployment,&m.origin))?);
    let old = previous.map(|d| &d.refresh.current).cloned().unwrap_or_default();
    let mut draft = Draft {
        input, environment:req.environment.clone(), deployment:m.deployment, target,
        objects, missing, gaps:vec![], groups:BTreeMap::new(), relations:BTreeMap::new(),
        refresh:old.refresh(&BTreeMap::new(),&BTreeMap::new(),0)?,
    };
    let build = || -> Result<_> {
        let requests = super::extract(Input {deployment:m.deployment, source:hash(client),
            environment:hash(env)},client,env)?;
        let service = express::extract(m.deployment,hash(server),server,hash(pkg),pkg)?;
        Ok((requests,service))
    };
    let (requests,service) = match build() {
        Ok(value) => value,
        Err(Error::Unsupported) => {
            draft.unresolved(None,host);
            return Ok(Stage::Ready(Box::new(draft)));
        }
        Err(e) => return Err(e),
    };
    let listener = gateway::Listener { deployment:m.deployment, origin:m.origin,
        routes:hash(routes), discovery:hash(discovery) };
    let gateway = match gateway::Gateway::discover(listener,routes,discovery,
        &BTreeMap::from([(m.upstream,&service)])) {
        Ok(g) => g,
        Err(Error::Unsupported) => {
            draft.unresolved(None,host);
            return Ok(Stage::Ready(Box::new(draft)));
        }
        Err(e) => return Err(e),
    };
    if requests.len() > 128 { return Err(Error::Limit); }
    if requests.is_empty() { draft.missing.insert("client send".into()); }
    let environment: super::Environment = serde_json::from_slice(env).map_err(|_|Error::Invalid)?;
    let shared = [hash(raw),hash(&snapshot),hash(routes),hash(discovery),hash(env),hash(pkg),hash(server)];
    let mut queries = BTreeMap::new();
    let network = BTreeMap::from([(entry,incremental::Node {gateway:&gateway,forward:BTreeMap::new()})]);
    for request in &requests {
        let start = request.send.start;
        let id = hash(&encode(&("s09/send",entry,&request.send))?);
        let hit = match gateway.intersect(request,&headers,m.complete_headers) {
            Ok(hit) => hit,
            Err(Error::Unsupported) => {
                draft.unresolved(Some(start),host);
                continue;
            }
            Err(e) => return Err(e),
        };
        if queries.insert(id,incremental::Query {entry,request,headers:&headers,complete:m.complete_headers}).is_some() {
            return Err(Error::Invalid);
        }
        let Some(hit) = hit else {
            draft.missing.insert(format!("route/{start}"));
            continue;
        };
        let decision = verify::summarize(hit,m.version.clone());
        let mut relations = BTreeSet::new();
        let mut evidence = shared.to_vec();
        let guards: Vec<_> = request.guards.iter().map(|g|(&g.key,g.equals,&g.value,&g.span)).collect();
        if request.guards.iter().any(|g|!environment.contains_key(&g.key))
            || request.body.as_ref().is_some_and(|v|v.resolved.is_none()) {
            draft.missing.insert(format!("effective-input/{start}"));
        }
        if let (Some(index),Some(coords)) = (&runtime,req.runtime.as_ref().and_then(|r|r.sends.get(&start))) {
            let replay = verify::replay(&gateway,&decision,coords.selection.clone(),client,env,&headers,m.complete_headers)?;
            relations = index.check(coords,&replay,&mut draft.missing)?;
            if let Some((digest,bytes)) = coords.receipt {
                draft.objects.entry(digest).or_insert_with(||bytes.to_vec());
                evidence.push(digest);
            }
            evidence.push(index.package);
            evidence.push(index.digest);
        } else {
            draft.missing.insert(format!("binding/{start}"));
        }
        let summary = encode(&(&decision,guards,&relations))?;
        let object = hash(&summary);
        draft.objects.insert(object,summary);
        evidence.push(object);
        draft.relations.insert(id,relations);
        draft.record(id,&decision,&evidence,object)?;
    }
    if let Some(index) = runtime {
        draft.objects.insert(index.package,index.bytes);
        draft.objects.insert(index.digest,index.coordinates);
    }
    draft.refresh = old.refresh(&network,&queries,1_000_000)?;
    // An unchanged HTTP route may have lost its runtime witness, or the
    // same deployment may now resolve to a different repository revision.
    if let Some(prior) = previous {
        for (id,group) in &prior.groups {
            match draft.groups.get(id) {
                None => { draft.refresh.retired.insert(*id); }
                Some(next) if next.id()!=group.id() => { draft.refresh.support_changes.insert(*id); }
                _ => {}
            }
        }
    }
    Ok(Stage::Ready(Box::new(draft)))
}

impl Draft {
    fn unresolved(&mut self, send: Option<usize>, host: &impl Host) {
        if let Some(gap) = host.gap(self.input,send) { self.gaps.push((send,gap)); }
        else { self.missing.insert(format!("inputs/{send:?}")); }
    }

    fn record(&mut self, id: Id, decision: &verify::Decision, evidence: &[Id], summary: Id) -> Result<()> {
        let p = &decision.path;
        let mut positive = vec![Honey::Source { revision:self.target.clone(), object:p.client,
            start:p.send.start as u64, end:p.send.end as u64 }];
        positive.extend(evidence.iter().map(|&archive|Honey::Report {archive,scope:"s09.path".into()}));
        let reads = evidence.iter().chain([&p.client]).map(|&object|Read::Point{object}).collect();
        let claim = Claim {
            input:self.input, proposition:Proposition::Observation, predicate:"s09.path".into(),
            target:self.target.clone(), context:format!("{:x?}",self.deployment),
            arguments:vec![p.send.start.to_string(),format!("{summary:02x?}")],
            conditions:vec![Condition {key:"decision".into(),value:format!("{:02x?}",decision.digest()?)}],
        };
        let obs = Observation::new(Record {
            producer:Producer {scene:"S09".into(),version:"1.0.0".into(),rule:"join".into(),rule_version:"1".into()},
            claim, status:Status::Observed, premises:vec![], reads, positive,
            negative:vec![],missing:vec![],
        }).map_err(|_|Error::Invalid)?;
        self.groups.insert(id,obs);
        Ok(())
    }
}
