//! Storage readiness, separate from the IPC throughput run. The workload's
//! resolved file graph is an immutable object of the published package. Each
//! probe also checks a physical R03 row distinguishing the two releases.
#![cfg(feature = "native")]

use lbug::{Database,SystemConfig};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{
    collections::BTreeMap,fs,path::Path,
    process::{Child,Command},
    time::{Duration,Instant},
};
use triai_core::{
    incremental::Patch,
    package::{Approval,EvidenceVerifier,History,ObjectId,Package,Source},
    paths::Paths,
    session::Target,
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog,commit::{Boundary,Native}},
    restore::{chain::{Commit,Plan},promote::{Error,Promotion},replay::Step},
};

const RULES:&str="triai/1";
const WORKLOAD:&[u8]=include_bytes!("../../../tools/bench/workload.json");
const CHILD:&str="TRIAI_RECOVERY_TIMING_CHILD";
const TIMEOUT:Duration=Duration::from_secs(120);
type File=(u32,Vec<(u32,u32)>,String);

struct Offline;
impl EvidenceVerifier for Offline {
    fn source(&self,p:&Package,s:&Source,excerpt:&[u8])->bool {
        s.4=="fixture/1" && excerpt==p.release.as_bytes()
    }
    fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool { false }
}

fn open(root:&Path)->Native<Offline>{
    let db=Database::new(root.join("db.lbug"),SystemConfig::default().max_num_threads(2)
        .buffer_pool_size(128<<20).max_db_size(1<<34).throw_on_wal_replay_failure(true)).unwrap();
    Native::open(db,Archive::open(root.join("objects")).unwrap(),Offline).unwrap()
}

fn target(n:u64)->Target { Target{generation:n+1,fingerprint:format!("snapshot-{n}")} }
fn sha(raw:&[u8])->String {format!("{:x}",Sha256::digest(raw))}

