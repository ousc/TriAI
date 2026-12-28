//! One worker per repository. The persisted scheduler is the only source of
//! deadlines, retry policy, generation numbers and branch visibility.
//! Fetch and candidate construction never hold the management mutex.
use super::{Action,Backend,Status,backend::{Manager,public}};
use crate::{jobs::{Jobs,Outcome,Phase},protocol::{Error,Scope,Permission,local::{LocalInput,LocalOutput}}};
use std::{
    collections::{BTreeMap,BTreeSet,VecDeque},
    sync::{Arc,Condvar,Mutex,MutexGuard},
    thread::{self,JoinHandle},
    time::{Duration,SystemTime,UNIX_EPOCH},
};
use triai_analysis::workspace::{mirror::GitMirror,sync::{Failure,Job,Mirror,Plan}};
use triai_core::workspace::{Mount,Revision};
use triai_analysis::workspace::watch::Watch;
use std::time::Instant;

#[derive(Default)]
struct LocalChanges {
    roots:BTreeSet<String>,
    watch:Option<Watch>,
}

/// Supplied by the trusted host. This callback must not re-enter the driver.
pub type Authorization=Arc<dyn Fn()->Result<(),Error>+Send+Sync>;

#[cfg(feature="native")]
pub(super) enum Dispatch {
    LocalUser,
    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    Terminal,
}

/// A committed pin. A callback must check its own index schema and
/// configuration, and be idempotent across host restarts.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct IndexTask{
    pub tracking:String,
    pub mount:Mount,
    pub release:String,
    pub fingerprint:String,
}
type Indexer=Box<dyn FnMut(&IndexTask)->Result<(),Failure>+Send>;

struct Authorized<'a>{
    mirror:&'a mut GitMirror,
    check:&'a Authorization,
}

impl Authorized<'_>{
    fn allowed(&self)->Result<(),Failure>{
        (self.check)().map_err(|_|Failure::Unauthorized)
    }
}

impl Mirror for Authorized<'_>{
    fn refresh(&mut self,id:&str,stop:&std::sync::atomic::AtomicBool)->Result<(),Failure>{
        self.allowed()?;
        self.mirror.refresh(id,stop)?;
        self.allowed()
    }
    fn resolve(&self,mount:&Mount)->Result<Revision,Failure>{
        self.allowed()?;
        self.mirror.resolve(mount)
    }
    fn is_ancestor(&self,id:&str,old:&str,new:&str)->Result<bool,Failure>{
        self.allowed()?;
        self.mirror.is_ancestor(id,old,new)
    }
}

struct Control{
    manager:Manager,
    stopped:bool,
    jobs:Jobs,
    generations:BTreeMap<u64,String>,
    history:VecDeque<String>,
    current:Option<String>,
    retry:Option<(String,u64)>,
}

impl Control{
    fn enqueue(&mut self)->Result<String,Error>{
        if let Some(id)=&self.current{return Ok(id.clone())}
        let id=self.jobs.create(self.manager.state().revision.to_string())?;
        self.current=Some(id.clone());
        self.retry=None;
        self.history.push_back(id.clone());
        while self.history.len()>1024{
            let old=self.history.pop_front().ok_or(Error::Internal)?;
            self.jobs.discard_terminal(&old);
            self.generations.retain(|_,v|*v!=old);
        }
        Ok(id)
    }
    fn retire(&mut self,id:&str,phase:Phase){
        if self.current.as_deref()==Some(id){self.current=None;}
        if matches!(phase,Phase::Cancelled|Phase::Failed)&&self.current.is_none(){
            self.retry=Some((id.into(),self.manager.state().revision));
        }
    }
    fn cancel(&mut self,id:&str)->Result<(),Error>{
        self.jobs.checkpoint(id,Phase::Cancelled)?;
        self.retire(id,Phase::Cancelled);
        Ok(())
    }
    fn finish(&mut self,id:&str,outcome:Outcome)->Result<(),Error>{
        let phase=self.jobs.finish(id,outcome)?;
        self.retire(id,phase);
        Ok(())
    }
    fn edit(&mut self,expected:u64,action:Action,now:u64)->Result<Status,Error>{
        let retarget=matches!(&action,Action::Track(_)|Action::Rebind(_)|Action::Untrack{..});
        let status=self.manager.change_at(expected,action,now)?;
        // A pending scan must not inherit a handle issued for another set
        // of inputs. A stale cancellation would otherwise stop the new scan.
        if retarget{
            if let Some(id)=self.current.clone(){self.cancel(&id)?;}
            self.retry=None;
        }
        if !status.running&&!status.manual_pending{
            if let Some(id)=self.current.clone(){self.cancel(&id)?;}
        }else if status.manual_pending{
            self.enqueue()?;
        }
        Ok(status)
    }
    fn pins(&self)->Vec<IndexTask>{
        self.manager.state().branches.iter().filter(|(_,b)|b.tracked).filter_map(|(tracking,b)|{
            let p=b.published.as_ref()?;
            Some(IndexTask{tracking:tracking.clone(),mount:b.inputs.root.clone(),release:p.release.clone(),fingerprint:p.fingerprint.clone()})
        }).collect()
    }
}

struct Shared{
    control:Mutex<Control>,
    changed:Condvar,
    authorize:Authorization,
    clock:Box<dyn Fn()->u64+Send+Sync>,
}

