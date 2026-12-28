//! S04 intake is pinned to a single S01 workspace, target and path.
//! Only complete, independently replayable bindings project to R31 inputs.
mod publish;
use super::{Id, agent, incremental::{self, Answer, Use}, verify};
use crate::{
    interop::native,
    production::{
        admission::Admission, archive::{self, Materials, Verifier}, coverage, dispatch, lifecycle,
        observation::{self, Claim, Condition, Honey, Observation, Producer, Proposition, Read,
            Record, Status, Support},
        offline, queue::TaskKey, registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version}, release,
        s01::pipeline::Workspace,
    },
    runtime::{Kind, Report},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::{package::{self, History, Nat, Package, Row, identity_key},
    workspace::snapshot::Publication};

pub const ID: Identity = Identity { scene:Scene::S04, version:Version::new(1,0,0) };
const TABLES: [&str;4] = ["foreignSig","exportSig","debugOrigin","loaded"];
fn trigger(table: &str) -> Trigger {
    Trigger { input:format!("s04.checked.{table}"), index:"s04.target".into() }
}

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let reads = TABLES.map(|t| trigger(t).input).into_iter().collect::<BTreeSet<_>>();
    Plugin { id:ID, minimum_host_api:ID.version, languages:set(&["C","C++","c","cpp","cmake",
        "rust","arkts","cangjie"]), conditions:BTreeSet::new(), requires:BTreeSet::new(),
        writes:reads.union(&set(&TABLES)).cloned().collect(), triggers:TABLES.map(trigger).into(),
        reads, rules:set(&TABLES).into_iter().chain(set(&["verify","slot","unpack"])).collect(),
        agent_templates:set(&["s04.wrapper/1"]), validators:set(&["s04.binding/1","s04.slot/1"]),
        dependency_keys:set(&["artifact","name","version","layout","search","slot","generation","wrapper"]),
        acceptance:set(&["19.147"]) }
}

pub fn register(registry: &mut Registry) -> Result<(),registry::Error> { registry.register(plugin()) }

#[derive(Debug)]
pub enum Error {
    Denied, Scope, Limit, Native(native::Error), Check(super::Error), Package(package::Error),
    Agent(agent::Error), Observation(observation::Error), Archive(archive::Error),
    Dispatch(dispatch::Error<()>), Coverage(coverage::Error), Release(release::Error),
}

pub struct Request<'a> {
    pub workspace: &'a Workspace,
    pub publication: &'a Publication,
    pub environment: &'a registry::Target,
    pub snapshot: incremental::Snapshot<'a>,
    pub build: Nat,
    pub deployment: Nat,
    pub conditions: BTreeMap<String,bool>,
}

pub trait Host {
    /// Bind the complete selected S01 link graph, ordered reports, roles,
    /// path conditions and source archive permissions to the repository manifest.
    fn permits(&self, request: &Request<'_>, manifest: &[u8]) -> bool;
    fn accepts(&self, target: Id, report: &Report) -> bool;
    fn slices(&self, input: Id, group: Id, task: &TaskKey, focus: &agent::Focus) -> bool;
}

pub enum Stage<'a> { Collect(&'static str), Ready(Box<Draft<'a>>) }
pub struct Draft<'a> {
    request: &'a Request<'a>,
    input: Id,
    manifest: Vec<u8>,
    index: incremental::Index,
    withdrawn: BTreeSet<Id>,
    missing: BTreeMap<Id,String>,
    gaps: BTreeSet<Id>,
    materials: offline::Objects,
    package: Package,
    proofs: BTreeMap<Id,(Row,Observation,Observation)>,
}

fn enabled(registry: &Registry, req: &Request<'_>) -> bool {
    registry.resolve(ID,req.environment) == Ok(&plugin())
}

fn store(objects: &mut offline::Objects, data: &[u8]) -> Id {
    let id = Id::from(Sha256::digest(data));
    objects.entry(id).or_insert_with(|| data.to_vec());
    id
}

fn encode(value: &impl serde::Serialize) -> Result<Vec<u8>,Error> {
    serde_json::to_vec(value).map_err(|_| Error::Scope)
}

fn honey(archive:Id, scope:&str) -> Honey { Honey::Report { archive, scope:scope.into() } }

fn reports(usage: &Use) -> impl Iterator<Item=(&'static str,&Report)> {
    let mut out = Vec::new();
    match usage {
        Use::Direct { events,mappings,lookup,.. } => {
            out.extend(events.iter().map(|r| ("runtime",r)));
            out.extend(mappings.iter().map(|r| ("debugger",r)));
            out.extend(lookup.iter().map(|r| ("loader",r)));
        }
        Use::Table { history,.. } => out.extend(history.iter().map(|r| ("table",r))),
    }
    out.into_iter()
}

