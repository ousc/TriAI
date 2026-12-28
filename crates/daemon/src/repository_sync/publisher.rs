//! The host assigns one existing Native catalog to one tracking binding.
//! Durable release records are the only idempotency ledger. A scheduler retry
//! may have a different generation after a crash, but it must still name the
//! same input, parent and rules. Never reparent an already computed package.
use sha2::{Digest,Sha256};
use std::{sync::{Arc,Mutex},time::{Duration,Instant}};
use triai_analysis::workspace::sync::{Failure,Plan};
use triai_core::{package::{EvidenceVerifier,History,Package},session::{Grant,Target}};
use triai_store::catalog::{Candidate,Catalog,Error,ReadLease,commit::{Native,Prepared}};

type Result<T>=std::result::Result<T,Failure>;

fn failure(error:Error)->Failure {
    match error {
        Error::Denied=>Failure::Unauthorized,
        Error::StaleTarget|Error::Expired|Error::NoRelease=>Failure::Cancelled,
        Error::Package(triai_core::package::Error::StaleParent)=>Failure::Cancelled,
        _=>Failure::Build,
    }
}

pub struct Publisher<V> {
    store:Arc<Native<V>>,
    grant:Grant,
    workspace:String,
    repository:String,
    tracking:String,
    rules:String,
    authorize:Box<dyn Fn(&Plan)->bool+Send+Sync>,
    commit:Mutex<()>,
}

pub struct Staged {
    data:Candidate<Prepared>,
}

fn parent(plan:&Plan)->Option<&str>{
    plan.previous.as_ref().map(|p|p.release.as_str())
}

impl<V:EvidenceVerifier+Send+Sync> Publisher<V> {
    /// authorize must check the live host grant (including dependencies).
    /// The final invocation is inside the write transaction. It must be
    /// nonblocking and must not call back into Native or the scheduler.
    pub fn new(
        store:Arc<Native<V>>,grant:Grant,workspace:String,repository:String,
        tracking:String,rules:String,authorize:impl Fn(&Plan)->bool+Send+Sync+'static,
    )->Result<Self>{
        if [&workspace,&repository,&tracking,&rules].iter().any(|s|s.trim().is_empty()) {
            return Err(Failure::Invalid)
        }
        store.current(&grant).map_err(failure)?;
        Ok(Self{store,grant,workspace,repository,tracking,rules,authorize:Box::new(authorize),commit:Mutex::new(())})
    }

    fn check(&self,plan:&Plan)->Result<()> {
        let inputs=plan.snapshot.inputs();
        if inputs.workspace!=self.workspace || inputs.root.repository!=self.repository ||
            plan.id!=self.tracking || !(self.authorize)(plan) {
            return Err(Failure::Unauthorized)
        }
        if plan.generation==0 {return Err(Failure::Invalid)}
        Ok(())
    }

    pub fn release(&self,plan:&Plan)->Result<String>{
        self.check(plan)?;
        let key=serde_json::to_vec(&("triai/repository-release/1",&self.workspace,&self.repository,
            &self.tracking,&self.rules,parent(plan),plan.snapshot.fingerprint())).map_err(|_|Failure::Invalid)?;
        Ok(format!("sync-{:x}",Sha256::digest(key)))
    }

    fn pin(&self,id:&str)->Result<ReadLease> {
        self.store.pin(&self.grant,id,&self.rules,Instant::now()+Duration::from_secs(300)).map_err(failure)
    }

    fn previous(&self,plan:&Plan)->Result<Option<ReadLease>> {
        let Some(previous)=&plan.previous else {return Ok(None)};
        let lease=self.pin(&previous.release)?;
        let target=&lease.revision(&self.grant).map_err(failure)?.target;
        if target.fingerprint!=previous.fingerprint || target.generation>=plan.generation {
            return Err(Failure::Cancelled)
        }
        Ok(Some(lease))
    }

    /// Return the actual verified package only when this exact operation
    /// already committed. A different Head is a conflict, never a cache hit.
    fn existing(&self,plan:&Plan)->Result<Option<Package>> {
        let expected=self.release(plan)?;
        let head=self.store.current(&self.grant).map_err(failure)?;
        if head.as_deref()==parent(plan) {
            self.previous(plan)?;
            return Ok(None)
        }
        if head.as_deref()!=Some(&expected){return Err(Failure::Cancelled)}
        let pin=self.pin(&expected)?;
        let target=&pin.revision(&self.grant).map_err(failure)?.target;
        if target.fingerprint!=plan.snapshot.fingerprint() || target.generation>plan.generation {
            return Err(Failure::Cancelled)
        }
        self.previous(plan)?;
        let saved=self.store.read(&self.grant,&pin).map_err(failure)?;
        if saved.release!=expected || saved.parent.as_deref()!=parent(plan) {return Err(Failure::Build)}
        if self.store.current(&self.grant).map_err(failure)?!=head {return Err(Failure::Cancelled)}
        self.check(plan)?;
        Ok(Some(saved))
    }

