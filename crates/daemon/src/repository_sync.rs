//! Dedicated desktop management port. It does not expand the read-only MCP
//! catalog or grant access to the repository through a branch name or a path.
use crate::{coverage::Caller,protocol::{Error,Permission,Request,Response,Scope}};
use crate::protocol::local::{LocalInput,LocalOutput};
use serde::{Deserialize,Serialize};
use std::collections::BTreeSet;
use triai_core::workspace::{Mount, Selection as CoreSelection};

pub const OP:&str="repository_sync";

pub fn task_op(op:&str)->bool{
    matches!(op,"jobs"|"job_events"|"job_cancel"|"job_retry")
}

#[derive(Clone,Debug,Eq,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case",deny_unknown_fields)]
pub enum Selection { Branch(String), Commit(String) }

#[derive(Clone,Debug,Eq,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub tracking:String,
    pub selection:Selection,
    pub profile:String,
    pub dependencies:String,
}

#[derive(Debug,Deserialize)]
#[serde(tag="action",rename_all="snake_case",deny_unknown_fields)]
pub enum Action {
    Status,
    Configure{enabled:bool,paused:bool,interval_seconds:u64},
    Sync,
    Cancel,
    Track(Binding),
    Untrack{tracking:String},
    SetDefault{tracking:String},
    Rebind(Binding),
}

#[derive(Clone,Copy,Debug,Eq,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="SCREAMING_SNAKE_CASE")]
pub enum Failure { Offline, Forbidden, BuildFailed, Internal, Missing, Cancelled }

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub tracking:String,
    pub selection:Selection,
    pub profile:String,
    pub dependencies:String,
    pub generation:String,
    pub remote_commit:Option<String>,
    pub published_commit:Option<String>,
    pub release:Option<String>,
    pub missing:bool,
    pub last_success:Option<String>,
    pub failure:Option<Failure>,
}

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub workspace:String,
    pub repository:String,
    pub revision:String,
    pub enabled:bool,
    pub paused:bool,
    pub interval_seconds:u64,
    pub running:bool,
    pub manual_pending:bool,
    pub default_tracking:Option<String>,
    pub last_success:Option<String>,
    pub next_sync:Option<String>,
    pub failure:Option<Failure>,
    pub branches:Vec<Branch>,
}

/// An authenticated host binds one backend to one registered repository.
/// Implementations must recheck the revision at commit, resolve handles in
/// the granted workspace and persist the scheduler change atomically.
pub trait Backend {
    fn status(&self)->Result<Status,Error>;
    fn change(&mut self, expected:u64, action:Action)->Result<Status,Error>;
    fn jobs(&self,_scope:&Scope<'_>,_input:LocalInput)->Result<LocalOutput,Error>{
        Err(Error::Forbidden)
    }
}