/// Reuse the existing ABI identity encoder. Select records by original object
/// range, not spelling. Keep the load generation distinct from the bind event.
fn project(req: &Request<'_>, checked: &verify::Verified, host: &impl Host)
    -> Result<Option<Vec<native::Record>>,Error>
{
    let target = req.snapshot.target;
    let flow = checked.recovery();
    let binding = checked.binding();
    let picked = &flow.candidates[binding.candidate];
    let mapping = &flow.mappings[binding.mapping];
    let projection = native::collect(target,req.snapshot.objects,std::slice::from_ref(mapping),
        &[],|_,report| host.accepts(target.id,report)).map_err(Error::Native)?;
    let inv = super::extract(target,req.snapshot.objects).map_err(Error::Check)?;
    let decl = &inv.modules[&flow.site.module][flow.declaration];
    let symbol = &inv.libraries[&picked.library].symbols[picked.symbol];
    let includes = |row: &native::Record, id, span: &std::ops::Range<usize>|
        row.origins.iter().any(|o| matches!(o,native::Origin::Object(key,r) if *key == id && r == span));
    let mut rows: Vec<_> = projection.records.into_iter().filter(|r| match r.table {
        "foreignSig" => includes(r,flow.site.module,&decl.span),
        "exportSig" | "debugOrigin" => includes(r,picked.library,&symbol.span),
        _ => false,
    }).collect();
    rows.sort_by_key(|r| r.table);
    let [debug,export,foreign] = rows.as_slice() else { return Ok(None) };
    if debug.table != "debugOrigin" || export.table != "exportSig" || foreign.table != "foreignSig"
        || debug.values[..2] != export.values[..2] || foreign.values[1..] != export.values[1..]
    { return Ok(None); }
    let load = &binding.loaded;
    let hash = target.id.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let key = identity_key(&[&hash,&req.build.to_string(),&req.deployment.to_string(),
        &load.run.to_string(),&load.instance.to_string(),&load.attempt.to_string(),&load.sequence.to_string()]);
    let values = vec![("native-instance".into(),key),foreign.values[0].clone(),export.values[0].clone()];
    let origins = binding.evidence.iter().map(|k| native::Origin::Report(flow.events[k].clone()))
        .chain([native::Origin::Report(checked.lookup().clone())]).collect();
    rows.push(native::Record { table:"loaded",values,origins });
    Ok(Some(rows))
}

pub fn produce<'a>(registry: &Registry, history: &History, req: &'a Request<'a>,
    prior: Option<&incremental::Index>, host: &impl Host) -> Result<Stage<'a>,Error>
{
    if !enabled(registry,req) { return Err(Error::Denied); }
    let ws = req.workspace.capture.snapshot();
    let tree = &req.workspace.root;
    if tree.entry.mount != ws.inputs().root || tree.revision.as_ref() != Some(ws.root()) {
        return Err(Error::Scope);
    }
    if !tree.failures.is_empty() || !tree.entry.scope.contains(b"".as_slice()) {
        return Ok(Stage::Collect("repository inventory"));
    }
    let manifest = ws.archive(req.publication).map_err(|_| Error::Scope)?;
    if !host.permits(req,&manifest) { return Err(Error::Denied); }
    let snap = &req.snapshot;
    let target = snap.target;
    let selected: BTreeSet<_> = target.callers.iter().chain(target.libraries.keys())
        .chain(target.libraries.values().flatten()).copied().collect();
    if target.callers.is_empty() || selected.iter().any(|k| !snap.objects.contains_key(k)) {
        return Ok(Stage::Collect("S01 compiler and linker inputs"));
    }
    let accepts = |r:&Report| r.header().build == req.build && r.header().deployment == req.deployment
        && host.accepts(target.id,r);
    let (index,withdrawn) = if let Some(old) = prior {
        let update = old.advance(snap,accepts).map_err(Error::Check)?;
        (update.next,update.withdraw)
    } else {
        (incremental::Index::build(snap,accepts).map_err(Error::Check)?,BTreeSet::new())
    };
    let mut missing = BTreeMap::new();
    let mut gaps = BTreeSet::new();
    let mut materials = BTreeMap::new();
    let manifest_id = store(&mut materials,&manifest);
    for key in &selected { materials.insert(*key,snap.objects[key].clone()); }
    let mut records = Vec::new();
    let mut summaries = Vec::new();
    let mut inputs = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    let mut seen = BTreeMap::new();
    for (&id,group) in snap.groups {
        let mut headers = Vec::new();
        let mut evidence = Vec::new();
        for (role,r) in reports(&group.usage) {
            let h = r.header();
            let event = match &h.kind {
                Kind::Declaration => None,
                Kind::Event(e) if req.publication.runs.contains(&e.run.to_string()) =>
                    Some((&e.run,&e.instance,&e.attempt,&e.sequence)),
                _ => return Err(Error::Scope),
            };
            let raw = *hashes.entry((r.raw().as_ptr(),r.raw().len()))
                .or_insert_with(|| store(&mut materials,r.raw()));
            evidence.push(honey(raw,&format!("{}..{}",h.lo,h.hi)));
            headers.push((role,h.producer.clone(),h.version.clone(),h.lo,h.hi,raw,event));
        }
        let site = match &group.usage {
            Use::Direct { site,.. } => (site.module,site.offset,Some(site.input)),
            Use::Table { module,call,.. } => (*module,*call,None),
        };
        let summary = store(&mut materials,&encode(&(id,site,&group.dependencies,headers))?);
        inputs.insert(summary,evidence);
        summaries.push((id,summary));
        match index.answer(&id).ok_or(Error::Scope)? {
            Answer::Direct { verified:Ok(v),.. } => {
                if v.binding().conditions.iter().any(|(k,b)| req.conditions.get(k) != Some(b)) {
                    return Err(Error::Scope);
                }
                if let Some(rows) = project(req,v,host)? {
                    let load = &rows[3].values;
                    if seen.insert((load[0].clone(),load[1].clone()),load[2].clone())
                        .is_some_and(|old| old != load[2]) { return Err(Error::Scope); }
                    records.extend(rows.into_iter().map(|r| (summary,r)));
                } else { missing.insert(id,"unresolved native signature".into()); }
            }
            Answer::Table(choice) => {
                if !req.publication.runs.contains(&choice.generation.run.to_string()) {
                    return Err(Error::Scope);
                }
            }
            Answer::Pending(reason) | Answer::Direct { verified:Err(reason),.. } => {
                let absent = match &group.usage {
                    Use::Direct { events,mappings,lookup,.. } =>
                        events.is_empty() || mappings.is_empty() || lookup.is_none(),
                    Use::Table { history,.. } => history.is_none(),
                };
                if !absent && *reason == super::Error::Unsupported { gaps.insert(id); }
                else { missing.insert(id,format!("{reason:?}")); }
            }
        }
    }
    let by_group: BTreeMap<_,_> = summaries.iter().copied().collect();
    let mut attachments = BTreeMap::new();
    let mut blocked = BTreeSet::new();
    for (&id,group) in snap.groups {
        if missing.contains_key(&id) || gaps.contains(&id) { continue; }
        let mut pending = group.dependencies.clone();
        let mut dependencies = BTreeSet::new();
        while let Some(dep) = pending.pop_first() {
            if dep == id || !by_group.contains_key(&dep) || missing.contains_key(&dep) || gaps.contains(&dep) {
                blocked.insert(by_group[&id]);
                missing.insert(id,"wrapper prerequisite".into());
                break;
            }
            if dependencies.insert(by_group[&dep]) {
                pending.extend(&snap.groups[&dep].dependencies);
            }
        }
        attachments.insert(by_group[&id],dependencies);
    }
    records.retain(|(summary,_)| !blocked.contains(summary));
    let env = req.environment;
    let contract = encode(&("s04/input/1",ID,manifest_id,snap.rule,target.id,&target.triple,
        &target.callers,target.libraries.iter().collect::<Vec<_>>(),&req.build,&req.deployment,
        &req.conditions,(&env.language,&env.conditions,&env.capabilities),summaries,
        missing.iter().collect::<Vec<_>>(),&gaps))?;
    let input = store(&mut materials,&contract);
    let (groups,items): (Vec<_>,Vec<_>) = records.into_iter().unzip();
    let projection = native::Projection { records:items,..Default::default() };
    let dictionary = history.allocate(projection.keys()).map_err(Error::Package)?;
    let keys = dictionary.iter().map(|(n,r,p)| ((r.clone(),p.clone()),n.clone())).collect();
    let rows = projection.rows(&keys).map_err(Error::Native)?;
    let mut proofs = BTreeMap::new();
    for ((row,r),summary) in rows.iter().zip(projection.records).zip(groups) {
        let mut evidence = vec![honey(input,"contract"),honey(manifest_id,"snapshot"),honey(summary,"use")];
        evidence.extend(selected.iter().map(|&k| honey(k,"compiler/linker")));
        evidence.extend(inputs[&summary].iter().cloned());
        for &dependency in &attachments[&summary] {
            evidence.push(honey(dependency,"wrapper"));
            evidence.extend(inputs[&dependency].iter().cloned());
        }
        for origin in r.origins {
            let (key,range) = match origin {
                native::Origin::Object(key,range) => (key,range),
                native::Origin::Report(report) => (store(&mut materials,report.raw()),
                    report.header().lo..report.header().hi),
            };
            evidence.push(honey(key,&format!("{}..{}",range.start,range.end)));
        }
        let claim = Claim { input, proposition:Proposition::Observation, predicate:row.0.clone(),
            target:target.triple.clone(), context:ws.fingerprint(),
            arguments:row.1.iter().map(ToString::to_string).collect(),
            conditions:req.conditions.iter().map(|(k,v)| Condition { key:k.clone(),value:v.to_string() }).collect() };
        let mut source = claim.clone();
        source.predicate = trigger(r.table).input;
        source.arguments.push(format!("{summary:?}"));
        let seed = observed(source,"verify",vec![],evidence)?;
        let root = observed(claim,r.table,vec![seed.id()],vec![honey(input,"contract")])?;
        proofs.insert(seed.id(),(row.clone(),seed,root));
    }
    let ids = (0..=4).map(Nat::from).chain(dictionary.iter().map(|(n,_,_)| n.clone()))
        .collect::<BTreeSet<_>>().into_iter().collect();
    let package = Package { schema:"triai/1".into(),release:req.publication.release.clone(),
        parent:history.head().map(str::to_owned),ids,dictionary,
        rows:rows.into_iter().collect::<BTreeSet<_>>().into_iter().collect(),
        objects:vec![],sources:vec![],approvals:vec![] };
    Ok(Stage::Ready(Box::new(Draft { request:req,input,manifest,index,withdrawn,missing,gaps,
        materials,package,proofs })))
}