    /// Call once before building and again under Driver::finish when
    /// recovering the interval between database COMMIT and checkpoint save.
    pub fn installed(&self,plan:&Plan)->Result<Option<String>> {
        Ok(self.existing(plan)?.map(|p|p.release))
    }

    pub fn history(&self,plan:&Plan)->Result<History>{
        self.check(plan)?;
        if self.store.current(&self.grant).map_err(failure)?.as_deref()!=parent(plan){
            return Err(Failure::Cancelled)
        }
        let history=match self.previous(plan)? {
            None=>History::default(),
            Some(pin)=>self.store.history(&self.grant,&pin).map_err(failure)?,
        };
        if history.head()!=parent(plan){return Err(Failure::Build)}
        self.check(plan)?;
        Ok(history)
    }

    /// Build and persist immutable objects outside the scheduler lock.
    pub fn stage(&self,plan:&Plan,package:Package)->Result<Staged>{
        if package.release!=self.release(plan)? || package.parent.as_deref()!=parent(plan) {
            return Err(Failure::Invalid)
        }
        if self.existing(plan)?.is_some(){return Err(Failure::Cancelled)}
        let target=Target{generation:plan.generation,fingerprint:plan.snapshot.fingerprint()};
        let bytes=serde_json::to_vec(&package).map_err(|_|Failure::Build)?;
        self.check(plan)?;
        self.store.observe(target.clone()).map_err(failure)?;
        let data=self.store.stage(&self.grant,&bytes,target,&self.rules).map_err(failure)?;
        if data.package!=package {return Err(Failure::Build)}
        Ok(Staged{data})
    }

    pub fn publish_staged(&self,plan:&Plan,staged:Staged)->Result<String> {
        self.publish_staged_if(plan, staged, || true)
    }

    pub(super) fn publish_staged_if(&self,plan:&Plan,staged:Staged,
        approved:impl Fn()->bool)->Result<String> {
        let _guard=self.commit.lock().map_err(|_|Failure::Build)?;
        if !approved(){return Err(Failure::Unauthorized)}
        let data=staged.data;
        if data.package.release!=self.release(plan)? || data.package.parent.as_deref()!=parent(plan)
            || data.rules!=self.rules || data.target.generation!=plan.generation
            || data.target.fingerprint!=plan.snapshot.fingerprint(){
            return Err(Failure::Cancelled)
        }
        if let Some(saved)=self.existing(plan)? {
            return if saved==data.package {Ok(saved.release)}else{Err(Failure::Build)}
        }
        self.store.publish_checked(&self.grant,data,||{
            if (self.authorize)(plan) && approved() {Ok(())} else {Err(Error::Denied)}
        }).map_err(failure)
    }

