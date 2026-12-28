//! One scheduler per authorized repository. All timestamps are caller-supplied
//! Unix seconds. Save the checkpoint in the host's private workspace store.
//! Workers own their input snapshot. Only the scheduler may install a head.
use serde::{Deserialize,Serialize};
use std::{
    collections::{BTreeMap,BTreeSet},
    sync::{Arc,atomic::{AtomicBool,Ordering}},
};
use triai_core::workspace::{Inputs,Mount,Revision,Selection,Snapshot};

/// Closed errors only. Never expose Git diagnostics, credential prompts or URLs.
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Failure {Unauthorized,Offline,Missing,Invalid,Cancelled,Build}

/// refresh may read local refs or update a separate mirror only. resolve must
/// recheck authorization and observe the current selected ref, not a checkout.
pub trait Mirror {
    fn refresh(&mut self,repository:&str,cancelled:&AtomicBool)->Result<(),Failure>;
    fn resolve(&self,mount:&Mount)->Result<Revision,Failure>;
    fn is_ancestor(&self,repository:&str,old:&str,new:&str)->Result<bool,Failure>;
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    pub commit:String,
    pub fingerprint:String,
    pub release:String,
    pub published_at:u64,
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub inputs:Inputs,
    pub tracked:bool,
    pub observed:Option<String>,
    pub published:Option<Published>,
    pub history:Vec<Published>,
    pub last_success:Option<u64>,
    pub failure:Option<Failure>,
    pub disconnected:bool,
}

/// Contains private build inputs. Only project approved display fields to UI.
#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub repository:String,
    pub revision:u64,
    pub generation:u64,
    pub enabled:bool,
    pub paused:bool,
    pub interval_secs:u64,
    pub next_sync:u64,
    pub running:bool,
    pub manual_pending:bool,
    pub default:Option<String>,
    pub branches:BTreeMap<String,Branch>,
    failures:u32,
}