// Same pre-resolved edges and synthetic source text as tools/bench/dataset.py.
// Each changed release edits the next 100 callers. Queries are checked against
// arithmetic ranges independently of the graph traversal.
fn wire(n:u32)->Vec<u8>{
    let files:Vec<File>=(0..10_000).map(|i:u32|{
        let caller=if i<n*100 {i+10_000}else{i};
        let mut edges=vec![(caller,20_000+i),(30_000+i/1000,caller)];
        if i<9984 {
            edges.push((caller,31_000+i/32));
            let start=40_000+257*(i/256)+i%256;
            edges.push((start,start+1));
        }
        (i,edges,format!("fn f{i}() {{ call({caller}); }}"))
    }).collect();
    let mut package=Package::parse(include_bytes!("../../../fixtures/packages/minimal.json")).unwrap();
    package.release=n.to_string();
    package.parent=n.checked_sub(1).map(|v|v.to_string());
    for id in 256u64..=260 {
        package.ids.push(id.into());
        package.dictionary.push((id.into(),"record".into(),format!(r#"["{id}"]"#)));
    }
    let row:triai_core::package::Row=("treeOf".into(),vec![256.into(),(257+u64::from(n)).into()]);
    let marker=ObjectId::Name(format!("release-{n}"));
    package.rows.push(row.clone());
    package.sources.push((row,marker.clone(),0.into(),1.into(),"fixture/1".into()));
    package.objects.push((marker,package.release.as_bytes().to_vec()));
    package.objects.push((ObjectId::Name(format!("files-{n}")),serde_json::to_vec(&files).unwrap()));
    serde_json::to_vec(&package).unwrap()
}

struct Graph { forward:Paths<u32>, reverse:Paths<u32>, version:u32 }
impl Graph {
    fn probe(&self,tick:u32,session:u32)->Vec<u32>{
        let i=(tick*97+session*31)%10_000;
        let (actual,expected):(Vec<_>,Vec<_>)=match (tick+session)%4 {
            2=>{
                let start=40_000+(i%39)*257;
                (self.forward.reachable(&start).into_iter().collect(),(start+1..=start+256).collect())
            }
            kind=>{
                let (graph,key,first,width)=match kind {
                    0=>(&self.reverse,20_000+i,i,1),
                    1=>(&self.forward,30_000+i/1000,(i/1000)*1000,1000),
                    _=>(&self.reverse,31_000+i%312,(i%312)*32,32),
                };
                let mut expected:Vec<_>=(first..first+width)
                    .map(|v|if v<100*self.version {v+10_000}else{v}).collect();
                expected.sort_unstable();
                (graph.successors(&key).copied().collect(),expected)
            }
        };
        assert_eq!(actual,expected,"recovery/{tick}/{session}");
        actual
    }
}

fn verified_graph(store:&Native<Offline>,version:u32,expected_digest:&str)->Graph {
    let grant=store.connect("probe".into()).unwrap();
    let release=version.to_string();
    let expires=Instant::now()+TIMEOUT;
    assert_eq!(store.current(&grant).unwrap().as_ref(),Some(&release));
    let pin=store.pin(&grant,&release,RULES,expires).unwrap();
    assert_eq!(pin.revision(&grant).unwrap().target,target(version.into()));
    let package=store.read(&grant,&pin).unwrap();
    assert_eq!(sha(&serde_json::to_vec(&package).unwrap()),expected_digest);
    let atoms=[257u64,258].map(|id|("R03".into(),vec![256.into(),1.into(),id.into()]));
    let answers=store.reader(&grant,&release,RULES,expires).unwrap().batch(&atoms,10_000).unwrap();
    assert_eq!(answers.len(),2);
    for (i,a) in answers.iter().enumerate() {
        assert_eq!(a.release,release);
        assert_eq!(a.atom,atoms[i]);
        assert_eq!(a.member,i==version as usize);
    }
    let files:Vec<File>=serde_json::from_slice(&package.objects[1].1).unwrap();
    assert_eq!(files.len(),10_000);
    let forward:Paths<_>=files.into_iter().flat_map(|(_,edges,_)|edges).collect();
    Graph{reverse:forward.reversed(),forward,version}
}

fn seed(root:&Path,initial:&[u8])->Native<Offline>{
    fs::create_dir(root.join("objects")).unwrap();
    let mut store=open(root);
    let grant=store.connect("seed".into()).unwrap();
    store.observe(target(0)).unwrap();
    store.init(&grant,initial,target(0),RULES).unwrap();
    store
}

fn workload()->(u32,u32,u32){
    let workload:Value=serde_json::from_slice(WORKLOAD).unwrap();
    let case=workload["scenarios"].as_array().unwrap().iter().find(|c|c["name"]=="recovery").unwrap();
    assert_eq!(workload["files"],10_000);
    assert_eq!(workload["queries"].as_array().unwrap().iter().map(|q|q["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["reverse_lookup","wide_fanout","deep_chain","impact_batch"]);
    let params=(case["restart_round"].as_u64().unwrap() as u32,case["sessions"].as_u64().unwrap() as u32,
        workload["rounds"].as_u64().unwrap() as u32);
    assert_eq!(params,(50,8,100));
    params
}

fn marker(root:&Path,value:Value){
    fs::write(root.join("pending"),serde_json::to_vec(&value).unwrap()).unwrap();
    fs::rename(root.join("pending"),root.join("signal")).unwrap();
}

fn writer(root:&Path,point:&str){
    let store=open(root);
    let grant=store.connect("writer".into()).unwrap();
    let input=wire(1);
    store.observe(target(1)).unwrap();
    let stop=|at:&str|{
        if point==at {
            marker(root,json!({"boundary":at}));
            // An abandoned child must not retain the database indefinitely.
            std::thread::sleep(TIMEOUT);
            panic!("fault controller disappeared");
        }
    };
    stop("before_objects");
    let staged=store.stage(&grant,&input,target(1),RULES).unwrap();
    stop("after_objects");
    store.publish_observed(&grant,staged,|b|match b {
        Boundary::Partition=>(),
        Boundary::Release=>stop("before_head"),
        Boundary::Head=>stop("after_head"),
        Boundary::Durable=>stop("after_commit"),
    }).unwrap();
    panic!("unknown boundary")
}

fn reader(root:&Path,point:&str){
    let begin=Instant::now();
    let digest=std::env::var("TRIAI_EXPECTED_SHA256").unwrap();
    let release=u32::from(point=="after_commit");
    let (tick,sessions,rounds)=workload();
    let store=open(root);
    let opened=begin.elapsed();
    let graph=verified_graph(&store,release,&digest);
    let checked=begin.elapsed();
    let answer=graph.probe(tick,0);
    let query=begin.elapsed();
    marker(root,json!({"release":release,"sha256":digest,"query":"deep_chain","job":format!("recovery/{tick}/0"),
        "answer_sha256":sha(&serde_json::to_vec(&answer).unwrap()),"members":answer.len(),
        "open_us":opened.as_micros(),"check_and_index_us":(checked-opened).as_micros(),
        "query_us":(query-checked).as_micros(),"ready_probe":"query_and_release"}));
    let until=if point=="restart" {rounds}else{tick+1};
    for round in tick..until {
        for session in 0..sessions {
            if (round,session)!=(tick,0){graph.probe(round,session);}
        }
    }
}

fn spawn(root:&Path,case:&str,digest:Option<&str>)->Child {
    let mut cmd=Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact","restart_and_fault_boundaries","--nocapture"])
        .current_dir(root).env(CHILD,case).env_remove("TRIAI_EXPECTED_SHA256");
    if let Some(sha)=digest {cmd.env("TRIAI_EXPECTED_SHA256",sha);}
    cmd.spawn().unwrap()
}

fn wait_signal(root:&Path,child:&mut Child)->Value{
    let start=Instant::now();
    let signal=root.join("signal");
    while !signal.exists() {
        if let Some(exit)=child.try_wait().unwrap(){
            assert!(signal.exists(),"child stopped before readiness: {exit}");
            break
        }
        if start.elapsed()>TIMEOUT {
            let _=child.kill();
            let _=child.wait();
            panic!("timed out waiting for child");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let value=serde_json::from_slice(&fs::read(&signal).unwrap()).unwrap();
    fs::remove_file(signal).unwrap();
    value
}

#[test]
fn restart_and_fault_boundaries(){
    if let Ok(case)=std::env::var(CHILD) {
        let root=std::env::current_dir().unwrap();
        return if std::env::var_os("TRIAI_EXPECTED_SHA256").is_some() {reader(&root,&case)}else{writer(&root,&case)};
    }
    let initial=wire(0);
    let old=sha(&initial);
    let new=sha(&wire(1));
    let (tick,sessions,_)=workload();
    for case in ["restart","before_objects","after_objects","before_head","after_head","after_commit"] {
        let dir=tempfile::tempdir().unwrap();
        let root=dir.path();
        let store=seed(root,&initial);
        let graph=verified_graph(&store,0,&old);
        if case=="restart" {
            for round in 0..tick {
                for session in 0..sessions {graph.probe(round,session);}
            }
        }
        let restart=Instant::now();
        drop(graph);
        drop(store);
        let fault=if case=="restart" {None}else{
            let mut child=spawn(root,case,None);
            let event=wait_signal(root,&mut child);
            let at=Instant::now();
            child.kill().unwrap();
            assert!(!child.wait().unwrap().success());
            assert_eq!(event["boundary"],case);
            Some(at)
        };
        let expected=if case=="after_commit" {&new}else{&old};
        let start=Instant::now();
        let mut child=spawn(root,case,Some(expected));
        let mut result=wait_signal(root,&mut child);
        let ready=Instant::now();
        assert!(child.wait().unwrap().success());
        assert_eq!(result["sha256"],expected.as_str());
        assert_eq!(result["members"],256);
        result["case"]=json!(case);
        result["workload_sha256"]=json!(sha(WORKLOAD));
        if case=="restart" {
            result["shutdown_to_ready_us"]=json!(ready.duration_since(restart).as_micros());
        }
        result["spawn_to_ready_us"]=json!(ready.duration_since(start).as_micros());
        result["kill_to_ready_us"]=json!(fault.map(|at|ready.duration_since(at).as_micros()));
        eprintln!("{result}");
    }
}

#[tokio::test]
async fn damaged_replay_stops_at_first_difference_without_promotion(){
    let live=tempfile::tempdir().unwrap();
    let backup=tempfile::tempdir().unwrap();
    let archive=Archive::open(backup.path()).unwrap();
    let initial=wire(0);
    let digest=sha(&initial);
    let store=seed(live.path(),&initial);
    let prior=verified_graph(&store,0,&digest).probe(50,0);
    let grant=store.connect("recovery".into()).unwrap();
    store.observe(target(3)).unwrap();
    let mut prefix=History::default();
    let mut previous=prefix.accept_verified(&initial,&Offline).unwrap();
    let mut history=History::default();
    history.accept_verified(&initial,&Offline).unwrap();
    let mut log=Vec::new();
    let mut steps=Vec::new();
    for n in 1..=3 {
        let bytes=wire(n);
        let frozen=history.accept_verified(&bytes,&Offline).unwrap();
        let mut objects=BTreeMap::new();
        for (id,body) in &frozen.objects {
            objects.insert(id.clone(),archive.put(body).await.unwrap());
        }
        log.push(Commit{release:frozen.release.clone(),rules:RULES.into(),
            package:archive.put(&bytes).await.unwrap(),objects});
        let patch=Patch{ids:frozen.ids.clone(),remove:previous.rows,insert:frozen.rows.clone()};
        previous=frozen.clone();
        steps.push(Step{frozen,patch,allocation:history.allocations().last().unwrap().clone()});
    }
    let plan=Plan::build(&archive,prefix,&log[0],&log[1..],RULES,"3").await.unwrap();
    // Two independent faults in the replay copy. The log remains pristine.
    steps[1].frozen.objects[0].1[0]^=1;
    steps[2].frozen.sources.clear();
    let start=Instant::now();
    let failure=Promotion::prepare(&store,&grant,target(3),RULES,plan,steps).err().unwrap();
    let rejected=start.elapsed();
    assert_eq!(failure.code(),"REPLAY_MISMATCH");
    let Error::Replay(mismatch)=failure else {panic!("expected a located replay mismatch")};
    assert_eq!((mismatch.position,mismatch.field),(1,"objects"));
    assert_eq!(store.current(&grant).unwrap().as_deref(),Some("0"));
    let expires=Instant::now()+TIMEOUT;
    for record in &log {
        assert!(matches!(store.pin(&grant,&record.release,RULES,expires),
            Err(triai_store::catalog::Error::NoRelease)));
    }
    assert_eq!(verified_graph(&store,0,&digest).probe(50,0),prior);
    drop(store);
    let reopened=open(live.path());
    assert_eq!(verified_graph(&reopened,0,&digest).probe(50,0),prior);
    eprintln!("{}",json!({"case":"damaged_replay","code":mismatch.code(),
        "suffix_position":mismatch.position,"first_release":log[mismatch.position].release,
        "field":mismatch.field,"retained_release":"0","sha256":digest,
        "reject_us":rejected.as_micros(),"recheck_complete_us":start.elapsed().as_micros()}));
}
