//! One writer process per protected workspace directory. Each request reloads
//! the immutable revision's current queue under the writer lock. The only
//! commit point is switching the protected head to the immutable snapshot
//! containing both the original votes and their rebuild jobs.
use super::{Actor,Archive,Decision,Error,LocalInput,Proposal,Queue,Scope};
use crate::{coverage::Registry,protocol::{Request,Response}};
use serde::{Serialize,Deserialize};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::Mutex,
};
use triai_core::plan::Plan;

static WRITE:Mutex<()>=Mutex::new(());
mod storage;
#[cfg(feature = "repository-sync")]
mod projection;
use storage::Storage;

#[derive(Serialize,Deserialize,Clone,Eq,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Submission{
    pub proposal:Proposal,
    pub input:Vec<u8>,
    pub response:Vec<u8>,
}

#[derive(Serialize,Deserialize,Clone,Eq,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rebuild{
    pub job_id:String,
    pub decision:Decision,
    pub original:Vec<u8>,
}

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Image{
    workspace:String,
    release:String,
    revision:String,
    proposals:BTreeMap<String,Submission>,
    jobs:BTreeMap<String,Rebuild>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")]
    withdrawals:BTreeMap<String,Withdrawal>,
}

#[derive(Serialize,Deserialize,Clone,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Withdrawal {
    pub reviewer:String,
    pub previous:String,
    pub job_id:String,
}

fn digest(data:&[u8])->String{format!("{:x}",Sha256::digest(data))}
fn key(value:impl Serialize)->Result<String,Error>{
    serde_json::to_vec(&value).map(|b|digest(&b)).map_err(|_|Error::Internal)
}

impl Image {
    fn proposal_id(&self,s:&Submission)->Result<String,Error>{
        let p=&s.proposal;
        if p.revision!=self.revision{return Err(Error::StaleParent)}
        if [&p.task,&p.fragment,&p.item,&p.claim].iter().any(|x|x.trim().is_empty())||
            s.input.is_empty()||s.response.is_empty()||p.input_object!=digest(&s.input)||
            p.response_object!=digest(&s.response){return Err(Error::BadSource)}
        key(("review-proposal/1",&self.workspace,&self.release,p))
    }

    fn job_id(&self,d:&Decision,raw:&[u8])->Result<String,Error>{
        let p=&self.proposals.get(&d.proposal).ok_or(Error::BadSource)?.proposal;
        if raw.is_empty()||d.reviewer.trim().is_empty()||d.object!=digest(raw)||
            d.object==p.input_object||d.object==p.response_object{return Err(Error::BadSource)}
        key(("review-rebuild/1",&self.workspace,&self.release,&self.revision,d))
    }

    fn restore(&self)->Result<Queue,Error>{
        let mut queue=Queue::new(self.workspace.clone(),self.release.clone(),self.revision.clone());
        let mut items=std::collections::BTreeSet::new();
        for (id,s) in &self.proposals{
            if self.proposal_id(s)?!=*id||!items.insert(&s.proposal.item){return Err(Error::ReplayMismatch)}
            queue.candidates.insert(id.clone(),s.proposal.clone());
        }
        for (id,job) in &self.jobs{
            if job.decision.proposal!=*id||self.job_id(&job.decision,&job.original)?!=job.job_id{
                return Err(Error::ReplayMismatch)
            }
            queue.reviewed.insert(id.clone(),(job.decision.clone(),job.job_id.clone()));
        }
        for (id,w) in &self.withdrawals {
            if self.jobs.contains_key(id) || !self.proposals.contains_key(id)
                || w.reviewer.trim().is_empty() || w.previous.is_empty()
                || w.job_id != key(("review-withdraw/1",&self.workspace,&self.release,
                    &self.revision,&w.reviewer,id,&w.previous))?
            { return Err(Error::ReplayMismatch); }
        }
        Ok(queue)
    }

}