pub struct Scheduler{
    state:State,
    active:Option<Arc<AtomicBool>>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Mode {Initial,InputsChanged,FastForward,RecheckBaseline}

pub struct Plan{
    pub id:String,
    pub generation:u64,
    pub snapshot:Snapshot,
    pub previous:Option<Published>,
    pub mode:Mode,
}

pub struct Job {
    token:Arc<AtomicBool>,
    generation:u64,
    tracked:BTreeMap<String,(Inputs,Option<Published>)>,
}

struct Observation{
    observed:Option<String>,
    result:Result<Plan,Failure>,
}

pub struct Prepared {
    token:Arc<AtomicBool>,
    generation:u64,
    branches:BTreeMap<String,Observation>,
}

impl Prepared{
    /// Build these candidates outside the publication lock. Unchanged and
    /// unavailable branches never reach the build queue.
    pub fn plans(&self)->impl Iterator<Item=&Plan>{
        self.branches.values().filter_map(|o|o.result.as_ref().ok()).filter(move |plan|!self.cancelled() && !plan.unchanged())
    }
    pub fn cancelled(&self)->bool{self.token.load(Ordering::Acquire)}
}

impl Plan{
    fn unchanged(&self)->bool{
        self.previous.as_ref().is_some_and(|p|p.fingerprint==self.snapshot.fingerprint())
    }
}

fn valid_id(id:&str)->bool{
    !id.is_empty() && id.len()<=255 && id.trim()==id && !id.chars().any(char::is_control)
}
fn period(value:u64)->Result<(),Failure>{
    if (1..=31_536_000).contains(&value){Ok(())}else{Err(Failure::Invalid)}
}
fn validate(repo:&str,id:&str,inputs:&Inputs)->Result<(),Failure>{
    if !(1..=128).contains(&id.len()) || matches!(id,"."|"..") ||
        !id.chars().all(|c|c.is_alphanumeric() || matches!(c,'_'|'-'|'.')) ||
        inputs.root.repository!=repo ||
        matches!(&inputs.root.selection,Selection::Branch(name) if name.len()>1024 || name.chars().any(char::is_control)){
        return Err(Failure::Invalid)
    }
    inputs.validate().map_err(|_|Failure::Invalid)
}
fn oid(value:&str)->bool{
    matches!(value.len(),40|64) && value.bytes().all(|c|c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

impl Scheduler{
    pub fn new(repository:String,interval_secs:u64,now:u64)->Result<Self,Failure>{
        period(interval_secs)?;
        Mount{repository:repository.clone(),selection:Selection::Branch("main".into())}.validate().map_err(|_|Failure::Invalid)?;
        Ok(Self{
            state:State{repository,revision:1,generation:0,enabled:true,paused:false,interval_secs,
                next_sync:now,running:false,manual_pending:false,default:None,branches:BTreeMap::new(),failures:0},
            active:None,
        })
    }
    pub fn state(&self)->&State{&self.state}
    pub fn save(&self)->Result<Vec<u8>,Failure>{
        serde_json::to_vec(&("triai-repository-sync/1",&self.state)).map_err(|_|Failure::Invalid)
    }
    pub fn restore(bytes:&[u8])->Result<Self,Failure>{
        let (tag,state):(String,State)=serde_json::from_slice(bytes).map_err(|_|Failure::Invalid)?;
        if tag!="triai-repository-sync/1" || state.revision==0 ||
            state.default.as_ref().is_some_and(|id|!state.branches.get(id).is_some_and(|b|b.tracked)){
            return Err(Failure::Invalid)
        }
        let mut scheduler=Self::new(state.repository.clone(),state.interval_secs,state.next_sync)?;
        for (id,b) in &state.branches{
            validate(&state.repository,id,&b.inputs)?;
            if b.observed.as_deref().is_some_and(|s|!oid(s)) ||
                b.history.iter().chain(&b.published).any(|p|!oid(&p.commit) || p.fingerprint.len()!=64 || !oid(&p.fingerprint) || !valid_id(&p.release)){
                return Err(Failure::Invalid)
            }
        }
        scheduler.state=state;
        if scheduler.state.running{
            scheduler.bump()?;
            scheduler.state.running=false;
            scheduler.state.manual_pending=true;
        }
        Ok(scheduler)
    }
    fn bump(&mut self)->Result<(),Failure>{
        self.state.revision=self.state.revision.checked_add(1).ok_or(Failure::Invalid)?;
        Ok(())
    }
    fn interrupt(&mut self){
        if let Some(token)=self.active.take(){token.store(true,Ordering::Release);}
        self.state.running=false;
    }
    fn changed(&mut self,now:u64){
        self.interrupt();
        self.state.failures=0;
        self.state.next_sync=now;
    }
    pub fn configure(&mut self,enabled:bool,paused:bool,interval_secs:u64,now:u64)->Result<(),Failure>{
        period(interval_secs)?;
        self.bump()?;
        if !enabled || paused{self.interrupt();}
        if !enabled{self.state.manual_pending=false;}
        if enabled && !self.state.enabled{self.state.next_sync=now;}
        else if self.state.interval_secs!=interval_secs && self.state.failures==0 && self.state.next_sync>now{
            self.state.next_sync=self.state.next_sync.saturating_sub(self.state.interval_secs).saturating_add(interval_secs);
        }
        self.state.enabled=enabled;
        self.state.paused=paused;
        self.state.interval_secs=interval_secs;
        Ok(())
    }
    /// A manual run bypasses the automatic interval and backoff, but never
    /// overrides a pause. A concurrent request joins the active scan.
    pub fn manual(&mut self,now:u64)->Result<(),Failure>{
        if !self.state.running && !self.state.manual_pending{
            self.bump()?;
            self.state.manual_pending=true;
            self.state.next_sync=now;
        }
        Ok(())
    }
    pub fn cancel(&mut self,now:u64)->Result<(),Failure>{
        if self.state.running || self.state.manual_pending{
            self.bump()?;
            self.interrupt();
            self.state.manual_pending=false;
            self.state.next_sync=now.saturating_add(self.state.interval_secs);
        }
        Ok(())
    }
    pub fn track(&mut self,id:String,inputs:Inputs,now:u64)->Result<(),Failure>{
        validate(&self.state.repository,&id,&inputs)?;
        if self.state.branches.get(&id).is_some_and(|previous| previous.tracked || previous.inputs!=inputs){
            return Err(Failure::Invalid)
        }
        self.bump()?;
        self.changed(now);
        if self.state.branches.is_empty(){self.state.default=Some(id.clone());}
        self.state.branches.entry(id).or_insert(Branch{
            inputs,tracked:true,observed:None,published:None,history:vec![],
            last_success:None,failure:None,disconnected:false,
        }).tracked=true;
        Ok(())
    }
    fn require(&self,id:&str)->Result<(),Failure>{
        if self.state.branches.get(id).is_some_and(|b|b.tracked){Ok(())}else{Err(Failure::Missing)}
    }
    pub fn untrack(&mut self,id:&str,now:u64)->Result<(),Failure>{
        self.require(id)?;
        self.bump()?;
        self.changed(now);
        self.state.branches.get_mut(id).ok_or(Failure::Missing)?.tracked=false;
        if self.state.default.as_deref()==Some(id){self.state.default=None;}
        Ok(())
    }
    pub fn set_default(&mut self,id:&str)->Result<(),Failure>{
        self.require(id)?;
        self.bump()?;
        self.state.default=Some(id.to_owned());
        Ok(())
    }
    /// Changing a selector requires an explicit call. Keep old releases in
    /// history, but never serve a different branch as the new branch's head.
    pub fn rebind(&mut self,id:&str,inputs:Inputs,now:u64)->Result<(),Failure>{
        self.require(id)?;
        validate(&self.state.repository,id,&inputs)?;
        self.bump()?;
        self.changed(now);
        let b=self.state.branches.get_mut(id).ok_or(Failure::Missing)?;
        if b.inputs.root!=inputs.root || b.inputs.workspace!=inputs.workspace{
            b.history.extend(b.published.take());
            b.observed=None;
            b.last_success=None;
            b.disconnected=false;
        }
        b.failure=None;
        b.inputs=inputs;
        Ok(())
    }
    /// A reader retains this immutable descriptor through a later promotion.
    pub fn head(&self,id:Option<&str>)->Option<Published>{
        let id=id.or(self.state.default.as_deref())?;
        self.state.branches.get(id).filter(|b|b.tracked)?.published.clone()
    }
    pub fn begin(&mut self,now:u64)->Result<Option<Job>,Failure>{
        self.begin_on_change(now,false)
    }
    /// An invalidation may advance the next ordinary scan. It cannot
    /// override backoff, suspension, or the active generation.
    pub fn begin_on_change(&mut self,now:u64,dirty:bool)->Result<Option<Job>,Failure>{
        let state=&self.state;
        let early=dirty && state.failures==0;
        if state.running || state.paused || (!state.manual_pending && (!state.enabled || (!early && now<state.next_sync))) ||
            !state.branches.values().any(|b|b.tracked){return Ok(None)}
        let generation=state.generation.checked_add(1).ok_or(Failure::Invalid)?;
        let tracked=state.branches.iter().filter(|(_,b)|b.tracked)
            .map(|(id,b)|(id.clone(),(b.inputs.clone(),b.published.clone()))).collect();
        self.bump()?;
        let token=Arc::new(AtomicBool::new(false));
        self.active=Some(token.clone());
        self.state.generation=generation;
        self.state.running=true;
        self.state.manual_pending=false;
        Ok(Some(Job{token,generation,tracked}))
    }
}

fn observe(mirror:&impl Mirror,inputs:&Inputs,refresh:&BTreeMap<String,Failure>,observed:&mut Option<String>)->Result<Snapshot,Failure>{
    let mut failure=None;
    let snap=inputs.clone().resolve(|mount|{
        let result=match refresh.get(&mount.repository){
            Some(err)=>Err(*err),
            None=>mirror.resolve(mount),
        };
        match result{
            Ok(revision)=>{
                if mount==&inputs.root && oid(&revision.commit){*observed=Some(revision.commit.clone());}
                Some(revision)
            }
            Err(error)=>{failure=Some(error);None}
        }
    });
    snap.map_err(|_|failure.unwrap_or(Failure::Invalid))
}

impl Job{
    pub fn generation(&self)->u64{self.generation}
    pub fn prepare(self,mirror:&mut impl Mirror)->Prepared{
        let mut errors=BTreeMap::new();
        let repositories:BTreeSet<_>=self.tracked.values().flat_map(|(i,_)|
            std::iter::once(&i.root).chain(i.dependencies.values()).map(|m|&m.repository)
        ).collect();
        for repo in repositories{
            if self.token.load(Ordering::Acquire){break}
            if let Err(e)=mirror.refresh(repo,&self.token){errors.insert(repo.clone(),e);}
        }
        let mut branches=BTreeMap::new();
        for (id,(inputs,previous)) in self.tracked{
            if self.token.load(Ordering::Acquire){break}
            let mut observed=None;
            let result=observe(mirror,&inputs,&errors,&mut observed).and_then(|snapshot|{
                let current=&snapshot.root().commit;
                let mode=match &previous{
                    None=>Mode::Initial,
                    Some(p) if &p.commit==current=>Mode::InputsChanged,
                    Some(p)=>match mirror.is_ancestor(&inputs.root.repository,&p.commit,current){
                        Ok(true)=>Mode::FastForward,
                        Ok(false)|Err(Failure::Missing)=>Mode::RecheckBaseline,
                        Err(error)=>return Err(error),
                    },
                };
                Ok(Plan{id:id.clone(),generation:self.generation,snapshot,previous,mode})
            });
            branches.insert(id,Observation{observed,result});
        }
        Prepared{token:self.token,generation:self.generation,branches}
    }
}

impl Scheduler{
    /// Call under the host publication lock after building plans off-thread.
    /// The callback atomically submits a validated candidate against previous.
    /// Errors are recorded per branch; a stale worker cannot finish a newer job.
    pub fn finish(
        &mut self,now:u64,prepared:Prepared,mirror:&impl Mirror,
        mut publish:impl FnMut(&Plan)->Result<String,Failure>
    )->Result<(),Failure>{
        if prepared.cancelled() || !self.state.running || self.state.generation!=prepared.generation ||
            !self.active.as_ref().is_some_and(|t|Arc::ptr_eq(t,&prepared.token)){
            return Err(Failure::Cancelled)
        }
        self.bump()?;
        self.active=None;
        self.state.running=false;
        let mut failed=false;
        let mut retry=false;
        for (id,observation) in prepared.branches{
            let branch=self.state.branches.get_mut(&id).ok_or(Failure::Cancelled)?;
            if !branch.tracked{return Err(Failure::Cancelled)}
            let mut observed=observation.observed;
            let result=observation.result.and_then(|plan|{
                if plan.snapshot.inputs()!=&branch.inputs || branch.published!=plan.previous{
                    return Err(Failure::Cancelled)
                }
                observed=None;
                let current=observe(mirror,&branch.inputs,&BTreeMap::new(),&mut observed)?;
                if current!=plan.snapshot{
                    retry=true;
                    return Err(Failure::Cancelled)
                }
                if !plan.unchanged(){
                    let release=publish(&plan)?;
                    if !valid_id(&release){return Err(Failure::Invalid)}
                    let head=Published{release,commit:current.root().commit.clone(),fingerprint:current.fingerprint(),published_at:now};
                    branch.history.extend(branch.published.replace(head));
                }
                Ok(())
            });
            if observed.is_some(){
                branch.observed=observed;
                branch.disconnected=false;
            }else if result==Err(Failure::Missing){
                branch.observed=None;
                branch.disconnected=true;
            }
            branch.failure=result.err();
            if branch.failure.is_none(){branch.last_success=Some(now);}
            else{failed=true;}
        }
        self.state.failures=if failed{self.state.failures.saturating_add(1)}else{0};
        let delay=if retry{0}else if failed{(5u64<<(self.state.failures-1).min(10)).min(3600)}else{self.state.interval_secs};
        self.state.next_sync=now.saturating_add(delay);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        tips:BTreeMap<String,String>,
        fetched:BTreeMap<String,usize>,
        failure:Option<Failure>,
        pruned:bool,
    }

    impl Fake {
        fn ready()->Self{
            let mut mirror=Self::default();
            for (name,commit) in [("main","a"),("dev","b"),("library","d")]{
                mirror.tip(name,commit);
            }
            mirror
        }
        fn tip(&mut self,name:&str,commit:&str){self.tips.insert(name.into(),commit.repeat(40));}
    }
    impl Mirror for Fake{
        fn refresh(&mut self,repo:&str,cancelled:&AtomicBool)->Result<(),Failure>{
            assert!(!cancelled.load(Ordering::Acquire));
            *self.fetched.entry(repo.into()).or_default()+=1;
            self.failure.map_or(Ok(()),Err)
        }
        fn resolve(&self,m:&Mount)->Result<Revision,Failure>{
            if let Some(error)=self.failure{return Err(error)}
            let commit=match &m.selection{
                Selection::Branch(name)=>self.tips.get(name).ok_or(Failure::Missing)?.clone(),
                Selection::Commit(id)=>id.clone(),
            };
            Ok(Revision{commit,tree:"e".repeat(40),parents:vec![],changes:BTreeMap::new()})
        }
        fn is_ancestor(&self,_:&str,old:&str,new:&str)->Result<bool,Failure>{
            if self.pruned{return Err(Failure::Missing)}
            Ok(old=="a".repeat(40) && new=="b".repeat(40))
        }
    }
    fn inputs(name:&str)->Inputs{
        let selection=if name=="pinned"{Selection::Commit("c".repeat(40))}else{Selection::Branch(name.into())};
        let mut input=Inputs{
            workspace:"w".into(),root:Mount{repository:"app".into(),selection},
            dependencies:BTreeMap::new(),configuration:b"debug".to_vec(),producer:"tests".into(),coverage:b"src".to_vec()
        };
        if name=="main"{
            input.dependencies.insert("dep".into(),Mount{repository:"lib".into(),selection:Selection::Branch("library".into())});
        }
        input
    }
    fn scheduler()->Scheduler{
        let mut s=Scheduler::new("app".into(),60,10).unwrap();
        s.track("main".into(),inputs("main"),10).unwrap();
        s
    }
    fn run(s:&mut Scheduler,m:&mut Fake,time:u64)->Vec<(String,Mode)>{
        let p=s.begin(time).unwrap().unwrap().prepare(m);
        let work=p.plans().map(|p|(p.id.clone(),p.mode)).collect::<Vec<_>>();
        let mut submitted=vec![];
        s.finish(time,p,m,|plan|{
            submitted.push((plan.id.clone(),plan.mode));
            Ok(format!("{}-{}",plan.id,plan.generation))
        }).unwrap();
        assert_eq!(work,submitted);
        work
    }
    #[test]
    fn interval_rebases_from_success_and_pruned_history_requires_recheck(){
        let mut s=scheduler();
        let mut m=Fake::ready();
        for id in ["..","a/b","a b"]{
            assert_eq!(s.track(id.into(),inputs("dev"),10),Err(Failure::Invalid));
        }
        run(&mut s,&mut m,10);
        s.configure(true,false,120,20).unwrap();
        assert!(s.begin(70).unwrap().is_none());
        assert_eq!(s.state().next_sync,130);
        s.configure(true,false,90,80).unwrap();
        assert_eq!(s.state().next_sync,100);
        m.pruned=true;
        m.tip("main","b");
        assert_eq!(run(&mut s,&mut m,100),[("main".into(),Mode::RecheckBaseline)]);
    }
    #[test]
    fn startup_catchup_coalesces_manual_timer_and_restores_paused_requests(){
        let mut s=scheduler();
        let mut m=Fake::ready();
        assert!(s.begin(9).unwrap().is_none());
        let job=s.begin(10).unwrap().unwrap();
        s.manual(10).unwrap();
        assert!(s.begin(11).unwrap().is_none());
        let before=job.prepare(&mut m);
        s.finish(12,before,&m,|_|Ok("first".into())).unwrap();
        assert_eq!(s.state().next_sync,72);
        assert!(s.begin(71).unwrap().is_none());
        let mut restored=Scheduler::restore(&s.save().unwrap()).unwrap();
        assert!(run(&mut restored,&mut m,180).is_empty());
        assert_eq!(m.fetched["app"],2);
        restored.configure(true,true,60,181).unwrap();
        restored.manual(182).unwrap();
        let mut restored=Scheduler::restore(&restored.save().unwrap()).unwrap();
        assert!(restored.begin(250).unwrap().is_none());
        restored.configure(true,false,60,251).unwrap();
        let old=restored.begin(251).unwrap().unwrap().prepare(&mut m);
        let mut restarted=Scheduler::restore(&restored.save().unwrap()).unwrap();
        let pending=restarted.begin(252).unwrap().unwrap();
        assert_eq!(restarted.finish(252,old,&m,|_|panic!("old incarnation")),Err(Failure::Cancelled));
        assert!(restarted.state().running);
        restarted.cancel(253).unwrap();
        assert!(pending.prepare(&mut m).cancelled());
        assert_eq!(restarted.state().next_sync,313);
        restarted.configure(false,false,60,254).unwrap();
        assert!(restarted.begin(400).unwrap().is_none());
        restarted.manual(401).unwrap();
        assert!(run(&mut restarted,&mut m,401).is_empty());
    }
    #[test]
    fn independent_branches_and_pin_refresh_only_changed_inputs(){
        let mut s=scheduler();
        let mut m=Fake::ready();
        for id in ["dev","pinned"]{s.track(id.into(),inputs(id),10).unwrap();}
        assert_eq!(run(&mut s,&mut m,10).len(),3);
        assert_eq!(m.fetched["app"],1);
        let original=s.head(None).unwrap();
        let pinned=s.head(Some("pinned")).unwrap();
        assert!(run(&mut s,&mut m,70).is_empty());
        m.tip("library","f");
        assert_eq!(run(&mut s,&mut m,130),[("main".into(),Mode::InputsChanged)]);
        let changed=s.head(None).unwrap();
        assert_eq!(changed.commit,original.commit);
        assert_ne!(changed.fingerprint,original.fingerprint);
        assert_eq!(s.state().branches["main"].history.as_slice(),std::slice::from_ref(&original));
        let mut dev=inputs("dev");
        dev.configuration=b"release".to_vec();
        s.rebind("dev",dev,131).unwrap();
        assert_eq!(run(&mut s,&mut m,131),[("dev".into(),Mode::InputsChanged)]);
        m.tip("main","b");
        assert_eq!(run(&mut s,&mut m,191),[("main".into(),Mode::FastForward)]);
        m.tip("main","e");
        assert_eq!(run(&mut s,&mut m,251),[("main".into(),Mode::RecheckBaseline)]);
        assert_eq!(s.head(Some("pinned")),Some(pinned));
        assert_eq!(original.commit,"a".repeat(40));
        assert_eq!(s.head(None).unwrap().commit,"e".repeat(40));
    }
    #[test]
    fn disappearance_and_explicit_rebind_never_fall_back(){
        let mut s=scheduler();
        let mut m=Fake::ready();
        s.track("dev".into(),inputs("dev"),10).unwrap();
        run(&mut s,&mut m,10);
        let first=s.head(None).unwrap();
        m.tips.remove("main");
        m.tip("renamed","c");
        assert!(run(&mut s,&mut m,70).is_empty());
        assert!(s.state().branches["main"].disconnected);
        assert_eq!(s.head(None),Some(first.clone()));
        s.rebind("main",inputs("renamed"),71).unwrap();
        assert!(s.head(None).is_none());
        assert_eq!(run(&mut s,&mut m,71),[("main".into(),Mode::Initial)]);
        assert_eq!(s.state().branches["main"].history,[first]);
        let current=s.head(None).unwrap();
        m.tip("renamed","d");
        let stale=s.begin(131).unwrap().unwrap().prepare(&mut m);
        s.untrack("main",132).unwrap();
        assert_eq!(stale.plans().count(),0);
        assert_eq!(s.finish(133,stale,&m,|_|panic!("untracked")),Err(Failure::Cancelled));
        assert!(s.head(None).is_none());
        assert!(s.head(Some("main")).is_none());
        assert_eq!(s.state().branches["main"].published,Some(current));
        s.set_default("dev").unwrap();
        assert_eq!(s.head(None),s.head(Some("dev")));
    }
    #[test]
    fn failed_refresh_build_and_moved_target_keep_the_previous_head(){
        let mut s=scheduler();
        let mut m=Fake::ready();
        run(&mut s,&mut m,10);
        let old=s.head(None);
        for (time,error,next) in [(70,Failure::Offline,75),(75,Failure::Unauthorized,85)]{
            m.failure=Some(error);
            assert!(run(&mut s,&mut m,time).is_empty());
            assert_eq!(s.state().next_sync,next);
            assert_eq!(s.state().branches["main"].failure,Some(error));
            assert_eq!(s.head(None),old);
            assert!(s.begin(next-1).unwrap().is_none());
        }
        m.failure=None;
        m.tip("main","b");
        let p=s.begin(85).unwrap().unwrap().prepare(&mut m);
        s.finish(85,p,&m,|_|Err(Failure::Build)).unwrap();
        assert_eq!(s.head(None),old);
        assert_eq!(s.state().branches["main"].observed,Some("b".repeat(40)));
        assert_eq!(s.state().next_sync,105);
        let stale=s.begin(105).unwrap().unwrap().prepare(&mut m);
        m.tip("main","f");
        s.finish(106,stale,&m,|_|panic!("moved baseline")).unwrap();
        assert_eq!(s.head(None),old);
        run(&mut s,&mut m,106);
        assert_eq!(s.head(None).unwrap().commit,"f".repeat(40));
        assert_eq!(s.state().branches["main"].last_success,Some(106));
        assert_eq!(s.state().next_sync,166);
    }
}
