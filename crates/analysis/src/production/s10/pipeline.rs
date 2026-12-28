//! S10 release adapter. Resolve a single host-pinned invocation and both
//! endpoint paths. Alternative paths and incomplete attempts stay separate.
use super::{Declaration,Error,EventKey,History,Kind,Report,Service,agent,incremental,reply,request,verify};
use crate::{
    nodes::Span,syntax::Parsed,
    production::{
        admission::Admission, archive, dispatch,
        observation::{Claim,Condition,Honey,Id,Observation,Producer,Proposition,Read,Record,Status,Support},
        offline::Objects,queue::TaskKey,registry::{self,Identity,Plugin,Registry,Scene,Trigger,Version},release,
    },
    workspace::{boot,frozen::{Entry,Frozen,Item}},
};
use sha2::{Digest,Sha256};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::{package::{History as Releases,Package},session::Target};

type Result<T>=std::result::Result<T,Error>;
pub const ID:Identity=Identity{scene:Scene::S10,version:Version::new(1,0,0)};
const PARTS:[&str;3]=["s10.binding","s10.dispatch","s10.transfer"];
const JOIN:&str="s10.group";
const BASE:&[&str]=&["annotation","protocolTag","recordBody","fieldSlot","foreignSig","loaded",
    "exportSig","debugOrigin","descriptor","endpointSpec","emits","inDeployment","route",
    "gateValue","accepts","eventRow","parentInput","sendsField","fieldMapping","readsField"];

fn trigger(name:&str)->Trigger {
    Trigger{input:name.into(),index:(if name=="file" {"workspace.source"}else{"s10.use"}).into()}
}

pub fn plugin()->Plugin {
    let set=|names:&[&str]|names.iter().map(|s|s.to_string()).collect::<BTreeSet<_>>();
    let reads=set(&PARTS).into_iter().chain(["file".into()]).collect::<BTreeSet<_>>();
    Plugin{id:ID,minimum_host_api:ID.version,
        languages:set(&["unknown","cmake","npm","cangjie","arkts","c","cpp"]),
        requires:BTreeSet::new(),conditions:BTreeSet::new(),
        triggers:reads.iter().map(|name|trigger(name)).collect(),reads,
        writes:set(BASE).into_iter().chain(set(&PARTS)).chain([JOIN.into()]).collect(),
        rules:set(&["observe","join","project","decode"]),
        agent_templates:set(&["s10.proxy/1","s10.decode/1"]),
        validators:set(&["s10.generation/1","s10.transaction/1","s10.delivery/1","s08.codec/1"]),
        dependency_keys:set(&["registration","generation","proxy","enum","dispatch","interface","request","response"]),
        acceptance:set(&["R29","R30","R31","R32","R33","R34","R35"]),
    }
}

pub fn register(registry:&mut Registry)->std::result::Result<(),registry::Error> {
    registry.register(plugin())
}

pub fn plan()->dispatch::Plan {
    dispatch::Plan{plugin:ID,phase:10,rule:"join".into(),output:JOIN.into(),kind:Proposition::Observation,
        inputs:PARTS.iter().map(|s|dispatch::Port{trigger:trigger(s),kind:Proposition::Observation,
            arguments:vec![dispatch::Argument::Variable(0)]}).collect()}
}

pub struct Source<'a> {
    pub slot:usize,
    pub tree:&'a Frozen,
    pub path:&'a [u8],
    pub parsed:&'a Parsed,
    pub entry:Span,
    pub rules:request::Rules,
}

pub struct Scope<'a> {
    pub input:Id,
    pub target:&'a Target,
    pub sender:Source<'a>,
    pub receiver:Source<'a>,
    pub parameter:Span,
    pub registry:&'a [Report],
    pub declarations:&'a [Declaration<'a>],
    pub client:&'a Declaration<'a>,
    pub generation:&'a EventKey,
    pub transaction:u32,
    pub mode:reply::Mode,
    pub request:Option<&'a verify::Pair<'a>>,
    pub response:Option<&'a verify::Pair<'a>>,
    pub use_id:Id,
    pub dependencies:incremental::Use,
}