pub fn identity(value:&str)->bool{
    (1..=128).contains(&value.len()) && !matches!(value,"."|"..") &&
    value.chars().all(|c|c.is_alphanumeric()||matches!(c,'_'|'-'|'.'))
}
fn decimal(value:&str)->Option<u64>{
    value.parse::<u64>().ok().filter(|n|n.to_string()==value)
}
fn valid_interval(n:u64)->bool{ (1..=31_536_000).contains(&n) }
fn oid(value:&str)->bool{
    matches!(value.len(),40|64) && value.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())
}
impl Selection{
    pub fn mount(&self,repository:&str)->Result<Mount,Error>{
        let selection=match self{
            Self::Branch(value) if value.len()<=1024&&!value.chars().any(char::is_control)=>CoreSelection::Branch(value.clone()),
            Self::Commit(value) if oid(value)=>CoreSelection::Commit(value.clone()),
            _=>return Err(Error::BadQuery),
        };
        let mount=Mount{repository:repository.into(),selection};
        mount.validate().map_err(|_|Error::BadQuery)?;
        Ok(mount)
    }
}
impl Status{
    pub fn check(&self,workspace:&str,repository:&str)->Result<u64,Error>{
        if self.workspace!=workspace||self.repository!=repository{return Err(Error::Forbidden)}
        let times=[self.last_success.as_ref(),self.next_sync.as_ref()];
        if !valid_interval(self.interval_seconds)||times.into_iter().flatten().any(|t|decimal(t).is_none()){
            return Err(Error::BadFrame)
        }
        let mut ids=BTreeSet::new();
        for b in &self.branches{
            if !ids.insert(b.tracking.as_str()) || !identity(&b.tracking)|| !identity(&b.profile)
                ||!identity(&b.dependencies)||b.selection.mount(repository).is_err()
                ||decimal(&b.generation).is_none()
                ||b.last_success.as_deref().is_some_and(|t|decimal(t).is_none())
                ||b.remote_commit.as_deref().is_some_and(|v|!oid(v))
                ||b.published_commit.as_deref().is_some_and(|v|!oid(v))
                ||b.published_commit.is_some()!=b.release.is_some()
                ||b.release.as_ref().is_some_and(|r|r.trim().is_empty()||r.chars().any(char::is_control)){
                return Err(Error::BadFrame)
            }
        }
        if self.default_tracking.as_deref().is_some_and(|id|!ids.contains(id)){return Err(Error::BadFrame)}
        decimal(&self.revision).ok_or(Error::BadFrame)
    }
}

