//! Native read service. The host grants access to an exact workspace
//! and approved package digests. The reader socket never accepts writes.
use crate::{
    execution::membership::{Read as SharedRead, Shared, Stop},
    scheduler::{Client, Cost, Limits, Quota, Scheduler},
    protocol::{Error,Permission,Scope,Request,Response},
    reader::{Job,Operation,Reply,wire}, retrieval::Export,transport,
};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},io::Write,path::{Path,PathBuf},
    sync::{Arc,Mutex,atomic::{AtomicU64,Ordering},mpsc},
    time::{Duration,Instant}};
use triai_core::{package::{Package,Approval,Source,EvidenceVerifier,Nat},plan::Plan,
    session::{Grant,QueryKey},honey::Honey};
use triai_store::{catalog::{self,Catalog,ReadLease,commit::Native},archive::Archive};
#[cfg(unix)]
use {crate::instance::{Instance,Peer}, std::net::Shutdown, triai_core::session::Target};
#[cfg(windows)]
use crate::instance::ServerListener as Instance;

#[cfg(unix)]
#[path="service/unix_host.rs"]
mod host;
#[cfg(windows)]
#[path="service/windows_host.rs"]
mod host;
#[cfg(windows)]
mod windows_endpoint;
use host::{Stamp,private_stamped,random_token};

const TTL:Duration=Duration::from_secs(300);
const DEADLINE:Duration=Duration::from_secs(30);
const BUDGET:usize=2_000_000;
const RULES:&str="triai/1";
// A parked transport owns cursors and honey, but no execution slot. Leave
// headroom for 20 MCP clients with four parked peers and one in flight each.
#[cfg(target_os="linux")]
const PEER_LIMIT:usize=112;
#[cfg(all(unix,not(target_os="linux")))]
const PEER_LIMIT:usize=32;
const READ_LIMIT:usize=16;

#[derive(Default)]
struct Admission {
    // Preserve the former aggregate bound of one running and two pending
    // requests per reader, independently of the number of parked sockets.
    admitted: std::sync::atomic::AtomicUsize,
    running: Mutex<usize>,
    ready: std::sync::Condvar,
}
struct Ticket<'a>(&'a Admission);
struct Slot<'a>(&'a Admission);
impl Admission {
    fn admit(&self) -> Option<Ticket<'_>> {
        self.admitted.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|
            (n < 3*READ_LIMIT).then_some(n+1)).ok().map(|_|Ticket(self))
    }
    fn acquire(&self, deadline:Instant, check:impl Fn()->Result<(),Error>) -> Result<Slot<'_>,Error> {
        loop {
            check()?;
            let mut running=self.running.lock().map_err(|_|Error::Internal)?;
            if *running < READ_LIMIT {
                *running+=1;
                return Ok(Slot(self))
            }
            let wait=deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(10));
            drop(self.ready.wait_timeout(running,wait).map_err(|_|Error::Internal)?);
        }
    }
}
impl Drop for Ticket<'_> {
    fn drop(&mut self) { self.0.admitted.fetch_sub(1,Ordering::Relaxed); }
}
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.running.lock().unwrap_or_else(|e|e.into_inner())-=1;
        self.0.ready.notify_one();
    }
}

#[cfg(all(unix,feature="search-text"))]
pub mod text;
#[cfg(all(target_os="linux",feature="search-text"))]
pub mod position_source;
#[cfg(all(target_os="linux",feature="search-text"))]
mod position_pipe;
#[cfg(all(target_os="linux",feature="repository-sync"))]
mod call_source;
#[cfg(all(target_os="linux",feature="repository-sync"))]
mod directory;
#[cfg(all(target_os="linux",feature="repository-sync"))]
mod publications;

#[derive(Clone,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy{
    workspace:String,
    replay:bool,
    approved:BTreeMap<String,String>,
    #[cfg(all(unix,feature="search-text"))]
    #[serde(default)]
    text_search:Vec<text::Selection>,
}

fn digest(package:&Package)->Result<String,Error>{
    Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(package).map_err(|_|Error::BadPackage)?)))
}
impl Policy {
    pub fn read(root:&Path,workspace:&str)->Result<Self,Error>{
        Self::stamped(root,workspace).map(|(value,_)|value)
    }
    fn stamped(root:&Path,workspace:&str)->Result<(Self,Stamp),Error>{
        let (bytes,stamp)=private_stamped(&root.join("policy.json"))?;
        let value:Self=serde_json::from_slice(&bytes).map_err(|_|Error::Forbidden)?;
        if workspace.trim().is_empty()||workspace!=value.workspace||value.approved.is_empty(){
            return Err(Error::Forbidden)
        }
        #[cfg(windows)]
        if value.replay{return Err(Error::Forbidden)}
        #[cfg(all(unix,feature="search-text"))]
        text::validate(&value)?;
        Ok((value,stamp))
    }
    fn allows(&self,package:&Package)->bool{
        self.approved.get(&package.release).is_some_and(|id|digest(package).as_ref()==Ok(id))
    }
}

// Only a fresh socket may re-enter after the original policy is restored.
// Launch-time authorities (publisher and private host ports) stay at epoch 0.
// Never acquire a catalog lock while holding this mutex. Publication checks
// the policy from within the catalog transaction.
struct PolicyWatch(Mutex<(u64,Option<Stamp>)>);
impl PolicyWatch {
    fn epoch(&self,root:&Path,policy:&Policy)->Result<u64,Error>{
        let mut state=self.0.lock().map_err(|_|Error::Forbidden)?;
        let stamp=match Policy::stamped(root,&policy.workspace){
            Ok((actual,stamp)) if &actual==policy=>stamp,
            _=>{
                state.1=None;
                return Err(Error::Forbidden)
            }
        };
        if state.1!=Some(stamp){
            state.0=state.0.checked_add(1).ok_or(Error::Forbidden)?;
            state.1=Some(stamp);
        }
        Ok(state.0)
    }