impl Shared{
    fn lock(&self)->Result<MutexGuard<'_,Control>,Error>{
        self.control.lock().map_err(|_|Error::Internal)
    }
    fn next(&self,mirror:&GitMirror,local:&mut LocalChanges)->Result<Option<(Job,String)>,Error>{
        let mut control=self.lock()?;
        while !control.stopped{
            let now=(self.clock)();
            let state=control.manager.state();
            if state.running{return Err(Error::Internal)}
            let roots:BTreeSet<_>=state.branches.values().filter(|b|state.enabled&&!state.paused&&b.tracked)
                .flat_map(|b|std::iter::once(&b.inputs.root).chain(b.inputs.dependencies.values()))
                .filter(|m|mirror.local_source(&m.repository)).map(|m|m.repository.clone()).collect();
            if local.roots!=roots {
                // Recursive watcher setup and teardown may block. Recheck
                // the tracked set on return before using any notification.
                drop(control);
                (self.authorize)()?;
                local.watch=None;
                if !roots.is_empty(){
                    let ids:Vec<_>=roots.iter().cloned().collect();
                    let interval=Duration::MAX;
                    local.watch=Some(Watch::open(mirror.registry(),&ids,interval)
                        .unwrap_or_else(|_|Watch::poll_only(interval)));
                }
                local.roots=roots;
                control=self.lock()?;
                continue;
            }
            if state.paused||(!state.enabled&&!state.manual_pending)||!state.branches.values().any(|b|b.tracked){
                control=self.changed.wait(control).map_err(|_|Error::Internal)?;
                continue;
            }
            // The persisted scheduler owns periodic and manual scans, even
            // when the native watcher failed. Drain only coalesced hints.
            let dirty=if let Some(watch)=local.watch.as_mut(){
                watch.poll(Instant::now(),|_|Ok::<(),Error>(()))?.is_some()
            }else{false};
            if state.manual_pending||state.next_sync<=now||dirty{
                // The running checkpoint must reach durable storage before
                // any fetch, even on a startup catch-up.
                (self.authorize)()?;
                let Some(job)=control.manager.begin_on_change(now,dirty)? else{continue};
                let id=control.enqueue()?;
                control.generations.insert(job.generation(),id.clone());
                control.jobs.advance(&id,Phase::Capturing)?;
                return Ok(Some((job,id)))
            }else{
                // Unix timestamps survive restart. Bound monotonic sleeps so
                // wall-clock corrections are noticed even without UI traffic.
                let wait=Duration::from_secs((state.next_sync-now).min(if local.watch.is_some(){1}else{60}));
                control=self.changed.wait_timeout(control,wait).map_err(|_|Error::Internal)?.0;
            }
        }
        Ok(None)
    }

    fn run<T>(&self,mut mirror:GitMirror,
        mut build:impl FnMut(&Plan,&GitMirror,&dyn Fn()->bool)->Result<T,Failure>,
        mut publish:impl FnMut(&Plan,T)->Result<String,Failure>,
        mut index:Option<Indexer>,
    )->Result<(),Error>{
        // The persisted published pins are the recovery queue, including a
        // crash after commit but before a secondary index was installed.
        let mut indexed=BTreeMap::new();
        if let Some(callback)=index.as_mut(){
            let pins=self.lock()?.pins();
            if !pins.is_empty(){
                let (id,revision)={
                    let mut control=self.lock()?;
                    let revision=control.manager.state().revision;
                    let id=control.jobs.create(revision.to_string())?;
                    control.jobs.checkpoint(&id,Phase::Indexing)?;
                    (id,revision)
                };
                let mut outcome=Outcome::default();
                self.index_pins(pins,&mut indexed,callback,&mut outcome)?;
                self.finish_index(&id,revision,outcome)?;
            }
        }
        let mut local=LocalChanges::default();
        while let Some((job,id))=self.next(&mirror,&mut local)?{
            let mut authorized=Authorized{mirror:&mut mirror,check:&self.authorize};
            let prepared=job.prepare(&mut authorized);
            let work=prepared.plans().next().is_some();
            if work{
                let mut control=self.lock()?;
                if control.stopped{return Ok(())}
                if prepared.cancelled(){continue}
                control.jobs.advance(&id,Phase::Analyzing)?;
            }
            let mut candidates=BTreeMap::new();
            for plan in prepared.plans(){
                if prepared.cancelled(){break}
                let candidate=authorized.allowed().and_then(|_|build(plan,authorized.mirror,&||{
                    prepared.cancelled()||(self.authorize)().is_err()
                }));
                candidates.insert(plan.id.clone(),candidate);
            }
            let mut control=self.lock()?;
            if control.stopped{return Ok(())}
            if prepared.cancelled(){continue}
            if work{control.jobs.advance(&id,Phase::Merging)?;}
            let mut committing=false;
            let mut published=BTreeMap::new();
            let Control{manager,jobs,..}=&mut *control;
            let saved=manager.finish(prepared,(self.clock)(),&authorized,|plan|{
                authorized.allowed()?;
                let candidate=candidates.remove(&plan.id).ok_or(Failure::Build)??;
                if !committing{
                    jobs.advance(&id,Phase::Committing).map_err(|_|Failure::Build)?;
                    committing=true;
                }
                let release=publish(plan,candidate)?;
                published.insert(plan.id.clone(),release.clone());
                Ok(release)
            });
            if let Err(e)=saved{
                // A failed checkpoint cannot confirm a publication, even if
                // the native store committed before the persistence failure.
                let mut outcome=Outcome::default();
                outcome.fail(match e{
                    Error::Forbidden|Error::Unauthorized=>super::Failure::Forbidden,
                    Error::Cancelled=>super::Failure::Cancelled,
                    _=>super::Failure::Internal,
                });
                control.finish(&id,outcome)?;
                return Err(e)
            }
            // Snapshot this generation while holding the scheduler lock.
            // A retained pin, no-op scan or index repair produces no release.
            // The scheduler received its timestamp before the native commits.
            // Record confirmation only after finish persisted this generation
            // and before any secondary indexing (which may fail independently).
            let confirmed_at=(self.clock)();
            let branches=&control.manager.state().branches;
            let mut outcome=Outcome::published(published.into_iter().filter_map(|(key,id)|{
                let branch=branches.get(&key)?;
                (branch.tracked && branch.failure.is_none() &&
                    branch.published.as_ref().is_some_and(|pin|pin.release==id)).then_some(id)
            }).collect(),confirmed_at);
            for failure in branches.values().filter(|b|b.tracked).filter_map(|b|b.failure){
                outcome.fail(public(failure));
            }
            let mut pins=control.pins();
            pins.retain(|p|indexed.get(&p.tracking)!=Some(p));
            let indexing=index.is_some()&&!pins.is_empty()&&(!work||committing);
            if indexing{
                control.jobs.checkpoint(&id,Phase::Indexing)?;
                control.current=None;
            }else{
                control.finish(&id,outcome)?;
                drop(control);
                drop(candidates);
                continue
            }
            // Discard rejected candidates outside the lock. A candidate
            // may hold temporary storage, a lease or a cleanup callback.
            let revision=control.manager.state().revision;
            drop(control);
            drop(candidates);
            self.index_pins(pins,&mut indexed,index.as_mut().ok_or(Error::Internal)?,&mut outcome)?;
            self.finish_index(&id,revision,outcome)?;
        }
        Ok(())
    }

    fn finish_index(&self,id:&str,revision:u64,outcome:Outcome)->Result<(),Error>{
        let mut state=self.lock()?;
        if state.manager.state().revision==revision{
            state.finish(id,outcome)
        }else{
            // A later scan may already own the retry slot.
            state.jobs.finish(id,outcome).map(|_|())
        }
    }

    fn index_pins(&self,pins:Vec<IndexTask>,indexed:&mut BTreeMap<String,IndexTask>,
        callback:&mut Indexer,outcome:&mut Outcome)->Result<(),Error>{
        for pin in pins{
            {
                let control=self.lock()?;
                if control.stopped{outcome.fail(super::Failure::Cancelled);return Ok(())}
                if !control.manager.state().branches.get(&pin.tracking).is_some_and(|b|
                    b.tracked&&b.inputs.root==pin.mount&&b.published.as_ref().is_some_and(|p|
                        p.release==pin.release&&p.fingerprint==pin.fingerprint)){
                    continue
                }
            }
            (self.authorize)()?;
            match callback(&pin){
                Ok(())=>{indexed.insert(pin.tracking.clone(),pin);}
                Err(failure)=>outcome.fail(public(failure)),
            }
        }
        Ok(())
    }
}

