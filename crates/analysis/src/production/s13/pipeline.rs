//! S13 production adapter. Each run starts from a workspace round. The
//! only reusable state is the immutable source index, never a prior support.
use super::{Error, Id, Report, Result, Source, agent, incremental::Index, verify::{self, Program}};
use crate::{
    production::{
        admission::{Admission,Purpose}, archive, dispatch,
        observation::{Claim, Condition, Honey, Observation, Producer, Proposition, Read, Record, Status, Support},
        queue::TaskKey, registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version}, release,
    },
    workspace::{boot, frozen::Entry},
};
use sha2::{Digest,Sha256};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::{package::{History,Package},session::Target};

pub const ID:Identity=Identity{scene:Scene::S13,version:Version::new(1,0,0)};
const PARTS:[&str;3]=["s13.plan","s13.entity","s13.execution"];
const JOIN:&str="s13.group";
const BASE:[&str;8]=["contractRow","subjectOf","verification","eventRow","observation",
    "completeDomain","preCase","postCase"];

fn trigger(name:&str)->Trigger {
    Trigger{input:name.into(),index:(if name=="file" {"workspace.source"}else{"s13.use"}).into()}
}

pub fn plugin()->Plugin {
    let set=|names:&[&str]|names.iter().map(|s|s.to_string()).collect::<BTreeSet<_>>();
    let reads=set(&PARTS).into_iter().chain(["file".into()]).collect::<BTreeSet<_>>();
    Plugin{
        id:ID,minimum_host_api:ID.version,
        languages:set(&["unknown","python","sql","cmake","npm","cangjie","arkts","c","cpp"]),
        requires:BTreeSet::new(),conditions:BTreeSet::new(),
        triggers:reads.iter().map(|name|trigger(name)).collect(),reads,
        writes:set(&BASE).into_iter().chain(set(&PARTS)).chain([JOIN.into()]).collect(),
        rules:set(&["observe","join","project","transform"]),
        agent_templates:set(&["s13.transform/1"]),
        validators:set(&["s13.sqlite/1","s13.trials/1","s13.contract/1"]),
        dependency_keys:set(&["catalog","migration","table","column","rendering","converter","scope"]),
        acceptance:set(&["R37","R39","R40","R41","R72"]),
    }
}

pub fn register(registry:&mut Registry)->std::result::Result<(),registry::Error> {
    registry.register(plugin())
}

pub fn plan()->dispatch::Plan {
    dispatch::Plan{plugin:ID,phase:13,rule:"join".into(),output:JOIN.into(),kind:Proposition::Observation,
        inputs:PARTS.iter().map(|s|dispatch::Port{trigger:trigger(s),kind:Proposition::Observation,
            arguments:vec![dispatch::Argument::Variable(0)]}).collect()}
}

pub struct Scope<'a> {
    pub input:Id,
    pub target:&'a Target,
    pub slot:usize,
    pub old:&'a Program<'a>,
    pub new:&'a Program<'a>,
}