/// Host-supplied grants. Never deserialize these sets from a request.
pub struct Access<'a>{
    pub repository:&'a str,
    pub profiles:&'a BTreeSet<String>,
    pub dependencies:&'a BTreeSet<String>,
}
impl Access<'_>{
    fn check(&self,status:&Status,workspace:&str)->Result<u64,Error>{
        let revision=status.check(workspace,self.repository)?;
        if status.branches.iter().any(|b|!self.profiles.contains(&b.profile)||!self.dependencies.contains(&b.dependencies)){
            return Err(Error::Forbidden)
        }
        Ok(revision)
    }
    pub fn dispatch(&self,backend:&mut impl Backend,caller:Caller,scope:&Scope<'_>,request:&Request)->Result<Response,Error>{
        let page=if task_op(&request.op){"tasks"}else{"repositories"};
        if caller!=Caller::Desktop(page){return Err(Error::Forbidden)}
        self.dispatch_granted(backend,scope,request)
    }

    // Private transports authenticate their own clients before using the
    // same repository, recipe, revision and task checks.
    pub(crate) fn dispatch_granted(&self,backend:&mut impl Backend,scope:&Scope<'_>,request:&Request)->Result<Response,Error>{
        if task_op(&request.op) {
            return self.tasks(backend,scope,request)
        }
        if !scope.permissions.contains(&Permission::Manage){
            return Err(Error::Forbidden)
        }
        if request.op!=OP||!request.valid_id(){
            return Err(Error::BadQuery)
        }
        let mut data=request.args.clone();
        let map=data.as_object_mut().ok_or(Error::BadQuery)?;
        if map.remove("workspace").as_ref().and_then(|v|v.as_str())!=Some(scope.workspace)
            ||map.remove("repository").as_ref().and_then(|v|v.as_str())!=Some(self.repository){
            return Err(Error::Forbidden)
        }
        if !identity(scope.workspace)||!identity(self.repository){return Err(Error::BadQuery)}
        let revision=map.remove("revision");
        let action_name=map.get("action").and_then(|v|v.as_str()).ok_or(Error::BadQuery)?;
        // serde ignores extra fields on internally tagged unit variants.
        if matches!(action_name,"status"|"sync"|"cancel") && map.len()!=1{return Err(Error::BadQuery)}
        let action:Action=serde_json::from_value(data).map_err(|_|Error::BadQuery)?;
        let current=backend.status()?;
        let version=self.check(&current,scope.workspace)?;
        let result=if matches!(action,Action::Status){
            if revision.is_some(){return Err(Error::BadQuery)}
            current
        }else{
            let expected=revision.as_ref().and_then(|v|v.as_str()).and_then(decimal).ok_or(Error::BadQuery)?;
            if expected!=version{return Err(Error::StaleParent)}
            let tracked=|id:&str|current.branches.iter().any(|b|b.tracking==id);
            match &action{
                Action::Configure{interval_seconds,..} if !valid_interval(*interval_seconds)=>return Err(Error::BadQuery),
                Action::Track(b)|Action::Rebind(b)=>{
                    if !identity(&b.tracking)||!identity(&b.profile)||!identity(&b.dependencies)
                        ||tracked(&b.tracking)!=matches!(&action,Action::Rebind(_)){return Err(Error::BadQuery)}
                    b.selection.mount(self.repository)?;
                    if !self.profiles.contains(&b.profile)||!self.dependencies.contains(&b.dependencies){
                        return Err(Error::Forbidden)
                    }
                }
                Action::SetDefault{tracking}|Action::Untrack{tracking} if !tracked(tracking)=>return Err(Error::BadQuery),
                _=>{}
            }
            let out=backend.change(expected,action)?;
            if self.check(&out,scope.workspace)?<version{return Err(Error::BadFrame)}
            out
        };
        Ok(Response::Success{id:request.id.clone(),result:serde_json::to_value(result).map_err(|_|Error::Internal)?})
    }

    fn tasks(&self,backend:&impl Backend,scope:&Scope<'_>,request:&Request)->Result<Response,Error>{
        let permission=match request.op.as_str(){
            "jobs"|"job_events"=>Permission::Read,
            "job_cancel"|"job_retry"=>Permission::Manage,
            _=>return Err(Error::BadQuery)
        };
        if !scope.permissions.contains(&permission){
            return Err(Error::Forbidden)
        }
        if !request.valid_id()||!identity(scope.workspace)||!identity(self.repository){
            return Err(Error::BadQuery)
        }
        let mut data=request.args.clone();
        let map=data.as_object_mut().ok_or(Error::BadQuery)?;
        if map.get("workspace").and_then(|v|v.as_str())!=Some(scope.workspace)
            || map.remove("repository").as_ref().and_then(|v|v.as_str())!=Some(self.repository){
            return Err(Error::Forbidden)
        }
        let input:LocalInput=serde_json::from_value(serde_json::json!({"op":request.op,"data":data}))
            .map_err(|_|Error::BadQuery)?;
        match &input {
            LocalInput::JobEvents{after,..} if decimal(after).is_none()=>return Err(Error::BadCursor),
            LocalInput::JobEvents{job_id,..}|LocalInput::JobCancel{job_id,..}|LocalInput::JobRetry{job_id,..}
                if !identity(job_id)=>return Err(Error::BadQuery),
            _=>{}
        }
        self.check(&backend.status()?,scope.workspace)?;
        let mut out=serde_json::to_value(backend.jobs(scope,input)?).map_err(|_|Error::Internal)?;
        if out["op"].as_str()!=Some(request.op.as_str()){return Err(Error::BadFrame)}
        self.check(&backend.status()?,scope.workspace)?;
        Ok(Response::Success{id:request.id.clone(),result:out["data"].take()})
    }
}

#[cfg(test)]
mod tests;

#[cfg(feature="repository-sync")]
pub mod backend;
#[cfg(feature="repository-sync")]
pub mod driver;
pub mod port;
#[cfg(any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64")))]
pub mod bindings;
#[cfg(all(feature="repository-sync",any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64"))))]
pub mod registry;
#[cfg(all(feature="repository-sync",any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64"))))]
pub mod host;
#[cfg(all(feature="repository-sync",any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64"))))]
pub mod fleet;
#[cfg(all(feature="repository-sync",feature="native"))]
pub mod publisher;
#[cfg(all(feature="repository-sync",feature="native"))]
pub mod pipeline;


#[cfg(all(feature="repository-sync",feature="native",any(
    all(target_os="linux",target_arch="x86_64"),
    all(target_os="macos",any(target_arch="aarch64",target_arch="x86_64")),
    all(windows,target_arch="x86_64")
)))]
pub(crate) mod installed;