    pub fn publish(&self,plan:&Plan,package:Package)->Result<String>{
        if let Some(saved)=self.existing(plan)? {
            return if saved==package {Ok(saved.release)}else{Err(Failure::Build)}
        }
        self.publish_staged(plan,self.stage(plan,package)?)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use lbug::{Database,SystemConfig};
    use std::{path::Path,sync::atomic::{AtomicBool,Ordering}};
    use triai_analysis::workspace::sync::{Mode,Published};
    use triai_core::{
        package::{Approval,ObjectId,Source},
        workspace::{Inputs,Mount,Revision,Selection},
    };
    use triai_store::archive::Archive;

    #[derive(Default,Clone)]
    struct Check {
        armed:Arc<AtomicBool>,
        revoked:Arc<AtomicBool>,
    }
    impl EvidenceVerifier for Check{
        fn source(&self,_:&Package,_:&Source,bytes:&[u8])->bool{
            // Revoke after publisher preflight, during Native's final
            // verification of the staged objects, before transactional COMMIT.
            if self.armed.swap(false,Ordering::SeqCst) {
                self.revoked.store(true,Ordering::SeqCst);
            }
            bytes==b"a" || bytes==b"b"
        }
        fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
    }
    fn open(path:&Path,check:Check)->Publisher<Check>{
        let db=Database::new(path.join("catalog.lbug"),SystemConfig::default()
            .max_num_threads(2).max_db_size(1<<34).buffer_pool_size(128<<20).throw_on_wal_replay_failure(true)).unwrap();
        let archive=Archive::open(path.join("objects")).unwrap();
        let store=Arc::new(Native::open(db,archive,check.clone()).unwrap());
        let grant=store.connect("sync".into()).unwrap();
        Publisher::new(store,grant,"work".into(),"repo".into(),"main".into(),"triai/1".into(),
            move |_|!check.revoked.load(Ordering::SeqCst)).unwrap()
    }
    fn plan(generation:u64,commit:&str,previous:Option<Published>)->Plan{
        let inputs=Inputs{
            workspace:"work".into(),
            root:Mount{repository:"repo".into(),selection:Selection::Branch("main".into())},
            dependencies:Default::default(),configuration:vec![1],producer:"fixture".into(),coverage:vec![1],
        };
        let snapshot=inputs.resolve(|_|Some(Revision{
            commit:commit.repeat(40),tree:"c".repeat(40),parents:vec![],changes:Default::default(),
        })).unwrap();
        let mode=if previous.is_none(){Mode::Initial}else{Mode::RecheckBaseline};
        Plan{id:"main".into(),generation,snapshot,previous,mode}
    }
    fn package(p:&Publisher<Check>,plan:&Plan)->Package{
        let mut data=Package::parse(include_bytes!("../../../../fixtures/packages/minimal.json")).unwrap();
        data.release=p.release(plan).unwrap();
        data.parent=parent(plan).map(str::to_owned);
        data.ids.push(256.into());
        data.dictionary.push((256.into(),"record".into(),r#"["item"]"#.into()));
        data.rows.push(("typeDecl".into(),vec![256.into()]));
        let key=ObjectId::Name(plan.snapshot.root().commit.clone());
        data.sources.push((data.rows[0].clone(),key.clone(),0.into(),1.into(),"fixture".into()));
        data.objects.push((key,vec![plan.snapshot.root().commit.as_bytes()[0]]));
        data
    }

    #[test]
    fn committed_before_scheduler_checkpoint_is_reused_after_restart(){
        let dir=tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("objects")).unwrap();
        let initial=plan(1,"a",None);
        let saved={
            let p=open(dir.path(),Check::default());
            assert_eq!(p.installed(&initial).unwrap(),None);
            let data=package(&p,&initial);
            let first=p.stage(&initial,data.clone()).unwrap();
            let retry=p.stage(&initial,data.clone()).unwrap();
            assert_eq!(p.publish_staged(&initial,first).unwrap(),data.release);
            assert_eq!(p.publish_staged(&initial,retry).unwrap(),data.release);
            data
        };
        let check=Check::default();
        let p=open(dir.path(),check.clone());
        let retry=plan(2,"a",None);
        assert_eq!(p.installed(&retry).unwrap().as_deref(),Some(saved.release.as_str()));
        assert_eq!(p.publish(&retry,saved.clone()).unwrap(),saved.release);
        let mut altered=saved.clone();
        altered.objects[0].1=b"b".to_vec();
        assert_eq!(p.publish(&retry,altered),Err(Failure::Build));
        let mut foreign=plan(2,"a",None);
        foreign.id="other".into();
        assert_eq!(p.installed(&foreign),Err(Failure::Unauthorized));
        check.revoked.store(true,Ordering::SeqCst);
        assert_eq!(p.installed(&retry),Err(Failure::Unauthorized));
    }

    #[test]
    fn revoked_during_native_verification_does_not_promote(){
        let dir=tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("objects")).unwrap();
        let check=Check::default();
        let p=open(dir.path(),check.clone());
        let initial=plan(1,"a",None);
        let old=p.publish(&initial,package(&p,&initial)).unwrap();
        let next=plan(2,"b",Some(Published{
            commit:initial.snapshot.root().commit.clone(),fingerprint:initial.snapshot.fingerprint(),
            release:old.clone(),published_at:1,
        }));
        let history=p.history(&next).unwrap();
        assert_eq!(history.head(),Some(old.as_str()));
        let reader=p.store.connect("reader".into()).unwrap();
        let lease=p.store.pin(&reader,&old,"triai/1",Instant::now()+Duration::from_secs(60)).unwrap();
        let data=package(&p,&next);
        let candidate=p.stage(&next,data.clone()).unwrap();
        check.armed.store(true,Ordering::SeqCst);
        assert_eq!(p.publish_staged(&next,candidate),Err(Failure::Unauthorized));
        assert!(check.revoked.load(Ordering::SeqCst));
        assert_eq!(p.store.current(&reader).unwrap().as_deref(),Some(old.as_str()));
        assert!(matches!(p.pin(&data.release),Err(Failure::Cancelled)));
        check.revoked.store(false,Ordering::SeqCst);
        assert_eq!(p.publish(&next,data.clone()).unwrap(),data.release);
        assert_eq!(p.store.read(&reader,&lease).unwrap().release,old);
        assert_eq!(p.installed(&initial),Err(Failure::Cancelled));
    }
}