    fn initial(&self,root:&Path,policy:&Policy)->Result<(),Error>{
        if self.epoch(root,policy)?!=0{return Err(Error::Forbidden)}
        Ok(())
    }

    // Cheap cancellation check while a worker is running. The request
    // boundaries still check the on-disk policy before delivering results.
    fn active(&self,epoch:u64)->Result<(),Error>{
        let state=self.0.lock().map_err(|_|Error::Forbidden)?;
        if state.0!=epoch || state.1.is_none(){return Err(Error::Forbidden)}
        Ok(())
    }
}
/// The standalone host only trusts explicit release-level attestations.
/// It does not authenticate human decisions. Embedders may supply a verifier.
impl EvidenceVerifier for Policy{
    fn attest_sources(&self,p:&Package)->Option<bool>{Some(self.allows(p))}
    fn source(&self,p:&Package,_:&Source,_:&[u8])->bool{self.allows(p)}
    fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}

fn failure(e:catalog::Error)->Error{
    match e{
        catalog::Error::Denied=>Error::Forbidden,
        catalog::Error::NoRelease=>Error::NoRelease,
        catalog::Error::Expired=>Error::BadCursor,
        catalog::Error::RulesChanged=>Error::BadProtocol,
        catalog::Error::ReplayMismatch=>Error::ReplayMismatch,
        _=>Error::Internal,
    }
}

/// Trusted local index adapter. It receives no object bytes or source handles.
/// The per-connection authorization is part of every index job, never returned
/// to the requesting peer. Implementations must reject mismatched job bindings.
pub trait SearchProvider:Send+Sync{
    fn text_ready(&self,_workspace:&str,_release:&str)->bool{false}
    fn search(&self,package:&Package,scope:&Scope<'_>,request:&Request,authorization:&str)->Result<Value,Error>;
}

type QueueObserver = Arc<dyn Fn(&Request, Duration) + Send + Sync>;

/// Host-injected catalog, verifier and installed sibling worker.
pub struct Service<V>{
    pub catalog:Native<V>,
    root:PathBuf,
    policy:Policy,
    watch:Arc<PolicyWatch>,
    worker:PathBuf,
    plan:Plan,
    search:Option<Arc<dyn SearchProvider>>,
    queue_observer:Option<QueueObserver>,
    membership:Shared,
    admission:Admission,
    // Hold the directory handles until the catalog and its consumers have dropped.
    #[cfg(windows)]
    _root_guard:crate::windows_policy::RootGuard,
}

struct Position {
    key:Value,
    after:Vec<Nat>,
    lease:ReadLease,
}
struct Subject{release:String,relation:String,args:Vec<Nat>}
struct ReplaySession {
    pin: ReadLease,
    export: Export,
    // A fresh, one-use wire token isolates successive exports of the same
    // immutable proof. The deterministic byte offset stays inside the host.
    continuation: Option<(String,String)>,
}
#[derive(Default)]
struct State{
    positions:BTreeMap<String,Position>,
    subjects:BTreeMap<String,Subject>,
    export:Option<ReplaySession>,
    // Only this connection's worker can mint a continuation. Never use a
    // provider's response fields to decide which other cursor to invalidate.
    provisional_cursor: Option<String>,
}
impl State{
    fn finish_cursor(&mut self, delivered: bool) {
        let Some(token) = self.provisional_cursor.take() else { return };
        if delivered { return; }
        self.positions.remove(&token);
        if self.export.as_ref().and_then(|page| page.continuation.as_ref())
            .is_some_and(|(id, _)| id == &token)
        {
            self.export = None;
        }
    }

