//! Shared membership uses production task identity, per-request cancellation
//! and scheduler permits even without the native storage feature.
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use triai_core::session::{Grant, Lease, QueryKey, Revision, Sessions, Target};
use triai_daemon::{
    execution::membership::{Read, Shared, Stop},
    protocol::Error,
    scheduler::{Client, Cost, Limits, Quota, Scheduler},
};

const WAIT: Duration = Duration::from_secs(10);

fn service() -> Shared {
    let quota=Quota { queued:1, running:1, parallelism:1, bytes:512 };
    Shared::new(Scheduler::new(Limits{global:quota,per_client:quota}).unwrap())
}

fn publish(s:&mut Sessions, parent:Option<&str>, release:&str, generation:u64) {
    let target=Target { generation, fingerprint:release.into() };
    s.observe(target.clone()).unwrap();
    s.publish(parent,Revision {id:release.into(),rules:"triai/1".into(),target}).unwrap();
}

struct Participant {
    grant:Grant,
    lease:Lease,
    stop:Stop,
}
impl Participant {
    fn new(s:&Sessions,scope:&str,release:&str)->Self {
        let grant=s.connect(scope.into());
        let lease=s.open(&grant,Some(release),Instant::now()+WAIT).unwrap();
        Self { grant,lease,stop:Stop::default() }
    }

    fn read(&self)->Read<'_> {
        Read {
            id:"same",grant:&self.grant,lease:&self.lease,client:Client(1),
            cost:Cost { parallelism:1,bytes:512,deadline:Instant::now()+WAIT },
            deadline:Instant::now()+WAIT,frame:512,stop:&self.stop,
        }
    }
}

fn key()->QueryKey {
    QueryKey {canonical:"query-a".into(),index_generation:1}
}

