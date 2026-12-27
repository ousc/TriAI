//! A management connection owns one staged submission at a time. Package,
//! patch and log names are opaque references to host-owned data, not paths.
//! A caller cannot mix two submissions, select a target, or supply a grant.
use crate::{
    coverage::Registry,
    protocol::{local::LocalInput,Error,Request,Scope},
};
use serde_json::{json,Value};
use std::time::Instant;
use triai_core::{
    incremental::{Patch,Projection},
    package::EvidenceVerifier,
    plan::Plan,
    session::{Grant,Target},
};
use triai_store::{
    catalog::{self,commit::Native,Catalog},
    restore::{chain, promote::{self,Promotion},replay::Step},
};

const RULES:&str="triai/1";

fn failure(err:catalog::Error)->Error{
    match err.code(){
        "ACCESS_DENIED"=>Error::Forbidden,
        "NO_RELEASE"=>Error::NoRelease,
        "BAD_PACKAGE"=>Error::BadPackage,
        "BAD_SOURCE"=>Error::BadSource,
        "INVALID_BASE"=>Error::InvalidBase,
        "STALE_PARENT"=>Error::StaleParent,
        "DUPLICATE_RELEASE"=>Error::DuplicateRelease,
        "REPLAY_MISMATCH"=>Error::ReplayMismatch,
        "STALE_TARGET"|"STALE_CONTEXT"=>Error::Cancelled,
        "CONTEXT_EXPIRED"=>Error::Timeout,
        _=>Error::Internal,
    }
}
fn recovery(err:promote::Error)->Error{
    match err{
        promote::Error::Catalogue(e)=>failure(e),
        promote::Error::Replay(_)=>Error::ReplayMismatch,
    }
}

pub enum Submission {
    Init(Vec<u8>),
    Commit{bytes:Vec<u8>,patch_id:String,patch:Patch},
    Restore{plan:chain::Plan,log_id:String,steps:Vec<Step>},
}

pub struct Endpoint<'a,V>{
    store:&'a Native<V>,
    grant:&'a Grant,
    workspace:&'a str,
    rules:&'a Plan,
    target:Target,
    expires:Instant,
    package_id:String,
    staged:Option<Submission>,
}

impl<'a,V:EvidenceVerifier+Send+Sync> Endpoint<'a,V>{
    #[allow(clippy::too_many_arguments)]
    pub fn new(store:&'a Native<V>,grant:&'a Grant,workspace:&'a str,rules:&'a Plan,
        target:Target,expires:Instant,package_id:String,submission:Submission)->Self{
        Self{store,grant,workspace,rules,target,expires,package_id,staged:Some(submission)}
    }

    pub fn register(registry:&mut Registry<Self>)->Result<(),Error>{
        registry.register("init",Self::dispatch,"publication::Endpoint::init")?;
        registry.register("commit",Self::dispatch,"publication::Endpoint::commit")?;
        registry.register("restore",Self::dispatch,"publication::Endpoint::restore")
    }

    fn dispatch(&mut self,scope:&Scope<'_>,request:&Request)->Result<Value,Error>{
        if self.workspace!=scope.workspace{return Err(Error::Forbidden)}
        // No publication command accepts a caller-selected read revision.
        let input=request.local_input(scope,|_,_|false,self.rules)?;
        match (&input,&self.staged){
            (LocalInput::Init{package,..},Some(Submission::Init(_))) if package==&self.package_id=>{},
            (LocalInput::Commit{package,patch,..},Some(Submission::Commit{patch_id,..}))
                if package==&self.package_id && patch==patch_id=>{},
            (LocalInput::Restore{package,log,..},Some(Submission::Restore{log_id,..}))
                if package==&self.package_id && log==log_id=>{},
            _=>return Err(Error::Forbidden),
        }
        if Instant::now()>=self.expires{return Err(Error::Timeout)}
        let head=self.store.current(self.grant).map_err(failure)?;
        let submission=self.staged.take().ok_or(Error::Forbidden)?;
        let release=match (input,submission){
            (LocalInput::Init{..},Submission::Init(bytes))=>{
                if head.is_some(){return Err(Error::StaleParent)}
                self.init(&bytes)?
            }
            (LocalInput::Commit{parent,..},Submission::Commit{bytes,patch,..})=>{
                if head.as_ref()!=Some(&parent){return Err(Error::StaleParent)}
                self.commit(&parent,&bytes,patch)?
            }
            (LocalInput::Restore{..},Submission::Restore{plan,steps,..})=>self.restore(plan,steps)?,
            _=>return Err(Error::Forbidden),
        };
        Ok(json!({"release":release}))
    }

    fn init(&self,bytes:&[u8])->Result<String,Error>{
        let candidate=self.store.stage(self.grant,bytes,self.target.clone(),RULES).map_err(failure)?;
        if candidate.package.parent.is_some(){return Err(Error::StaleParent)}
        self.store.publish(self.grant,candidate).map_err(failure)
    }

    fn commit(&self,parent:&str,bytes:&[u8],patch:Patch)->Result<String,Error>{
        let lease=self.store.pin(self.grant,parent,RULES,self.expires).map_err(failure)?;
        let old=self.store.read(self.grant,&lease).map_err(failure)?;
        let (projection,_)=Projection::new(old.ids,old.rows).and_then(|p|p.apply(patch))
            .map_err(|_|Error::InvalidBase)?;
        let candidate=self.store.stage(self.grant,bytes,self.target.clone(),RULES).map_err(failure)?;
        if candidate.package.parent.as_deref()!=Some(parent){return Err(Error::StaleParent)}
        if projection.ids()!=candidate.package.ids || projection.rows()!=candidate.package.rows{
            return Err(Error::ReplayMismatch)
        }
        lease.revision(self.grant).map_err(failure)?;
        self.store.publish(self.grant,candidate).map_err(failure)
    }

    fn restore(&self,plan:chain::Plan,steps:Vec<Step>)->Result<String,Error>{
        Promotion::prepare(self.store,self.grant,self.target.clone(),RULES,plan,steps)
            .and_then(|p|p.publish(self.store,self.grant)).map_err(recovery)
    }
}