/// Host-scoped handles never come with authority. Construct per authenticated
/// session, and drop the session on revocation. File paths and actors cannot
/// be supplied in the local request.
pub struct Session<'a>{
    storage:Storage,
    workspace:String,
    release:String,
    revision:String,
    actor:Actor<'a>,
    plan:&'a Plan,
    proposals:BTreeMap<String,Submission>,
    decisions:BTreeMap<String,Rebuild>,
}

impl<'a> Session<'a>{
    /// Provision once from the trusted host. An absent head on a subsequent
    /// open must never be interpreted as an empty queue.
    pub fn initialize(dir:&Path,heads:&Path,workspace:&str,release:&str,revision:&str)->Result<(),Error>{
        Self::initialize_checked(dir,heads,workspace,release,revision,&||Ok(()))
    }

    pub fn initialize_checked(dir:&Path,heads:&Path,workspace:&str,release:&str,revision:&str,
        authorize:&dyn Fn()->Result<(),Error>)->Result<(),Error>{
        if [workspace,release,revision].iter().any(|s|s.trim().is_empty()){return Err(Error::BadQuery)}
        let _lock=WRITE.lock().map_err(|_|Error::Internal)?;
        authorize()?;
        let storage=Storage::new(dir,heads,workspace,release)?;
        storage.initialize(&Image{workspace:workspace.into(),release:release.into(),revision:revision.into(),
            proposals:BTreeMap::new(),jobs:BTreeMap::new(),withdrawals:BTreeMap::new()},authorize)
    }

    pub fn open(dir:&Path,heads:&Path,workspace:&str,release:&str,revision:&str,actor:Actor<'a>,plan:&'a Plan)->Result<Self,Error>{
        if [workspace,release,revision].iter().any(|s|s.trim().is_empty()){return Err(Error::BadQuery)}
        if matches!(&actor,Actor::Human(name) if name.trim().is_empty()){return Err(Error::Forbidden)}
        let session=Self{storage:Storage::new(dir,heads,workspace,release)?,
            workspace:workspace.into(),release:release.into(),revision:revision.into(),
            actor,plan,proposals:BTreeMap::new(),decisions:BTreeMap::new()};
        session.read()?.restore()?;
        Ok(session)
    }

    fn read(&self)->Result<Image,Error>{
        let image=self.storage.read()?;
        if image.workspace!=self.workspace||image.release!=self.release{return Err(Error::ReplayMismatch)}
        if image.revision!=self.revision{return Err(Error::StaleParent)}
        Ok(image)
    }