fn observed(claim: Claim, rule:&str, premises:Vec<Id>, positive:Vec<Honey>)
    -> Result<Observation,Error>
{
    let reads = positive.iter().filter_map(|item| match item {
        Honey::Report { archive,.. } => Some(Read::Point { object:*archive }),
        _ => None,
    }).collect();
    Observation::new(Record {
        producer:Producer { scene:"S04".into(),version:"1.0.0".into(),
            rule:rule.into(),rule_version:"1".into() },
        claim,status:Status::Observed,premises,positive,reads,negative:vec![],missing:vec![],
    }).map_err(Error::Observation)
}

impl Draft<'_> {
    pub fn input(&self) -> Id { self.input }
    pub fn index(&self) -> &incremental::Index { &self.index }
    pub fn withdrawn(&self) -> &BTreeSet<Id> { &self.withdrawn }
    pub fn missing(&self) -> &BTreeMap<Id,String> { &self.missing }
    pub fn gaps(&self) -> &BTreeSet<Id> { &self.gaps }
    pub fn materials(&self) -> &offline::Objects { &self.materials }
    pub fn dictionary(&self) -> &[package::Identity] { &self.package.dictionary }
    pub fn projections(&self) -> impl Iterator<Item=(&Row,&Observation,&Observation)> {
        self.proofs.values().map(|(r,s,o)| (r,s,o))
    }
    pub fn mapping(&self,row:&Row) -> Option<&Claim> {
        self.projections().find(|(r,_,_)| *r == row).map(|(_,_,root)| root.claim())
    }

    fn allowed(&self, registry:&Registry,host:&impl Host) -> bool {
        let req = self.request;
        enabled(registry,req) && host.permits(req,&self.manifest)
            && req.snapshot.groups.values().all(|group| reports(&group.usage)
                .all(|(_,r)| host.accepts(req.snapshot.target.id,r)))
    }

    pub fn propose<'j>(&'j self, registry:&Registry, host:&impl Host, id:Id, task:TaskKey,
        focus:&agent::Focus, model:&'j [u8]) -> Result<agent::Job<'j>,Error>
    {
        if !self.allowed(registry,host) || !self.missing.is_empty() || !self.gaps.contains(&id)
            || task.plugin != ID || task.coverage != self.input || task.target != self.request.snapshot.target.triple
            || !host.slices(self.input,id,&task,focus) { return Err(Error::Denied); }
        let group = &self.request.snapshot.groups[&id];
        match (&group.usage,&focus.gap) {
            (Use::Table { module,call,.. },agent::Gap::Slot { call:offset,.. })
                if call == offset && module == &focus.module && task.rule == "slot" => {}
            (Use::Direct { site,.. },agent::Gap::Unpack { .. })
                if site.module == focus.module && task.rule == "unpack" => {}
            _ => return Err(Error::Scope),
        }
        agent::prepare(task,self.request.snapshot.target,focus,&self.materials,model).map_err(Error::Agent)
    }
}