fn until(ready:impl Fn()->bool) {
    let deadline=Instant::now()+WAIT;
    while !ready() {
        assert!(Instant::now()<deadline,"timed out waiting for registered readers");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn only_equivalent_live_leases_join_and_revocation_is_checked_per_delivery(){
    let svc=service();
    let mut db=Sessions::default();
    publish(&mut db,None,"a",1);
    publish(&mut db,Some("a"),"b",2);
    let owner=Participant::new(&db,"read","a");
    let revoked=Participant::new(&db,"read","a");
    let peer=Participant::new(&db,"read","a");
    let other=Participant::new(&db,"restricted","a");
    let newer=Participant::new(&db,"read","b");
    std::thread::scope(|threads|{
        let (entered,started)=mpsc::channel();
        let (release,go)=mpsc::channel();
        let host=&svc;
        let first=&owner;
        let leader=threads.spawn(move||host.run(first.read(),key(),|worker|{
            entered.send(()).unwrap();
            go.recv_timeout(WAIT).unwrap();
            worker.check()?;
            Ok(true)
        }));
        started.recv_timeout(WAIT).unwrap();
        // A mismatched request needs its own permit. The one available
        // permit is occupied, so no incompatible caller can receive true.
        for (participant,query) in [
            (&other,key()),(&newer,key()),
            (&peer,QueryKey{canonical:"query-b".into(),..key()}),
            (&peer,QueryKey{index_generation:2,..key()}),
        ] {
            assert_eq!(svc.run(participant.read(),query,|_|panic!()),Err(Error::Busy));
        }
        let second=threads.spawn(||svc.run(peer.read(),key(),|_|panic!("duplicate computation")));
        let denied=threads.spawn(||svc.run(revoked.read(),key(),|_|panic!("duplicate computation")));
        until(||svc.readers()==3);
        db.revoke(&revoked.grant);
        assert!(owner.stop.cancel());
        assert!(!owner.stop.cancel());
        release.send(()).unwrap();
        assert_eq!(leader.join().unwrap(),Err(Error::Cancelled));
        assert_eq!(second.join().unwrap(),Ok(true));
        assert_eq!(denied.join().unwrap(),Err(Error::Forbidden));
    });
    assert_eq!(svc.readers(),0);
}

#[test]
fn last_departure_keeps_the_permit_and_snapshot_until_blocking_work_exits(){
    let svc=service();
    let mut db=Sessions::default();
    publish(&mut db,None,"a",1);
    let owner=Participant::new(&db,"read","a");
    let peer=Participant::new(&db,"read","a");
    publish(&mut db,Some("a"),"b",2);
    let newer=Participant::new(&db,"read","b");
    let (entered,started)=mpsc::channel();
    let (observed,stopped)=mpsc::channel();
    let (exit,go)=mpsc::channel();
    let stop=&owner.stop;
    std::thread::scope(|threads|{
        let host=&svc;
        let first=&owner;
        let leader=threads.spawn(move||host.run(first.read(),key(),|worker|{
            entered.send(()).unwrap();
            until(||worker.check()==Err(Error::Cancelled));
            observed.send(()).unwrap();
            go.recv_timeout(WAIT).unwrap();
            Ok(false) // a late result is not a valid negative
        }));
        started.recv_timeout(WAIT).unwrap();
        let follower=threads.spawn(||svc.run(peer.read(),key(),|_|panic!()));
        until(||svc.readers()==2);
        stop.cancel();
        peer.stop.cancel();
        stopped.recv_timeout(WAIT).unwrap();
        assert_eq!(follower.join().unwrap(),Err(Error::Cancelled));
        assert_eq!(svc.run(newer.read(),key(),|_|panic!()),Err(Error::Busy));
        exit.send(()).unwrap();
        assert_eq!(leader.join().unwrap(),Err(Error::Cancelled));
    });
    drop((owner,peer));
    assert!(db.retire("a"));
    assert_eq!(svc.run(newer.read(),key(),|_|Ok(true)),Ok(true));
}

#[test]
fn an_expired_result_does_not_poison_the_next_request() {
    let svc=service();
    let mut db=Sessions::default();
    publish(&mut db,None,"a",1);
    let first=Participant::new(&db,"read","a");
    let mut read=first.read();
    let deadline=Instant::now()+Duration::from_millis(40);
    read.cost.deadline=deadline;
    let mut returned=false;
    let expired=svc.run(read,key(),|_| {
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        returned=true;
        Ok(false)
    });
    assert!(returned);
    assert_eq!(expired,Err(Error::Timeout));
    assert_eq!(svc.readers(),0);
    let fresh=Participant::new(&db,"read","a");
    assert_eq!(svc.run(fresh.read(),key(),|_|Ok(true)),Ok(true));
}

#[test]
fn dropping_every_client_lease_cannot_retire_a_running_task() {
    use triai_daemon::execution::Subscriptions;
    let mut db=Sessions::default();
    publish(&mut db,None,"a",1);
    let caller=Participant::new(&db,"read","a");
    publish(&mut db,Some("a"),"b",2);
    let quota=Quota {queued:1,running:1,parallelism:1,bytes:512};
    let schedule=Scheduler::<()>::new(Limits{global:quota,per_client:quota}).unwrap();
    let permit=schedule.try_reserve(Client(1),caller.read().cost,512).unwrap();
    let mut client=Subscriptions::default();
    let (worker,_)=client.start("1".into(),&caller.lease,&caller.grant,key(),permit).unwrap();
    let (entered,started)=mpsc::channel();
    let (exit,go)=mpsc::channel();
    let worker=std::thread::spawn(move||worker.run(|worker,_|{
        entered.send(()).unwrap();
        go.recv_timeout(WAIT).unwrap();
        worker.check()
    }));
    started.recv_timeout(WAIT).unwrap();
    drop((client,caller));
    assert!(!db.retire("a"));
    assert_eq!(schedule.usage(Client(1)).0.running,1);
    exit.send(()).unwrap();
    assert!(matches!(worker.join().unwrap(),Err(Error::Cancelled)));
    assert!(db.retire("a"));
    assert_eq!(schedule.usage(Client(1)).0,Quota::default());
}

#[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
mod native {
    use super::*;
    use serde_json::json;
    use sha2::{Digest,Sha256};
    use std::{
        fs,
        io::Write,
        os::unix::{fs::{DirBuilderExt,OpenOptionsExt},net::UnixStream},
        sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}},
    };
    use triai_core::package::{Approval,EvidenceVerifier,Package,Source};
    use triai_daemon::{
        instance::Instance,
        protocol::{Hello,MAX_FRAME,Request,Response,VERSION},
        service::{Policy,Service},
        transport::{read_frame,write_frame},
    };

    // Pause just the first authenticated restore after bootstrap. This
    // synchronizes real socket readers before the isolated worker starts.
    struct Observe {
        policy:Policy,
        pause:Arc<Mutex<Option<(mpsc::Sender<()>,mpsc::Receiver<()>)>>>,
        visits:Arc<AtomicUsize>,
    }
    impl EvidenceVerifier for Observe {
        fn source(&self,p:&Package,s:&Source,bytes:&[u8])->bool {
            if s.0.0=="refAt" {
                self.visits.fetch_add(1,Ordering::SeqCst);
                let pause=self.pause.lock().unwrap().take();
                if let Some((entered,release))=pause {
                    entered.send(()).unwrap();
                    release.recv_timeout(WAIT).unwrap();
                }
            }
            self.policy.source(p,s,bytes)
        }
        fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
    }

    fn connect(instance:&Instance)->UnixStream {
        let mut peer=Instance::connect(instance.root()).unwrap().into_stream();
        peer.set_read_timeout(Some(WAIT)).unwrap();
        write_frame(&mut peer,&Hello{protocol:VERSION,max_frame:MAX_FRAME},256).unwrap();
        assert_eq!(read_frame::<Hello>(&mut peer,256).unwrap().protocol,VERSION);
        peer
    }
    fn ask(peer:&mut UnixStream,id:&str) {
        let args=json!({"workspace":"w","release":"a","request":{
            "op":"ask","query":["atom","R01","256","257","258"]
        }});
        write_frame(peer,&Request{id:id.into(),op:"query".into(),args},MAX_FRAME).unwrap();
    }
    fn answer(peer:&mut UnixStream,id:&str) {
        let Response::Success{id:actual,result}=read_frame::<Response>(peer,MAX_FRAME).unwrap()
            else {panic!("missing shared result")};
        assert_eq!(actual,id);
        assert_eq!(result,json!({"workspace":"w","release":"a","result":{"op":"ask","member":true}}));
    }

    #[test]
    fn one_verified_restore_serves_two_peers_after_the_owner_disconnects() {
        let dir=tempfile::tempdir_in("/tmp").unwrap();
        let root=dir.path().join("store");
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let rows=json!([["refAt",[256,256,257,258]],["treeOf",[258,256]]]);
        let bytes=serde_json::to_vec(&json!({
            "schema":"triai/1","release":"a","parent":null,"ids":[0,1,2,3,4,256,257,258],
            "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"],[258,"symbol","[\"c\"]"]],
            "rows":rows,"objects":[["proof","YQ=="]],
            "sources":[[rows[0],"proof",0,1,"fixture/1"],[rows[1],"proof",0,1,"fixture/1"]],"approvals":[]
        })).unwrap();
        let p=Package::parse(&bytes).unwrap();
        let digest=format!("{:x}",Sha256::digest(serde_json::to_vec(&p).unwrap()));
        let private=|name:&str,bytes:&[u8]|{
            fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
                .open(root.join(name)).unwrap().write_all(bytes).unwrap();
        };
        private("initial.json",&bytes);
        private("policy.json",&serde_json::to_vec(&json!({
            "workspace":"w","replay":false,"approved":{"a":digest}
        })).unwrap());
        let instance=Instance::acquire(&root).unwrap();
        let policy=Policy::read(&root,"w").unwrap();
        let pause=Arc::new(Mutex::new(None));
        let visits=Arc::new(AtomicUsize::new(0));
        let verifier=Observe{policy:policy.clone(),pause:pause.clone(),visits:visits.clone()};
        let service=Service::open(&instance,policy,verifier,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
        std::thread::scope(|threads|{
            let serve=||service.serve_peer(instance.accept().unwrap()).unwrap();
            let owner=threads.spawn(serve);
            let mut first=connect(&instance);
            threads.spawn(serve);
            let mut second=connect(&instance);
            threads.spawn(serve);
            let mut third=connect(&instance);
            visits.store(0,Ordering::SeqCst);
            let (entered,started)=mpsc::channel();
            let (resume,wait)=mpsc::channel();
            *pause.lock().unwrap()=Some((entered,wait));
            ask(&mut first,"same");
            started.recv_timeout(WAIT).unwrap();
            ask(&mut second,"same");
            ask(&mut third,"other");
            until(||service.active_membership_readers()==3);
            drop(first);
            until(||service.active_membership_readers()==2);
            resume.send(()).unwrap();
            answer(&mut second,"same");
            answer(&mut third,"other");
            owner.join().unwrap();
            assert_eq!(service.active_membership_readers(),0);
            let shared=visits.load(Ordering::SeqCst);
            assert!(shared>0);
            // An independent repeat must pay exactly one more restore.
            ask(&mut second,"repeat");
            answer(&mut second,"repeat");
            assert_eq!(visits.load(Ordering::SeqCst),2*shared);
        });
    }
}

