//! One authorized, directional exchange per draft. Stage retained package
//! facts and observation-only codec summaries separately. The host approves
//! the deployment, both inventories, conversion rules and capture identities.
mod relations;
use super::{Error, Format, Id, Inventory, Result, agent, incremental, link::{self, Codec}, trace, verify};
use crate::{
    production::{
        admission::Admission, archive::{Materials,Verifier}, coverage, lifecycle,
        observation::{Claim, Condition, Honey, Observation, Producer, Proposition, Read, Record, Status},
        offline::Objects, queue::TaskKey,
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    publish::Key,
    runtime::release::Verified,
    workspace::capture::Capture,
};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range,sync::atomic::{AtomicBool,Ordering}};
use triai_core::{package::{Nat,Package,Row},workspace::snapshot::Publication};

pub const ID:Identity=Identity {scene:Scene::S08,version:Version::new(1,0,0)};
const READS:&[&str]=&["s08.definition","s08.codec","s08.message","s08.consumer","R30","R35"];

pub fn plugin()->Plugin {
    let set=|items:&[&str]|items.iter().map(|s|(*s).to_owned()).collect::<BTreeSet<_>>();
    Plugin {
        id:ID,minimum_host_api:ID.version,conditions:BTreeSet::new(),requires:BTreeSet::new(),
        languages:set(&["proto","protobuf","arkts","cangjie","cpp","C++","c","js","javascript"]),
        reads:set(READS),writes:set(&["s08.transfer"]),rules:set(&["join"]),
        triggers:READS.iter().map(|s|Trigger {input:(*s).into(),index:"s08.exchange".into()}).collect(),
        agent_templates:set(&["s08.length/1","s08.codec/1","s08.discard/1"]),
        validators:set(&["s08.wire/1","s08.roundtrip/1"]),
        dependency_keys:set(&["protocol","version","tag","layout","unknown","cursor","writer","reader","consumer"]),
        acceptance:set(&["21.188"]),
    }
}

pub fn register(registry:&mut Registry)->std::result::Result<(),registry::Error> { registry.register(plugin()) }

fn enabled(registry:&Registry,target:&registry::Target)->Result<()> {
    if registry.resolve(ID,target).ok()==Some(&plugin()) { Ok(()) } else { Err(Error::Invalid) }
}

fn hash(bytes:&[u8])->Id { Sha256::digest(bytes).into() }
fn encode<T:Serialize>(v:&T)->Result<Vec<u8>> { serde_json::to_vec(v).map_err(|_|Error::Invalid) }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File { slot:Option<String>, path:Vec<u8> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Layout {
    Tagged { format:Format, scope:String },
    Ordered,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint { version:Id, file:File, layout:Layout }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format:String, protocol:Id, sender:Endpoint, receiver:Endpoint,
    #[serde(default)]
    supplements:Vec<File>,
}

enum Loaded {
    Tagged(Inventory,String),
    Ordered(Vec<trace::Op>),
}

impl Loaded {
    fn read(endpoint:&Endpoint,bytes:&[u8])->Result<Self> {
        match &endpoint.layout {
            Layout::Tagged {format,scope}=>{
                let inventory=super::extract(endpoint.version,hash(bytes),*format,bytes)?;
                if !inventory.messages.contains_key(scope) { return Err(Error::Invalid); }
                Ok(Self::Tagged(inventory,scope.clone()))
            }
            Layout::Ordered=>{
                let plan:Vec<trace::Op>=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
                if trace::plan_digest(&plan)?!=hash(bytes) { return Err(Error::Digest); }
                Ok(Self::Ordered(plan))
            }
        }
    }

    fn codec(&self)->Codec<'_> {
        match self {
            Self::Tagged(inventory,scope)=>Codec::Tagged{inventory,scope},
            Self::Ordered(plan)=>Codec::Ordered{plan},
        }
    }
}

#[derive(Serialize)]
pub struct VersionKey {
    pub version:String,
    /// Digest of the authenticated FileDescriptorProto JSON in the runtime
    /// archive. Distinct from the source or FileDescriptorSet digest.
    pub descriptor_sha256:String,
    pub endpoint:Key,
}

#[derive(Serialize)]
pub struct Coordinates {
    pub operation:Key,
    pub sender:VersionKey,
    pub receiver:VersionKey,
    pub context:Nat,
    pub deployment:Nat,
}