pub struct Driver{
    shared:Arc<Shared>,
    worker:Option<JoinHandle<Result<(),Error>>>,
    routes:Option<BTreeSet<(String,Mount)>>,
}

#[cfg(all(feature="native",any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64"))))]
pub(super) struct SelectionPin {
    pub tracking:String,
    pub mount:Option<Mount>,
    pub release:String,
    pub fingerprint:String,
    pub generation:u64,
}

impl Driver{
    #[cfg(all(feature="native",any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64"))))]
    pub(super) fn select_pin(&self,release:Option<&str>)->Result<Option<SelectionPin>,Error>{
        let control=self.active()?;
        let state=control.manager.state();
        let mut found=None;
        for (id,branch) in &state.branches {
            if release.is_none() && (!branch.tracked || state.default.as_ref()!=Some(id)) {
                continue;
            }
            // Rebinding moves the head into history. Its original mount is
            // no longer in the scheduler row, so never infer it from inputs.
            let current=branch.published.iter().map(|p|(p,true));
            let history=branch.history.iter().filter(|_|release.is_some()).map(|p|(p,false));
            for (pin,head) in current.chain(history) {
                if release.is_some_and(|r|r!=pin.release){continue}
                if found.is_some(){return Err(Error::ReplayMismatch)}
                found=Some(SelectionPin{
                    tracking:id.clone(),
                    mount:head.then(||branch.inputs.root.clone()),
                    release:pin.release.clone(),fingerprint:pin.fingerprint.clone(),
                    generation:state.generation,
                });
            }
        }
        if release.is_none() && found.is_none(){return Err(Error::NoRelease)}
        Ok(found)
    }
    /// Build may run for a long time and should poll the cancellation
    /// callback. Publish is a short, atomic commit under the repository
    /// lock. It must not re-enter this driver or repeat candidate construction.
    pub fn start<T>(
        manager:Manager,mirror:GitMirror,
        build:impl FnMut(&Plan,&GitMirror,&dyn Fn()->bool)->Result<T,Failure>+Send+'static,
        publish:impl FnMut(&Plan,T)->Result<String,Failure>+Send+'static,
    )->Result<Self,Error>{
        Self::start_authorized(manager,mirror,build,publish,Arc::new(||Ok(())))
    }

    pub fn start_authorized<T>(
        manager:Manager,mirror:GitMirror,
        build:impl FnMut(&Plan,&GitMirror,&dyn Fn()->bool)->Result<T,Failure>+Send+'static,
        publish:impl FnMut(&Plan,T)->Result<String,Failure>+Send+'static,
        authorize:Authorization,
    )->Result<Self,Error>{
        Self::spawn(manager,mirror,build,publish,authorize,None,||{
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
        })
    }

