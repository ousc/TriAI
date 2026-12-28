//! Offline S05 production. A repository selects expressions and a module,
//! while a separate collector identifies an invocation and its authority.
//! Neither a debugger pause nor a possible language edge supplies a call.
mod intake;
use super::{Error, EventKey, Report, agent, dispatch, incremental, verify};
use crate::{
    production::{
        admission::Admission, archive::{Materials, Verifier}, coverage, lifecycle,
        observation::{Claim, Condition, Honey, Id, Observation, Producer, Proposition, Read, Record, Status},
        offline::Objects, queue::{SliceKey,TaskKey},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    runtime::release::Original,
    syntax::{Parsed,Syntax,Version as SourceVersion},
    workspace::capture::Capture,
};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{cell::RefCell,collections::{BTreeMap,BTreeSet},ops::Range,sync::{Arc,atomic::AtomicBool}};
use triai_core::{
    package::{History,Package,identity_key},
    workspace::{Snapshot,snapshot::Publication},
};

pub use intake::{freeze,produce,replay,version};

pub const ID: Identity = Identity {scene:Scene::S05,version:Version::new(1,0,0)};
const INPUTS: &[&str] = &["s05.lifecycle","s05.loader","s05.members","s05.invoke","R10","R18","R31"];

pub fn plugin() -> Plugin {
    let set = |names:&[&str]|names.iter().map(|s|(*s).to_owned()).collect::<BTreeSet<_>>();
    Plugin {
        id:ID,minimum_host_api:ID.version,conditions:BTreeSet::new(),
        languages:set(&["js","javascript","arkts","cangjie","c","cpp","C","C++"]),
        requires:BTreeSet::new(),reads:set(INPUTS),
        triggers:INPUTS.iter().map(|name|Trigger {input:(*name).into(),index:"s05.receiver-site".into()}).collect(),
        writes:set(&["s05.checked"]),rules:set(&["join"]),
        agent_templates:set(&["s05.loader/1","s05.proxy/1","s05.concatenation/1"]),
        validators:set(&["s05.replay/1","s05.language/1"]),
        dependency_keys:set(&["runtime","context","initializer","module","order","export","prototype",
            "name","write","hook","binding","argument","result","invocation"]),
        acceptance:set(&["19.158"]),
    }
}

pub fn register(registry:&mut Registry)->Result<(),registry::Error> { registry.register(plugin()) }

fn enabled(registry:&Registry, target:&registry::Target)->Result<(),Error> {
    if registry.resolve(ID,target).ok()==Some(&plugin()) { Ok(()) } else { Err(Error::Unauthorized) }
}

fn encode(v:&impl Serialize)->Result<Vec<u8>,Error> { serde_json::to_vec(v).map_err(|_|Error::Decode) }
fn hash(raw:&[u8])->Id { Sha256::digest(raw).into() }

/// Repository names are byte paths in the already selected root or slot.
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File { pub slot:Option<String>, pub path:Vec<u8> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expression { file:File, expression:Range<usize> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format:String, site:String, loader:Expression, members:Expression, module:File,
    #[serde(default)]
    probes:Vec<File>,
}

impl Manifest {
    fn files(&self)->impl Iterator<Item=&File> {
        [&self.loader.file,&self.members.file,&self.module].into_iter().chain(&self.probes)
    }
}

/// This separate, host-approved manifest references the original headers
/// and unmodified log objects, including the independent bridge receipt.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub format:String,
    pub invocation:EventKey,
    pub events:Vec<Original>,
    pub loader:Original,
    pub members:Original,
    pub receipt:Original,
    pub coordinates:Option<verify::Coordinates>,
}

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    format:String, snapshot:Id, path:Vec<u8>, manifest:Id, files:Vec<Id>,
    evidence:Id, package:Option<Id>,
}

pub struct Request<'a> {
    pub capture:&'a Capture,
    pub path:&'a [u8],
    pub evidence:&'a [u8],
    pub logs:&'a Objects,
    pub package:Option<&'a Package>,
}

pub struct Context<'a> {
    pub registry:&'a Registry,
    pub environment:&'a registry::Target,
    pub publication:&'a Publication,
    pub history:&'a History,
    pub syntax:&'a mut Syntax,
    pub cancel:&'a AtomicBool,
    pub budget:usize,
}