    fn reviewer(&self, scope: &Scope<'_>) -> Result<&'a str, Error> {
        if scope.workspace != self.workspace || !scope.permissions.contains(&super::Permission::Manage) {
            return Err(Error::Forbidden);
        }
        // Only Agent sessions can stage proposals. Those sessions cannot vote,
        // even when their caller happens to have management permission.
        match &self.actor {
            Actor::Human(name) if !name.trim().is_empty() => Ok(*name),
            _ => Err(Error::Forbidden),
        }
    }

    /// Include completed items so that a restarted desktop can distinguish
    /// explicit rejection from a missing or still pending decision.
    pub fn candidates(&self, scope: &Scope<'_>) -> Result<Vec<(String, Proposal, String)>, Error> {
        self.reviewer(scope)?;
        Self::project(&self.storage, &self.workspace, &self.release, &self.revision)
    }

    /// A read-only management view does not require a reviewer identity or
    /// create a session with authority to stage decisions.
    pub fn read_candidates(
        dir: &Path,
        heads: &Path,
        workspace: &str,
        release: &str,
        revision: &str,
        _plan: &Plan,
        scope: &Scope<'_>,
    ) -> Result<Vec<(String, Proposal, String)>, Error> {
        if scope.workspace != workspace || !scope.permissions.contains(&super::Permission::Manage) {
            return Err(Error::Forbidden);
        }
        if [workspace, release, revision].iter().any(|id| id.trim().is_empty()) {
            return Err(Error::BadQuery);
        }
        let storage = Storage::new(dir, heads, workspace, release)?;
        Self::project(&storage, workspace, release, revision)
    }

    fn project(
        storage: &Storage,
        workspace: &str,
        release: &str,
        revision: &str,
    ) -> Result<Vec<(String, Proposal, String)>, Error> {
        let _lock = WRITE.lock().map_err(|_| Error::Internal)?;
        let head = storage.current()?;
        let image = storage.read()?;
        if image.workspace != workspace || image.release != release {
            return Err(Error::ReplayMismatch);
        }
        if image.revision != revision {
            return Err(Error::StaleParent);
        }
        let queue = image.restore()?;
        let rows = queue.candidates.into_iter().map(|(id, proposal)| {
            let status = match queue.reviewed.get(&id) {
                None if image.withdrawals.contains_key(&id) => "withdrawn",
                None => "pending",
                Some((vote, _)) if vote.accept => "confirmed",
                Some(_) => "rejected",
            };
            (id, proposal, status.to_owned())
        }).collect();
        if storage.current()? != head {
            return Err(Error::StaleParent);
        }
        Ok(rows)
    }

    fn ticket(&self, reviewer: &str, proposal: &str, accept: bool) -> Result<Vec<u8>, Error> {
        serde_json::to_vec(&(
            "review-decision/1", &self.workspace, &self.release, &self.revision,
            reviewer, proposal, accept,
        )).map_err(|_| Error::Internal)
    }

    /// The desktop passes a normalized vote. Bind its archived bytes to the
    /// authenticated session, then compare and commit under the writer lock.
    pub fn decide(
        &mut self,
        scope: &Scope<'_>,
        proposal: &str,
        accept: bool,
        original: Vec<u8>,
        authorize: &dyn Fn() -> Result<(), Error>,
    ) -> Result<String, Error> {
        let reviewer = self.reviewer(scope)?;
        if proposal.len() != 64 || !proposal.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(Error::BadQuery);
        }
        let expected = self.ticket(reviewer, proposal, accept)?;
        if original != expected {
            return Err(Error::BadSource);
        }
        let _lock = WRITE.lock().map_err(|_| Error::Internal)?;
        authorize()?;
        let head = self.storage.current()?;
        let check = || {
            authorize()?;
            if self.storage.current()? != head {
                return Err(Error::StaleParent);
            }
            Ok(())
        };
        let mut image = self.read()?;
        image.restore()?;
        if !image.proposals.contains_key(proposal) || image.withdrawals.contains_key(proposal) {
            return Err(Error::StaleParent);
        }
        let decision = Decision {
            proposal: proposal.to_owned(),
            reviewer: reviewer.to_owned(),
            object: digest(&original),
            accept,
        };
        let job_id = image.job_id(&decision, &original)?;
        let vote = Rebuild { job_id: job_id.clone(), decision, original };
        check()?;
        if let Some(prior) = image.jobs.get(proposal) {
            if prior != &vote {
                return Err(Error::StaleParent);
            }
            return Ok(job_id);
        }
        image.jobs.insert(proposal.to_owned(), vote);
        self.storage.commit_checked(&image, &check)?;
        Ok(job_id)
    }