    /// The index callback runs outside the manager lock and never changes
    /// which release was committed. Failed pins are retried on the next scan.
    pub fn start_indexed<T>(
        manager:Manager,mirror:GitMirror,
        build:impl FnMut(&Plan,&GitMirror,&dyn Fn()->bool)->Result<T,Failure>+Send+'static,
        publish:impl FnMut(&Plan,T)->Result<String,Failure>+Send+'static,
        authorize:Authorization,
        index:impl FnMut(&IndexTask)->Result<(),Failure>+Send+'static,
    )->Result<Self,Error>{
        Self::spawn(manager,mirror,build,publish,authorize,Some(Box::new(index)),||{
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
        })
    }

    /// Host-supplied Unix seconds; call wake after advancing a manual clock.
    pub fn start_with_clock<T>(
        manager:Manager,mirror:GitMirror,
        build:impl FnMut(&Plan,&GitMirror,&dyn Fn()->bool)->Result<T,Failure>+Send+'static,
        publish:impl FnMut(&Plan,T)->Result<String,Failure>+Send+'static,
        clock:impl Fn()->u64+Send+Sync+'static,
    )->Result<Self,Error>{
        Self::spawn(manager,mirror,build,publish,Arc::new(||Ok(())),None,clock)
    }

    fn spawn<T>(
        manager:Manager,mirror:GitMirror,
        build:impl FnMut(&Plan,&GitMirror,&dyn Fn()->bool)->Result<T,Failure>+Send+'static,
        publish:impl FnMut(&Plan,T)->Result<String,Failure>+Send+'static,
        authorize:Authorization,
        index:Option<Indexer>,
        clock:impl Fn()->u64+Send+Sync+'static,
    )->Result<Self,Error>{
        authorize()?;
        if manager.state().running{return Err(Error::Busy)}
        let workspace=manager.status()?.workspace;
        let jobs=Jobs::repository(workspace,&manager.state().repository,manager.state().revision)?;
        let mut control=Control{manager,stopped:false,jobs,generations:BTreeMap::new(),history:VecDeque::new(),current:None,retry:None};
        if control.manager.state().manual_pending{control.enqueue()?;}
        let shared=Arc::new(Shared{
            control:Mutex::new(control),
            changed:Condvar::new(),authorize,clock:Box::new(clock),
        });
        let runner=Arc::clone(&shared);
        let worker=thread::Builder::new().name("triai-repository-sync".into())
            .spawn(move||runner.run(mirror,build,publish,index)).map_err(|_|Error::Internal)?;
        Ok(Self{shared,worker:Some(worker),routes:None})
    }

    pub fn bound_to(&self,authorize:&Authorization)->bool{
        Arc::ptr_eq(&self.shared.authorize,authorize)
    }

    pub fn generation_job(&self,scope:&Scope<'_>,generation:u64)->Result<Option<String>,Error>{
        let control=self.active()?;
        control.jobs.authorize(scope,scope.workspace,Permission::Read)?;
        Ok(control.generations.get(&generation).cloned())
    }

    /// Share the live scheduler's cancellation and retry boundaries. A stale
    /// task ID can never cancel a newer generation or restart another branch.
    pub fn jobs(&self,scope:&Scope<'_>,input:LocalInput)->Result<LocalOutput,Error>{
        let mut control=self.active()?;
        self.dispatch_jobs(&mut control,scope,input)
    }

    // A native commit can outlive a client's deadline. Take the
    // scheduler lock once for the whole request, including both status checks.
    // Contention must never report Busy *after* executing a retry or cancel.
    #[cfg(feature="native")]
    pub(super) fn dispatch_locked(&self,channel:Dispatch,access:&super::Access<'_>,scope:&Scope<'_>,
        request:&crate::protocol::Request,live:&dyn Fn()->Result<(),Error>,
    )->Result<crate::protocol::Response,Error>{
        use std::{cell::RefCell,sync::TryLockError};
        struct Guard<'a>{
            channel:Dispatch,
            driver:&'a Driver,
            control:RefCell<MutexGuard<'a,Control>>,
            live:&'a dyn Fn()->Result<(),Error>,
        }
        impl Backend for Guard<'_>{
            fn status(&self)->Result<Status,Error>{
                (self.live)()?;
                self.control.borrow().manager.status()
            }
            fn change(&mut self,expected:u64,action:Action)->Result<Status,Error>{
                self.driver.edit_locked(self.control.get_mut(),expected,action,self.live)
            }
            fn jobs(&self,scope:&Scope<'_>,input:LocalInput)->Result<LocalOutput,Error>{
                (self.live)()?;
                let mut control=self.control.borrow_mut();
                match self.channel {
                    Dispatch::LocalUser => {}
                    #[cfg(all(target_os="linux",target_arch="x86_64"))]
                    Dispatch::Terminal => {
                        if let LocalInput::JobEvents{workspace,job_id,after}=&input{
                            return control.jobs.terminal_events(scope,workspace,job_id,after)
                        }
                    }
                }
                self.driver.dispatch_jobs(&mut control,scope,input)
            }
        }
        live()?;
        let control=self.shared.control.try_lock().map_err(|error|match error{
            TryLockError::WouldBlock=>Error::Busy,
            TryLockError::Poisoned(_)=>Error::Internal,
        })?;
        self.check_active(&control)?;
        let mut guard=Guard{channel,driver:self,control:RefCell::new(control),live};
        access.dispatch_granted(&mut guard,scope,request)
    }

    fn dispatch_jobs(&self,c:&mut Control,scope:&Scope<'_>,input:LocalInput)->Result<LocalOutput,Error>{
        match input{
            LocalInput::JobCancel{workspace,job_id}=>{
                c.jobs.authorize(scope,&workspace,Permission::Manage)?;
                c.jobs.state(&job_id)?;
                let cancelled=c.current.as_ref()==Some(&job_id);
                if cancelled{
                    let rev=c.manager.state().revision;
                    c.edit(rev,Action::Cancel,(self.shared.clock)())?;
                    self.shared.changed.notify_one();
                }
                Ok(LocalOutput::JobCancel{cancelled})
            }
            LocalInput::JobRetry{workspace,job_id}=>{
                c.jobs.authorize(scope,&workspace,Permission::Manage)?;
                let rev=c.manager.state().revision;
                if c.retry.as_ref()!=Some(&(job_id,rev))||c.current.is_some(){return Err(Error::StaleParent)}
                c.edit(rev,Action::Sync,(self.shared.clock)())?;
                self.shared.changed.notify_one();
                Ok(LocalOutput::JobRetry{job_id:c.current.clone().ok_or(Error::Internal)?})
            }
            request=>c.jobs.handle(scope,request),
        }
    }

    /// Restrict future tracking changes to the host's installed destinations.
    #[cfg(feature="native")]
    pub(super) fn with_routes(mut self,routes:BTreeSet<(String,Mount)>)->Self{
        self.routes=Some(routes);
        self
    }

    fn active(&self)->Result<MutexGuard<'_,Control>,Error>{
        let control=self.shared.lock()?;
        self.check_active(&control)?;
        Ok(control)
    }

    fn check_active(&self,control:&Control)->Result<(),Error>{
        (self.shared.authorize)()?;
        if self.worker.as_ref().is_none_or(JoinHandle::is_finished){return Err(Error::Internal)}
        if control.stopped{return Err(Error::Cancelled)}
        Ok(())
    }

    /// Re-evaluate the deadline without forcing an automatic or manual run.
    /// The mutex prevents a lost wakeup between inspecting state and sleeping.
    pub fn wake(&self)->Result<(),Error>{
        let _control=self.active()?;
        self.shared.changed.notify_one();
        Ok(())
    }

    fn stop(&mut self,revoked:bool)->Result<(),Error>{
        let Some(worker)=self.worker.take() else{return Ok(())};
        let interrupted=self.shared.lock().and_then(|mut control|{
            control.stopped=true;
            let now=(self.shared.clock)();
            let result=if revoked{control.manager.revoke(now)}else{control.manager.interrupt(now)};
            self.shared.changed.notify_one();
            result
        });
        let joined=worker.join().map_err(|_|Error::Internal)?;
        interrupted.and(joined)
    }

    /// Cancel the active token and save a pending retry before waiting for
    /// the worker to release the mirror. A user cancellation stays cancelled.
    pub fn shutdown(mut self)->Result<(),Error>{self.stop(false)}

    /// Host-side repository revocation cancels rather than rescheduling work.
    pub fn revoke(mut self)->Result<(),Error>{self.stop(true)}
}