pub struct Release<'a> {
    pub package:&'a Package,
    pub seal:&'a Verified,
    pub coordinates:&'a Coordinates,
}

pub struct Request<'a> {
    pub capture:&'a Capture,
    pub publication:&'a Publication,
    pub environment:&'a registry::Target,
    pub manifest:&'a [u8],
    pub objects:&'a Objects,
    pub exchange:Id,
    pub sample:Id,
    pub subscriptions:&'a incremental::Subscriptions,
    pub release:Option<Release<'a>>,
    pub cancel:&'a AtomicBool,
    pub budget:usize,
}

pub trait Host {
    /// Approve the manifest, independent log and sample pins, endpoint
    /// identities, rule origins, subscriptions and any release coordinates.
    fn authorizes(&self,request:&Request<'_>,snapshot:&[u8],manifest:&[u8])->bool;
    /// Confirm the exact deployed descriptor and static access sites for
    /// each transfer against the collector's actual downstream consumer.
    fn binds(&self,checked:&link::Checked<'_>,release:&Release<'_>)->bool;
    fn permits(&self,input:Id,task:&TaskKey,context:&agent::Context)->bool;
}

pub enum Stage { Collect(BTreeSet<String>), Ready(Box<Draft>) }

pub struct Draft {
    target:registry::Target,
    protocol:Id,
    wire:Id,
    endpoints:[Id;2],
    replay:verify::Replay,
    index:incremental::Index,
    changes:Option<incremental::Changes>,
    observation:Observation,
    materials:Objects,
    rows:BTreeSet<Row>,
    missing:BTreeSet<String>,
    unresolved:Vec<Range<usize>>,
}

impl Draft {
    pub fn input(&self)->Id { self.observation.claim().input }
    pub fn observation(&self)->&Observation { &self.observation }
    pub fn materials(&self)->&Objects { &self.materials }
    pub fn index(&self)->&incremental::Index { &self.index }
    pub fn changes(&self)->Option<&incremental::Changes> { self.changes.as_ref() }
    pub fn replay(&self)->&verify::Replay { &self.replay }
    pub fn relations(&self)->&BTreeSet<Row> { &self.rows }
    pub fn missing(&self)->&BTreeSet<String> { &self.missing }
    pub fn unresolved(&self)->&[Range<usize>] { &self.unresolved }

    pub fn propose<'a>(&'a self,registry:&Registry,task:TaskKey,context:agent::Context,
        model:&'a [u8],host:&impl Host)->std::result::Result<agent::Job<'a>,agent::Error> {
        let wire=task.slices.get(context.wire).ok_or(agent::Error::Invalid)?;
        if enabled(registry,&self.target).is_err() || !self.missing.is_empty()
            || task.plugin!=ID || task.target!=self.observation.claim().target || task.coverage!=self.input()
            || context.protocol!=self.protocol || context.sender_version!=self.replay.writer_version
            || context.receiver_version!=self.replay.reader_version || wire.object!=self.wire
            || !self.unresolved.iter().any(|span|wire.start==span.start as u64 && wire.end==span.end as u64)
            || !host.permits(self.input(),&task,&context)
        { return Err(agent::Error::Invalid); }
        agent::prepare(task,context,&self.materials,model)
    }