    /// The parent package is pinned by the authenticated desktop service.
    /// A withdrawal schedules a child decision, never rewrites a vote.
    pub(crate) fn withdraw(&self, scope:&Scope<'_>, proposal:&str, previous:&str,
        parent:&triai_core::package::Package, authorize:&dyn Fn()->Result<(),Error>,
    )->Result<String,Error>{
        use triai_core::package::Nat;
        let reviewer=self.reviewer(scope)?;
        let _lock=WRITE.lock().map_err(|_|Error::Internal)?;
        authorize()?;
        if parent.release!=self.release {return Err(Error::StaleParent)}
        let head=self.storage.current()?;
        let check=||{
            authorize()?;
            if self.storage.current()?!=head{return Err(Error::StaleParent)}
            Ok(())
        };
        let mut image=self.read()?;
        image.restore()?;
        if image.jobs.contains_key(proposal){return Err(Error::StaleParent)}
        let submission=image.proposals.get(proposal).ok_or(Error::StaleParent)?;
        let row=&submission.proposal;
        let nat=|s:&str|->Result<Nat,Error>{
            if s.len()>128{return Err(Error::BadSource)}
            let n:Nat=serde_json::from_str(s).map_err(|_|Error::BadSource)?;
            if n.to_string()!=s{return Err(Error::BadSource)}
            Ok(n)
        };
        let snapshot=nat(previous)?;
        let item=nat(&row.item)?;
        let task=nat(&row.task)?;
        let fragment=nat(&row.fragment)?;
        let claim=nat(&row.claim)?;
        let full=|name:&str,args:Vec<Nat>,bytes:&[u8]|parent.sources.iter().any(|s|
            s.0.0==name && s.0.1==args && s.2==Nat::default()
            && s.3==Nat::from(bytes.len() as u64)
            && parent.objects.iter().any(|(id,raw)|id==&s.1&&raw.as_slice()==bytes));
        if !parent.rows.contains(&("published".into(),vec![snapshot.clone(),item.clone()]))
            || !parent.rows.contains(&("candidateAt".into(),vec![snapshot,fragment.clone(),claim.clone(),item.clone()]))
            || !full("taskInput",vec![task.clone(),fragment],&submission.input)
            || !full("candidateItem",vec![task,item,claim],&submission.response)
        {return Err(Error::BadSource)}
        let job_id=key(("review-withdraw/1",&self.workspace,&self.release,&self.revision,
            reviewer,proposal,previous))?;
        let w=Withdrawal{reviewer:reviewer.into(),previous:previous.into(),job_id:job_id.clone()};
        check()?;
        if let Some(old)=image.withdrawals.get(proposal){
            if old!=&w{return Err(Error::StaleParent)}
            return Ok(job_id);
        }
        image.withdrawals.insert(proposal.into(),w);
        image.restore()?;
        self.storage.commit_checked(&image,&check)?;
        Ok(job_id)
    }

    pub fn withdrawals(&self,scope:&Scope<'_>)->Result<BTreeMap<String,Withdrawal>,Error>{
        self.reviewer(scope)?;
        let image=self.read()?;
        image.restore()?;
        Ok(image.withdrawals)
    }

    /// Admit a trusted manifest with one head switch, independent of its size.
    #[cfg(all(feature="native",feature="repository-sync",target_os="linux",target_arch="x86_64"))]
    pub(crate) fn import_manifest(
        &self, scope: &Scope<'_>, rows: impl Iterator<Item=Submission>,
        authorize: &dyn Fn() -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !matches!(self.actor, Actor::Agent) || scope.workspace != self.workspace
            || !scope.permissions.contains(&super::Permission::Propose) {
            return Err(Error::Forbidden);
        }
        let _lock = WRITE.lock().map_err(|_| Error::Internal)?;
        authorize()?;
        let head = self.storage.current()?;
        let check = || {
            authorize()?;
            if self.storage.current()? != head { return Err(Error::StaleParent); }
            Ok(())
        };
        let mut image = self.read()?;
        let count = image.proposals.len();
        for row in rows {
            let id = image.proposal_id(&row)?;
            if let Some(old) = image.proposals.get(&id) {
                if old != &row { return Err(Error::ReplayMismatch); }
            } else {
                image.proposals.insert(id, row);
            }
        }
        // Includes cross-manifest item uniqueness and all existing votes.
        image.restore()?;
        check()?;
        if image.proposals.len() != count { self.storage.commit_checked(&image, &check)?; }
        Ok(())
    }

    /// Trusted producer only. The wire operation accepts just the returned ID.
    pub fn stage_proposal(&mut self,s:Submission)->Result<String,Error>{
        if !matches!(self.actor,Actor::Agent){return Err(Error::Forbidden)}
        let id=self.read()?.proposal_id(&s)?;
        self.proposals.insert(id.clone(),s);
        Ok(id)
    }