impl Backend for Driver{
    fn jobs(&self,scope:&Scope<'_>,input:LocalInput)->Result<LocalOutput,Error>{
        Driver::jobs(self,scope,input)
    }
    fn status(&self)->Result<Status,Error>{
        self.active()?.manager.status()
    }
    fn change(&mut self,expected:u64,action:Action)->Result<Status,Error>{
        let mut control=self.active()?;
        self.edit_locked(&mut control,expected,action,||Ok(()))
    }
}

impl Driver{
    fn edit_locked(&self,control:&mut Control,expected:u64,action:Action,live:impl FnOnce()->Result<(),Error>)->Result<Status,Error>{
        if let (Some(routes),Action::Track(binding)|Action::Rebind(binding))=(&self.routes,&action){
            let mount=binding.selection.mount(&control.manager.state().repository)?;
            if !routes.contains(&(binding.tracking.clone(),mount)){return Err(Error::Forbidden)}
        }
        live()?;
        let status=control.edit(expected,action,(self.shared.clock)())?;
        self.shared.changed.notify_one();
        Ok(status)
    }
}

impl Drop for Driver{
    fn drop(&mut self){let _=self.stop(false);}
}

#[cfg(all(test,any(target_os="linux",target_os="macos")))]
mod tests{
    use super::*;
    use super::super::{Binding,Selection,backend::Recipe};
    use std::{
        env,fs,os::unix::fs::PermissionsExt,path::PathBuf,process::Command,
        sync::{atomic::{AtomicU64,Ordering},mpsc},time::Instant,
    };
    use triai_core::workspace::Inputs;

    struct Fixture{
        root:tempfile::TempDir,
        git:PathBuf,
    }
    impl Fixture{
        fn new()->Self{
            let root=tempfile::tempdir().unwrap();
            fs::set_permissions(root.path(),fs::Permissions::from_mode(0o700)).unwrap();
            let git=env::split_paths(&env::var_os("PATH").unwrap())
                .map(|dir|dir.join("git")).find(|p|p.is_absolute()&&p.is_file()).unwrap();
            let f=Self{root,git};
            fs::create_dir(f.source()).unwrap();
            f.command(&["init","--quiet","--template=","-b","main"]);
            f.commit("first");
            f
        }
        fn source(&self)->PathBuf{self.root.path().join("authorized")}
        fn command(&self,args:&[&str]){
            let result=Command::new(&self.git).current_dir(self.source()).env_clear()
                .env("PATH","/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM","1")
                .env("GIT_CONFIG_GLOBAL","/dev/null")
                .args(["-c","user.name=Fixture","-c","user.email=test@example.invalid"])
                .args(args).output().unwrap();
            assert!(result.status.success());
        }
        fn commit(&self,label:&str){self.command(&["commit","--quiet","--allow-empty","-m",label]);}
        fn mirror(&self)->GitMirror{
            let mut mirror=GitMirror::new(&self.git).unwrap();
            mirror.grant_local("app",&self.source()).unwrap();
            mirror
        }
        fn open(&self,now:u64)->Manager{
            let recipe=Recipe{profile:"standard".into(),dependencies:"base".into(),inputs:Inputs{
                workspace:"ws".into(),root:Self::binding().selection.mount("app").unwrap(),
                configuration:vec![1],coverage:vec![1],producer:"git".into(),dependencies:BTreeMap::new(),
            }};
            Manager::open(self.root.path(),"ws","app",10,now,vec![recipe]).unwrap()
        }
        fn binding()->Binding{
            Binding{tracking:"main".into(),selection:Selection::Branch("main".into()),
                profile:"standard".into(),dependencies:"base".into()}
        }
        fn tracked(&self)->Manager{
            let mut manager=self.open(100);
            let start=manager.state().revision;
            manager.change_at(start,Action::Track(Self::binding()),100).unwrap();
            manager
        }
    }

