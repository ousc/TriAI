//! A live repository belongs to one authorized workspace. Only the host may
//! construct recipes, acquire the private store or publish prepared snapshots.
use super::{identity,Action,Backend,Binding,Branch,Error,Failure,Selection,Status};
use std::{collections::BTreeMap,path::Path,time::{SystemTime,UNIX_EPOCH}};
use triai_analysis::workspace::{sync::{self,Job,Mirror,Plan,Prepared,Scheduler,State},sync_store::Store};
use triai_core::workspace::{Inputs,Selection as CoreSelection};

/// Pre-authorized pair, including its resolved dependency mounts. The branch
/// selector is the only build input the management request can supply.
#[derive(Clone)]
pub struct Recipe{
    pub profile:String,
    pub dependencies:String,
    pub inputs:Inputs,
}

pub struct Manager{
    workspace:String,
    recipes:BTreeMap<(String,String),Inputs>,
    bindings:BTreeMap<String,Binding>,
    scheduler:Scheduler,
    store:Store,
    stopped:Option<Error>,
}

fn error(e:sync::Failure)->Error{
    match e{
        sync::Failure::Unauthorized=>Error::Forbidden,
        sync::Failure::Cancelled=>Error::Cancelled,
        sync::Failure::Missing|sync::Failure::Invalid=>Error::BadQuery,
        sync::Failure::Offline|sync::Failure::Build=>Error::Internal,
    }
}
pub(super) fn public(e:sync::Failure)->Failure{
    match e{
        sync::Failure::Offline=>Failure::Offline,
        sync::Failure::Unauthorized=>Failure::Forbidden,
        sync::Failure::Missing=>Failure::Missing,
        sync::Failure::Build=>Failure::BuildFailed,
        sync::Failure::Cancelled=>Failure::Cancelled,
        sync::Failure::Invalid=>Failure::Internal,
    }
}
impl Manager{
    /// Retain the exclusive store for the lifetime of the management port.
    /// Callers re-open with a fresh trusted catalog after a grant change.
    pub fn open(root:&Path,workspace:&str,repository:&str,interval_secs:u64,now:u64,recipes:Vec<Recipe>)->Result<Self,Error>{
        if !identity(workspace)||!identity(repository)||!super::valid_interval(interval_secs){
            return Err(Error::BadQuery)
        }
        let mut approved=BTreeMap::new();
        for recipe in recipes{
            if recipe.inputs.workspace!=workspace||recipe.inputs.root.repository!=repository{
                return Err(Error::Forbidden)
            }
            if !identity(&recipe.profile)||!identity(&recipe.dependencies)||recipe.inputs.validate().is_err()
                ||approved.insert((recipe.profile,recipe.dependencies),recipe.inputs).is_some(){
                return Err(Error::BadQuery)
            }
        }
        let (store,scheduler)=Store::open(root,workspace,repository,interval_secs,now).map_err(error)?;
        let bindings=if store.metadata().is_empty(){BTreeMap::new()}
            else{serde_json::from_slice(store.metadata()).map_err(|_|Error::InvalidBase)?};
        let manager=Self{workspace:workspace.into(),recipes:approved,bindings,scheduler,store,stopped:None};
        if manager.state().repository!=repository{return Err(Error::Forbidden)}
        // Never resume private inputs from disk on the authority of a handle
        // alone. The approved bytes, roots and all mounts must still agree.
        if manager.bindings.len()!=manager.state().branches.values().filter(|b|b.tracked).count(){
            return Err(Error::InvalidBase)
        }
        for (id,branch) in &manager.state().branches{
            if branch.inputs.workspace!=workspace || branch.inputs.root.repository!=repository{return Err(Error::Forbidden)}
            if branch.tracked{
                let binding=manager.bindings.get(id).ok_or(Error::InvalidBase)?;
                if binding.tracking!=*id || manager.resolve(binding)?!=branch.inputs{return Err(Error::Forbidden)}
            }
        }
        manager.status()?;
        Ok(manager)
    }