    /// The authenticated editor supplies its exact decision bytes and the
    /// matching action. The reviewer is always taken from the session.
    pub fn stage_decision(&mut self,proposal:&str,accept:bool,original:Vec<u8>)->Result<String,Error>{
        let Actor::Human(name)=&self.actor else{return Err(Error::Forbidden)};
        let decision=Decision{proposal:proposal.into(),reviewer:(*name).into(),object:digest(&original),accept};
        let job_id=self.read()?.job_id(&decision,&original)?;
        let token=key(("review-ticket/1",&job_id))?;
        self.decisions.insert(token.clone(),Rebuild{job_id,decision,original});
        Ok(token)
    }

    /// Host-only durable outbox. The rebuild coordinator deduplicates by job
    /// ID and revalidates the archived bytes before publishing any facts.
    pub fn rebuilds(&self,scope:&Scope<'_>)->Result<Vec<(Submission,Rebuild)>,Error>{
        if scope.workspace!=self.workspace||!scope.permissions.contains(&super::Permission::Manage)
            ||!matches!(self.actor,Actor::Human(_)){return Err(Error::Forbidden)}
        let image=self.read()?;
        image.restore()?;
        Ok(image.jobs.into_iter().map(|(id,job)|(image.proposals[&id].clone(),job)).collect())
    }

    pub fn register(registry:&mut Registry<Self>)->Result<(),Error>{
        for op in ["propose","review_queue","review_decide"]{
            registry.register(op,Self::dispatch,"review::persistent::Session::dispatch")?;
        }
        Ok(())
    }

    pub fn dispatch(&mut self,scope:&Scope<'_>,request:&Request)->Result<Value,Error>{
        self.dispatch_checked(scope,request,&||Ok(()))
    }

    pub fn dispatch_checked(&mut self,scope:&Scope<'_>,request:&Request,
        authorize:&dyn Fn()->Result<(),Error>)->Result<Value,Error>{
        let input=request.local_input(scope,|w,r|w==self.workspace&&r==self.release,self.plan)?;
        let actor=match (&self.actor,&input){
            (Actor::Agent,LocalInput::Propose{..})=>Actor::Agent,
            (Actor::Human(name),LocalInput::ReviewQueue{..}|LocalInput::ReviewDecide{..})=>Actor::Human(name),
            _=>return Err(Error::Forbidden),
        };
        let _lock=WRITE.lock().map_err(|_|Error::Internal)?;
        authorize()?;
        let head=self.storage.current()?;
        let check=||{
            authorize()?;
            if self.storage.current()?!=head{return Err(Error::StaleParent)}
            Ok(())
        };
        let mut image=self.read()?;
        let mut queue=image.restore()?;
        let mut transaction=Transaction{session:self,image:&mut image,dirty:false};
        let response=queue.handle(scope,actor,input,&mut transaction)?;
        if let super::LocalOutput::Propose{proposal_id}=&response{
            let staged=self.proposals.get(proposal_id).ok_or(Error::Forbidden)?;
            let existing=transaction.image.proposals.insert(proposal_id.clone(),staged.clone());
            if existing.as_ref().is_some_and(|s|s!=staged){return Err(Error::BadSource)}
            transaction.dirty=existing.is_none();
        }
        let mut encoded=serde_json::to_value(response).map_err(|_|Error::BadFrame)?;
        if encoded["op"]!=request.op{return Err(Error::BadFrame)}
        let result=encoded["data"].take();
        request.local_reply(Response::Success{id:request.id.clone(),result:result.clone()})?;
        check()?;
        if transaction.dirty{self.storage.commit_checked(&image,&check)?;}
        Ok(result)
    }
}

struct Transaction<'a,'s>{
    session:&'a Session<'s>,
    image:&'a mut Image,
    dirty:bool,
}

