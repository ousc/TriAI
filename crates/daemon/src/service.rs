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

#[cfg(feature="search-text")]
pub mod text;
#[cfg(feature="repository-sync")]
mod source_index;
#[cfg(feature="search-text")]
pub mod position_source;
#[cfg(feature="search-text")]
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
    #[cfg(feature="search-text")]
    #[serde(default)]
    text_search:Vec<text::Selection>,
}

fn digest(package:&Package)->Result<String,Error>{
    Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(package).map_err(|_|Error::BadPackage)?)))
}
impl Policy {
    pub fn read(root:&Path,workspace:&str)->Result<Self,Error>{
        Self::stamped(root,workspace,false).map(|(value,_)|value)
    }
    fn stamped(root:&Path,workspace:&str,terminal:bool)->Result<(Self,Stamp),Error>{
        let (bytes,stamp)=private_stamped(&root.join("policy.json"))?;
        let value:Self=serde_json::from_slice(&bytes).map_err(|_|Error::Forbidden)?;
        if workspace.trim().is_empty()||workspace!=value.workspace{
            return Err(Error::Forbidden)
        }
        if value.approved.is_empty() {
            // Only a managed Linux terminal may attach before the first
            // readable package. An empty allowlist grants no read authority.
            if !cfg!(all(target_os="linux",feature="repository-sync")) || !terminal
                || value.replay || bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{')
                || !matches!(root.join("initial.json").symlink_metadata(),
                    Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err(Error::Forbidden)
            }
            #[cfg(feature="search-text")]
            if !value.text_search.is_empty(){return Err(Error::Forbidden)}
        }
        #[cfg(feature="search-text")]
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
// Owned by the desktop, outside the repository and client protocol.
// Absence keeps unattended and pre-existing installations isolated.
fn local_consent(root: &Path, workspace: &str) -> Result<Option<Stamp>, Error> {
    let path = root.join("query-mode");
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_file() && meta.len() <= 4096 => (),
        _ => return Err(Error::Forbidden),
    }
    let (bytes, stamp) = private_stamped(&path)?;
    if bytes == format!("local\n{workspace}\n").as_bytes() {
        Ok(Some(stamp))
    } else if bytes == format!("isolated\n{workspace}\n").as_bytes() {
        Ok(None)
    } else {
        Err(Error::Forbidden)
    }
}

struct PolicyWatch(Mutex<(u64,Option<Stamp>)>, Option<Stamp>);
impl PolicyWatch {
    fn epoch(&self,root:&Path,policy:&Policy)->Result<u64,Error>{
        let mut state=self.0.lock().map_err(|_|Error::Forbidden)?;
        let stamp=match Policy::stamped(root,&policy.workspace,policy.approved.is_empty()){
            Ok((actual,stamp)) if &actual==policy && self.1.is_none_or(|consent|
                matches!(local_consent(root, &policy.workspace), Ok(Some(now)) if now == consent)) => stamp,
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
    #[cfg(all(target_os="linux",feature="repository-sync",feature="search-text"))]
    fn desktop_index(&self,_workspace:&str,_release:&str)->Option<text::DesktopIndex<'_>>{None}
    fn text_ready(&self,_workspace:&str,_release:&str)->bool{false}
    fn search(&self,package:&Package,scope:&Scope<'_>,request:&Request,authorization:&str)->Result<Value,Error>;
}

type QueueObserver = Arc<dyn Fn(&Request, Duration) + Send + Sync>;

/// Host-injected catalog, verifier and installed sibling worker.
pub struct Service<V>{
    #[cfg(feature="repository-sync")]
    source_calls:source_index::Cache,
    #[cfg(feature="repository-sync")]
    initial_documents:Option<source_index::Documents>,
    #[cfg(feature="repository-sync")]
    routes:std::sync::OnceLock<crate::repository_sync::fleet::Routes>,
    #[cfg(feature="repository-sync")]
    installed_sync:std::sync::OnceLock<()>,
    pub catalog:Native<V>,
    root:PathBuf,
    policy:Policy,
    watch:Arc<PolicyWatch>,
    worker:PathBuf,
    plan:Plan,
    search:Option<Arc<dyn SearchProvider>>,
    queue_observer:Option<QueueObserver>,
    membership:Shared,
    membership_stats:triai_core::incremental::reuse::ReuseStats,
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
// One answer on one authenticated socket. No old read lease, row, object,
// honey handle or cursor is retained. Replay always projects the new package.
struct Membership {
    owner: triai_core::session::Binding,
    release: String,
    context: [u8; 32],
    inputs: [u8; 32],
    member: bool,
}

#[cfg(feature="repository-sync")]
use crate::repository_sync::fleet::Route;
#[cfg(feature="repository-sync")]
struct BranchRead {
    approval: Option<(String,Stamp)>,
    route: Route,
    grant: Grant,
    state: Box<State>,
}
#[cfg(feature="repository-sync")]
impl Drop for BranchRead {
    fn drop(&mut self){let _=self.route.store.revoke(&self.grant);}
}
#[derive(Default)]
struct State{
    #[cfg(feature="repository-sync")]
    branches:BTreeMap<String,BranchRead>,
    #[cfg(feature="repository-sync")]
    delivering:Option<String>,
    membership: Option<Membership>,
    pending_membership: Option<Membership>,
    positions:BTreeMap<String,Position>,
    subjects:BTreeMap<String,Subject>,
    export:Option<ReplaySession>,
    // Only this connection's worker can mint a continuation. Never use a
    // provider's response fields to decide which other cursor to invalidate.
    provisional_cursor: Option<String>,
}
impl State{
    fn finish_cursor(&mut self, delivered: bool) {
        #[cfg(feature="repository-sync")]
        if let Some(id)=self.delivering.take(){
            if let Some(branch)=self.branches.get_mut(&id){branch.state.finish_cursor(delivered);}
            return;
        }
        if let Some(answer) = self.pending_membership.take() {
            if delivered { self.membership = Some(answer); }
        }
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
        #[cfg(feature="repository-sync")]
        self.branches.retain(|_,b|{
            b.state.prune(&b.grant);
            b.route.authorize().is_ok()
        });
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
    #[cfg(feature="repository-sync")]
    routed:Option<(&'a Route,&'a Grant,&'a Option<(String,Stamp)>)>,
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
    fn approved_digest(&self,id:&str)->Option<&String>{
        #[cfg(feature="repository-sync")]
        if let Some((route,_,approval))=self.routed{
            if route.release!=id{return None}
            if let Some((hash,_))=approval{return Some(hash)}
        }
        self.host.policy.approved.get(id)
    }
    fn allows_package(&self,p:&Package)->bool{
        self.approved_digest(&p.release).is_some_and(|hash|digest(p).as_ref()==Ok(hash))
    }
    fn read(&self,lease:&ReadLease)->catalog::Result<Package>{
        #[cfg(feature="repository-sync")]
        if let Some((route,_,_))=self.routed{return route.store.read(self.grant,lease)}
        self.host.catalog.read(self.grant,lease)
    }
    fn authorize(&self)->Result<(),Error>{
        #[cfg(feature="repository-sync")]
        if let Some((route,parent,approval))=self.routed{
            self.host.authorize_at(parent,self.epoch)?;
            return self.host.check_branch(route,approval)
        }
        self.host.authorize_at(self.grant,self.epoch)
    }
    fn check(&self)->Result<(),Error>{
        self.host.watch.active(self.epoch)?;
        self.stop.check(self.deadline)
    }
    fn dispatch(&self, job: Job<'_>, check: impl Fn() -> Result<(),Error>) -> Result<Reply,Error> {
        if self.host.watch.1.is_some() {
            job.run_local(self.grant, || {
                check()?;
                self.authorize()
            })
        } else {
            job.run_checked(&self.host.worker, self.grant, check)
        }
    }
    fn execute(&self,lease:&ReadLease,op:Operation)->Result<Reply,Error>{
        self.check()?;
        let job=Job::prepare_with_read(self.grant,lease,&self.scope,op,BUDGET,
            |p|self.allows_package(p),||self.read(lease))?;
        self.dispatch(job, ||self.check())
    }

    fn membership(&self, state:&mut State, lease:&ReadLease, req:Request)->Result<Value,Error>{
        let revision = lease.revision(self.grant).map_err(failure)?;
        // Preserve every query and access parameter except the published
        // revision. The worker compares the actual domain, plan and read set.
        let mut args = req.args.clone();
        args.as_object_mut().ok_or(Error::BadQuery)?.remove("release");
        let mut hash = Sha256::new();
        serde_json::to_writer(&mut hash, &(
            self.client.0, self.epoch, self.scope.workspace, self.scope.permissions,
            &revision.rules, self.frame, BUDGET, &req.op, &args,
        )).map_err(|_|Error::BadQuery)?;
        let context: [u8;32] = hash.finalize().into();
        let mut receipt = None;
        // IDs belong to transports and are deliberately excluded. The
        // service instance owns the immutable plan, worker and grant policy.
        let key = QueryKey {
            canonical: serde_json::to_string(&(
                self.client.0, self.epoch, self.scope.workspace, self.scope.permissions,
                &revision.id, self.approved_digest(&revision.id), &revision.rules, &revision.target.fingerprint,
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
            let mut previous = None;
            let job=Job::prepare_with_read(self.grant,lease,&self.scope,
                Operation::Wire{request:req,after:None},BUDGET,|p|{
                    if !self.allows_package(p) { return false; }
                    previous = state.membership.as_ref().filter(|old|
                        old.owner.check(self.grant).is_ok() && old.context == context
                        && p.parent.as_ref() == Some(&old.release)
                        && self.host.policy.approved.contains_key(&old.release)
                    ).map(|old| (old.inputs, old.member));
                    true
                },||self.read(lease))?.compare_membership(previous.map(|(inputs,_)| inputs));
            let Reply::Wire{value,next:None,issued}=self.dispatch(job, ||{
                    self.host.watch.active(self.epoch)?;
                    worker.check()
                }
            )? else{return Err(Error::BadFrame)};
            if !issued.is_empty() || value["workspace"]!=self.scope.workspace
                || value["release"]!=revision.id || value["result"]["op"]!="ask" {
                return Err(Error::BadFrame)
            }
            let result = &value["result"];
            let inputs: [u8;32] = serde_json::from_value(result["inputs"].clone())
                .map_err(|_|Error::BadFrame)?;
            let (answer, reused) = match result.get("member") {
                Some(Value::Bool(member)) => (*member, false),
                Some(Value::Null) => {
                    let (_, member) = previous.filter(|(old,_)| *old == inputs)
                        .ok_or(Error::BadFrame)?;
                    (member, true)
                }
                _ => return Err(Error::BadFrame),
            };
            receipt = Some((inputs, reused));
            Ok(answer)
        })?;
        self.authorize()?;
        lease.revision(self.grant).map_err(failure)?;
        self.check()?;
        if let Some((inputs, reused)) = receipt {
            let stats = &self.host.membership_stats;
            let counter = if reused { &stats.refreshed } else { &stats.recomputed };
            counter.fetch_add(1, Ordering::Relaxed);
            state.pending_membership = Some(Membership {
                owner: self.grant.binding(), context, inputs, member,
                release: revision.id.clone(),
            });
        }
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
        let mut out=match replay.export.page(&self.scope,release,&id,internal) {
            // Export checks the release and subject before advancing. A
            // mismatched request must not consume another query's cursor.
            Err(Error::BadCursor) if cursor.is_some() => {
                state.export=Some(replay);
                return Err(Error::BadCursor);
            }
            result=>result?,
        };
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
        if self.host.policy.approved.is_empty() {
            // Management-only startup cannot transition into a reader. A
            // later publication needs a fresh approved policy and startup.
            if req.op!="context"{return Err(Error::Forbidden)}
            req.validate(&self.scope,|_,_|false,&self.host.plan)?;
            return Err(Error::NoRelease)
        }
        if !matches!(req.op.as_str(),"context"|"search"|"references"|"trace"|"calls"|"impact"|"query"|"explain"){
            return Err(Error::Forbidden)
        }
        let selector=match req.args.get("release"){
            Some(Value::String(id))=>Some(id.as_str()),
            None if req.op=="context"=>None,
            _=>return Err(Error::BadQuery),
        };
        #[cfg(feature="repository-sync")]
        if let Some(routes)=self.host.routes.get().filter(|_| {
            // The installed application's context stays pinned to its own
            // catalog. A branch query always names an approved release.
            selector.is_some() || self.host.installed_sync.get().is_none()
        }){
            if let Some(route)=routes.resolve(selector)?{
                let release=route.release.clone();
                let approval=self.host.branch_approval(&release)?;
                if selector.is_some_and(|id|id!=release) {return Err(Error::NoRelease)}
                route.authorize()?;
                if !state.branches.contains_key(&release){
                    if state.branches.len()>=32 {
                        let vacant=state.branches.iter().find(|(_,b)|b.state.positions.is_empty()
                            && b.state.export.is_none() && b.state.subjects.is_empty())
                            .map(|(k,_)|k.clone()).ok_or(Error::Busy)?;
                        state.branches.remove(&vacant);
                    }
                    let grant=route.store.connect(format!("branch:{}:{}",self.client.0,self.scope.workspace))
                        .map_err(failure)?;
                    state.branches.insert(release.clone(),BranchRead{
                        approval,route:route.clone(),grant,state:Box::default(),
                    });
                }
                let branch=state.branches.get_mut(&release).ok_or(Error::Internal)?;
                self.host.check_branch(&route,&branch.approval)?;
                if !branch.route.same(&route){return Err(Error::StaleParent)}
                let pin=route.store.pin(&branch.grant,&release,RULES,Instant::now()+TTL).map_err(failure)?;
                let revision=pin.revision(&branch.grant).map_err(failure)?;
                if revision.id!=release || revision.target.fingerprint!=route.fingerprint
                    || !routes.resolve(selector)?.is_some_and(|r|r.same(&route)){
                    return Err(Error::StaleParent)
                }
                let run=Running{
                    routed:Some((&route,self.grant,&branch.approval)),host:self.host,grant:&branch.grant,epoch:self.epoch,
                    scope:Scope{workspace:self.scope.workspace,permissions:self.scope.permissions},
                    authorization:self.authorization,client:self.client,stop:self.stop,
                    deadline:self.deadline,frame:self.frame,
                };
                state.delivering=Some(release.clone());
                let out=run.process_pin(&mut branch.state,req,release,pin)?;
                run.authorize()?;
                return Ok(out)
            }
            if selector.is_some_and(|id|state.branches.contains_key(id)){return Err(Error::NoRelease)}
        }
        let release=match selector{
            Some(id)=>id.to_owned(),
            None=>store.current(self.grant).map_err(failure)?.ok_or(Error::NoRelease)?,
        };
        if !self.host.policy.approved.contains_key(&release){return Err(Error::NoRelease)}
        let pin=store.pin(self.grant,&release,RULES,Instant::now()+TTL).map_err(failure)?;
        self.process_pin(state,req,release,pin)
    }
    fn process_pin(&self,state:&mut State,req:Request,release:String,pin:ReadLease)->Result<Value,Error>{
        req.validate(&self.scope,|_,r|r==release,&self.host.plan)?;
        // Search, pagination, honey and issued handles require independent
        // connection state. Only the validated boolean operation is shareable.
        if req.op=="query" && req.args["request"]["op"]=="ask" {
            return self.membership(state,&pin,req);
        }
        if let ("search",Some(provider))=(req.op.as_str(),&self.host.search){
            if req.args.get("cursor").is_some(){return Err(Error::BadCursor)}
            let mut package=self.read(&pin).map_err(failure)?;
            if package.release!=release||package.schema!=RULES||!self.allows_package(&package){
                return Err(Error::Forbidden)
            }
            package.objects.clear();
            package.sources.clear();
            package.approvals.clear();
            self.authorize()?;
            self.check()?;
            let result=provider.search(&package,&self.scope,&req,self.authorization)?;
            self.authorize()?;
            self.check()?;
            pin.revision(self.grant).map_err(failure)?;
            if result["workspace"]!=self.scope.workspace||result["release"]!=release{
                return Err(Error::NoRelease)
            }
            return Ok(result)
        }
        if req.op=="explain"{return self.explain(state,&req,&release,pin)}
        let entity_page=matches!(req.op.as_str(),"references"|"calls"|"trace"|"impact");
        let mut key=req.args.clone();
        let page=if entity_page{Some(&mut key)}else{key.get_mut("request")};
        let supplied=page.and_then(Value::as_object_mut).and_then(|obj|obj.remove("cursor"))
            .and_then(|token|token.as_str().map(str::to_owned));
        let key=json!([req.op,key]);
        let (lease,after)=if let Some(token)=supplied{
            if state.positions.get(&token).is_none_or(|p|p.key!=key){return Err(Error::BadCursor)}
            let pos=state.positions.remove(&token).ok_or(Error::BadCursor)?;
            (pos.lease,Some(pos.after))
        }else{(pin,None)};
        let reply=if req.op=="query" && matches!(req.args["request"]["op"].as_str(),Some("source_symbols"|"document_relations")) {
            #[cfg(feature="repository-sync")]
            { self.source_page(&lease,&req,after.as_deref())? }
            #[cfg(not(feature="repository-sync"))]
            { return Err(Error::IndexNotReady); }
        }else{
            self.execute(&lease,Operation::Wire{request:req,after})?
        };
        let Reply::Wire{mut value,next,issued}=reply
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
            if entity_page { value["next_cursor"]=json!(token); }
            else { value["result"]["next_cursor"]=json!(token); }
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
    // Separate host consent, scoped to one immutable package. A writable
    // repository and its registry cannot grant access to query clients.
    #[cfg(feature="repository-sync")]
    fn branch_approval(&self, release:&str)->Result<Option<(String,Stamp)>,Error>{
        if self.policy.approved.contains_key(release){return Ok(None)}
        let hex=|v:&str|v.len()==64 && v.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'));
        if self.installed_sync.get().is_none() || !release.strip_prefix("sync-").is_some_and(hex){
            return Err(Error::NoRelease)
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Approval {workspace:String,release:String,sha256:String}
        let (bytes,stamp)=private_stamped(&self.root.join(format!("read-{release}.json")))
            .map_err(|_|Error::NoRelease)?;
        let a:Approval=serde_json::from_slice(&bytes).map_err(|_|Error::NoRelease)?;
        if a.workspace!=self.policy.workspace || a.release!=release || !hex(&a.sha256){
            return Err(Error::NoRelease)
        }
        Ok(Some((a.sha256,stamp)))
    }
    #[cfg(feature="repository-sync")]
    fn check_branch(&self,route:&Route,approval:&Option<(String,Stamp)>)->Result<(),Error>{
        route.authorize()?;
        if &self.branch_approval(&route.release)?!=approval{return Err(Error::Forbidden)}
        Ok(())
    }

    #[cfg(feature="repository-sync")]
    fn installed_repositories(self: &Arc<Self>)
        -> Result<Option<(
            Option<crate::repository_sync::installed::control::Control>,
            crate::repository_sync::fleet::Fleet,
        )>, Error>
    where V: 'static {
        use crate::repository_sync::installed::control;
        let entries = crate::repository_sync::installed::entries(&self.root, &self.policy.workspace)?;
        if entries.is_empty() { return Ok(None); }
        self.installed_sync.set(()).map_err(|_| Error::Busy)?;
        let fleet = self.start_repositories(entries)?;
        let host = Arc::downgrade(self);
        let live = Arc::new(move || host.upgrade().ok_or(Error::Forbidden)?.initial_policy());
        let channel = control::serve(&self.root, &self.policy.workspace, &fleet, live)?;
        // Tuple drop order stops the receiver before revoking its routes.
        Ok(Some((channel, fleet)))
    }

    /// Bind an explicitly provisioned set of branch workers to this service.
    /// The caller retains the fleet. Its shutdown revokes every route.
    #[cfg(feature="repository-sync")]
    pub fn start_repositories(
        self: &Arc<Self>, entries: Vec<crate::repository_sync::fleet::Startup>,
    ) -> Result<crate::repository_sync::fleet::Fleet, Error> {
        use crate::repository_sync::fleet::Fleet;
        self.initial_policy()?;
        if self.routes.get().is_some() { return Err(Error::Busy); }
        let fleet = Fleet::start(&self.root, &self.policy.workspace, entries)?;
        self.initial_policy()?;
        self.routes.set(fleet.routes()).map_err(|_|Error::Busy)?;
        Ok(fleet)
    }

    pub fn open(instance:&Instance,policy:Policy,verifier:V,worker:PathBuf)->Result<Self,Error>{
        Self::open_inner(instance,policy,verifier,worker,false)
    }

    fn open_inner(instance:&Instance,policy:Policy,verifier:V,worker:PathBuf,terminal:bool)->Result<Self,Error>{
        let root=instance.root().to_owned();
        let (observed,stamp)=Policy::stamped(&root,&policy.workspace,terminal)?;
        let consent = local_consent(&root, &policy.workspace)?;
        if observed != policy || (consent.is_none() && (!worker.is_absolute() || !worker.is_file())) {
            return Err(Error::Forbidden)
        }
        let watch=Arc::new(PolicyWatch(Mutex::new((0,Some(stamp))), consent));
        #[cfg(unix)]
        let objects=host::prepare_root(&root,&policy.workspace)?;
        #[cfg(windows)]
        let (objects,root_guard)=host::prepare_root(&root,&policy.workspace)?;
        let config=lbug::SystemConfig::default()
            .max_num_threads(2).max_db_size(1<<34)
            .throw_on_wal_replay_failure(true);
        #[cfg(windows)]
        let config=config.read_only(true);
        let db=lbug::Database::new(root.join("catalog.lbug"),config).map_err(|_|Error::Internal)?;
        let archive=Archive::open(objects).map_err(|_|Error::Internal)?;
        #[cfg(unix)]
        let (store,head)=Native::open_with_head(db,archive,verifier).map_err(failure)?;
        #[cfg(windows)]
        let (store,head)=Native::open_existing_with_head(db,archive,verifier).map_err(failure)?;
        let grant=store.connect("bootstrap".into()).map_err(failure)?;
        let current=store.current(&grant).map_err(failure)?;
        #[cfg(feature="repository-sync")]
        let mut initial_documents=None;
        if head.as_ref().map(|p|&p.release)!=current.as_ref(){return Err(Error::Forbidden)}
        if policy.approved.is_empty() {
            if current.is_some(){return Err(Error::Forbidden)}
        } else {
            // The opening replay has verified every archive and physical
            // partition. Fresh publication also restores the staged archive
            // and compares it with both the candidate and the stored rows.
            // Reuse only that immutable bootstrap result, never a live cache.
            let package=if let Some(p)=head{
                if !policy.allows(&p){return Err(Error::Forbidden)}
                p
            }else{
                #[cfg(windows)]
                return Err(Error::Forbidden);
                #[cfg(unix)]
                {
                    let (input,_)=private_stamped(&root.join("initial.json"))?;
                    let p=Package::parse(&input).map_err(|_|Error::BadPackage)?;
                    let fingerprint=digest(&p)?;
                    if policy.approved.get(&p.release)!=Some(&fingerprint){return Err(Error::Forbidden)}
                    let target=Target{generation:1,fingerprint};
                    store.observe(target.clone()).map_err(failure)?;
                    let staged=store.stage(&grant,&input,target,RULES).map_err(failure)?;
                    if staged.package!=p{return Err(Error::BadPackage)}
                    store.publish_checked(&grant,staged,||watch.initial(&root,&policy)
                        .map_err(|_|catalog::Error::Denied)).map_err(failure)?;
                    p
                }
            };
            let current=store.current(&grant).map_err(failure)?.ok_or(Error::NoRelease)?;
            let lease=store.pin(&grant,&current,RULES,Instant::now()+TTL).map_err(failure)?;
            let rev=lease.revision(&grant).map_err(failure)?;
            if package.release!=rev.id{return Err(Error::Forbidden)}
            #[cfg(feature="repository-sync")]
            if package.schema==RULES {
                initial_documents=source_index::Documents::approved(
                    &package,rev.target.generation,&rev.target.fingerprint,
                    policy.approved.get(&rev.id).ok_or(Error::Forbidden)?);
            }
        }
        store.revoke(&grant).map_err(failure)?;
        let quota=Quota{queued:1,running:READ_LIMIT,parallelism:READ_LIMIT,
            bytes:READ_LIMIT*crate::protocol::MAX_FRAME as usize};
        let membership=Shared::new(Scheduler::new(Limits{global:quota,per_client:quota})?);
        let service=Self{
            #[cfg(feature="repository-sync")]
            source_calls:Default::default(),
            #[cfg(feature="repository-sync")]
            initial_documents,
            #[cfg(feature="repository-sync")]
            routes:std::sync::OnceLock::new(),
            #[cfg(feature="repository-sync")]
            installed_sync:std::sync::OnceLock::new(),
            root,policy,watch,worker,catalog:store,plan:Plan::embedded().map_err(|_|Error::Internal)?,
            search:None,queue_observer:None,membership,admission:Admission::default(),
            membership_stats:Default::default(),
            #[cfg(windows)]
            _root_guard:root_guard,
        };
        #[cfg(feature="search-text")]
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

    /// Completed isolated asks (full evaluations, equal-input reuses).
    /// Waiters sharing an in-flight computation do not count as new jobs.
    pub fn membership_counts(&self) -> (u64, u64) {
        (self.membership_stats.recomputed.load(Ordering::Relaxed),
         self.membership_stats.refreshed.load(Ordering::Relaxed))
    }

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

    /// Read the current release through the selected query mode before READY.
    pub fn check_worker(&self)->Result<(),Error>{
        let grant=self.catalog.connect("readiness".into()).map_err(failure)?;
        let rights=BTreeSet::from([Permission::Read]);
        let run=Running{
            #[cfg(feature="repository-sync")]
            routed:None,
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
                    let run=Running{
                        #[cfg(feature="repository-sync")]
                        routed:None,
                        host:self,grant:&grant,epoch,scope:scope(),authorization:&authorization,client,stop:&stop,deadline,frame};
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
                    #[cfg(feature="repository-sync")]
                    let access=access.and_then(|_|match &state.delivering {
                        Some(id)=>state.branches.get(id).ok_or(Error::Forbidden)
                            .and_then(|b|self.check_branch(&b.route,&b.approval)),
                        None=>Ok(()),
                    });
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
    prepare_inner(root,workspace,worker,false)
}

#[cfg(unix)]
fn prepare_inner(root:&Path,workspace:&str,worker:&Path,terminal:bool)->Result<(Instance,Arc<Service<Policy>>),Error>{
    if !root.is_absolute(){return Err(Error::Forbidden)}
    let instance=Instance::acquire(root).map_err(|_|Error::Forbidden)?;
    let (policy,stamp)=Policy::stamped(instance.root(),workspace,terminal)?;
    let service=Arc::new(Service::open_inner(&instance,policy.clone(),policy,worker.to_owned(),terminal)?);
    if service.policy.approved.is_empty() {
        // There is no reader in this mode. Recheck identity before the
        // management supervisor can accept work and on every later probe.
        let (current,observed)=Policy::stamped(instance.root(),workspace,terminal)?;
        if !terminal || current!=service.policy || stamp!=observed{return Err(Error::Forbidden)}
        service.initial_policy()?;
    } else {
        service.check_worker()?;
    }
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
    // Excerpt access has its own parent-bound channel.
    #[cfg(not(target_os="linux"))]
    if publisher_enabled || terminal.is_some() || ["TRIAI_REPOSITORY_SYNC_FD","TRIAI_TUI_FD"]
        .into_iter().any(|key|std::env::var_os(key).is_some()){
        return Err(Error::Forbidden)
    }
    let root=PathBuf::from(std::env::var_os("TRIAI_STORE").ok_or(Error::Forbidden)?);
    let workspace=std::env::var("TRIAI_WORKSPACE").map_err(|_|Error::Forbidden)?;
    let worker=std::env::current_exe().map_err(|_|Error::Internal)?.with_file_name("triai-reader");
    let (instance,service)=prepare(&root,&workspace,&worker)?;
    #[cfg(feature="repository-sync")]
    let _fleet = if terminal.is_none() && !publisher_enabled {
        service.installed_repositories()?
    } else { None };
    #[cfg(feature="search-text")]
    let positions=position_pipe::configured(&service.policy)?;
    #[cfg(not(feature="search-text"))]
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
    #[cfg(feature="search-text")]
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
pub(crate) use installation::launch_terminal_repositories;

#[cfg(all(target_os="linux",feature="repository-sync"))]
mod installation {
    use super::{Error,Instance,Policy,Service,Shutdown,prepare_inner,ready};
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
            self.open_authorized_window(repository,image,None)
        }
        pub(crate) fn open_authorized_window(&mut self,repository:&str,image:&Path,
            bindings:Option<crate::repository_sync::port::editor::Grant>)->Result<(),Error>{
            if !self.running(){return Err(Error::Internal)}
            if !self.repository_running(repository){return Err(Error::Forbidden)}
            let directory=super::directory::authorized(Arc::clone(&self.service),repository)?;
            let fleet=self.fleet.as_mut().ok_or(Error::Internal)?;
            let permits=fleet.call_permits(repository)?;
            let source=super::call_source::authorized(Arc::clone(&self.service),repository,permits)?;
            let read=super::publications::bind(Arc::clone(&self.service),permits,repository)?;
            fleet.open_desktop_with_publications(repository,image,&self.instance,read,(directory,source),bindings)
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
        launch_repositories(root,workspace,reader,entries,false)
    }

    pub(crate) fn launch_terminal_repositories(
        root:&Path,workspace:&str,reader:&Path,entries:Vec<Startup>,
    )->Result<RepositoryService,Error>{
        launch_repositories(root,workspace,reader,entries,true)
    }

    fn launch_repositories(
        root:&Path,workspace:&str,reader:&Path,entries:Vec<Startup>,terminal:bool,
    )->Result<RepositoryService,Error>{
        if entries.is_empty(){return Err(Error::BadQuery)}
        let (instance,service)=prepare_inner(root,workspace,reader,terminal)?;
        instance.set_nonblocking(true).map_err(|_|Error::Internal)?;
        let instance=Arc::new(instance);
        // Bind the window to the same policy epoch as its private readers.
        // Advancing the catalog head does not change this authorization.
        let authority=Arc::downgrade(&service);
        let fleet=Fleet::start_checked(instance.root(),workspace,entries,Some(Arc::new(move||
            authority.upgrade().ok_or(Error::Forbidden)?.initial_policy()
        )))?;
        service.routes.set(fleet.routes()).map_err(|_|Error::Internal)?;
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