    pub fn state(&self)->&State{self.scheduler.state()}
    #[cfg(all(feature="native",any(target_os="linux",target_os="macos",windows)))]
    pub(super) fn pristine(&self)->bool{
        let state=self.state();
        !self.store.restored() && self.bindings.is_empty() && self.store.metadata().is_empty()
            && state.revision==1 && state.generation==0 && state.enabled && !state.paused
            && !state.running && !state.manual_pending && state.default.is_none()
            && state.branches.is_empty()
    }
    fn live(&self)->Result<(),Error>{
        if let Some(reason)=self.stopped{return Err(reason)}
        Ok(())
    }
    fn resolve(&self,b:&Binding)->Result<Inputs,Error>{
        if !identity(&b.tracking){return Err(Error::BadQuery)}
        let mut inputs=self.recipes.get(&(b.profile.clone(),b.dependencies.clone())).ok_or(Error::Forbidden)?.clone();
        inputs.root=b.selection.mount(&self.state().repository)?;
        Ok(inputs)
    }
    fn persist(&mut self)->Result<(),Error>{
        let metadata=serde_json::to_vec(&self.bindings).map_err(|_|Error::Internal)?;
        if let Err(e)=self.store.save_with(&self.scheduler,&metadata){
            // A failed fsync can have an ambiguous result. Fail closed rather
            // than accepting another write against an unconfirmed revision.
            let failure=error(e);
            self.stopped=Some(failure);
            let _=self.scheduler.cancel(0);
            return Err(failure)
        }
        Ok(())
    }

    pub fn change_at(&mut self,expected:u64,action:Action,now:u64)->Result<Status,Error>{
        self.live()?;
        if self.state().revision!=expected{return Err(Error::StaleParent)}
        match action{
            Action::Status=>return Err(Error::BadQuery),
            Action::Configure{enabled,paused,interval_seconds}=>self.scheduler.configure(enabled,paused,interval_seconds,now).map_err(error)?,
            Action::Sync=>self.scheduler.manual(now).map_err(error)?,
            Action::Cancel=>self.scheduler.cancel(now).map_err(error)?,
            Action::SetDefault{tracking}=>self.scheduler.set_default(&tracking).map_err(error)?,
            Action::Untrack{tracking}=>{
                self.scheduler.untrack(&tracking,now).map_err(error)?;
                self.bindings.remove(&tracking);
            }
            Action::Track(binding)=>{
                let inputs=self.resolve(&binding)?;
                self.scheduler.track(binding.tracking.clone(),inputs,now).map_err(error)?;
                self.bindings.insert(binding.tracking.clone(),binding);
            }
            Action::Rebind(binding)=>{
                let inputs=self.resolve(&binding)?;
                self.scheduler.rebind(&binding.tracking,inputs,now).map_err(error)?;
                self.bindings.insert(binding.tracking.clone(),binding);
            }
        }
        if self.state().revision!=expected{self.persist()?}
        self.status()
    }
    pub fn begin(&mut self,now:u64)->Result<Option<Job>,Error>{
        self.begin_on_change(now,false)
    }
    pub(super) fn begin_on_change(&mut self,now:u64,dirty:bool)->Result<Option<Job>,Error>{
        self.live()?;
        let job=self.scheduler.begin_on_change(now,dirty).map_err(error)?;
        if job.is_some(){self.persist()?}
        Ok(job)
    }
    /// The publisher must be idempotent under crash recovery and recheck
    /// authorization before installing the snapshot in the publication store.
    pub fn finish(&mut self,prepared:Prepared,now:u64,mirror:&impl Mirror,
        publish:impl FnMut(&Plan)->Result<String,sync::Failure>)->Result<(),Error>{
        self.live()?;
        self.scheduler.finish(now,prepared,mirror,publish).map_err(error)?;
        self.persist()
    }
    pub fn interrupt(&mut self,now:u64)->Result<(),Error>{
        self.live()?;
        if self.state().running{
            self.scheduler.cancel(now).map_err(error)?;
            self.scheduler.manual(now).map_err(error)?;
            self.persist()?;
        }
        Ok(())
    }
    /// Per-repository grant revocation also invalidates an active worker.
    pub fn revoke(&mut self,now:u64)->Result<(),Error>{
        self.live()?;
        self.stopped=Some(Error::Forbidden);
        self.scheduler.cancel(now).map_err(error)?;
        self.persist()
    }
}
impl Backend for Manager{
    fn status(&self)->Result<Status,Error>{
        self.live()?;
        let s=self.state();
        let mut branches=Vec::new();
        let mut last_success=None;
        let mut failure=None;
        for (id,branch) in &s.branches{
            if !branch.tracked{continue}
            let binding=self.bindings.get(id).ok_or(Error::InvalidBase)?;
            last_success=last_success.max(branch.last_success);
            failure=failure.or(branch.failure.map(public));
            branches.push(Branch{
                tracking:id.clone(),
                selection:match &branch.inputs.root.selection{
                    CoreSelection::Branch(name)=>Selection::Branch(name.clone()),
                    CoreSelection::Commit(commit)=>Selection::Commit(commit.clone()),
                },
                profile:binding.profile.clone(),dependencies:binding.dependencies.clone(),
                generation:s.generation.to_string(),remote_commit:branch.observed.clone(),
                published_commit:branch.published.as_ref().map(|p|p.commit.clone()),
                release:branch.published.as_ref().map(|p|p.release.clone()),
                missing:branch.disconnected,last_success:branch.last_success.map(|t|t.to_string()),
                failure:branch.failure.map(public),
            });
        }
        let out=Status{workspace:self.workspace.clone(),repository:s.repository.clone(),
            revision:s.revision.to_string(),enabled:s.enabled,paused:s.paused,interval_seconds:s.interval_secs,
            running:s.running,manual_pending:s.manual_pending,default_tracking:s.default.clone(),
            last_success:last_success.map(|t|t.to_string()),
            next_sync:(!s.paused && (s.enabled||s.manual_pending)).then(||s.next_sync.to_string()),failure,branches};
        out.check(&self.workspace,&s.repository)?;
        Ok(out)
    }
    fn change(&mut self,expected:u64,action:Action)->Result<Status,Error>{
        let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|Error::Internal)?.as_secs();
        self.change_at(expected,action,now)
    }
}