/// The host independently binds the program symbols, operation dictionary,
/// codec locations, path choices and deployment to this particular attempt.
pub trait Host {
    type Resolver:request::Resolver;
    fn sender(&self)->&Self::Resolver;
    fn receiver(&self)->&Self::Resolver;
    fn continuation(&self)->&Self::Resolver;
    fn pinned(&self,scope:&Scope<'_>)->bool;
    fn declaration(&self,service:&Service,report:&Report)->bool;
    fn registry(&self,report:&Report)->bool;
    fn transfer(&self,service:&Service,report:&Report)->bool;
    fn bound(&self,scope:&Scope<'_>,send:&request::Path,client:&reply::Route,service:&reply::Route,
        transfer:&verify::Transfer,witness:&verify::Witness,response:Option<&verify::Witness>)->bool;
    fn collect(&self,scope:&Scope<'_>,missing:Missing)->Collection;
    fn check(&self,scope:&Scope<'_>,record:&Record,parents:&[Support])->bool;
    fn project(&self,draft:&Draft<'_>,state:&dispatch::Frozen,history:&Releases)->Result<Package>;
    fn validate_row(&self,draft:&Draft<'_>,group:&Group,root:&Support)->bool;
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Missing { Registration, LocalOnly, Transaction, Request, Response, Paths, Ambiguous }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Collection { Waiting, Refreeze, Exhausted }

pub struct Group {
    pub key:String,
    pub conditions:Vec<Condition>,
    pub parts:[Observation;3],
    pub paths:[usize;3],
    pub request:verify::Witness,
    pub response:Option<verify::Witness>,
}

pub struct Draft<'a> {
    scope:Scope<'a>,
    history:History,
    index:incremental::Index,
    changes:incremental::Changes,
    send:request::Analysis,
    client:reply::Analysis,
    service:reply::Analysis,
    group:Option<Group>,
    missing:Option<Missing>,
}

fn enabled(registry:&Registry,scope:&Scope<'_>,host:&impl Host)->Result<()> {
    let env=registry::Target{language:"arkts".into(),conditions:BTreeSet::new(),capabilities:BTreeSet::new()};
    if !host.pinned(scope) || registry.resolve(ID,&env).map_err(|_|Error::Unauthorized)?!=&plugin() {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn source_id(source:&Source<'_>)->Result<Id> {
    let Some(Item::File{bytes,..})=source.tree.files.get(source.path) else {return Err(Error::Invalid)};
    if source.tree.content_id().is_none() || source.tree.revision.is_none()
        || !source.parsed.diagnostics().is_empty() || source.parsed.source().as_bytes()!=bytes.as_slice()
        || !source.path.ends_with(b".ets")
    {return Err(Error::Invalid);}
    Ok(Sha256::digest(bytes).into())
}

pub fn prepare<'a>(registry:&Registry,scope:Scope<'a>,old:Option<&incremental::Index>,host:&impl Host)
    ->Result<Draft<'a>>
{
    enabled(registry,&scope,host)?;
    let a=&scope.sender;
    let b=&scope.receiver;
    source_id(a)?;
    source_id(b)?;
    if scope.dependencies.service!=scope.client.service
        || scope.dependencies.rules.maximum!=a.rules.maximum || scope.dependencies.rules.first!=a.rules.first
    {return Err(Error::Invalid);}
    let uses=BTreeMap::from([(scope.use_id,scope.dependencies.clone())]);
    let (index,changes)=if let Some(prior)=old {
        prior.advance(a.parsed,uses,host.sender())?
    } else {
        let index=incremental::Index::build(a.parsed,uses,host.sender())?;
        let mut changes=incremental::Changes::default();
        changes.recomputed.insert(scope.use_id);
        changes.bindings.insert(scope.use_id);
        changes.dispatch.insert(scope.use_id);
        changes.requests.insert(scope.use_id);
        if scope.dependencies.response_codec.is_some() {changes.responses.insert(scope.use_id);}
        (index,changes)
    };
    let history=super::collect(scope.declarations,scope.registry,
        |s,r|host.declaration(s,r),|r|host.registry(r))?;
    let send=request::analyze(a.parsed,a.entry.clone(),a.rules,host.sender())?;
    let selector=|parameter|reply::Selector{transaction:scope.transaction,
        interface:scope.client.service.interface.clone(),mode:scope.mode,parameter};
    let client=reply::analyze(a.parsed,a.entry.clone(),a.rules,host.continuation(),selector(None))?;
    let service=reply::analyze(b.parsed,b.entry.clone(),b.rules,host.receiver(),selector(Some(scope.parameter.clone())))?;
    let mut draft=Draft{scope,history,index,changes,send,client,service,group:None,missing:None};
    match draft.resolve(host)? {
        Ok(group)=>draft.group=Some(group),
        Err(reason)=>draft.missing=Some(reason),
    }
    enabled(registry,&draft.scope,host)?;
    Ok(draft)
}

fn material(report:&Report)->Honey {
    let archive=Sha256::digest(report.raw()).into();
    let h=report.header();
    let scope=format!("{}@{}:{}:{}:{}..{}",h.producer,h.version,h.build,h.deployment,h.lo,h.hi);
    if let Kind::Event(key)=&h.kind {
        Honey::Runtime{archive,scope,run:key.run.to_string(),
            event:format!("{}-{}-{}",key.instance,key.attempt,key.sequence)}
    } else {Honey::Report{archive,scope}}
}

fn fingerprint(value:impl serde::Serialize)->Result<Id> {
    Ok(Sha256::digest(serde_json::to_vec(&value).map_err(|_|Error::Invalid)?).into())
}

fn identity(scope:&Scope<'_>)->Result<Id> {
    let g=scope.generation;
    fingerprint(("s10.binding/1",scope.input,scope.use_id,&scope.target.fingerprint,
        scope.sender.slot,scope.sender.path,source_id(&scope.sender)?,
        scope.receiver.slot,scope.receiver.path,source_id(&scope.receiver)?,
        (&g.run,&g.instance,&g.attempt,&g.sequence),scope.transaction,material(scope.client.report),
        (scope.sender.entry.clone(),scope.receiver.entry.clone(),scope.parameter.clone()),
        (scope.request.map(|p|material(p.writer.event)),scope.response.map(|p|material(p.writer.event))),
        format!("{:?}",scope.mode)))
}

fn hex(id:Id)->String {id.iter().map(|v|format!("{v:02x}")).collect()}

fn observe(scope:&Scope<'_>,predicate:&str,key:&str,guards:&[Condition],positive:Vec<Honey>)
    ->Result<Observation>
{
    let reads=positive.iter().map(|h|Read::Point{object:match h {
        Honey::Source{object,..}=>*object,
        Honey::Generated{archive,..}|Honey::Runtime{archive,..}|Honey::Report{archive,..}=>*archive,
    }}).collect();
    Observation::new(Record{
        producer:Producer{scene:"S10".into(),version:"1.0.0".into(),rule:"observe".into(),rule_version:"1.0.0".into()},
        claim:Claim{input:scope.input,proposition:Proposition::Observation,predicate:predicate.into(),
            target:scope.target.fingerprint.clone(),context:hex(identity(scope)?),
            arguments:vec![key.into()],conditions:guards.to_vec()},
        reads,positive,premises:vec![],negative:vec![],missing:vec![],status:Status::Observed,
    }).map_err(|_|Error::Invalid)
}

impl<'a> Draft<'a> {
    pub fn scope(&self)->&Scope<'a> {&self.scope}
    pub fn history(&self)->&History {&self.history}
    pub fn index(&self)->&incremental::Index {&self.index}
    pub fn changes(&self)->&incremental::Changes {&self.changes}
    pub fn send(&self)->&request::Analysis {&self.send}
    pub fn client(&self)->&reply::Analysis {&self.client}
    pub fn service(&self)->&reply::Analysis {&self.service}
    pub fn group(&self)->Option<&Group> {self.group.as_ref()}
    pub fn missing(&self)->Option<Missing> {self.missing}
    pub fn proposition(&self)->Result<Id> {identity(&self.scope)}
    pub fn into_index(self)->incremental::Index {self.index}

    fn resolve(&self,host:&impl Host)->Result<std::result::Result<Group,Missing>> {
        let s=&self.scope;
        let Some(conversion)=self.history.conversion(s.generation) else {return Ok(Err(Missing::Registration))};
        if !matches!(conversion.branch,super::Branch::Remote{..}) {return Ok(Err(Missing::LocalOnly));}
        if self.index.code(&s.use_id).and_then(|c|c.value)!=Some(s.transaction) {
            return Ok(Err(Missing::Transaction));
        }
        let Some(pair)=s.request else {return Ok(Err(Missing::Request))};
        let delivery=verify::delivered(&self.history,s.client,pair,|service,r|{
            if std::ptr::eq(r,s.client.report) {host.declaration(service,r)} else {host.transfer(service,r)}
        })
            .map_err(|e|if e==verify::Error::Unauthorized {Error::Unauthorized}else{Error::Conflict})?;
        let transfer:verify::Transfer=serde_json::from_slice(pair.writer.event.excerpt()).map_err(|_|Error::Decode)?;
        if &transfer.generation!=s.generation || transfer.mode!=s.mode ||
            matches!(transfer.transaction,verify::Transaction::Ipc(code) if code!=s.transaction)
        {return Err(Error::Conflict);}
        let response=match (s.mode,s.response) {
            (reply::Mode::OneWay,None)=>None,
            (reply::Mode::OneWay,Some(_))=>return Err(Error::Conflict),
            (_,None)=>return Ok(Err(Missing::Response)),
            (_,Some(reply))=>Some(delivery.response(reply,|service,r|host.transfer(service,r))
                .map_err(|e|if e==verify::Error::Unauthorized {Error::Unauthorized}else{Error::Conflict})?),
        };
        let expected=match s.mode {
            reply::Mode::OneWay=>reply::Outcome::OneWay,
            reply::Mode::Synchronous=>reply::Outcome::Synchronous,
            reply::Mode::Asynchronous=>reply::Outcome::Callback,
        };
        let mut selected=None;
        let mut budget=16384usize;
        for (i,send) in self.send.paths.iter().enumerate() {
            let request::Exit::Send{site,code,..}=&send.exit else {continue};
            if code.value!=Some(s.transaction) || !code.reads.contains(&s.dependencies.operand) {continue;}
            for (j,client) in self.client.routes.iter().enumerate() {
                budget=budget.checked_sub(1).ok_or(Error::Limit)?;
                if client.outcome!=expected || !client.path.dispatch.iter().any(|step|
                    matches!(step,reply::Step::Operation{site:actual,action:reply::Resolved::Send(v),..}
                        if actual==site && v.value==Some(s.transaction))) {continue;}
                for (k,service) in self.service.routes.iter().enumerate() {
                    budget=budget.checked_sub(1).ok_or(Error::Limit)?;
                    if service.outcome!=expected || !host.bound(s,send,client,service,&transfer,
                        delivery.request(),response.as_ref()) {continue;}
                    if selected.replace([i,j,k]).is_some() {return Ok(Err(Missing::Ambiguous));}
                }
            }
        }
        let Some(paths)=selected else {return Ok(Err(Missing::Paths))};
        let mut conditions=conversion.conditions.iter().map(|(id,value)|Condition{
            key:format!("s10.factory.{id}"),value:value.to_string()
        }).collect::<Vec<_>>();
        let mut code=Vec::new();
        for (source,side,path) in [
            (&s.sender,"client",&self.send.paths[paths[0]]),
            (&s.sender,"client",&self.client.routes[paths[1]].path),
            (&s.receiver,"service",&self.service.routes[paths[2]].path),
        ] {
            let object=source_id(source)?;
            let revision=&source.parsed.version().revision;
            let mut cite=|range:&Span|->Result<()> {
                if range.is_empty() || source.parsed.source().get(range.clone()).is_none() {return Err(Error::Invalid);}
                code.push(Honey::Source{revision:revision.clone(),object,start:range.start as u64,end:range.end as u64});
                Ok(())
            };
            cite(&source.entry)?;
            for (test,value) in &path.conditions {
                cite(test)?;
                conditions.push(Condition{key:format!("s10.{side}.{}.{}",test.start,test.end),value:value.to_string()});
            }
            for (site,_) in &path.calls {cite(site)?;}
            for field in &path.writes {cite(&field.site)?;cite(&field.input)?;}
            if let request::Exit::Send{site,code,..}=&path.exit {
                cite(site)?;
                for read in &code.reads {if !read.is_empty() {cite(read)?;}}
            }
            for step in &path.dispatch {
                match step {
                    reply::Step::Token{test,..}=>cite(test)?,
                    reply::Step::Code{test,value,..}=>{cite(test)?;for read in &value.reads {if !read.is_empty() {cite(read)?;}}}
                    reply::Step::Operation{site,action:reply::Resolved::Table{entries},..}=>{
                        cite(site)?;
                        for entry in entries {
                            cite(&entry.site)?;
                            cite(&entry.reference)?;
                            if let Some(decl)=&entry.declaration {cite(decl)?;}
                            for read in &entry.code.reads {if !read.is_empty() {cite(read)?;}}
                        }
                    }
                    reply::Step::Operation{site,..}=>cite(site)?,
                }
            }
        }
        conditions.sort();
        conditions.dedup();
        if conditions.windows(2).any(|p|p[0].key==p[1].key) {return Err(Error::Conflict);}
        let binding=self.history.binding_at(s.generation,&transfer.registry_cut).ok_or(Error::Conflict)?;
        let mut discovery=vec![material(s.client.report)];
        discovery.extend(self.history.declarations(&binding.service,&binding.instance).iter().map(material));
        for event in [&binding.registration,&binding.discovery,s.generation,&transfer.registry_cut] {
            let events=self.history.sources(event);
            if events.is_empty() {return Err(Error::Stream);}
            discovery.extend(events.iter().map(material));
        }
        let mut wire=Vec::new();
        for leg in [Some(pair),s.response].into_iter().flatten() {
            wire.extend([material(leg.writer.event),material(leg.reader.event)]);
            for (name,data) in [("payload",leg.payload),("writer",leg.writer.log),("reader",leg.reader.log)] {
                wire.push(Honey::Report{archive:Sha256::digest(data).into(),scope:format!("s10.{name}")});
            }
        }
        let key=hex(fingerprint((identity(s)?,paths,&conditions,&discovery,&code,&wire))?);
        let parts=[
            observe(s,PARTS[0],&key,&conditions,discovery)?,
            observe(s,PARTS[1],&key,&conditions,code)?,
            observe(s,PARTS[2],&key,&conditions,wire)?,
        ];
        Ok(Ok(Group{key,conditions,parts,paths,request:delivery.into_request(),response}))
    }

    pub fn collect(&self,registry:&Registry,host:&impl Host)->Result<Collection> {
        enabled(registry,&self.scope,host)?;
        let status=host.collect(&self.scope,self.missing.ok_or(Error::Invalid)?);
        enabled(registry,&self.scope,host)?;
        Ok(status)
    }

    /// A proposed decoder cannot supply missing delivery observations or
    /// change a local path into a remote call. Collection that succeeded
    /// requires a new round with a new input and new observations.
    pub fn window<'b>(&self,registry:&Registry,host:&impl Host,task:TaskKey,gap:agent::Gap,
        hops:Vec<(usize,usize)>,objects:&'b Objects,model:&'b [u8])->Result<agent::Job<'b>>
    {
        let allowed=matches!((self.missing,gap),
            (Some(Missing::Registration|Missing::Paths|Missing::Ambiguous),agent::Gap::Proxy(_)) |
            (Some(Missing::Transaction|Missing::Paths|Missing::Ambiguous),agent::Gap::BitField(_)));
        if !allowed || task.plugin!=ID || task.proposition!=self.proposition()?
            || task.target!=self.scope.target.fingerprint || task.rule!="decode" || task.rule_version!="1.0.0"
        {return Err(Error::Unauthorized);}
        let sender=source_id(&self.scope.sender)?;
        let receiver=source_id(&self.scope.receiver)?;
        let mut authorized=BTreeSet::new();
        if matches!(gap,agent::Gap::Proxy(_)) {
            for report in self.scope.registry {
                if !host.registry(report) {return Err(Error::Unauthorized);}
                let h=report.header();
                authorized.insert((Id::from(Sha256::digest(report.raw())),h.lo as u64,h.hi as u64));
            }
        }
        if task.slices.iter().any(|s|s.object!=sender && s.object!=receiver
            && !authorized.contains(&(s.object,s.start,s.end)))
            || self.collect(registry,host)?!=Collection::Exhausted {return Err(Error::Unauthorized);}
        agent::prepare(task,gap,hops,objects,model).map_err(|_|Error::Invalid)
    }
}

struct Router<'a,H> { draft:&'a Draft<'a>, host:&'a H }

impl<H:Host> dispatch::Host for Router<'_,H> {
    fn routes(&self,claim:&Claim,_:&[Condition])->BTreeSet<(Id,String)> {
        if PARTS.contains(&claim.predicate.as_str()) {
            BTreeSet::from([(self.draft.scope.input,"s10.use".into())])
        } else {BTreeSet::new()}
    }
    fn derive(&self,task:&dispatch::Task,ordered:&[&Support])->dispatch::Decision {
        let no=dispatch::Decision::NoMatch;
        if task.plugin!=ID || task.rule!="join" || task.unit!=self.draft.scope.input || ordered.len()!=3 {
            return no;
        }
        let [key]=ordered[0].observation().claim().arguments.as_slice() else {return no};
        let Some(group)=self.draft.group.as_ref().filter(|g| g.key==*key) else {return no};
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
            Err(_)=>dispatch::Decision::Pending("S10 incomplete use".into()),
        }
    }
    fn verify(&self,unit:Id,plugin:&Plugin,record:&Record,joint:&[Support])->bool {
        unit==self.draft.scope.input && plugin.id==ID && self.host.pinned(&self.draft.scope)
            && self.host.check(&self.draft.scope,record,joint)
    }
}


impl Draft<'_> {
    pub fn program(&self)->Result<release::Program> {
        let unit=dispatch::Unit{target:self.scope.target.fingerprint.clone(),context:hex(identity(&self.scope)?),
            environment:registry::Target{language:"arkts".into(),conditions:BTreeSet::new(),capabilities:BTreeSet::new()}};
        Ok(release::Program{units:BTreeMap::from([(self.scope.input,unit)]),plans:vec![plan()]})
    }

    /// Recheck both ends against live, independently granted repository
    /// entries. No transfer proof from an older generation is carried over.
    pub fn settle(&self,boot:&boot::Host<'_>,entries:&[Entry],host:&impl Host,
        mut charge:impl FnMut()->std::result::Result<(),()>)
        ->std::result::Result<dispatch::Frozen,release::Error>
    {
        let scope=&self.scope;
        enabled(boot.plugins,scope,host).map_err(|_|release::Error::Revoked)?;
        let group=self.group.as_ref().ok_or(release::Error::InvalidInput)?;
        if !host.declaration(&scope.client.service,scope.client.report)
            || scope.registry.iter().any(|r|!host.registry(r))
            || scope.declarations.iter().any(|d|!host.declaration(&d.service,d.report))
            || [scope.request,scope.response].into_iter().flatten().any(|pair|
                !host.transfer(&scope.client.service,pair.writer.event)
                    || !host.transfer(&scope.client.service,pair.reader.event))
        {return Err(release::Error::Revoked);}
        let round=boot::start(boot,entries,|_,_,_,_,_|Ok(())).map_err(release::Error::Intake)?;
        for endpoint in [&scope.sender,&scope.receiver] {
            let tree=round.frozen.get(endpoint.slot).ok_or(release::Error::InvalidInput)?;
            let batch=round.batches.get(endpoint.slot).ok_or(release::Error::InvalidInput)?;
            let id=source_id(endpoint).map_err(|_|release::Error::InvalidInput)?;
            let hit=batch.subscribers.get(&ID).into_iter().flatten().filter_map(|i|batch.added.get(*i))
                .any(|item|item.path.as_slice()==endpoint.path && item.key==boot::KeyAt::Object(id));
            if !hit || tree.entry!=endpoint.tree.entry || tree.revision!=endpoint.tree.revision
                || tree.content_id()!=endpoint.tree.content_id() {return Err(release::Error::InvalidInput);}
        }
        let mut seeds=Vec::new();
        for part in &group.parts {
            if !(boot.authorized)() || !host.pinned(scope) {return Err(release::Error::Revoked);}
            charge().map_err(|_|release::Error::Interrupted)?;
            seeds.push(part.verify(&[],|record,parents|host.check(scope,record,parents))
                .map_err(|_|release::Error::InvalidInput)?);
        }
        let program=self.program().map_err(|_|release::Error::InvalidInput)?;
        let state=dispatch::run(boot.plugins,scope.input,&program.units,&program.plans,seeds,
            &Router{draft:self,host},||{
                if !(boot.authorized)() || !host.pinned(scope) {return Err(());}
                charge()
            }).map_err(release::Error::Dispatch)?;
        if !(boot.authorized)() || !host.pinned(scope) {return Err(release::Error::Revoked);}
        Ok(state)
    }

    /// The host projects against the current history and supplies the
    /// original archive. S10 summaries are never admitted as base tables.
    pub fn seal(&self,boot:&boot::Host<'_>,entries:&[Entry],host:&impl Host,
        history:&Releases,gate:&Admission<'_>,rules:String,
        charge:impl FnMut()->std::result::Result<(),()>)
        ->std::result::Result<release::Candidate,release::Error>
    {
        use release::Error::{InvalidInput,Revoked};
        if gate.input!=self.scope.input {return Err(InvalidInput);}
        let mut state=self.settle(boot,entries,host,charge)?;
        if !(boot.authorized)() || !host.pinned(&self.scope) {return Err(Revoked);}
        if !state.supports.values().any(|s|s.observation().claim().predicate==JOIN) {
            return Err(InvalidInput);
        }
        let package=host.project(self,&state,history).map_err(|_|InvalidInput)?;
        if package.sources.is_empty() {return Err(InvalidInput);}
        let context=hex(identity(&self.scope).map_err(|_|InvalidInput)?);
        let objects:BTreeMap<_,_>=package.objects.iter().map(|(k,b)|(k,b.as_slice())).collect();
        for source in &package.sources {
            let bytes=objects.get(&source.1).ok_or(InvalidInput)?;
            let root=archive::replay(source,bytes,gate).map_err(release::Error::Archive)?;
            let record=root.observation().record();
            let predicate=source.0.0.as_str();
            if record.producer.scene!="S10" || record.producer.version!="1.0.0"
                || record.producer.rule!="project" || record.producer.rule_version!="1.0.0"
                || record.claim.input!=self.scope.input || record.claim.target!=self.scope.target.fingerprint
                || record.claim.context!=context
                || record.claim.predicate!=predicate || !BASE.contains(&predicate)
            {return Err(InvalidInput);}
            let [parent]=record.premises.as_slice() else {return Err(InvalidInput)};
            let joined=state.supports.get(parent).ok_or(InvalidInput)?;
            let claim=joined.observation().claim();
            let [key]=claim.arguments.as_slice() else {return Err(InvalidInput)};
            let group=self.group.as_ref().filter(|g| g.key==*key).ok_or(InvalidInput)?;
            if claim.predicate!=JOIN || root.conditions()!=group.conditions.as_slice()
                || !host.validate_row(self,group,&root)
            {return Err(InvalidInput);}
            if matches!(predicate,"eventRow"|"parentInput")
                && (!matches!(record.claim.proposition,Proposition::Occurred{..})
                    || !record.positive.iter().any(|h|matches!(h,Honey::Runtime{..})
                        && group.parts[2].record().positive.contains(h))) {
                return Err(InvalidInput);
            }
            if matches!(predicate,"sendsField"|"readsField"|"fieldMapping")
                && group.request.fields.is_empty() && group.response.as_ref().is_none_or(|w|w.fields.is_empty()) {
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