impl Archive for Transaction<'_,'_>{
    fn proposal(&self,_:&str,_:&str,handle:&str)->Result<Proposal,Error>{
        self.session.proposals.get(handle).map(|s|s.proposal.clone()).ok_or(Error::Forbidden)
    }
    fn decision(&self,_:&str,_:&str,handle:&str)->Result<Decision,Error>{
        self.session.decisions.get(handle).map(|s|s.decision.clone()).ok_or(Error::Forbidden)
    }
    fn commit(&mut self,w:&str,r:&str,p:&Proposal,d:&Decision)->Result<String,Error>{
        if w!=self.image.workspace||r!=self.image.release||p.revision!=self.image.revision||
            self.image.proposals.get(&d.proposal).map(|s|&s.proposal)!=Some(p){
            return Err(Error::StaleParent)
        }
        let id=self.session.decisions.values().find(|job|&job.decision==d).ok_or(Error::Forbidden)?;
        if self.image.job_id(d,&id.original)?!=id.job_id{return Err(Error::BadSource)}
        if self.image.withdrawals.contains_key(&d.proposal)
            || self.image.jobs.insert(d.proposal.clone(),id.clone()).is_some(){return Err(Error::StaleParent)}
        self.dirty=true;
        Ok(id.job_id.clone())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{coverage::Caller,protocol::Permission};
    use serde_json::json;
    use std::{collections::BTreeSet,fs};

    fn private()->tempfile::TempDir{
        let dir=tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o700)).unwrap();
        }
        dir
    }

    fn submission(item:&str)->Submission{
        let input=b"reviewed document".to_vec();
        let response=serde_json::to_vec(&json!({"item":item,"claim":"10"})).unwrap();
        Submission{proposal:Proposal{revision:"frozen".into(),task:"t".into(),fragment:"9".into(),
            claim:"10".into(),item:item.into(),input_object:digest(&input),response_object:digest(&response)},
            input,response}
    }

    fn request(op:&str,mut args:Value)->Request{
        args["workspace"]=json!("w");
        args["release"]=json!("r");
        Request{id:"review".into(),op:op.into(),args}
    }

    #[test]
    fn registry_dispatch_persists_queue_authorized_decision_and_single_rebuild(){
        let root=private();
        let heads=private();
        let plan=Plan::embedded().unwrap();
        let dir=root.path().canonicalize().unwrap();
        let trusted=heads.path().canonicalize().unwrap();
        Session::initialize(&dir,&trusted,"w","r","frozen").unwrap();
        let open=|actor|Session::open(&dir,&trusted,"w","r","frozen",actor,&plan).unwrap();
        let mut producer=open(Actor::Agent);
        let mut human=open(Actor::Human("editor"));
        let mut other=open(Actor::Human("second"));
        let mut routes=Registry::catalog().unwrap();
        Session::register(&mut routes).unwrap();
        let desktop=Caller::Desktop("review");
        let manager=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Manage])};
        let proposal=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Propose])};
        let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
        let foreign=Scope{workspace:"another",permissions:manager.permissions};
        let exists=|w:&str,r:&str|w=="w"&&r=="r";
        let list=request("review_queue",json!({}));
        for (caller,scope) in [(Caller::Agent,&manager),(Caller::Desktop("tasks"),&manager),
            (desktop,&read),(desktop,&foreign)]{
            assert!(matches!(routes.dispatch(&mut human,caller,scope,&list,&plan,exists),Err(Error::Forbidden)));
        }
        assert!(matches!(routes.dispatch(&mut producer,desktop,&manager,&list,&plan,exists),Err(Error::Forbidden)));
        assert!(routes.report().all(|r|r.observed.is_empty()));

        let mut ids=Vec::new();
        for item in ["one","two"]{
            let id=producer.stage_proposal(submission(item)).unwrap();
            let req=request("propose",json!({"proposal":id}));
            let response=routes.dispatch(&mut producer,Caller::Proposal,&proposal,&req,&plan,exists).unwrap();
            assert!(matches!(req.local_reply(response),Ok(super::super::LocalOutput::Propose{proposal_id}) if proposal_id==id));
            ids.push(id);
        }
        drop(producer);
        let response=routes.dispatch(&mut human,desktop,&manager,&list,&plan,exists).unwrap();
        let super::super::LocalOutput::ReviewQueue{release,candidates,next_cursor}=list.local_reply(response).unwrap() else{panic!()};
        assert_eq!(release,"r");
        assert!(next_cursor.is_none());
        assert_eq!(candidates.into_iter().collect::<BTreeSet<_>>(),ids.iter().cloned().collect());

        let raw=b"reviewer editor denies one".to_vec();
        let ticket=human.stage_decision(&ids[0],false,raw.clone()).unwrap();
        let vote=request("review_decide",json!({"revision":"frozen","decision":ticket}));
        assert!(matches!(routes.dispatch(&mut human,desktop,&proposal,&vote,&plan,exists),Err(Error::Forbidden)));
        assert!(matches!(routes.dispatch(&mut other,desktop,&manager,&vote,&plan,exists),Err(Error::Forbidden)));
        let stale=request("review_decide",json!({"revision":"old","decision":ticket}));
        assert!(matches!(routes.dispatch(&mut human,desktop,&manager,&stale,&plan,exists),Err(Error::StaleParent)));
        assert!(routes.report().find(|r|r.op=="review_decide").unwrap().observed.is_empty());
        assert!(human.rebuilds(&manager).unwrap().is_empty());

        let previous=human.storage.current().unwrap();
        // Crash boundary: the new object may be durable, but failure to
        // replace the head must leave the original queue and jobs visible.
        let head=fs::read_dir(&trusted).unwrap().next().unwrap().unwrap().path();
        let barrier=head.with_extension("head.pending");
        fs::create_dir(&barrier).unwrap();
        assert!(matches!(routes.dispatch(&mut human,desktop,&manager,&vote,&plan,exists),Err(Error::Internal)));
        fs::remove_dir(barrier).unwrap();
        assert_eq!(human.storage.current().unwrap(),previous);
        assert!(open(Actor::Human("editor")).rebuilds(&manager).unwrap().is_empty());
        assert!(routes.report().find(|r|r.op=="review_decide").unwrap().observed.is_empty());
        let response=routes.dispatch(&mut human,desktop,&manager,&vote,&plan,exists).unwrap();
        let super::super::LocalOutput::ReviewDecide{job_id}=vote.local_reply(response).unwrap() else{panic!()};
        drop(human);
        let mut reopened=open(Actor::Human("editor"));
        assert_eq!(reopened.stage_decision(&ids[0],false,raw.clone()).unwrap(),ticket);
        let retry=routes.dispatch(&mut reopened,desktop,&manager,&vote,&plan,exists).unwrap();
        assert!(matches!(vote.local_reply(retry),Ok(super::super::LocalOutput::ReviewDecide{job_id:job}) if job==job_id));
        let jobs=reopened.rebuilds(&manager).unwrap();
        assert_eq!(jobs.len(),1);
        assert_eq!(jobs[0].1.original,raw);
        assert_eq!(jobs[0].1.job_id,job_id);
        assert_eq!(jobs[0].0.response,submission("one").response);
        assert!(!jobs[0].1.decision.accept);
        assert!(matches!(reopened.rebuilds(&read),Err(Error::Forbidden)));
        let response=routes.dispatch(&mut other,desktop,&manager,&list,&plan,exists).unwrap();
        assert!(matches!(list.local_reply(response),Ok(super::super::LocalOutput::ReviewQueue{candidates,..}) if candidates==ids[1..]));
        let conflict=other.stage_decision(&ids[0],true,b"accept instead".to_vec()).unwrap();
        let attempt=request("review_decide",json!({"revision":"frozen","decision":conflict}));
        assert!(matches!(routes.dispatch(&mut other,desktop,&manager,&attempt,&plan,exists),Err(Error::StaleParent)));
        assert_eq!(reopened.rebuilds(&manager).unwrap().len(),1);
        let audit=routes.consumers();
        let observed=|caller|audit[&caller].iter().filter(|e|e.observed).map(|e|e.op).collect::<BTreeSet<_>>();
        assert_eq!(observed(desktop),BTreeSet::from(["review_queue","review_decide"]));
        assert_eq!(observed(Caller::Proposal),BTreeSet::from(["propose"]));
        let manifest=routes.export().unwrap().to_string();
        for private in [&ticket,&job_id,&ids[0],&ids[1]]{
            assert!(!manifest.contains(private.as_str()));
        }
        assert!(matches!(Session::open(&dir,&trusted,"w","r","other",Actor::Human("editor"),&plan),Err(Error::StaleParent)));
        assert!(matches!(Session::initialize(&dir,&trusted,"w","r","frozen"),Err(Error::StaleParent)));
        let path=dir.join(reopened.storage.current().unwrap());
        let saved=fs::read(&path).unwrap();
        // Recompute every self-reported content key, including the rebuild
        // ID. A forged archive still cannot move the protected head.
        let mut forged=reopened.read().unwrap();
        let mut job=forged.jobs.remove(&ids[0]).unwrap();
        job.original=b"editor approved".to_vec();
        job.decision.object=digest(&job.original);
        job.decision.accept=true;
        job.job_id=forged.job_id(&job.decision,&job.original).unwrap();
        forged.jobs.insert(ids[0].clone(),job);
        forged.restore().unwrap();
        let rewritten=serde_json::to_vec(&("review/2",forged)).unwrap();
        fs::write(&path,rewritten).unwrap();
        assert!(matches!(Session::open(&dir,&trusted,"w","r","frozen",Actor::Human("editor"),&plan),Err(Error::ReplayMismatch)));
        fs::write(&path,fs::read(dir.join(previous)).unwrap()).unwrap();
        assert!(matches!(reopened.rebuilds(&manager),Err(Error::ReplayMismatch)));
        fs::write(&path,&saved).unwrap();
        assert_eq!(open(Actor::Human("editor")).rebuilds(&manager).unwrap()[0].1.job_id,job_id);
        fs::write(&path,b"truncated").unwrap();
        assert!(matches!(routes.dispatch(&mut reopened,desktop,&manager,&list,&plan,exists),Err(Error::ReplayMismatch)));
        println!("{manifest}");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_directory_replacement_links_and_missing_head(){
        use std::os::unix::fs::symlink;
        let root=private();
        let trusted=private();
        let dir=root.path().canonicalize().unwrap();
        let heads=trusted.path().canonicalize().unwrap();
        let plan=Plan::embedded().unwrap();
        let open=||Session::open(&dir,&heads,"w","r","frozen",Actor::Human("editor"),&plan);
        assert!(matches!(open(),Err(Error::ReplayMismatch)));
        assert!(matches!(Session::initialize(&dir,&dir,"w","r","frozen"),Err(Error::Forbidden)));
        Session::initialize(&dir,&heads,"w","r","frozen").unwrap();
        let session=open().unwrap();
        let path=dir.join(session.storage.current().unwrap());
        let backup=dir.join("original");
        fs::rename(&path,&backup).unwrap();
        symlink(&backup,&path).unwrap();
        assert!(session.read().is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&backup,&path).unwrap();
        assert!(matches!(session.read(),Err(Error::Forbidden)));
        fs::remove_file(&backup).unwrap();
        session.read().unwrap();
        let moved=dir.with_extension("displaced");
        fs::rename(&dir,&moved).unwrap();
        symlink(&moved,&dir).unwrap();
        assert!(matches!(session.read(),Err(Error::Forbidden)));
        assert!(matches!(open(),Err(Error::Forbidden)));
        fs::remove_file(&dir).unwrap();
        fs::rename(&moved,&dir).unwrap();
        let head=fs::read_dir(&heads).unwrap().next().unwrap().unwrap().path();
        fs::remove_file(head).unwrap();
        assert!(matches!(open(),Err(Error::ReplayMismatch)));
    }
}
