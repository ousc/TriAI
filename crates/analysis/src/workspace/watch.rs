//! Notifications request a fresh read. They are never themselves a delta.
//! The owning event loop calls poll with its monotonic clock, including when
//! no backend is available, so missed branch and configuration edits recover.
use crate::git::repository::{Error,Registry};
use notify::{Config,Event,EventKind,RecommendedWatcher,RecursiveMode,Watcher};
use std::{sync::{Arc,atomic::{AtomicU8,Ordering}},time::{Duration,Instant}};

const DIRTY:u8=1;
const LOST:u8=2;
const FAILED:u8=4;
const MANUAL:u8=8;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Trigger { Startup, Change, Overflow, BackendFailure, Periodic, Manual }

pub struct Watch {
    _backend:Option<RecommendedWatcher>,
    pending:Arc<AtomicU8>,
    interval:Duration,
    last:Option<Instant>,
    degraded:bool,
}

impl Watch {
    pub fn open(registry:&Registry,repositories:&[String],interval:Duration)->Result<Self,Error>{
        let roots=repositories.iter().map(|name|registry.authorized_root(name))
            .collect::<Result<Vec<_>,_>>()?;
        let mut state=Self::poll_only(interval);
        let send=state.pending.clone();
        let config=Config::default().with_follow_symlinks(false);
        let backend=RecommendedWatcher::new(move |event:notify::Result<Event>|{
            let flag=match event{
                Err(_)=>FAILED,
                Ok(e) if e.need_rescan()=>LOST,
                Ok(e) if matches!(e.kind,EventKind::Access(_))=>return,
                Ok(_)=>DIRTY,
            };
            send.fetch_or(flag,Ordering::Release);
        },config);
        if let Ok(mut backend)=backend{
            // Watch the root itself, including HEAD, packed-refs, refs and
            // build configuration. Never turn a callback path into an input.
            state.degraded=false;
            for root in roots{
                if backend.watch(root,RecursiveMode::Recursive).is_err(){
                    state.degraded=true;
                    state.pending.fetch_or(FAILED,Ordering::Release);
                }
            }
            state._backend=Some(backend);
        }
        Ok(state)
    }
    pub fn poll_only(interval:Duration)->Self{
        Self{_backend:None,pending:Arc::new(AtomicU8::new(0)),interval,last:None,degraded:true}
    }
    pub fn degraded(&self)->bool{self.degraded || self.pending.load(Ordering::Acquire)&FAILED!=0}
    pub fn request(&self){self.pending.fetch_or(MANUAL,Ordering::Release);}
    pub fn configuration_changed(&self){self.pending.fetch_or(DIRTY,Ordering::Release);}

    /// One scan per drain. A failed read or an event during the read leaves
    /// another scan pending. Only the rescan's validated target can be used.
    pub fn poll<T,E>(&mut self,now:Instant,scan:impl FnOnce(Trigger)->Result<T,E>)->Result<Option<T>,E>{
        let flags=self.pending.swap(0,Ordering::AcqRel);
        self.degraded|=flags&FAILED!=0;
        let why=match self.last{
            None=>Trigger::Startup,
            _ if flags&FAILED!=0=>Trigger::BackendFailure,
            _ if flags&LOST!=0=>Trigger::Overflow,
            _ if flags&MANUAL!=0=>Trigger::Manual,
            Some(last) if now.saturating_duration_since(last)>=self.interval=>Trigger::Periodic,
            _ if flags&DIRTY!=0=>Trigger::Change,
            _=>return Ok(None),
        };
        match scan(why){
            Ok(target)=>{self.last=Some(now);Ok(Some(target))}
            Err(e)=>{self.pending.fetch_or(LOST,Ordering::Release);Err(e)}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::repository::tests::Fixture;
    use triai_core::workspace::{Inputs,Mount,Selection,Tracker};
    #[test]
    fn duplicate_notifications_and_unreported_git_updates(){
        let repo=Fixture::new();
        repo.git(&["commit","-q","-m","first"]);
        let mut registry=Registry::default();
        registry.grant("app",&repo.0).unwrap();
        let inputs=Inputs{workspace:"w".into(),root:Mount{repository:"app".into(),selection:Selection::Branch("main".into())},
            dependencies:Default::default(),configuration:b"build".to_vec(),producer:"git/1".into(),coverage:b"src".to_vec()};
        let mut tracker=Tracker::default();
        let mut count=0;
        let mut scan=|why|{
            count+=1;
            tracker.rescan(inputs.clone(),|m|registry.resolve(m).ok()).map(|(target,_)|(why,target.generation))
        };
        let mut watch=Watch::poll_only(Duration::from_secs(10));
        let now=Instant::now();
        assert_eq!(watch.poll(now,&mut scan).unwrap(),Some((Trigger::Startup,1)));
        for _ in 0..50{watch.configuration_changed();}
        assert_eq!(watch.poll(now,&mut scan).unwrap(),Some((Trigger::Change,1)));
        assert_eq!(watch.poll(now,&mut scan).unwrap(),None);
        repo.git(&["commit","-q","--allow-empty","-m","second"]);
        let later=now+Duration::from_secs(11);
        assert_eq!(watch.poll(later,&mut scan).unwrap(),Some((Trigger::Periodic,2)));
        watch.pending.fetch_or(LOST|DIRTY,Ordering::Release);
        assert_eq!(watch.poll(later,&mut scan).unwrap(),Some((Trigger::Overflow,2)));
        watch.pending.fetch_or(FAILED,Ordering::Release);
        assert_eq!(watch.poll(later,&mut scan).unwrap(),Some((Trigger::BackendFailure,2)));
        watch.request();
        assert_eq!(watch.poll(later,&mut scan).unwrap(),Some((Trigger::Manual,2)));
        assert_eq!(count,6);
        assert!(watch.degraded());
    }
    #[test]
    fn failed_scan_and_notifications_during_scan_are_not_lost(){
        let mut w=Watch::poll_only(Duration::from_secs(30));
        let now=Instant::now();
        let send=w.pending.clone();
        w.poll(now,|_|{send.fetch_or(DIRTY,Ordering::Release);Ok::<_,()>(())}).unwrap();
        assert_eq!(w.poll(now,Err::<(),_>),Err(Trigger::Change));
        assert_eq!(w.poll(now,Ok::<_,()>),Ok(Some(Trigger::Overflow)));
        assert!(matches!(Watch::open(&Registry::default(),&["other".into()],Duration::ZERO),Err(Error::Unauthorized)));
    }
}