    fn prune(&mut self, grant: &Grant) {
        self.positions.retain(|_, pos| pos.lease.revision(grant).is_ok());
        if self.export.as_ref().is_some_and(|page| page.pin.revision(grant).is_err()) {
            self.export = None;
        }
    }
    fn remember(&mut self,id:String,release:&str,relation:String,args:Vec<Nat>)->Result<(),Error>{
        if self.subjects.len()>=1024 && !self.subjects.contains_key(&id){return Err(Error::Busy)}
        self.subjects.insert(id,Subject{release:release.into(),relation,args});
        Ok(())
    }
}

struct Running<'a,V>{
    host:&'a Service<V>,
    grant:&'a Grant,
    epoch:u64,
    scope:Scope<'a>,
    authorization:&'a str,
    client:Client,
    stop:&'a Stop,
    deadline:Instant,
    frame:usize,
}
impl<V:EvidenceVerifier+Send+Sync> Running<'_,V>{
    fn check(&self)->Result<(),Error>{
        self.host.watch.active(self.epoch)?;
        self.stop.check(self.deadline)
    }
    fn execute(&self,lease:&ReadLease,op:Operation)->Result<Reply,Error>{
        self.check()?;
        let job=Job::prepare_checked(&self.host.catalog,self.grant,lease,&self.scope,op,BUDGET,
            |p|self.host.policy.allows(p))?;
        job.run_checked(&self.host.worker,self.grant,||self.check())
    }

    fn membership(&self, lease:&ReadLease, req:Request)->Result<Value,Error>{
        let revision = lease.revision(self.grant).map_err(failure)?;
        // IDs belong to transports and are deliberately excluded. The
        // service instance owns the immutable plan, worker and grant policy.
        let key = QueryKey {
            canonical: serde_json::to_string(&(
                self.client.0, self.epoch, self.scope.workspace, self.scope.permissions,
                &revision.id, &revision.rules, &revision.target.fingerprint,
                self.frame, BUDGET, &req.op, &req.args,
            )).map_err(|_|Error::BadQuery)?,
            index_generation: revision.target.generation,
        };
        let id=req.id.clone();
        let read=SharedRead{
            id:&id,grant:self.grant,lease:lease.session_lease(),client:self.client,
            stop:self.stop,frame:self.frame as u32,deadline:self.deadline,
            // This bound is set once, when the worker starts. Queue time
            // still consumes the requesting peer's own deadline above.
            cost:Cost{parallelism:1,bytes:self.frame,deadline:Instant::now()+DEADLINE},
        };
        let member=self.host.membership.run(read,key,|worker|{
            // This worker keeps the original read pin until process exit.
            // Its stop condition covers all waiters, not the initiating peer.
            worker.check()?;
            let job=Job::prepare_checked(&self.host.catalog,self.grant,lease,&self.scope,
                Operation::Wire{request:req,after:None},BUDGET,|p|self.host.policy.allows(p))?;
            let Reply::Wire{value,next:None,issued}=job.run_checked(
                &self.host.worker,self.grant,||{
                    self.host.watch.active(self.epoch)?;
                    worker.check()
                }
            )? else{return Err(Error::BadFrame)};
            if !issued.is_empty() || value["workspace"]!=self.scope.workspace
                || value["release"]!=revision.id || value["result"]["op"]!="ask" {
                return Err(Error::BadFrame)
            }
            value["result"]["member"].as_bool().ok_or(Error::BadFrame)
        })?;
        self.host.authorize_at(self.grant,self.epoch)?;
        lease.revision(self.grant).map_err(failure)?;
        self.check()?;
        Ok(json!({"workspace":self.scope.workspace,"release":revision.id,
                  "result":{"op":"ask","member":member}}))
    }

    fn explain(&self,state:&mut State,req:&Request,release:&str,lease:ReadLease)->Result<Value,Error>{
        let subject=&req.args["subject"];
        let (id,relation,args)=if let Some(id)=subject["honey_id"].as_str(){
            let entry=state.subjects.get(id).filter(|e|e.release==release).ok_or(Error::BadQuery)?;
            (id.to_owned(),entry.relation.clone(),entry.args.clone())
        }else{
            let relation=subject["relation"].as_str().ok_or(Error::BadQuery)?.to_owned();
            let args=subject["args"].as_array().ok_or(Error::BadQuery)?.iter()
                .map(|v|serde_json::from_str::<Nat>(v.as_str().ok_or(Error::BadQuery)?).map_err(|_|Error::BadQuery))
                .collect::<Result<Vec<_>,_>>()?;
            (wire::handle(self.scope.workspace,release,&relation,&args)?,relation,args)
        };
        let cursor=req.args["cursor"].as_str();
        if req.args["view"]=="summary" {
            if cursor.is_some(){return Err(Error::BadCursor)}
            let mut expression=vec![json!("atom").to_string(),json!(relation).to_string()];
            let numbers:Vec<_>=args.iter().map(ToString::to_string).collect();
            expression.extend(numbers.iter().cloned());
            let Reply::Member(member)=self.execute(&lease,Operation::Ask(format!("[{}]",expression.join(","))))?
                else{return Err(Error::Internal)};
            state.remember(id.clone(),release,relation.clone(),args)?;
            return Ok(json!({"workspace":self.scope.workspace,"release":release,"rule_version":RULES,
                "result":{"view":"summary","member":member,"honey_id":id,"relation":relation,"args":numbers}}))
        }
        if cursor.is_none(){
            let Reply::Honey(data)=self.execute(&lease,Operation::Explain{relation,args})?
                else{return Err(Error::Internal)};
            let proof=Honey::decode(data.as_bytes()).map_err(|_|Error::BadSource)?;
            let chunk=(self.frame.saturating_sub(512)/2).clamp(1,256*1024);
            state.export=Some(ReplaySession{
                pin:lease,export:Export::new(&self.scope,id.clone(),&proof,chunk)?,continuation:None,
            });
        }
        let replay=state.export.as_ref().ok_or(Error::BadCursor)?;
        if cursor!=replay.continuation.as_ref().map(|(wire,_)|wire.as_str()){
            return Err(Error::BadCursor)
        }
        let mut replay=state.export.take().ok_or(Error::BadCursor)?;
        replay.pin.revision(self.grant).map_err(failure)?;
        let internal=replay.continuation.as_ref().map(|(_,raw)|raw.as_str());
        let mut out=replay.export.page(&self.scope,release,&id,internal)?;
        self.check()?;
        replay.pin.revision(self.grant).map_err(failure)?;
        if let Some(raw)=out["result"]["next_cursor"].as_str(){
            let token=random_token()?;
            replay.continuation=Some((token.clone(),raw.to_owned()));
            state.provisional_cursor=Some(token.clone());
            out["result"]["next_cursor"]=Value::String(token);
            state.export=Some(replay);
        }
        Ok(out)
    }

    fn process(&self,state:&mut State,req:Request)->Result<Value,Error>{
        self.check()?;
        let store=&self.host.catalog;
        if req.args.get("workspace").is_some_and(|w|w!=self.scope.workspace){return Err(Error::Forbidden)}
        if !matches!(req.op.as_str(),"context"|"search"|"references"|"trace"|"calls"|"impact"|"query"|"explain"){
            return Err(Error::Forbidden)
        }
        let release=match req.args.get("release"){
            Some(Value::String(id))=>id.clone(),
            None if req.op=="context"=>store.current(self.grant).map_err(failure)?.ok_or(Error::NoRelease)?,
            _=>return Err(Error::BadQuery)
        };
        if !self.host.policy.approved.contains_key(&release){return Err(Error::NoRelease)}
        let pin=store.pin(self.grant,&release,RULES,Instant::now()+TTL).map_err(failure)?;
        req.validate(&self.scope,|_,r|r==release,&self.host.plan)?;
        // Search, pagination, honey and issued handles require independent
        // connection state. Only the validated boolean operation is shareable.
        if req.op=="query" && req.args["request"]["op"]=="ask" {
            return self.membership(&pin,req);
        }
        if let ("search",Some(provider))=(req.op.as_str(),&self.host.search){
            if req.args.get("cursor").is_some(){return Err(Error::BadCursor)}
            let mut package=store.read(self.grant,&pin).map_err(failure)?;
            if package.release!=release||package.schema!=RULES||!self.host.policy.allows(&package){
                return Err(Error::Forbidden)
            }
            package.objects.clear();
            package.sources.clear();
            package.approvals.clear();
            self.host.authorize_at(self.grant,self.epoch)?;
            self.check()?;
            let result=provider.search(&package,&self.scope,&req,self.authorization)?;
            self.host.authorize_at(self.grant,self.epoch)?;
            self.check()?;
            pin.revision(self.grant).map_err(failure)?;
            if result["workspace"]!=self.scope.workspace||result["release"]!=release{
                return Err(Error::NoRelease)
            }
            return Ok(result)
        }
        if req.op=="explain"{return self.explain(state,&req,&release,pin)}
        let mut key=req.args.clone();
        let supplied=key["request"].get("cursor").and_then(Value::as_str).map(str::to_owned);
        if let Some(query)=key.get_mut("request").and_then(Value::as_object_mut){query.remove("cursor");}
        let (lease,after)=if let Some(token)=supplied{
            if state.positions.get(&token).is_none_or(|p|p.key!=key){return Err(Error::BadCursor)}
            let pos=state.positions.remove(&token).ok_or(Error::BadCursor)?;
            (pos.lease,Some(pos.after))
        }else{(pin,None)};
        let Reply::Wire{mut value,next,issued}=self.execute(&lease,Operation::Wire{request:req,after})?
            else{return Err(Error::Internal)};
        // Reserve the entire reply before exposing any new honey handles.
        let additional=issued.iter().map(|(id,_,_)|id)
            .filter(|id|!state.subjects.contains_key(*id)).collect::<BTreeSet<_>>().len();
        if additional>1024usize.saturating_sub(state.subjects.len()){return Err(Error::Busy)}
        if let Some(after)=next{
            if state.positions.len()>=32{return Err(Error::Busy)}
            static TOKEN:AtomicU64=AtomicU64::new(1);
            let id=TOKEN.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_add(1)).map_err(|_|Error::Busy)?;
            let token=format!("s{id}");
            value["result"]["next_cursor"]=json!(token);
            state.provisional_cursor=Some(token.clone());
            state.positions.insert(token,Position{key,after,lease});
        }
        for (id,relation,args) in issued{state.remember(id,&release,relation,args)?;}
        Ok(value)
    }
}