    fn change(driver:&mut Driver,action:Action)->Status{
        let revision=driver.status().unwrap().revision.parse().unwrap();
        driver.change(revision,action).unwrap()
    }
    fn wait(driver:&Driver,success:u64)->Status{
        let end=Instant::now()+Duration::from_secs(10);
        loop{
            let status=driver.status().unwrap();
            if !status.running&&status.last_success==Some(success.to_string()){return status}
            assert!(Instant::now()<end,"scheduler did not complete a successful cycle");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn phases(driver:&Driver,scope:&Scope<'_>,id:&str,expected:&[&str]){
        let until=Instant::now()+Duration::from_secs(10);
        loop{
            let LocalOutput::JobEvents{events,gap,..}=driver.jobs(scope,LocalInput::JobEvents{
                workspace:"ws".into(),job_id:id.into(),after:"0".into()
            }).unwrap() else{panic!()};
            assert!(!gap);
            let actual=events.iter().enumerate().map(|(i,event)|{
                let row:serde_json::Value=serde_json::from_str(event).unwrap();
                assert_eq!(row["sequence"],(i+1).to_string());
                row["phase"].as_str().unwrap().to_owned()
            }).collect::<Vec<_>>();
            if actual.len()>=expected.len()||Instant::now()>=until{
                assert_eq!(actual,expected);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn desktop_resumes_only_authorized_jobs_and_rejects_retargeted_handles(){
        use super::super::Access;
        use crate::{coverage::Caller,protocol::Request};
        use serde_json::{Value,json};
        let f=Fixture::new();
        let mut manager=f.tracked();
        let revision=manager.state().revision;
        manager.change_at(revision,Action::Configure{enabled:true,paused:true,interval_seconds:10},100).unwrap();
        let mut driver=Driver::spawn(manager,f.mirror(),|_,_,_|panic!("paused"),
            |_,_:()|panic!("paused"),Arc::new(||Ok(())),None,||100).unwrap();
        let queued=change(&mut driver,Action::Sync);
        let access=Access{repository:"app",profiles:&BTreeSet::from(["standard".into()]),
            dependencies:&BTreeSet::from(["base".into()])};
        let scope=Scope{workspace:"ws",permissions:&BTreeSet::from([Permission::Read,Permission::Manage])};
        let read=Scope{workspace:"ws",permissions:&BTreeSet::from([Permission::Read])};
        let tasks=Caller::Desktop("tasks");
        let request=|op:&str,mut args:Value|{
            let map=args.as_object_mut().unwrap();
            map.entry("workspace").or_insert(json!("ws"));
            map.entry("repository").or_insert(json!("app"));
            Request{id:"task-1".into(),op:op.into(),args}
        };
        let call=|driver:&mut Driver,req:Request|req.local_reply(access.dispatch(driver,tasks,&scope,&req)?);
        let list=request("jobs",json!({}));
        assert!(matches!(access.dispatch(&mut driver,Caller::Agent,&scope,&list),Err(Error::Forbidden)));
        let denied=Access{repository:"app",profiles:&BTreeSet::new(),dependencies:access.dependencies};
        assert!(matches!(denied.dispatch(&mut driver,tasks,&scope,&list),Err(Error::Forbidden)));
        let LocalOutput::Jobs{job_ids}=call(&mut driver,list).unwrap() else{panic!()};
        assert_eq!(job_ids.len(),1);
        let id=&job_ids[0];
        let resume=|after:&str|request("job_events",json!({"job_id":id,"after":after}));
        let LocalOutput::JobEvents{sequence,events,gap}=call(&mut driver,resume("0")).unwrap() else{panic!()};
        assert!(!gap && events.len()==1 && sequence=="1");
        let event:Value=serde_json::from_str(&events[0]).unwrap();
        assert_eq!(event,json!({"sequence":"1","phase":"queued","revision":queued.revision,"reset":false}));
        for foreign in [json!({"workspace":"else","job_id":id}),json!({"repository":"else","job_id":id})]{
            assert!(matches!(call(&mut driver,request("job_cancel",foreign)),Err(Error::Forbidden)));
        }
        let cancel=request("job_cancel",json!({"job_id":id}));
        assert!(matches!(access.dispatch(&mut driver,tasks,&read,&cancel),Err(Error::Forbidden)));
        assert!(matches!(call(&mut driver,resume("2")),Err(Error::BadCursor)));
        assert!(matches!(call(&mut driver,resume("00")),Err(Error::BadCursor)));
        assert!(matches!(call(&mut driver,request("jobs",json!({"path":"/"}))),Err(Error::BadQuery)));
        change(&mut driver,Action::Rebind(Fixture::binding()));
        assert!(matches!(call(&mut driver,cancel),Ok(LocalOutput::JobCancel{cancelled:false})));
        assert!(matches!(call(&mut driver,request("job_retry",json!({"job_id":id}))),Err(Error::StaleParent)));
        let LocalOutput::JobEvents{sequence,events,gap}=call(&mut driver,resume(&sequence)).unwrap() else{panic!()};
        assert!(!gap && events.len()==1 && sequence=="2");
        let event:Value=serde_json::from_str(&events[0]).unwrap();
        assert_eq!(event["phase"],"cancelled");
        assert!(matches!(call(&mut driver,resume(&sequence)),Ok(LocalOutput::JobEvents{events,gap:false,..}) if events.is_empty()));
        let LocalOutput::Jobs{job_ids}=call(&mut driver,request("jobs",json!({}))).unwrap() else{panic!()};
        assert_eq!(job_ids.len(),2);
        let current=job_ids.iter().find(|other|*other!=id).unwrap();
        assert!(matches!(call(&mut driver,request("job_cancel",json!({"job_id":current}))),Ok(LocalOutput::JobCancel{cancelled:true})));
        assert!(matches!(call(&mut driver,request("job_retry",json!({"job_id":current}))),Ok(LocalOutput::JobRetry{job_id}) if &job_id!=current));
        driver.shutdown().unwrap();
    }

    #[test]
    fn long_build_detects_revocation_without_a_management_request(){
        use std::sync::atomic::AtomicBool;
        let f=Fixture::new();
        let permit=Arc::new(AtomicBool::new(true));
        let check=permit.clone();
        let (signal,received)=mpsc::channel();
        let driver=Driver::start_authorized(f.tracked(),f.mirror(),move|_,_,cancelled|{
            signal.send("started").unwrap();
            let until=Instant::now()+Duration::from_secs(10);
            while !cancelled(){
                assert!(Instant::now()<until);
                thread::sleep(Duration::from_millis(5));
            }
            signal.send("stopped").unwrap();
            Err::<(),_>(Failure::Cancelled)
        },|_,_|panic!("revoked publication"),Arc::new(move||{
            if check.load(Ordering::Acquire){Ok(())}else{Err(Error::Forbidden)}
        })).unwrap();
        assert_eq!(received.recv_timeout(Duration::from_secs(10)).unwrap(),"started");
        permit.store(false,Ordering::Release);
        assert_eq!(received.recv_timeout(Duration::from_secs(10)).unwrap(),"stopped");
        driver.revoke().unwrap();
        assert!(f.open(120).state().branches["main"].published.is_none());
    }

    #[test]
    fn real_jobs_cancel_retry_and_repair_index_without_republishing(){
        let f=Fixture::new();
        let (build,entered)=mpsc::channel();
        let (commit,committed)=mpsc::channel();
        let (index,observed)=mpsc::channel();
        let mut fail=true;
        let mut driver=Driver::spawn(f.tracked(),f.mirror(),move|plan,_,cancelled|{
            build.send(plan.generation).unwrap();
            if plan.generation==1{
                let until=Instant::now()+Duration::from_secs(10);
                while !cancelled(){
                    assert!(Instant::now()<until);
                    thread::sleep(Duration::from_millis(5));
                }
                return Err(Failure::Cancelled)
            }
            Ok(plan.snapshot.root().commit.clone())
        },move|plan,oid|{
            assert_eq!(plan.snapshot.root().commit,oid);
            commit.send(plan.generation).unwrap();
            Ok(format!("v{}",plan.generation))
        },Arc::new(||Ok(())),Some(Box::new(move|pin:&IndexTask|{
            index.send(pin.release.clone()).unwrap();
            if std::mem::take(&mut fail){Err(Failure::Build)}else{Ok(())}
        })),||100).unwrap();
        let timeout=Duration::from_secs(10);
        let all=Scope{workspace:"ws",permissions:&BTreeSet::from([Permission::Read,Permission::Manage])};
        let read=Scope{workspace:"ws",permissions:&BTreeSet::from([Permission::Read])};
        assert_eq!(entered.recv_timeout(timeout).unwrap(),1);
        let first=driver.generation_job(&read,1).unwrap().unwrap();
        let cancel=||LocalInput::JobCancel{workspace:"ws".into(),job_id:first.clone()};
        assert!(matches!(driver.jobs(&read,cancel()),Err(Error::Forbidden)));
        change(&mut driver,Action::Sync);
        assert_eq!(driver.generation_job(&read,1).unwrap().as_ref(),Some(&first));
        assert!(matches!(driver.jobs(&all,cancel()),Ok(LocalOutput::JobCancel{cancelled:true})));
        phases(&driver,&read,&first,&["queued","capturing","analyzing","cancelled"]);
        let retry=|id:&str|LocalInput::JobRetry{workspace:"ws".into(),job_id:id.into()};
        let LocalOutput::JobRetry{job_id:second}=driver.jobs(&all,retry(&first)).unwrap() else{panic!()};
        assert_eq!(entered.recv_timeout(timeout).unwrap(),2);
        assert_eq!(committed.recv_timeout(timeout).unwrap(),2);
        assert_eq!(observed.recv_timeout(timeout).unwrap(),"v2");
        phases(&driver,&read,&second,&["queued","capturing","analyzing","merging","committing","indexing","failed"]);
        assert_eq!(driver.status().unwrap().branches[0].release.as_deref(),Some("v2"));
        assert!(matches!(driver.jobs(&all,retry(&first)),Err(Error::StaleParent)));
        assert!(matches!(driver.jobs(&all,cancel()),Ok(LocalOutput::JobCancel{cancelled:false})));
        let LocalOutput::JobRetry{job_id:third}=driver.jobs(&all,retry(&second)).unwrap() else{panic!()};
        assert_eq!(observed.recv_timeout(timeout).unwrap(),"v2");
        phases(&driver,&read,&third,&["queued","capturing","indexing","completed"]);
        assert!(committed.try_recv().is_err()&&entered.try_recv().is_err());
        f.commit("increment");
        change(&mut driver,Action::Sync);
        assert_eq!(entered.recv_timeout(timeout).unwrap(),4);
        assert_eq!(committed.recv_timeout(timeout).unwrap(),4);
        assert_eq!(observed.recv_timeout(timeout).unwrap(),"v4");
        let fourth=driver.generation_job(&read,4).unwrap().unwrap();
        phases(&driver,&read,&fourth,&["queued","capturing","analyzing","merging","committing","indexing","completed"]);
        driver.shutdown().unwrap();
        let recovered=f.open(101);
        let branch=&recovered.state().branches["main"];
        assert_eq!(branch.history.len(),1);
        assert_eq!(branch.history[0].release,"v2");
        assert_eq!(branch.published.as_ref().unwrap().release,"v4");
        // The recovering worker rechecks the last committed pin even if no
        // future fetch is due. It need not reconstruct or re-commit inputs.
        let (repair,restored)=mpsc::channel();
        let restarted=Driver::spawn(recovered,f.mirror(),
            |_,_,_|panic!("recovery must not re-analyze"),
            |_,_:()|panic!("recovery must not re-publish"),
            Arc::new(||Ok(())),Some(Box::new(move|pin:&IndexTask|{
                repair.send(pin.release.clone()).unwrap();
                Ok(())
            })),||101).unwrap();
        assert_eq!(restored.recv_timeout(timeout).unwrap(),"v4");
        assert!(matches!(restarted.jobs(&all,cancel()),Err(Error::BadQuery)));
        restarted.shutdown().unwrap();
    }

    #[test]
    fn stop_and_restart_during_build_then_pause_resume_and_timer(){
        let f=Fixture::new();
        let (entered,rx)=mpsc::channel();
        let mut driver=Driver::start_with_clock(f.tracked(),f.mirror(),move|plan,_,cancelled|{
            entered.send(plan.generation).unwrap();
            let end=Instant::now()+Duration::from_secs(10);
            while !cancelled(){
                assert!(Instant::now()<end);
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        },|_,_|panic!("cancelled build reached publisher"),||100).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(),1);
        let joined=change(&mut driver,Action::Sync);
        assert!(joined.running&&!joined.manual_pending);
        driver.shutdown().unwrap();
        let manager=f.open(101);
        assert!(manager.state().manual_pending);
        assert!(!manager.state().running);
        let time=Arc::new(AtomicU64::new(101));
        let clock=Arc::clone(&time);
        let mut driver=Driver::start_with_clock(manager,f.mirror(),
            |plan,_,_|Ok(plan.snapshot.root().commit.clone()),
            |plan,commit|{
                assert_eq!(plan.snapshot.root().commit,commit);
                Ok(format!("release:main/{}",plan.generation))
            },move||clock.load(Ordering::Acquire)).unwrap();
        let resumed=wait(&driver,101);
        assert_eq!(resumed.branches[0].release.as_deref(),Some("release:main/2"));
        let pause=|paused|Action::Configure{enabled:true,paused,interval_seconds:10};
        change(&mut driver,pause(true));
        time.store(125,Ordering::Release);
        let pending=change(&mut driver,Action::Sync);
        assert!(pending.paused&&pending.manual_pending&&!pending.running);
        change(&mut driver,pause(false));
        let same=wait(&driver,125);
        assert_eq!(same.branches[0].release,resumed.branches[0].release);
        f.commit("second");
        time.store(135,Ordering::Release);
        driver.wake().unwrap();
        let new=wait(&driver,135);
        assert_eq!(new.branches[0].release.as_deref(),Some("release:main/4"));
        assert_ne!(new.branches[0].published_commit,resumed.branches[0].published_commit);
        driver.shutdown().unwrap();
        let recovered=f.open(136);
        assert_eq!(recovered.state().branches["main"].history.len(),1);
        assert!(!recovered.state().manual_pending);
    }

    #[test]
    fn scheduled_fetch_runs_without_an_external_notification(){
        let f=Fixture::new();
        let mut manager=f.tracked();
        let revision=manager.state().revision;
        manager.change_at(revision,Action::Configure{enabled:true,paused:false,interval_seconds:1},100).unwrap();
        let clock=Arc::new(AtomicU64::new(100));
        let observe=clock.clone();
        let driver=Driver::start_with_clock(manager,f.mirror(),|_,_,_|Ok(()),
            |plan,()|Ok(format!("release:main/{}",plan.generation)),
            move||observe.load(Ordering::Acquire)).unwrap();
        let first=wait(&driver,100);
        f.commit("timer");
        clock.store(101,Ordering::Release);
        // No call to wake(), manual sync or a watcher. Only the periodic
        // condition-variable timeout can trigger this next generation.
        let second=wait(&driver,101);
        assert_ne!(first.branches[0].published_commit,second.branches[0].published_commit);
        driver.shutdown().unwrap();
    }

    #[test]
    fn revoked_worker_discards_late_candidate_and_does_not_queue_a_retry(){
        let f=Fixture::new();
        let (entered,rx)=mpsc::channel();
        let driver=Driver::start_with_clock(f.tracked(),f.mirror(),move|_,_,cancelled|{
            entered.send(()).unwrap();
            let end=Instant::now()+Duration::from_secs(10);
            while !cancelled(){
                assert!(Instant::now()<end);
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        },|_,_|panic!("revoked build reached publisher"),||100).unwrap();
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        driver.revoke().unwrap();
        let recovered=f.open(101);
        assert!(!recovered.state().manual_pending&&!recovered.state().running);
        assert!(recovered.state().branches["main"].published.is_none());
    }
}