/// Host policy must separately authorize the frozen repository inventory,
/// collector scope, incarnation, module revision and compiler coordinates.
/// Replaying previously signed bytes does not bypass current authorization.
pub trait Host: verify::Archive {
    fn authorize(&self,input:Id,publication:&Publication,environment:&registry::Target)->bool;
    fn event(&self,report:&Report)->bool;
    fn accepts(&self,evidence:&Evidence,receipt:&Report,loader:&Report,members:&Report,
        module:&[u8],snapshot:&Snapshot)->bool;
    fn immutable(&self,parsed:&Parsed,usage:Range<usize>)->Option<Range<usize>>;
    fn gaps(&self,checked:&verify::Checked)->Vec<agent::Gap>;
    fn permits(&self,input:Id,task:&TaskKey,scope:&agent::Scope,roles:&BTreeMap<agent::Role,SliceKey>)->bool;
}

pub enum Frozen {
    Collect(BTreeSet<String>),
    /// A content address is not authorization. The host pins the frozen
    /// inventories independently before it allows this input to replay.
    Input { input:Id, objects:Objects },
}

pub enum Stage {
    Collect(BTreeSet<String>),
    Ready(Box<Draft>),
}

pub struct Draft {
    checked:verify::Checked,
    changes:incremental::Refresh,
    environment:registry::Target,
    relations:Option<verify::Relations>,
    observation:Observation,
    materials:Objects,
    missing:BTreeSet<String>,
    gaps:Vec<agent::Gap>,
}

impl Draft {
    pub fn input(&self)->Id { self.observation.claim().input }
    pub fn checked(&self)->&verify::Checked { &self.checked }
    pub fn changes(&self)->&incremental::Refresh { &self.changes }
    pub fn relations(&self)->Option<&verify::Relations> { self.relations.as_ref() }
    pub fn observation(&self)->&Observation { &self.observation }
    pub fn materials(&self)->&Objects { &self.materials }
    pub fn missing(&self)->&BTreeSet<String> { &self.missing }
    pub fn gaps(&self)->&[agent::Gap] { &self.gaps }

    pub fn propose<'a>(&'a self,registry:&Registry,task:TaskKey,gap:agent::Gap,
        question:agent::Question,roles:&BTreeMap<agent::Role,SliceKey>,model:&'a [u8],host:&impl Host)
        ->Result<agent::Job<'a>,agent::Error> {
        if enabled(registry,&self.environment).is_err() || task.plugin!=ID || task.coverage!=self.input()
            || task.target!=self.observation.claim().target || !self.missing.is_empty()
            || !self.gaps.contains(&gap) || !self.changes.current.witnesses().contains_key(self.checked.invocation())
        { return Err(agent::Error::Unauthorized); }
        let trace=dispatch::trace(self.checked.history()).map_err(|_|agent::Error::Scope)?;
        let call=trace.calls.iter().find(|call|call.invoked==self.checked.invocation()).ok_or(agent::Error::Scope)?;
        let site=agent::call_key(call,question)?;
        let scope=agent::Scope {site,gap,question};
        agent::prepare(task,scope,roles,&self.materials,model,
            |task,scope,roles|host.permits(self.input(),task,scope,roles))
    }

    /// A checked execution is internal honey only. Existing R10/R18/R31
    /// members retain their language or bridge producer and source objects.
    pub fn admit(&self,registry:&Registry,gate:&Admission<'_>,implementation:Id)->Result<lifecycle::Run,Error> {
        enabled(registry,&self.environment)?;
        let input=self.input();
        if gate.input!=input { return Err(Error::Unauthorized); }
        let mut coverage=coverage::Coverage::new(ID,input,input,coverage::Scope::Open);
        let local:Materials<'_>=self.materials.iter().map(|(id,b)|(*id,b.as_slice())).collect();
        let checked=self.observation.verify(&[],|r,p|gate.verify(r,p,&local)).map_err(|_|Error::Unauthorized)?;
        coverage.scan(input,coverage::Scan::Success).map_err(|_|Error::Stream)?;
        coverage.accept(input,&checked).map_err(|_|Error::Stream)?;
        for reason in self.missing.iter().cloned().chain(self.gaps.iter().map(|g|format!("transform/{g:?}"))) {
            coverage.scan(hash(reason.as_bytes()),coverage::Scan::Failed(reason)).map_err(|_|Error::Stream)?;
        }
        let contract=plugin();
        let rules=contract.rules.iter().map(|s|(s.clone(),"1".into())).collect();
        let pin=lifecycle::Pin {contract,implementation,rules};
        Ok(lifecycle::Run {pin,coverage,conflicts:vec![],reports:BTreeMap::new()})
    }
}