fn response(id:String,out:Result<Value,Error>)->Response{
    match out{
        Ok(result)=>Response::Success{id,result},
        Err(error)=>Response::Failure{id,error}
    }
}

impl<V:EvidenceVerifier+Send+Sync> Service<V>{
    pub fn open(instance:&Instance,policy:Policy,verifier:V,worker:PathBuf)->Result<Self,Error>{
        // Embedders can supply an existing instance and bypass prepare().
        #[cfg(any(target_os="macos",windows))]
        crate::reader::require_verified_reader()?;
        let root=instance.root().to_owned();
        let (observed,stamp)=Policy::stamped(&root,&policy.workspace)?;
        if !worker.is_absolute()||!worker.is_file()||observed!=policy{
            return Err(Error::Forbidden)
        }
        let watch=Arc::new(PolicyWatch(Mutex::new((0,Some(stamp)))));
        #[cfg(unix)]
        let objects=host::prepare_root(&root,&policy.workspace)?;
        #[cfg(windows)]
        let (objects,root_guard)=host::prepare_root(&root,&policy.workspace)?;
        let config=lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128<<20).max_db_size(1<<34)
            .throw_on_wal_replay_failure(true);
        #[cfg(windows)]
        let config=config.read_only(true);
        let db=lbug::Database::new(root.join("catalog.lbug"),config).map_err(|_|Error::Internal)?;
        let archive=Archive::open(objects).map_err(|_|Error::Internal)?;
        #[cfg(unix)]
        let store=Native::open(db,archive,verifier).map_err(failure)?;
        #[cfg(windows)]
        let store=Native::open_existing(db,archive,verifier).map_err(failure)?;
        let grant=store.connect("bootstrap".into()).map_err(failure)?;
        if store.current(&grant).map_err(failure)?.is_none(){
            #[cfg(windows)]
            return Err(Error::Forbidden);
            #[cfg(unix)]
            {
                let (input,_)=private_stamped(&root.join("initial.json"))?;
                let p=Package::parse(&input).map_err(|_|Error::BadPackage)?;
                if !policy.allows(&p){return Err(Error::Forbidden)}
                let target=Target{generation:1,fingerprint:digest(&p)?};
                store.observe(target.clone()).map_err(failure)?;
                let staged=store.stage(&grant,&input,target,RULES).map_err(failure)?;
                store.publish_checked(&grant,staged,||watch.initial(&root,&policy)
                    .map_err(|_|catalog::Error::Denied)).map_err(failure)?;
            }
        }
        let current=store.current(&grant).map_err(failure)?.ok_or(Error::NoRelease)?;
        let lease=store.pin(&grant,&current,RULES,Instant::now()+TTL).map_err(failure)?;
        if !policy.allows(&store.read(&grant,&lease).map_err(failure)?){return Err(Error::Forbidden)}
        store.revoke(&grant).map_err(failure)?;
        let quota=Quota{queued:1,running:READ_LIMIT,parallelism:READ_LIMIT,
            bytes:READ_LIMIT*crate::protocol::MAX_FRAME as usize};
        let membership=Shared::new(Scheduler::new(Limits{global:quota,per_client:quota})?);
        let service=Self{
            root,policy,watch,worker,catalog:store,plan:Plan::embedded().map_err(|_|Error::Internal)?,
            search:None,queue_observer:None,membership,admission:Admission::default(),
            #[cfg(windows)]
            _root_guard:root_guard,
        };
        #[cfg(all(unix,feature="search-text"))]
        let service=service.configure_search()?;
        service.initial_policy()?;
        Ok(service)
    }

    /// Trusted host instrumentation. Reports time from the enqueue attempt to
    /// dequeue for admitted requests only. Never log request bodies here.
    pub fn with_queue_observer(mut self, observer: QueueObserver) -> Self {
        self.queue_observer = Some(observer);
        self
    }

    pub fn with_search(mut self,provider:Arc<dyn SearchProvider>)->Self{
        self.search=Some(provider);
        self
    }

    /// Host-side aggregate only. No grant, expression or release leaves here.
    pub fn active_membership_readers(&self)->usize { self.membership.readers() }

    /// Explicit host maintenance only. Never expose historical identifiers
    /// through the reader socket, or return a partial count for hidden roots.
    pub fn audit_retention(&self, grant: &Grant) -> Result<crate::retention::Report, Error> {
        self.authorize(grant)?;
        let result = crate::retention::audit(&self.catalog, grant);
        self.authorize(grant)?;
        let report = result?;
        if report.releases.keys().any(|id| !self.policy.approved.contains_key(id)) {
            return Err(Error::Forbidden);
        }
        Ok(report)
    }

    /// Confirm the installed worker can enter isolation, decode the wire
    /// protocol and read the current release before reporting readiness.
    pub fn check_worker(&self)->Result<(),Error>{
        let grant=self.catalog.connect("readiness".into()).map_err(failure)?;
        let rights=BTreeSet::from([Permission::Read]);
        let run=Running{
            host:self,grant:&grant,epoch:0,scope:Scope{workspace:&self.policy.workspace,permissions:&rights},
            authorization:"",client:Client(0),stop:&Stop::default(),deadline:Instant::now()+DEADLINE,
            frame:crate::protocol::MAX_FRAME as usize,
        };
        self.authorize(&grant)?;
        let request=Request{id:"ready".into(),op:"context".into(),args:json!({})};
        let result=run.process(&mut State::default(),request)?;
        self.authorize(&grant)?;
        self.catalog.revoke(&grant).map_err(failure)?;
        if result["workspace"]!=self.policy.workspace||result["rule_version"]!=RULES||
            result["release"].as_str().is_none_or(|r|!self.policy.approved.contains_key(r)){
            return Err(Error::BadProtocol)
        }
        Ok(())
    }

    fn initial_policy(&self)->Result<(),Error>{
        self.watch.initial(&self.root,&self.policy)
    }

    fn authorize(&self,grant:&Grant)->Result<(),Error>{
        self.authorize_at(grant,0)
    }

    fn authorize_at(&self,grant:&Grant,epoch:u64)->Result<(),Error>{
        // A publication can hold the catalog lock. Recheck the policy after
        // waiting, so a decision taken before that wait cannot authorize output.
        self.catalog.current(grant).map_err(failure)?;
        if self.watch.epoch(&self.root,&self.policy)!=Ok(epoch){
            self.catalog.revoke(grant).map_err(failure)?;
            return Err(Error::Forbidden)
        }
        Ok(())
    }

    #[cfg(unix)]
    pub fn serve_peer(&self,peer:Peer)->Result<(),Error>{
        let uid=peer.uid();
        self.serve_socket(uid,peer.into_stream())
    }

    #[cfg(unix)]
    fn serve_socket(&self,uid:u32,socket:std::os::unix::net::UnixStream)->Result<(),Error>{
        self.serve_connection(uid,Client(u64::from(uid)),move || {
            // Allow the last admitted request to deliver its deadline response
            // before an idle read on the next frame shuts down both directions.
            socket.set_read_timeout(Some(DEADLINE+Duration::from_secs(5))).map_err(|_|Error::Internal)?;
            socket.set_write_timeout(Some(DEADLINE)).map_err(|_|Error::Internal)?;
            let shutdown=socket.try_clone().map_err(|_|Error::Internal)?;
            let input=socket.try_clone().map_err(|_|Error::Internal)?;
            Ok((input,socket,move || {let _=shutdown.shutdown(Shutdown::Both);}))
        })
    }

    // Only OS-authenticated adapters may enter here. Keep the full principal
    // for the grant, independently of the scheduler's numeric quota key.
    // Split after authorization. Closing must wake blocked I/O in both directions.
    fn serve_connection<R,W,C>(
        &self,
        principal:impl std::fmt::Display,
        client:Client,
        split:impl FnOnce()->Result<(R,W,C),Error>,
    )->Result<(),Error>
    where
        R:std::io::Read,
        W:Write+Send,
        C:FnOnce()+Send+'static,
    {
        let authorization=random_token()?;
        let epoch=self.watch.epoch(&self.root,&self.policy)?;
        let grant=self.catalog.connect(format!("read:{}:{}",principal,self.policy.workspace)).map_err(failure)?;
        self.authorize_at(&grant,epoch)?;
        let (input,output,close)=split()?;
        let active=Arc::new(Mutex::new(BTreeMap::<String,Arc<Stop>>::new()));
        let pending=Arc::clone(&active);
        let (mut reader,writer)=transport::accept(input,output,true,move|_|{
            for flag in pending.lock().unwrap().values(){flag.cancel();}
            close();
        })?;
        let frame=writer.frame_limit() as usize;
        let writer=Mutex::new(writer);
        let mut rights=BTreeSet::from([Permission::Read]);
        if self.policy.replay{rights.insert(Permission::Replay);}
        let scope=||Scope{workspace:&self.policy.workspace,permissions:&rights};
        // Keep only IDs in the FIFO. A cancelled waiter can release its
        // payload and admission ticket before an earlier long read finishes.
        let queued=Mutex::new(BTreeMap::<String,(Request,Ticket<'_>)>::new());
        let (send,recv)=mpsc::sync_channel::<(String,Arc<Stop>,Instant)>(2);
        std::thread::scope(|threads| -> Result<(),Error> {
            std::thread::Builder::new().name("triai-read".into()).spawn_scoped(threads,||{
                let requests = recv;
                let mut state=State::default();
                loop {
                    let next = requests.recv_timeout(Duration::from_secs(1));
                    state.prune(&grant);
                    let (id,stop,enqueued) = match next {
                        Ok(next) => next,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let deadline = enqueued + DEADLINE;
                    let run=Running{host:self,grant:&grant,epoch,scope:scope(),authorization:&authorization,client,stop:&stop,deadline,frame};
                    let pending=queued.lock().unwrap().remove(&id);
                    let out=self.admission.acquire(deadline,||run.check()).and_then(|_slot|{
                        let (req,_ticket)=pending.ok_or(Error::Cancelled)?;
                        if let Some(observe) = &self.queue_observer {
                            observe(&req, enqueued.elapsed());
                        }
                        self.authorize_at(&grant,epoch)?;
                        run.process(&mut state,req)
                    });
                    let mut delivery=writer.lock().unwrap();
                    active.lock().unwrap().remove(&id);
                    let access=self.authorize_at(&grant,epoch);
                    let retired=access.is_err();
                    let out=access.and_then(|_|run.check()).and(out);
                    let success=out.is_ok();
                    if delivery.respond(&response(id,out)).is_err(){break}
                    state.finish_cursor(success);
                    if retired {
                        delivery.close();
                        break;
                    }
                }
            }).map_err(|_|Error::Busy)?;
            while let Ok(req)=reader.receive(){
                let id=req.id.clone();
                if let Err(error)=self.authorize_at(&grant,epoch){
                    let _=writer.lock().unwrap().respond(&response(id,Err(error)));
                    break;
                }
                let out=if req.op=="cancel"{
                    req.validate(&scope(),|_,_|false,&self.plan).map(|_|{
                        let tasks=active.lock().unwrap();
                        let target=req.args["request_id"].as_str().unwrap_or_default();
                        let cancelled=tasks.get(target).is_some_and(|flag|flag.cancel());
                        if cancelled {queued.lock().unwrap().remove(target);}
                        json!({"cancelled":cancelled})
                    })
                }else if let Some(ticket)=self.admission.admit(){
                    let stop=Arc::new(Stop::default());
                    active.lock().unwrap().insert(id.clone(),stop.clone());
                    queued.lock().unwrap().insert(id.clone(),(req,ticket));
                    if send.try_send((id.clone(),stop,Instant::now())).is_ok(){continue}
                    queued.lock().unwrap().remove(&id);
                    active.lock().unwrap().remove(&id);
                    Err(Error::Busy)
                }else{Err(Error::Busy)};
                if writer.lock().unwrap().respond(&response(id,out)).is_err(){break}
            }
            drop(reader);
            drop(send);
            Ok(())
        })?;
        self.catalog.revoke(&grant).map_err(failure)
    }
}

#[cfg(unix)]
fn prepare(root:&Path,workspace:&str,worker:&Path)->Result<(Instance,Arc<Service<Policy>>),Error>{
    if !root.is_absolute(){return Err(Error::Forbidden)}
    // Refuse unsupported confinement before creating the lock or socket.
    #[cfg(target_os="macos")]
    crate::reader::require_verified_reader()?;
    let instance=Instance::acquire(root).map_err(|_|Error::Forbidden)?;
    let policy=Policy::read(instance.root(),workspace)?;
    let service=Arc::new(Service::open(&instance,policy.clone(),policy,worker.to_owned())?);
    service.check_worker()?;
    Ok((instance,service))
}

#[cfg(unix)]
fn ready()->Result<(),Error>{
    let mut out=std::io::stdout().lock();
    out.write_all(b"READY\n").and_then(|()|out.flush()).map_err(|_|Error::Internal)
}

/// One listener per private root. Client connections have independent queues,
/// pinned pages and cancellation flags, with a hard cap on concurrent readers.
#[cfg(unix)]
pub fn launch()->Result<(),Error>{
    launch_inner(None,false)
}

#[cfg(target_os="linux")]
mod publisher;

#[cfg(target_os="linux")]
pub fn launch_publisher()->Result<(),Error>{
    publisher::check_pipes()?;
    launch_inner(None,true)
}

/// Only an explicit terminal launch may bind the child to this reader.
#[cfg(target_os="linux")]
pub fn launch_tui(image:&Path)->Result<(),Error>{
    if ["TRIAI_OWNER_PID","TRIAI_POSITION_GRANT","TRIAI_REPOSITORY_SYNC_FD","TRIAI_TUI_FD"]
        .into_iter().any(|key|std::env::var_os(key).is_some()){
        return Err(Error::Forbidden)
    }
    launch_inner(Some(image),false)
}

#[cfg(unix)]
fn launch_inner(terminal:Option<&Path>,publisher_enabled:bool)->Result<(),Error>{
    // Darwin serves only the read socket. Reject inherited private grants
    // before opening the store, even if the corresponding feature was built.
    #[cfg(not(target_os="linux"))]
    if publisher_enabled || terminal.is_some() || ["TRIAI_POSITION_GRANT","TRIAI_REPOSITORY_SYNC_FD","TRIAI_TUI_FD"]
        .into_iter().any(|key|std::env::var_os(key).is_some()){
        return Err(Error::Forbidden)
    }
    let root=PathBuf::from(std::env::var_os("TRIAI_STORE").ok_or(Error::Forbidden)?);
    let workspace=std::env::var("TRIAI_WORKSPACE").map_err(|_|Error::Forbidden)?;
    let worker=std::env::current_exe().map_err(|_|Error::Internal)?.with_file_name("triai-reader");
    let (instance,service)=prepare(&root,&workspace,&worker)?;
    #[cfg(all(target_os="linux",feature="search-text"))]
    let positions=position_pipe::configured(&service.policy)?;
    #[cfg(all(target_os="linux",not(feature="search-text")))]
    if std::env::var_os("TRIAI_POSITION_GRANT").is_some(){return Err(Error::Forbidden)}
    #[cfg(target_os="linux")]
    let mut tui=if let Some(image)=terminal{
        instance.set_nonblocking(true).map_err(|_|Error::Internal)?;
        Some(crate::tui::host::Host::start(instance.root(),&workspace,image)?)
    }else{None};
    service.initial_policy()?;
    ready()?;
    #[cfg(target_os="linux")]
    if publisher_enabled {
        publisher::start(Arc::clone(&service))?;
    }
    #[cfg(all(target_os="linux",feature="search-text"))]
    if let Some(pipe)=positions{pipe.start(Arc::clone(&service))?;}
    let mut workers:Vec<std::thread::JoinHandle<()>>=Vec::new();
    loop{
        #[cfg(target_os="linux")]
        if let Some(host)=&mut tui{
            if host.tick(&service.plan,||service.initial_policy().is_ok())? {
                return Ok(())
            }
        }
        let peer=match instance.accept(){
            Ok(p)=>p,
            #[cfg(target_os="linux")]
            Err(e) if tui.is_some()&&e.kind()==std::io::ErrorKind::WouldBlock=>{
                std::thread::sleep(Duration::from_millis(25));
                continue
            }
            Err(e) if matches!(e.kind(),std::io::ErrorKind::PermissionDenied|std::io::ErrorKind::Interrupted)=>continue,
            Err(_)=>return Err(Error::Internal)
        };
        workers.retain(|w|!w.is_finished());
        if workers.len()>=PEER_LIMIT{continue}
        let host=Arc::clone(&service);
        if let Ok(worker)=std::thread::Builder::new().name("triai-peer".into())
            .spawn(move||{let _=host.serve_peer(peer);}) {workers.push(worker)}
    }
}

#[cfg(all(target_os="linux",feature="repository-sync"))]
pub use installation::{RepositoryService,launch_with_repositories};

#[cfg(all(target_os="linux",feature="repository-sync"))]
mod installation {
    use super::{Error,Instance,Policy,Service,Shutdown,prepare,ready};
    use crate::repository_sync::fleet::{Fleet,Startup};
    use crate::review::persistent::{Rebuild,Submission};
    use std::{
        io::ErrorKind,os::unix::net::UnixStream,path::Path,
        sync::{Arc,Weak,mpsc},thread::{self,JoinHandle},time::Duration,
    };

    struct Reader {
        socket:Weak<UnixStream>,
        worker:JoinHandle<()>,
    }
    enum Command { Activate, Stop }

    // Keep the instance lock through shutdown, including joins of peers still
    // waiting for a handshake. A weak socket must never prolong a closed peer.
    fn listen(instance:&Instance,service:&Arc<Service<Policy>>,stop:mpsc::Receiver<Command>)->Result<(),Error>{
        let mut readers=Vec::<Reader>::new();
        let mut result=loop{
            if !matches!(stop.try_recv(),Err(mpsc::TryRecvError::Empty)){break Ok(())}
            let peer=match instance.accept(){
                Ok(peer)=>peer,
                Err(e) if e.kind()==ErrorKind::WouldBlock=>{
                    if !matches!(stop.recv_timeout(Duration::from_millis(20)),Err(mpsc::RecvTimeoutError::Timeout)){
                        break Ok(())
                    }
                    continue
                }
                Err(e) if matches!(e.kind(),ErrorKind::Interrupted|ErrorKind::PermissionDenied)=>continue,
                Err(_)=>break Err(Error::Internal),
            };
            readers.retain(|r|!r.worker.is_finished());
            if readers.len()>=super::PEER_LIMIT{continue}
            let uid=peer.uid();
            let socket=peer.into_stream();
            let Ok(handle)=socket.try_clone() else{continue};
            let handle=Arc::new(handle);
            let weak=Arc::downgrade(&handle);
            let host=Arc::clone(service);
            let worker=thread::Builder::new().name("triai-peer".into()).spawn(move||{
                let _guard=handle;
                let _=host.serve_socket(uid,socket);
            });
            match worker{
                Ok(worker)=>readers.push(Reader{socket:weak,worker}),
                Err(_)=>continue,
            }
        };
        for reader in &readers{
            if let Some(socket)=reader.socket.upgrade(){let _=socket.shutdown(Shutdown::Both);}
        }
        for reader in readers{
            if reader.worker.join().is_err(){result=Err(Error::Internal)}
        }
        result
    }

    /// A workspace installation owns both the local read endpoint and all its
    /// repository supervisors. The private read policy still grants only the
    /// explicitly approved releases; sync rights confer no new read access.
    #[must_use = "keep the service until the installation shuts down"]
    pub struct RepositoryService{
        commands:mpsc::Sender<Command>,
        listener:Option<JoinHandle<Result<(),Error>>>,
        fleet:Option<Fleet>,
        service:Arc<Service<Policy>>,
        instance:Arc<Instance>,
    }

    impl RepositoryService{
        fn repositories(&mut self)->&mut Fleet{
            self.fleet.as_mut().expect("shutdown consumes the handle")
        }

        /// Management stays in the trusted host, separate from the read socket.
        pub fn refresh(&self)->Result<(),Error>{
            self.fleet.as_ref().ok_or(Error::Internal)?.refresh()
        }
        pub fn repository_running(&self,repository:&str)->bool{
            self.fleet.as_ref().is_some_and(|fleet|fleet.running(repository))
        }
        /// Host-only review outbox. The installation supplies an authenticated
        /// management scope. A running repository alone never grants review access.
        pub fn review_rebuilds(
            &self,repository:&str,scope:&super::Scope<'_>,release:&str,revision:&str,
        )->Result<Vec<(Submission,Rebuild)>,Error>{
            let check=||{
                if !self.running()||!self.repository_running(repository){
                    return Err(Error::Forbidden)
                }
                self.service.initial_policy()
            };
            check()?;
            let grant=self.service.catalog.connect("review-rebuilds".into()).map_err(super::failure)?;
            let jobs=self.service.review_rebuilds(&grant,scope,release,revision)?;
            check()?;
            Ok(jobs)
        }
        /// The trusted installation chooses an existing repository. The
        /// separate tui.json must authorize that repository and CLI image.
        /// Returning from this session leaves every sync worker in the fleet.
        pub fn run_tui(&mut self,repository:&str,image:&Path)->Result<(),Error>{
            let terminal=self.repositories().terminal(repository)?;
            let service=&self.service;
            let workspace=&service.policy.workspace;
            let live=||self.running()&&service.initial_policy().is_ok();
            if !live(){return Err(Error::Forbidden)}
            let mut host=crate::tui::host::Host::managed(&service.root,workspace,image,terminal)?;
            while !host.tick(&service.plan,live)?{
                thread::sleep(Duration::from_millis(25));
            }
            Ok(())
        }
        pub fn open_desktop(&mut self,repository:&str,image:&Path)->Result<(),Error>{
            if !self.running(){return Err(Error::Internal)}
            self.fleet.as_mut().ok_or(Error::Internal)?.open_desktop_for(repository,image,Some(&self.instance))
        }
        /// Separate opt-in for workspace release summaries. Neither an archive
        /// grant nor the ability to sync a repository implies history access.
        pub fn open_desktop_with_publications(&mut self,repository:&str,image:&Path)->Result<(),Error>{
            if !self.running(){return Err(Error::Internal)}
            if !self.repository_running(repository){return Err(Error::Forbidden)}
            let directory=super::directory::authorized(Arc::clone(&self.service),repository)?;
            let fleet=self.fleet.as_mut().ok_or(Error::Internal)?;
            let permits=fleet.call_permits(repository)?;
            let source=super::call_source::authorized(Arc::clone(&self.service),repository,permits)?;
            let read=super::publications::bind(Arc::clone(&self.service),permits)?;
            fleet.open_desktop_with_publications(repository,image,&self.instance,read,directory,source)
        }
        /// A release can span several repositories. The trusted installation
        /// must select the exact R18 tuples approved for this repository.
        pub fn open_desktop_with_source(&mut self,repository:&str,image:&Path,release:&str,
            approved:std::collections::BTreeSet<[String;3]>)->Result<(),Error>{
            if !self.running(){return Err(Error::Internal)}
            if !self.repository_running(repository){return Err(Error::Forbidden)}
            let source=super::call_source::bind(Arc::clone(&self.service),repository,release,approved)?;
            self.fleet.as_mut().ok_or(Error::Internal)?
                .open_desktop_with_source(repository,image,&self.instance,source)
        }
        /// Only the installation may select a publication, root and commit.
        /// Directory navigation grants no access to source bytes or replay.
        pub fn open_desktop_with_directory(&mut self,repository:&str,image:&Path,release:&str,
            publication:triai_core::workspace::snapshot::Publication,commit:&str,
            source:Option<std::collections::BTreeSet<[String;3]>>)->Result<(),Error>{
            if !self.running(){return Err(Error::Internal)}
            if !self.repository_running(repository){return Err(Error::Forbidden)}
            let directory=super::directory::bind(Arc::clone(&self.service),repository,release,publication,commit)?;
            let source=source.map(|approved|super::call_source::bind(
                Arc::clone(&self.service),repository,release,approved)).transpose()?;
            self.fleet.as_mut().ok_or(Error::Internal)?
                .open_desktop_with_directory(repository,image,&self.instance,source,directory)
        }
        pub fn desktop_pid(&self,repository:&str)->Result<u32,Error>{
            if !self.running(){return Err(Error::Internal)}
            self.fleet.as_ref().ok_or(Error::Internal)?.desktop_pid(repository)
        }
        pub fn desktop_read_coverage(&self,repository:&str)->Result<serde_json::Value,Error>{
            if !self.running(){return Err(Error::Internal)}
            self.fleet.as_ref().ok_or(Error::Internal)?.desktop_read_coverage(repository)
        }
        pub fn close_desktop(&mut self,repository:&str)->Result<(),Error>{
            self.repositories().close_desktop(repository)
        }
        pub fn wait_desktop(&mut self,repository:&str,timeout:Duration)->Result<std::process::ExitStatus,Error>{
            self.repositories().wait_desktop(repository,timeout)
        }

        pub fn running(&self)->bool{
            self.listener.as_ref().is_some_and(|worker|!worker.is_finished())
        }

        fn stop(&mut self)->Result<(),Error>{
            let _=self.commands.send(Command::Stop);
            let sync=self.fleet.take().map_or(Ok(()),Fleet::shutdown);
            let reads=self.listener.take().map_or(Ok(()),|worker|worker.join().unwrap_or(Err(Error::Internal)));
            sync.and(reads)
        }
        pub fn shutdown(mut self)->Result<(),Error>{self.stop()}
    }
    impl Drop for RepositoryService{
        fn drop(&mut self){let _=self.stop();}
    }

    /// The installation supplies an approved reader executable and pre-bound
    /// repository resources. No environment variable enables synchronization.
    pub fn launch_with_repositories(
        root:&Path,workspace:&str,reader:&Path,entries:Vec<Startup>,
    )->Result<RepositoryService,Error>{
        if entries.is_empty(){return Err(Error::BadQuery)}
        let (instance,service)=prepare(root,workspace,reader)?;
        instance.set_nonblocking(true).map_err(|_|Error::Internal)?;
        let instance=Arc::new(instance);
        // Bind the window to the same policy epoch as its private readers.
        // Advancing the catalog head does not change this authorization.
        let authority=Arc::downgrade(&service);
        let fleet=Fleet::start_checked(instance.root(),workspace,entries,Some(Arc::new(move||
            authority.upgrade().ok_or(Error::Forbidden)?.initial_policy()
        )))?;
        let endpoint=Arc::clone(&instance);
        let (commands,requests)=mpsc::channel();
        let serving=Arc::clone(&service);
        let listener=thread::Builder::new().name("triai-listener".into()).spawn(move||{
            if !matches!(requests.recv(),Ok(Command::Activate)){return Ok(())}
            listen(&endpoint,&serving,requests)
        }).map_err(|_|Error::Internal)?;
        let host=RepositoryService{commands,listener:Some(listener),fleet:Some(fleet),service,instance};
        host.refresh()?;
        host.service.initial_policy()?;
        ready()?;
        host.commands.send(Command::Activate).map_err(|_|Error::Internal)?;
        Ok(host)
    }
}