#[cfg(all(test,any(target_os="linux",target_os="macos")))]
mod tests{
    use super::*;
    use crate::{coverage::Caller,protocol::{Permission,Request,Scope,Response}};
    use crate::repository_sync::Access;
    use std::collections::BTreeSet;
    use serde_json::json;

    fn recipe(profile:&str,lock:&str)->Recipe{
        Recipe{profile:profile.into(),dependencies:lock.into(),inputs:Inputs{
            workspace:"w".into(),root:Selection::Branch("main".into()).mount("r").unwrap(),
            dependencies:BTreeMap::new(),producer:"trusted-compiler".into(),
            configuration:format!("private:{profile}").into_bytes(),coverage:vec![1],
        }}
    }
    fn binding()->Binding{
        Binding{tracking:"stable".into(),selection:Selection::Branch("topic/next".into()),profile:"debug".into(),dependencies:"a".into()}
    }
    fn open(path:&Path)->Manager{
        Manager::open(path,"w","r",60,10,vec![recipe("debug","a"),recipe("release","b")]).unwrap()
    }
    #[test]
    fn durable_management_requires_a_registered_pair_and_current_revision(){
        let dir=tempfile::tempdir().unwrap();
        let mut host=open(dir.path());
        let access=Access{repository:"r",profiles:&BTreeSet::from(["debug".into(),"release".into()]),
            dependencies:&BTreeSet::from(["a".into(),"b".into()])};
        let scope=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Manage])};
        let mut request=Request{id:"c".into(),op:super::super::OP.into(),
            args:json!({"workspace":"w","repository":"r","revision":"1","action":"track",
                "profile":"debug","dependencies":"b","tracking":"stable","selection":{"branch":"topic/next"}})};
        let page=Caller::Desktop("repositories");
        assert!(matches!(access.dispatch(&mut host,page,&scope,&request),Err(Error::Forbidden)));
        assert_eq!(host.state().revision,1);
        request.args["dependencies"]=json!("a");
        let Response::Success{result,..}=access.dispatch(&mut host,page,&scope,&request).unwrap()else{panic!()};
        assert_eq!(result["branches"][0]["selection"]["branch"],"topic/next");
        assert!(!result.to_string().contains("trusted-compiler"));
        assert!(matches!(access.dispatch(&mut host,page,&scope,&request),Err(Error::StaleParent)));
        let narrowed=Access{repository:"r",profiles:access.profiles,dependencies:&BTreeSet::from(["b".into()])};
        let status=Request{id:"s".into(),op:super::super::OP.into(),
            args:json!({"workspace":"w","repository":"r","action":"status"})};
        assert!(matches!(narrowed.dispatch(&mut host,page,&scope,&status),Err(Error::Forbidden)));
        let saved=host.status().unwrap();
        drop(host);
        assert!(matches!(Manager::open(dir.path(),"w","r",60,10,vec![]),Err(Error::Forbidden)));
        let mut changed=recipe("debug","a");
        changed.inputs.configuration.push(0);
        assert!(matches!(Manager::open(dir.path(),"w","r",60,10,vec![changed]),Err(Error::Forbidden)));
        let mut host=open(dir.path());
        assert_eq!(host.status().unwrap(),saved);
        let mut next=binding();
        next.selection=Selection::Commit("a".repeat(40));
        next.profile="release".into();
        next.dependencies="b".into();
        let updated=host.change_at(2,Action::Rebind(next),12).unwrap();
        drop(host);
        assert_eq!(open(dir.path()).status().unwrap(),updated);
    }
    #[test]
    fn restart_and_shutdown_do_not_lose_work_or_restore_revoked_handles(){
        let dir=tempfile::tempdir().unwrap();
        let mut host=open(dir.path());
        host.change_at(1,Action::Track(binding()),11).unwrap();
        let job=host.begin(11).unwrap().unwrap();
        drop(host);
        let mut host=open(dir.path());
        assert!(host.status().unwrap().manual_pending);
        let next=host.begin(12).unwrap().unwrap();
        assert!(next.generation()>job.generation());
        host.interrupt(13).unwrap();
        assert!(host.status().unwrap().manual_pending);
        drop(host);
        let mut host=open(dir.path());
        let _active=host.begin(14).unwrap().unwrap();
        host.revoke(15).unwrap();
        assert_eq!(host.status(),Err(Error::Forbidden));
        assert!(matches!(host.begin(16),Err(Error::Forbidden)));
        drop(host);
        let mut host=open(dir.path());
        let rev=host.state().revision;
        host.change_at(rev,Action::Untrack{tracking:"stable".into()},17).unwrap();
        drop(host);
        assert!(open(dir.path()).status().unwrap().branches.is_empty());
    }

    #[test]
    fn published_status_survives_failure_and_rejects_late_candidates(){
        use triai_core::workspace::{Mount,Revision};
        use std::sync::atomic::AtomicBool;
        struct Source(bool);
        impl Mirror for Source{
            fn refresh(&mut self,_:&str,_:&AtomicBool)->Result<(),sync::Failure>{
                if self.0{Ok(())}else{Err(sync::Failure::Offline)}
            }
            fn resolve(&self,_:&Mount)->Result<Revision,sync::Failure>{
                Ok(Revision{commit:"a".repeat(40),tree:"b".repeat(40),parents:vec![],changes:BTreeMap::new()})
            }
            fn is_ancestor(&self,_:&str,_:&str,_:&str)->Result<bool,sync::Failure>{Ok(true)}
        }
        let dir=tempfile::tempdir().unwrap();
        let mut source=Source(true);
        let mut host=open(dir.path());
        host.change_at(1,Action::Track(binding()),11).unwrap();
        let plan=host.begin(11).unwrap().unwrap().prepare(&mut source);
        host.finish(plan,12,&source,|_|Ok("v1".into())).unwrap();
        drop(host);
        let mut host=open(dir.path());
        source.0=false;
        let plan=host.begin(72).unwrap().unwrap().prepare(&mut source);
        host.finish(plan,73,&source,|_|panic!("offline publish")).unwrap();
        drop(host);
        let mut host=open(dir.path());
        let status=host.status().unwrap();
        assert_eq!(status.last_success.as_deref(),Some("12"));
        assert_eq!(status.failure,Some(Failure::Offline));
        assert_eq!(status.branches[0].release.as_deref(),Some("v1"));
        assert_eq!(status.branches[0].published_commit,Some("a".repeat(40)));
        source.0=true;
        let plan=host.begin(78).unwrap().unwrap().prepare(&mut source);
        let rev=host.state().revision;
        host.change_at(rev,Action::Untrack{tracking:"stable".into()},79).unwrap();
        assert_eq!(host.finish(plan,80,&source,|_|panic!("late publish")),Err(Error::Cancelled));
        assert!(host.status().unwrap().branches.is_empty());
    }
}