#[test]
fn staggered_deadlines_detach_two_waiters_but_do_not_renew_the_worker_limit() {
    for expire_worker in [false,true] {
        let svc=service();
        let mut db=Sessions::default();
        publish(&mut db,None,"a",1);
        let first=Participant::new(&db,"read","a");
        let short=Participant::new(&db,"read","a");
        let long=Participant::new(&db,"read","a");
        std::thread::scope(|threads|{
            let mut owner=first.read();
            let mut follower=short.read();
            let now=Instant::now();
            owner.deadline=now+Duration::from_millis(300);
            follower.deadline=now+Duration::from_millis(200);
            let wake=now+Duration::from_millis(400);
            if expire_worker { owner.cost.deadline=wake; }
            let (entered,started)=mpsc::channel();
            let host=&svc;
            let leader=threads.spawn(move||host.run(owner,key(),|worker|{
                entered.send(()).unwrap();
                std::thread::sleep(wake.saturating_duration_since(Instant::now()));
                worker.check()?;
                Ok(true)
            }));
            started.recv_timeout(WAIT).unwrap();
            let a=threads.spawn(move||host.run(follower,key(),|_|panic!("duplicate work")));
            let b=threads.spawn(||svc.run(long.read(),key(),|_|panic!("duplicate work")));
            until(||svc.readers()==3);
            assert_eq!(a.join().unwrap(),Err(Error::Timeout));
            assert_eq!(leader.join().unwrap(),Err(Error::Timeout));
            assert_eq!(b.join().unwrap(),if expire_worker {Err(Error::Timeout)} else {Ok(true)});
            assert_eq!(svc.readers(),0);
        });
    }
}