    pub fn admit(&self,registry:&Registry,gate:&Admission<'_>,implementation:Id)->Result<lifecycle::Run> {
        enabled(registry,&self.target)?;
        let input=self.input();
        if gate.input!=input { return Err(Error::Invalid); }
        let materials:Materials<'_>=self.materials.iter().map(|(id,b)|(*id,b.as_slice())).collect();
        let support=self.observation.verify(&[],|r,p|gate.verify(r,p,&materials)).map_err(|_|Error::Invalid)?;
        let mut coverage=coverage::Coverage::new(ID,input,input,coverage::Scope::Open);
        coverage.scan(input,coverage::Scan::Success).map_err(|_|Error::Invalid)?;
        coverage.accept(input,&support).map_err(|_|Error::Invalid)?;
        for reason in self.missing.iter().cloned().chain(self.replay.findings.iter()
            .map(|f|format!("{:?}/{:?}/{:?}",f.side,f.bytes,f.reason))) {
            coverage.scan(hash(reason.as_bytes()),coverage::Scan::Failed(reason)).map_err(|_|Error::Invalid)?;
        }
        let contract=plugin();
        let rules=contract.rules.iter().map(|r|(r.clone(),"1".into())).collect();
        let pin=lifecycle::Pin {contract,implementation,rules};
        Ok(lifecycle::Run {pin,coverage,conflicts:vec![],reports:BTreeMap::new()})
    }
}

fn keep(objects:&mut Objects,left:&mut usize,raw:&[u8])->Result<Id> {
    let id=hash(raw);
    if let std::collections::btree_map::Entry::Vacant(e)=objects.entry(id) {
        *left=left.checked_sub(raw.len()).ok_or(Error::Limit)?;
        e.insert(raw.to_vec());
    }
    Ok(id)
}

pub fn produce(registry:&Registry,req:&Request<'_>,host:&impl Host,previous:Option<&Draft>)->Result<Stage> {
    enabled(registry,req.environment)?;
    if req.cancel.load(Ordering::Relaxed) { return Err(Error::Limit); }
    let snapshot=req.capture.snapshot().archive(req.publication).map_err(|_|Error::Invalid)?;
    let Some(raw)=req.capture.source(None,req.manifest) else {
        return Ok(Stage::Collect(BTreeSet::from(["repository manifest".into()])));
    };
    if raw.len()>1024*1024 { return Err(Error::Limit); }
    let m:Manifest=serde_json::from_slice(raw).map_err(|_|Error::Invalid)?;
    if m.format!="triai-s08/1" || m.supplements.len()>32 || !host.authorizes(req,&snapshot,raw) {
        return Err(Error::Invalid);
    }
    let Some(exchange)=req.objects.get(&req.exchange) else {
        return Ok(Stage::Collect(BTreeSet::from(["exchange".into()])));
    };
    if exchange.len()>4*1024*1024 || hash(exchange)!=req.exchange { return Err(Error::Digest); }
    let ex:link::Exchange=serde_json::from_slice(exchange).map_err(|_|Error::Invalid)?;
    if ex.protocol!=m.protocol || ex.encode.version!=m.sender.version || ex.decode.version!=m.receiver.version {
        return Err(Error::Invalid);
    }
    let mut materials=Objects::new();
    let mut left=192*1024*1024usize;
    let mut missing=BTreeSet::new();
    let mut files=Vec::new();
    for file in [&m.sender.file,&m.receiver.file].into_iter().chain(&m.supplements) {
        if let Some(bytes)=req.capture.source(file.slot.as_deref(),&file.path) {
            if bytes.len()>8*1024*1024 { return Err(Error::Limit); }
            files.push(keep(&mut materials,&mut left,bytes)?);
        } else { missing.insert(format!("file/{:?}/{:?}",file.slot,file.path)); }
    }
    for id in [req.exchange,req.sample,ex.encode.object,ex.writer_log,ex.reader_log] {
        if let Some(bytes)=req.objects.get(&id) {
            if keep(&mut materials,&mut left,bytes)?!=id { return Err(Error::Digest); }
        } else { missing.insert(format!("object/{id:02x?}")); }
    }
    if !missing.is_empty() { return Ok(Stage::Collect(missing)); }
    let sender=Loaded::read(&m.sender,&materials[&files[0]])?;
    let receiver=Loaded::read(&m.receiver,&materials[&files[1]])?;
    let checked=link::check(exchange,req.exchange,&materials[&ex.encode.object],
        [sender.codec(),receiver.codec()],&materials[&ex.writer_log],&materials[&ex.reader_log])?;
    let replay=verify::check(&checked,&materials[&req.sample],req.sample)?;
    let endpoints=[ex.sender,ex.receiver];
    let (index,changes)=match previous {
        Some(prior)=>{
            let (index,mut delta)=prior.index.refresh(&checked,req.subscriptions)?;
            // A corrected measurement or revoked crosswalk can change which
            // observed transfers qualify even with an identical wire frame.
            if prior.replay.sample!=replay.sample {
                delta.rebind=true;
                delta.endpoints.extend(prior.endpoints);
                delta.endpoints.extend(endpoints);
                for current in [&prior.index,&index] {
                    for (&consumer,transfers) in current.consumers() {
                        if transfers.iter().any(|t|prior.replay.passed.get(&t.bytes.start)
                            !=replay.passed.get(&t.bytes.start)) {
                            delta.consumers.insert(consumer);
                        }
                    }
                }
            }
            (index,Some(delta))
        }
        None=>(incremental::Index::build(&checked,req.subscriptions)?,None),
    };
    let mut unresolved=Vec::new();
    for finding in &replay.findings {
        match finding.reason {
            verify::Reason::MissingObservation=>{ missing.insert(format!("sample/{}",finding.bytes.start)); }
            verify::Reason::NoConsumer(link::Gap::Unused)=>{ missing.insert(format!("consumer/{}",finding.bytes.start)); }
            verify::Reason::NoConsumer(link::Gap::Condition)=>{ missing.insert(format!("condition/{}",finding.bytes.start)); }
            verify::Reason::NoConsumer(link::Gap::Layout|link::Gap::Unmapped)
                |verify::Reason::Unsupported=>unresolved.push(finding.bytes.clone()),
            _=>{}
        }
    }
    let mut rows=BTreeSet::new();
    let release=if matches!(sender,Loaded::Tagged(..)) && matches!(receiver,Loaded::Tagged(..)) {
        if let Some(release)=&req.release {
            if !host.binds(&checked,release) { return Err(Error::Invalid); }
            rows=relations::check(req,&snapshot,&checked,&replay,release,&mut missing)?;
            Some((keep(&mut materials,&mut left,&encode(release.package)?)?,
                keep(&mut materials,&mut left,&encode(release.coordinates)?)?))
        } else { missing.insert("published field bindings".into()); None }
    } else { None };
    let mut changes=changes;
    if let (Some(prior),Some(delta))=(previous,changes.as_mut()) {
        if prior.rows!=rows {
            delta.rebind=true;
            delta.endpoints.extend(prior.endpoints);
            delta.endpoints.extend(endpoints);
            delta.consumers.extend(prior.index.consumers().keys().copied());
            delta.consumers.extend(index.consumers().keys().copied());
        }
    }
    let snapshot_id=keep(&mut materials,&mut left,&snapshot)?;
    let manifest=keep(&mut materials,&mut left,raw)?;
    let deps=req.subscriptions;
    let subscriptions=encode(&(deps.rules,deps.unknown,&deps.tags,&deps.cursors,
        deps.sites.iter().collect::<Vec<_>>()))?;
    let subscriptions=keep(&mut materials,&mut left,&subscriptions)?;
    let input=keep(&mut materials,&mut left,&encode(&("s08/input/1",snapshot_id,req.manifest,
        manifest,&files,req.exchange,req.sample,subscriptions,release))?)?;
    let findings=replay.findings.iter().map(|f|format!("{:?}/{:?}/{:?}",f.side,f.bytes,f.reason)).collect::<Vec<_>>();
    let summary=keep(&mut materials,&mut left,&encode(&("s08/observed/1",input,&replay.passed,
        findings,&rows,&missing))?)?;
    if req.cancel.load(Ordering::Relaxed) { return Err(Error::Limit); }
    let context=format!("{:02x?}/{:02x?}",ex.run,ex.transaction);
    let mut positive=vec![Honey::Report{archive:input,scope:"s08.exchange".into()},
        Honey::Generated{archive:summary,scope:"s08.observed".into()}];
    for (id,role,invocation) in [(ex.writer_log,"encode",ex.encode.invocation),
        (ex.reader_log,"decode",ex.decode.invocation)] {
        positive.push(Honey::Runtime {archive:id,scope:role.into(),run:format!("{:02x?}",ex.run),
            event:format!("{invocation:02x?}")});
    }
    let claim=Claim {input,proposition:Proposition::Observation,predicate:"s08.transfer".into(),
        target:req.publication.target.fingerprint.clone(),context,arguments:vec![format!("{summary:02x?}")],
        conditions:vec![Condition {key:"direction".into(),value:format!("{:02x?}/{:02x?}",ex.sender,ex.receiver)}]};
    let observation=Observation::new(Record {
        producer:Producer {scene:"S08".into(),version:"1.0.0".into(),rule:"join".into(),rule_version:"1".into()},
        claim,status:Status::Observed,positive,negative:vec![],premises:vec![],missing:vec![],
        reads:materials.keys().map(|&object|Read::Point {object}).collect(),
    }).map_err(|_|Error::Invalid)?;
    Ok(Stage::Ready(Box::new(Draft {target:req.environment.clone(),protocol:m.protocol,
        wire:ex.encode.object,endpoints,replay,index,changes,observation,materials,rows,missing,unresolved})))
}
