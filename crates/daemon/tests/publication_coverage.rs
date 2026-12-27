#![cfg(feature="native")]

use base64::{Engine,engine::general_purpose::STANDARD};
use lbug::{Database,SystemConfig};
use serde_json::{json,Value};
use std::{
    collections::{BTreeMap,BTreeSet}, future::Future,path::Path,sync::Arc,
    task::{Context,Poll,Wake,Waker},thread,time::{Duration,Instant},
};
use triai_core::{
    incremental::Patch,
    package::{Approval,EvidenceVerifier,History,Package,Source},
    plan::Plan,session::Target,
};
use triai_daemon::{
    coverage::{Caller,Registry},
    protocol::{Error,Permission,Request,Scope,local::LocalOutput},
    publication::endpoints::{Endpoint,Submission},
};
use triai_store::{
    archive::Archive,catalog::{Catalog,commit::Native},
    restore::{chain::{Commit,Plan as Chain},replay::Step},
};

const RULES:&str="triai/1";
struct Verified;
impl EvidenceVerifier for Verified {
    fn source(&self,p:&Package,s:&Source,part:&[u8])->bool{
        s.4=="file/1" && part==p.release.as_bytes() && s.0.0=="rangeAt"
            && s.0.1[2]==s.2 && s.0.1[3]==s.3
    }
    fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}

fn open(root:&Path)->Native<Verified>{
    let objects=root.join("objects");
    std::fs::create_dir_all(&objects).unwrap();
    let db=Database::new(root.join("catalog.lbug"),SystemConfig::default()
        .max_num_threads(2).max_db_size(1<<34).buffer_pool_size(128<<20)
        .throw_on_wal_replay_failure(true)).unwrap();
    Native::open(db,Archive::open(objects).unwrap(),Verified).unwrap()
}

fn wire(n:u64)->Vec<u8>{
    let id=n.to_string();
    let row=json!(["rangeAt",[257,256,n-1,n]]);
    serde_json::to_vec(&json!({
        "schema":RULES,"release":id,"parent":(n>1).then(||(n-1).to_string()),
        "ids":[0,1,2,3,4,256,257],
        "dictionary":[[256,"file","[\"lib\"]"],[257,"symbol","[\"name\"]"]],
        "rows":[row],"objects":[[id,STANDARD.encode("1234")]],
        "sources":[[row,id,n-1,n,"file/1"]],"approvals":[]
    })).unwrap()
}

fn patch(n:u64)->Patch{
    let row=|i:u64|("rangeAt".to_string(),vec![257.into(),256.into(),(i-1).into(),i.into()]);
    Patch{ids:[0u64,1,2,3,4,256,257].map(Into::into).to_vec(),remove:vec![row(n-1)],insert:vec![row(n)]}
}

// Local Archive supports synchronous polling outside a Tokio runtime.
fn wait<T>(future:impl Future<Output=T>)->T{
    struct Resume(thread::Thread);
    impl Wake for Resume {fn wake(self:Arc<Self>){self.0.unpark()}}
    let waker=Waker::from(Arc::new(Resume(thread::current())));
    let mut cx=Context::from_waker(&waker);
    let mut f=std::pin::pin!(future);
    loop{match f.as_mut().poll(&mut cx){Poll::Ready(t)=>return t,Poll::Pending=>thread::park()}}
}

async fn recovery(archive:&Archive,damaged:bool)->Submission{
    let mut prefix=History::default();
    let mut history=History::default();
    for n in [1,2]{
        prefix.accept_verified(&wire(n),&Verified).unwrap();
        history.accept_verified(&wire(n),&Verified).unwrap();
    }
    let mut records=Vec::new();
    let mut steps=Vec::new();
    for n in [3,4]{
        let raw=wire(n);
        let frozen=history.accept_verified(&raw,&Verified).unwrap();
        let mut objects=BTreeMap::new();
        for (k,v) in &frozen.objects{objects.insert(k.clone(),archive.put(v).await.unwrap());}
        records.push(Commit{release:n.to_string(),rules:RULES.into(),objects,
            package:archive.put(&raw).await.unwrap()});
        steps.push(Step{patch:patch(n),frozen,allocation:history.allocations().last().unwrap().clone()});
    }
    let plan=Chain::build(archive,prefix,&records[0],&records[1..],RULES,"4").await.unwrap();
    if damaged{steps[1].patch.insert.clear()}
    Submission::Restore{plan,log_id:"log-ref".into(),steps}
}