/// Material access, coverage, row identities and runtime authorizations
/// belong to the host. Trial matches can request another frozen capture,
/// but cannot alter a draft or discharge a missing prerequisite.
pub trait Host {
    fn pinned(&self,scope:&Scope<'_>)->bool;
    fn authorize(&self,report:&Report)->bool;
    fn check(&self,scope:&Scope<'_>,record:&Record,parents:&[Support])->bool;
    fn collect(&self,scope:&Scope<'_>,gap:&Gap)->Collection;
    fn project(&self,draft:&Draft<'_>,state:&dispatch::Frozen,history:&History)->Result<Package>;
    fn validate_row(&self,draft:&Draft<'_>,group:&Group,root:&Support)->bool;
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Collection { Waiting, Refreeze, Exhausted }

pub struct Gap {
    pub id:Id,
    pub source:Source,
    pub branch:Option<usize>,
    pub reason:Error,
}

pub struct Group {
    pub use_site:(usize,usize),
    pub conditions:Vec<Condition>,
    pub key:String,
    pub parts:[Observation;3],
}

pub struct Draft<'a> {
    scope:Scope<'a>,
    index:Index<'a>,
    matrix:verify::Matrix,
    groups:BTreeMap<String,Group>,
    gaps:BTreeMap<Id,Gap>,
}

fn environment()->registry::Target {
    registry::Target{language:"unknown".into(),conditions:BTreeSet::new(),capabilities:BTreeSet::new()}
}

fn enabled(registry:&Registry,scope:&Scope<'_>,host:&impl Host)->Result<()> {
    if !host.pinned(scope) || registry.resolve(ID,&environment()).map_err(|_|Error::Unauthorized)?!=&plugin() {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn digest(input:impl serde::Serialize)->Result<Id> {
    Ok(Sha256::digest(serde_json::to_vec(&input).map_err(|_|Error::Invalid)?).into())
}

fn observe(scope:&Scope<'_>,predicate:&str,context:&str,key:&str,guards:&[Condition],
    sources:&[&Source])->Result<Observation>
{
    let revision=scope.new.frozen.revision.as_ref().ok_or(Error::Missing)?;
    let mut positive=Vec::new();
    for s in sources {
        positive.push(Honey::Source {revision:revision.commit.clone(),object:s.object,
            start:s.span.start as u64,end:s.span.end as u64});
    }
    let record=Record{
        producer:Producer{scene:"S13".into(),version:"1.0.0".into(),rule:"observe".into(),rule_version:"1.0.0".into()},
        claim:Claim{input:scope.input,proposition:Proposition::Observation,predicate:predicate.into(),
            target:scope.target.fingerprint.clone(),context:context.into(),arguments:vec![key.into()],
            conditions:guards.to_vec()},
        reads:sources.iter().map(|s|Read::Point{object:s.object}).collect(),positive,
        premises:vec![],negative:vec![],missing:vec![],status:Status::Observed,
    };
    Observation::new(record).map_err(|_|Error::Invalid)
}

pub fn prepare<'a>(registry:&Registry,scope:Scope<'a>,prior:Option<&Index<'_>>,host:&impl Host)
    ->Result<Draft<'a>>
{
    enabled(registry,&scope,host)?;
    let new=scope.new;
    let index=Index::build(prior,new.frozen,&new.input,new.models,new.failure,|r|host.authorize(r))?;
    let matrix=verify::verify(scope.old,new,|r|host.authorize(r))?;
    let mut draft=Draft{scope,index,matrix,groups:BTreeMap::new(),gaps:BTreeMap::new()};
    draft.partition()?;
    enabled(registry,&draft.scope,host)?;
    Ok(draft)
}

impl<'a> Draft<'a> {
    pub fn scope(&self)->&Scope<'a> {&self.scope}
    pub fn index(&self)->&Index<'a> {&self.index}
    pub fn matrix(&self)->&verify::Matrix {&self.matrix}
    pub fn gaps(&self)->&BTreeMap<Id,Gap> {&self.gaps}
    pub fn groups(&self)->&BTreeMap<String,Group> {&self.groups}
    pub fn into_index(self)->Index<'a> {self.index}

    fn partition(&mut self)->Result<()> {
        let history=self.index.history();
        let slice=self.index.queries();
        let scope=&self.scope;
        let mut gap=|source:&Source,branch:Option<usize>,reason:Error|->Result<()> {
            let id=digest(("s13.gap/1",scope.input,&slice.snapshot,&source.path,source.object,
                source.span.clone(),branch,format!("{reason:?}")))?;
            self.gaps.insert(id,Gap{id,source:source.clone(),branch,reason});
            Ok(())
        };
        for s in &slice.unresolved {gap(s,None,Error::Unsupported)?;}
        if let Some(failure)=history.failure {
            gap(&history.steps.last().ok_or(Error::Missing)?.source,None,failure)?;
        }
        let context=scope.old.frozen.content_id().ok_or(Error::Missing)?;
        let current=self.matrix.checks.iter().find(|c| c.program==verify::Side::New
            && c.structure==verify::Side::New && !c.transaction_local && c.prefix==slice.prefix)
            .ok_or(Error::Missing)?;
        let models=scope.new.models.iter().map(|m|super::entities::expected(
            scope.new.frozen,&history.connection,m)).collect::<Result<Vec<_>>>()?;
        let mut capacity=65536usize;
        for (q,query) in slice.queries.iter().enumerate() {
            let site=&query.execution;
            let branches=match &query.branches {
                Ok(items) if !items.is_empty()=>items,
                Err(e)=>{gap(site,None,*e)?;continue;}
                _=>{gap(site,None,Error::Missing)?;continue;}
            };
            for (b,branch) in branches.iter().enumerate() {
                let Some(accesses)=branch.accesses.as_ref().ok().filter(|a|!a.is_empty()) else {
                    gap(site,Some(b),branch.accesses.as_ref().err().copied().unwrap_or(Error::Missing))?;
                    continue;
                };
                if history.failure.is_some() || history.state.pending.is_some()
                    || accesses.iter().any(|a|a.fields.is_empty())
                    || current.findings.iter().any(|f| f.execution==*site && f.branch==Some(b)
                        && matches!(f.issue,verify::Issue::Unknown(_)))
                {gap(site,Some(b),Error::Missing)?;continue;}
                let mut plan=vec![&history.connection.factory];
                plan.extend(history.connection.config.iter());
                plan.extend(history.connection.assignment.iter());
                // Include renames, transaction boundaries and rollbacks:
                // the surviving column declaration alone cannot explain them.
                plan.extend(history.steps.iter().map(|s|&s.source).filter(|s|!s.span.is_empty()));
                let mut model=Vec::new();
                let mut query_sources=vec![site];
                query_sources.extend(query.caller.iter());
                query_sources.extend(branch.definitions.iter());
                query_sources.extend(branch.parameters.iter().map(|p|&p.source));
                for a in accesses {
                    plan.push(&a.declaration);
                    for field in &a.fields {
                        let entity=models.iter().find(|m|m.class==field.entity && m.table==a.table &&
                            m.fields.get(&field.name).is_some_and(|f| f.declaration==field.source))
                            .ok_or(Error::Invalid)?;
                        model.extend([&entity.class_definition,&entity.declaration,&field.source]);
                        if let Some(conv)=&entity.fields[&field.name].converter {
                            model.push(&conv.source);
                            model.extend(conv.bind.iter());
                            model.extend(conv.read.iter());
                        }
                    }
                }
                capacity=capacity.checked_sub(plan.len()+model.len()+query_sources.len()).ok_or(Error::Limit)?;
                let guards:Vec<_>=branch.conditions.iter().map(|(k,v)|Condition{
                    key:format!("s13.{k}"),value:v.to_string()}).collect();
                let key=digest(("s13.use/1",scope.input,scope.slot,context,&slice.snapshot,slice.catalog,
                    &site.path,site.object,site.span.clone(),q,b,&branch.sql,&guards))?;
                let key=key.iter().map(|n|format!("{n:02x}")).collect::<String>();
                let part=|i:usize,sources:&[&Source]|observe(scope,PARTS[i],context,&key,&guards,sources);
                let parts=[part(0,&plan)?,part(1,&model)?,part(2,&query_sources)?];
                let group=Group{key:key.clone(),use_site:(q,b),parts,conditions:guards};
                if self.groups.insert(key,group).is_some() {return Err(Error::Conflict);}
            }
        }
        Ok(())
    }

    pub fn collect(&self,registry:&Registry,host:&impl Host,id:Id)->Result<Collection> {
        enabled(registry,&self.scope,host)?;
        let result=host.collect(&self.scope,self.gaps.get(&id).ok_or(Error::Missing)?);
        enabled(registry,&self.scope,host)?;
        Ok(result)
    }

    /// A successful collection invalidates this snapshot. A model can be
    /// consulted only after the host has exhausted the original inputs.
    pub fn window(&self,registry:&Registry,host:&impl Host,id:Id,task:TaskKey,gap:agent::Gap,
        context:agent::Context<'a>,model:&'a [u8])->Result<agent::Job<'a>>
    {
        enabled(registry,&self.scope,host)?;
        let missing=self.gaps.get(&id).ok_or(Error::Missing)?;
        let input=&self.scope.new.input;
        let c=&context.input;
        if task.proposition!=id || task.target!=self.scope.target.fingerprint
            || task.rule!="transform" || task.rule_version!="1.0.0"
            || c.deployment!=input.deployment || c.factory!=input.factory || c.config!=input.config
            || c.directory!=input.directory || c.through!=input.through || c.mode!=input.mode
            || !context.calls.contains(&missing.source)
            || context.entity.as_ref().is_some_and(|e| !self.scope.new.models.iter().any(|m|
                e.deployment==m.deployment && e.catalog==m.catalog && e.path==m.path && e.class==m.class))
        {return Err(Error::Unauthorized);}
        if self.collect(registry,host,id)?!=Collection::Exhausted {return Err(Error::Missing);}
        agent::prepare(task,self.scope.new.frozen,gap,context,model)
    }
}

struct Router<'a,H> { draft:&'a Draft<'a>, host:&'a H }

impl<H:Host> dispatch::Host for Router<'_,H> {
    fn routes(&self,claim:&Claim,_:&[Condition])->BTreeSet<(Id,String)> {
        if PARTS.contains(&claim.predicate.as_str()) {
            BTreeSet::from([(self.draft.scope.input,"s13.use".into())])
        } else {BTreeSet::new()}
    }
    fn derive(&self,task:&dispatch::Task,ordered:&[&Support])->dispatch::Decision {
        let no=dispatch::Decision::NoMatch;
        if task.plugin!=ID || task.rule!="join" || task.unit!=self.draft.scope.input || ordered.len()!=3 {
            return no;
        }
        let [key]=ordered[0].observation().claim().arguments.as_slice() else {return no};
        let Some(group)=self.draft.groups.get(key) else {return no};
        let mut joint=group.parts[0].record().clone();
        joint.claim.predicate=JOIN.into();
        joint.producer.rule="join".into();
        for (expected,part) in group.parts.iter().zip(ordered) {
            if part.observation()!=expected || part.conditions()!=group.conditions.as_slice() {return no;}
            joint.premises.push(expected.id());
            joint.reads.extend(expected.record().reads.iter().cloned());
            joint.positive.extend(expected.record().positive.iter().cloned());
        }
        match Observation::new(joint) {
            Ok(observation)=>dispatch::Decision::Proposed(Box::new(observation)),
            Err(_)=>dispatch::Decision::Pending("S13 incomplete use".into()),
        }
    }
    fn verify(&self,unit:Id,plugin:&Plugin,record:&Record,joint:&[Support])->bool {
        unit==self.draft.scope.input && plugin.id==ID && self.host.pinned(&self.draft.scope)
            && self.host.check(&self.draft.scope,record,joint)
    }
}

impl Draft<'_> {
    pub fn program(&self)->Result<release::Program> {
        let context=self.scope.old.frozen.content_id().ok_or(Error::Missing)?;
        let unit=dispatch::Unit{target:self.scope.target.fingerprint.clone(),context:context.to_owned(),
            environment:environment()};
        Ok(release::Program{units:BTreeMap::from([(self.scope.input,unit)]),plans:vec![plan()]})
    }

    /// Match a live repository-list delivery to the exact pinned input.
    /// Rebuild support membership from zero, so withdrawn groups never
    /// survive by following a previous package or an old observation ID.
    pub fn settle(&self,boot:&boot::Host<'_>,entries:&[Entry],host:&impl Host,
        mut charge:impl FnMut()->std::result::Result<(),()>)
        ->std::result::Result<dispatch::Frozen,release::Error>
    {
        let scope=&self.scope;
        enabled(boot.plugins,scope,host).map_err(|_|release::Error::Revoked)?;
        let round=boot::start(boot,entries,|_,_,_,_,_|Ok(())).map_err(release::Error::Intake)?;
        let tree=round.frozen.get(scope.slot).ok_or(release::Error::InvalidInput)?;
        let batch=round.batches.get(scope.slot).ok_or(release::Error::InvalidInput)?;
        if tree.entry!=scope.new.frozen.entry || tree.revision!=scope.new.frozen.revision
            || tree.content_id()!=scope.new.frozen.content_id() || tree.content_id().is_none()
        {return Err(release::Error::InvalidInput);}
        let paths=batch.subscribers.get(&ID).into_iter().flatten().filter_map(|i|{
            let item=batch.added.get(*i)?;
            if let boot::KeyAt::Object(id)=&item.key {Some((item.path.as_slice(),*id))}else{None}
        }).collect::<BTreeSet<_>>();
        let mut seeds=Vec::new();
        for group in self.groups.values() {
            let site=&self.index.queries().queries[group.use_site.0].execution;
            if !paths.contains(&(site.path.as_bytes(),site.object)) {return Err(release::Error::InvalidInput);}
            if !(boot.authorized)() || !host.pinned(scope) {return Err(release::Error::Revoked);}
            for part in &group.parts {
                charge().map_err(|_|release::Error::Interrupted)?;
                let support=part.verify(&[],|record,parents|host.check(scope,record,parents))
                    .map_err(|_|release::Error::InvalidInput)?;
                seeds.push(support);
            }
        }
        let program=self.program().map_err(|_|release::Error::InvalidInput)?;
        dispatch::run(boot.plugins,scope.input,&program.units,&program.plans,seeds,
            &Router{draft:self,host},||{
                if !(boot.authorized)() || !host.pinned(scope) {return Err(());}
                charge()
            }).map_err(release::Error::Dispatch)
    }

    /// The host projects against the current history and supplies the
    /// original archive. S13 summaries are never admitted as base tables.
    pub fn seal(&self,boot:&boot::Host<'_>,entries:&[Entry],host:&impl Host,
        history:&History,gate:&Admission<'_>,rules:String,
        charge:impl FnMut()->std::result::Result<(),()>)
        ->std::result::Result<release::Candidate,release::Error>
    {
        use release::Error::{InvalidInput,Revoked};
        if gate.input!=self.scope.input {return Err(InvalidInput);}
        let mut state=self.settle(boot,entries,host,charge)?;
        if !(boot.authorized)() || !host.pinned(&self.scope) {return Err(Revoked);}
        let package=host.project(self,&state,history).map_err(|_|InvalidInput)?;
        let objects:BTreeMap<_,_>=package.objects.iter().map(|(k,b)|(k,b.as_slice())).collect();
        for source in &package.sources {
            let bytes=objects.get(&source.1).ok_or(InvalidInput)?;
            let root=archive::replay(source,bytes,gate).map_err(release::Error::Archive)?;
            let record=root.observation().record();
            let predicate=source.0.0.as_str();
            if record.producer.scene!="S13" || record.producer.version!="1.0.0"
                || record.producer.rule!="project" || record.producer.rule_version!="1.0.0"
                || record.claim.input!=self.scope.input || record.claim.target!=self.scope.target.fingerprint
                || record.claim.context!=self.scope.old.frozen.content_id().ok_or(InvalidInput)?
                || record.claim.predicate!=predicate || !BASE.contains(&predicate)
            {return Err(InvalidInput);}
            let [parent]=record.premises.as_slice() else {return Err(InvalidInput)};
            let joined=state.supports.get(parent).ok_or(InvalidInput)?;
            let claim=joined.observation().claim();
            let [key]=claim.arguments.as_slice() else {return Err(InvalidInput)};
            let group=self.groups.get(key).ok_or(InvalidInput)?;
            if claim.predicate!=JOIN || root.conditions()!=group.conditions.as_slice()
                || !host.validate_row(self,group,&root)
            {return Err(InvalidInput);}
            if matches!(predicate,"eventRow"|"observation")
                && (!matches!(record.claim.proposition,Proposition::Occurred{..})
                    || !record.positive.iter().any(|h|matches!(h,Honey::Runtime{..}))) {
                return Err(InvalidInput);
            }
            if predicate=="completeDomain" && (!self.gaps.is_empty() || !state.pending.is_empty()
                || !matches!(gate.authority.purpose(&record.claim),Some(Purpose::Complete|Purpose::Exact))) {
                return Err(InvalidInput);
            }
            state.supports.insert(root.observation().id(),root);
        }
        enabled(boot.plugins,&self.scope,host).map_err(|_|Revoked)?;
        if !(boot.authorized)() {return Err(Revoked);}
        let candidate=release::seal(history,gate,self.scope.target.clone(),rules,package,&state)?;
        if !(boot.authorized)() || !host.pinned(&self.scope) {return Err(Revoked);}
        Ok(candidate)
    }
}