fn request(op:&str,extra:Value)->Request{
    let mut args=json!({"workspace":"w","package":"opaque-ref"});
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    Request{id:op.into(),op:op.into(),args}
}

#[test]
fn native_publications_require_authority_and_survive_reopen(){
    let root=tempfile::tempdir().unwrap();
    let backup=tempfile::tempdir().unwrap();
    let archive=Archive::open(backup.path()).unwrap();
    let rules=Plan::embedded().unwrap();
    let manage=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Manage])};
    let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
    let caller=Caller::Publication;
    let expires=Instant::now()+Duration::from_secs(120);
    let report={
        let store=open(root.path());
        let manager=store.connect("manager".into()).unwrap();
        let revoked=store.connect("other".into()).unwrap();
        store.revoke(&revoked).unwrap();
        let mut registry=Registry::catalog().unwrap();
        Endpoint::register(&mut registry).unwrap();
        for (n,req) in [
            (1,request("init",json!({}))),
            (2,request("commit",json!({"parent":"1","patch":"patch-ref"}))),
            (4,request("restore",json!({"log":"log-ref"}))),
        ]{
            let target=Target{generation:n,fingerprint:n.to_string()};
            store.observe(target.clone()).unwrap();
            let submission=|damaged|match n{
                1=>Submission::Init(if damaged{b"{}".to_vec()}else{wire(1)}),
                2=>Submission::Commit{bytes:wire(2),patch_id:"patch-ref".into(),
                    patch:if damaged{patch(3)}else{patch(2)}},
                _=>wait(recovery(&archive,damaged)),
            };
            let bind=|grant,sub|Endpoint::new(&store,grant,"w",&rules,target.clone(),expires,"opaque-ref".into(),sub);
            let before=store.current(&manager).unwrap();
            let mut state=bind(&manager,submission(false));
            let mut wrong=request(&req.op,req.args.clone());
            wrong.args[match n{1=>"package",2=>"patch",_=>"log"}]=json!("alien");
            for (who,scope,input) in [
                (Caller::Agent,&manage,&req),(caller,&read,&req),(caller,&manage,&wrong),
            ]{
                assert_eq!(registry.dispatch(&mut state,who,scope,input,&rules,|_,_|false).unwrap_err(),Error::Forbidden);
            }
            let mut denied=bind(&revoked,submission(false));
            assert_eq!(registry.dispatch(&mut denied,caller,&manage,&req,&rules,|_,_|false).unwrap_err(),Error::Forbidden);
            let mut bad=bind(&manager,submission(true));
            assert_eq!(registry.dispatch(&mut bad,caller,&manage,&req,&rules,|_,_|false).unwrap_err(),
                if n==1{Error::BadPackage}else{Error::ReplayMismatch});
            assert_eq!(store.current(&manager).unwrap(),before);
            if n==4{
                assert!(matches!(store.pin(&manager,"3",RULES,expires),Err(triai_store::catalog::Error::NoRelease)));
            }
            assert!(registry.consumers()[&caller].iter().any(|e|e.op==req.op&&!e.observed));
            let response=registry.dispatch(&mut state,caller,&manage,&req,&rules,|_,_|false).unwrap();
            let release=match (n,req.local_reply(response).unwrap()){
                (1,LocalOutput::Init{release})|(2,LocalOutput::Commit{release})|(4,LocalOutput::Restore{release})=>release,
                _=>panic!("wrong publication reply"),
            };
            assert_eq!(release,n.to_string());
            assert_eq!(store.current(&manager).unwrap(),Some(release));
            assert_eq!(registry.dispatch(&mut state,caller,&manage,&req,&rules,|_,_|false).unwrap_err(),Error::Forbidden);
        }
        let observed=registry.consumers().values().flatten().filter(|e|e.observed)
            .map(|e|(e.caller,e.op)).collect::<BTreeSet<_>>();
        assert_eq!(observed,BTreeSet::from([(caller,"init"),(caller,"commit"),(caller,"restore")]));
        let report=registry.export().unwrap();
        for handle in ["opaque-ref","log-ref","patch-ref"]{assert!(!report.to_string().contains(handle))}
        report
    };
    let store=open(root.path());
    let reader=store.connect("read".into()).unwrap();
    assert_eq!(store.current(&reader).unwrap().as_deref(),Some("4"));
    let mut expected=History::default();
    for n in 1..=4{
        let pin=store.pin(&reader,&n.to_string(),RULES,expires).unwrap();
        assert_eq!(store.read(&reader,&pin).unwrap(),expected.accept_verified(&wire(n),&Verified).unwrap());
    }
    println!("{report}");
}
