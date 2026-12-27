//! Storage correctness under the churn trace. The benchmark's synthetic files
//! are grouped into independently sourced tree facts. Paths and exact search
//! read the published bytes, while pagination and honey use the native snapshot.
//! Logical rounds here are correctness checks, not service throughput samples.
#![cfg(feature="native")]

use lbug::{Database,SystemConfig};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::time::{Duration,Instant};
use triai_core::{
    package::{Approval,EvidenceVerifier,History,Nat,ObjectId,Package,Row,Source},
    paths::Paths,
    plan::Plan,
    query::{BoundQuery,Page},
    search::{self,Batch,Coverage,Index,Mode,Scope,TextConfig,VectorConfig},
    session::{Grant,Target},
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog,Error,commit::Native,snapshot::Snapshot},
    honey::{reads::export,verify::{self,Mismatch}},
    incremental::Update,
};

const BUDGET:usize=5_000_000;
const PAGE:usize=5;
const SELECT:&str="[null,1,256]";
const TRACE:&[u8]=include_bytes!("../../../tools/bench/workload.json");

fn sha(bytes:&[u8])->String {format!("{:x}",Sha256::digest(bytes))}
fn expiry()->Instant {Instant::now()+Duration::from_secs(900)}

struct Compiler;
impl EvidenceVerifier for Compiler {
    fn source(&self,_:&Package,s:&Source,part:&[u8])->bool {
        s.4=="dataset/1" && s.1==ObjectId::Name(sha(part))
    }
    fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}

fn range(block:u32)->std::ops::Range<u32>{
    if block<10 {block*100..block*100+100}
    else {let first=1000+(block-10)*900; first..first+900}
}

fn wire(version:u32)->Vec<u8>{
    let mut package=Package::parse(include_bytes!("../../../fixtures/packages/minimal.json")).unwrap();
    package.release=version.to_string();
    package.parent=version.checked_sub(1).map(|v|v.to_string());
    // Stable, preallocated identifiers. The final update changes no fact.
    for id in 256u64..=286 {
        package.ids.push(id.into());
        package.dictionary.push((id.into(),"record".into(),format!(r#"["{id}"]"#)));
    }
    for block in (0..20u32).rev() {
        let changed=block<version.min(10);
        let mut text=String::new();
        for file in range(block) {
            let caller=file+if changed {10_000}else{0};
            text.push_str(&format!("fn f{file}() {{ call({caller}); }}"));
            if version==11 && block==0 {text.push_str(" // source-only")}
            text.push('\n');
        }
        let name=ObjectId::Name(sha(text.as_bytes()));
        let tree=if changed {257+block}else{256};
        let row:Row=("treeOf".into(),vec![u64::from(286-block).into(),u64::from(tree).into()]);
        package.rows.push(row.clone());
        package.sources.push((row,name.clone(),0.into(),(text.len() as u64).into(),"dataset/1".into()));
        package.objects.push((name,text.into_bytes()));
    }
    serde_json::to_vec(&package).unwrap()
}

fn target(version:u32,bytes:&[u8])->Target{
    Target{generation:u64::from(version)+1,fingerprint:sha(bytes)}
}

fn source(package:&Package,block:u32)->&[u8]{
    let row=&package.rows[(19-block) as usize];
    let link=package.sources.iter().find(|s|&s.0==row).unwrap();
    let bytes=&package.objects.iter().find(|o|o.0==link.1).unwrap().1;
    assert_eq!(link.1,ObjectId::Name(sha(bytes)));
    bytes
}

struct Graph {
    forward:Paths<u32>,
    reverse:Paths<u32>,
    release:String,
}
impl Graph {
    fn load(p:&Package)->Self {
        let mut edges=Vec::new();
        for block in 0..20 {
            let lines=std::str::from_utf8(source(p,block)).unwrap().lines();
            let mut count=0;
            for (file,line) in range(block).zip(lines) {
                let call=line.strip_prefix(&format!("fn f{file}() {{ call(")).unwrap();
                let caller=call.split_once("); }").unwrap().0.parse::<u32>().unwrap();
                edges.extend([(caller,20_000+file),(30_000+file/1000,caller)]);
                if file<9984 {
                    edges.push((caller,31_000+file/32));
                    let start=40_000+257*(file/256)+file%256;
                    edges.push((start,start+1));
                }
                count+=1;
            }
            assert_eq!(count,range(block).len());
        }
        let forward:Paths<_>=edges.into_iter().collect();
        Self{reverse:forward.reversed(),forward,release:p.release.clone()}
    }
    fn check(&self,n:u32,tick:u32,session:u32){
        assert_eq!(self.release,n.to_string());
        let i=(tick*97+session*31)%10_000;
        let kind=(tick+session)%4;
        if kind==2 {
            let start=40_000+(i%39)*257;
            assert!(self.forward.reachable(&start).into_iter().eq(start+1..=start+256));
            return
        }
        let (index,key,first,width)=match kind {
            0=>(&self.reverse,20_000+i,i,1),
            1=>(&self.forward,30_000+i/1000,(i/1000)*1000,1000),
            _=>(&self.reverse,31_000+i%312,(i%312)*32,32),
        };
        let mut expected:Vec<_>=(first..first+width).map(|x|if x<100*n.min(10){x+10_000}else{x}).collect();
        expected.sort_unstable();
        assert!(index.successors(&key).copied().eq(expected),"churn/{tick}/{session}");
    }
}

// Keep the exact hit and its real scope together when testing a delayed reply.
fn search_plan(snapshot:&Snapshot,g:&Grant,request:&str)->search::Plan{
    let r=snapshot.lease().revision(g).unwrap();
    let scope=Scope{workspace:"churn".into(),release:r.id.clone(),rules:r.rules.clone(),
        build:"dataset/1".into(),manifest:r.target.fingerprint.clone()};
    let text=TextConfig{tokenizer:"words".into(),chunker:"line".into(),generation:"1".into()};
    let vector=VectorConfig{tokenizer:"words".into(),chunker:"line".into(),generation:"1".into(),
        model:"offline".into(),dimensions:1,distance:"cosine".into()};
    let unavailable=search::Plan::pin(&scope,request,Mode::Text,(&text,&Index::Building),(&vector,&Index::Missing));
    assert_eq!(unavailable.unwrap_err(),search::Error::IndexNotReady);
    search::Plan::pin(&scope,request,Mode::Exact,(&text,&Index::Missing),(&vector,&Index::Missing)).unwrap()
}
fn hits(snapshot:&Snapshot,g:&Grant,request:&str)->Batch {
    let p=snapshot.package(g).unwrap();
    let plan=search_plan(snapshot,g,request);
    let mut ranked=Vec::new();
    for block in 0..20 {
        if std::str::from_utf8(source(p,block)).unwrap().contains(request) {
            ranked.push((p.rows[(19-block) as usize].1[0].clone(),1.0));
        }
    }
    Batch{job:plan.jobs()[0].clone(),coverage:Coverage::Complete,ranked}
}
fn exact(snapshot:&Snapshot,g:&Grant,n:u32,block:u32)->String{
    let file=block*100;
    let caller=if block<n.min(10){file+10_000}else{file};
    let request=format!("fn f{file}() {{ call({caller}); }}");
    let result=search_plan(snapshot,g,&request).merge(vec![hits(snapshot,g,&request)]).unwrap();
    assert_eq!(result.jobs[0].scope.release,n.to_string());
    assert_eq!(result.candidates.len(),1);
    assert_eq!(result.candidates[0].entity,Nat::from(u64::from(286-block)));
    result.jobs[0].scope.release.clone()
}

fn first(q:&BoundQuery<'_>)->Page {q.select_page("R03",SELECT,None,PAGE).unwrap()}
fn remaining(q:&BoundQuery<'_>,mut page:Page,n:u32)->Vec<Value>{
    let mut rows=Vec::new();
    let mut trace=Vec::new();
    loop {
        assert_eq!(q.release(),n.to_string());
        assert!(!page.rows.is_empty() && page.rows.len()<=PAGE);
        trace.push(json!({"release":q.release(),"items":page.rows.len(),"after":page.next}));
        rows.extend(page.rows);
        let Some(after)=page.next else {break};
        assert_eq!(rows.last(),Some(&after));
        assert!(rows.len()<20);
        page=q.select_page("R03",SELECT,Some(&after),PAGE).unwrap();
    }
    let expected:Vec<_>=(267u64..=286-u64::from(n.min(10))).map(|id|vec![Nat::from(id),1.into(),256.into()]).collect();
    assert_eq!(rows,expected);
    trace
}

fn proof(s:&Snapshot,g:&Grant,n:u32,block:u32)->(Vec<u8>,Vec<Nat>,String){
    let tree=if block<n.min(10){257+block}else{256};
    let args=vec![Nat::from(u64::from(286-block)),1.into(),u64::from(tree).into()];
    let honey=export(s,g,"R03",&args,BUDGET).unwrap();
    assert_eq!(honey.projection().release,n.to_string());
    assert!(honey.replay(BUDGET).unwrap());
    let object=sha(source(s.package(g).unwrap(),block));
    assert!(honey.projection().objects.iter().any(|(key,_)|key==&ObjectId::Name(object.clone())));
    let bytes=honey.encode().unwrap();
    assert!(verify::verify(s,g,"R03",&args,&bytes,BUDGET).unwrap());
    (bytes,args,object)
}

#[test]
fn retained_pages_and_honey_survive_ten_patches_and_source_only_change(){
    let spec:Value=serde_json::from_slice(TRACE).unwrap();
    let case=spec["scenarios"].as_array().unwrap().iter().find(|s|s["name"]=="churn").unwrap();
    assert_eq!(spec["files"],10_000);
    assert_eq!(spec["rounds"],100);
    assert_eq!(case["change_every"],10);
    assert_eq!(case["changed_files"],100);
    assert_eq!(case["sessions"],8);
    assert_eq!(spec["queries"].as_array().unwrap().iter().map(|q|q["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["reverse_lookup","wide_fanout","deep_chain","impact_batch"]);
    let dir=tempfile::tempdir().unwrap();
    let db=Database::new(dir.path().join("index.lbug"),SystemConfig::default()
        .max_num_threads(2).max_db_size(1<<34).buffer_pool_size(128<<20).throw_on_wal_replay_failure(true)).unwrap();
    let objects=dir.path().join("objects");
    std::fs::create_dir(&objects).unwrap();
    let mut store=Native::open(db,Archive::open(objects).unwrap(),Compiler).unwrap();
    let writer=store.connect("writer".into()).unwrap();
    let reader=store.connect("long-reader".into()).unwrap();
    let rules=sha(include_bytes!("../../../tools/rules/plan.json"));
    let plan=Plan::embedded().unwrap();
    let mut history=History::default();
    let initial=wire(0);
    store.observe(target(0,&initial)).unwrap();
    store.init(&writer,&initial,target(0,&initial),&rules).unwrap();
    history.accept_verified(&initial,&Compiler).unwrap();

    let root=store.snapshot(&reader,"0",&rules,expiry()).unwrap();
    let long=BoundQuery::new("0",Some(root.package(&reader).unwrap()),&plan,BUDGET).unwrap();
    let first_page=first(&long);
    let root_honey=proof(&root,&reader,0,0);
    let mut current=store.snapshot(&reader,"0",&rules,expiry()).unwrap();
    let mut count=0usize;
    for n in 1..=11u32 {
        let id=n.to_string();
        let parent=(n-1).to_string();
        let source_only=n==11;
        let block=if source_only {0}else{n-1};
        let request=format!("fn f{}()",block*100);
        let previous=current.package(&reader).unwrap();
        let old_query=BoundQuery::new(&parent,Some(previous),&plan,BUDGET).unwrap();
        let page=first(&old_query);
        let delayed=hits(&current,&reader,&request);
        let (old_honey,old_args,old_object)=proof(&current,&reader,n-1,block);
        let previous_lease=store.pin(&writer,&parent,&rules,expiry()).unwrap();
        let bytes=wire(n);
        let new_target=target(n,&bytes);
        let begin=Instant::now();
        store.observe(new_target.clone()).unwrap();
        let pending=Update{parent:&previous_lease,history:&history,verifier:&Compiler,
            rules:&rules,target:new_target.clone(),force_full:false}.stage(&store,&writer,&bytes).unwrap();
        let staged=begin.elapsed();
        assert_eq!(store.current(&reader).unwrap().as_ref(),Some(&parent));
        assert!(matches!(store.pin(&reader,&id,&rules,expiry()),Err(Error::NoRelease)));
        let commit_time=Instant::now();
        let committed=pending.commit(&mut store,&writer).unwrap();
        let commit_us=commit_time.elapsed().as_micros();
        assert_eq!(store.current(&reader).unwrap().as_ref(),Some(&id));
        let next=store.snapshot(&reader,&id,&rules,expiry()).unwrap();
        assert_eq!(next.lease().revision(&reader).unwrap().target,new_target);
        let published=next.package(&reader).unwrap();
        let graph=Graph::load(published);
        assert_eq!(graph.release,id);
        assert!(graph.reverse.successors(&20_000).copied().eq([10_000]));
        let hit=exact(&next,&reader,n,block);
        let (new_honey,args,object)=proof(&next,&reader,n,block);
        let ready=begin.elapsed();
        assert_eq!(&history.accept_verified(&bytes,&Compiler).unwrap(),published);
        assert_eq!(committed.candidate(),published);
        assert_eq!(committed.contributions().withdrawn.len(),1);
        assert_eq!(committed.contributions().added.len(),1);
        let patch=committed.patch();
        assert_eq!((patch.insert.len(),patch.remove.len()),if source_only {(0,0)}else{(1,1)});
        let mut changed=0;
        for group in 0..20 {
            let old=std::str::from_utf8(source(previous,group)).unwrap();
            let new=std::str::from_utf8(source(published,group)).unwrap();
            assert_eq!(old.lines().count(),range(group).len());
            assert_eq!(new.lines().count(),range(group).len());
            for (a,b) in old.lines().zip(new.lines()){
                if a!=b {
                    assert_eq!(group,block);
                    if source_only {assert_eq!(b.strip_suffix(" // source-only"),Some(a))}
                    changed+=1;
                }
            }
        }
        assert_eq!(changed,100);

        if !source_only {
            for tick in (n-1)*10..n*10 {
                for session in 0..8 {
                    graph.check(n,tick,session);
                    count+=1;
                }
            }
        }else{
            assert_eq!(published.rows,previous.rows);
            assert_eq!(args,old_args);
            assert_eq!(Graph::load(previous).reverse.successors(&20_000).copied().collect::<Vec<_>>(),
                graph.reverse.successors(&20_000).copied().collect::<Vec<_>>());
        }
        // Resume the actual select cursor only after Head has moved. Also
        // exercise a delayed search response under both old and new scopes.
        let old_pages=remaining(&old_query,page,n-1);
        let new_query=BoundQuery::new(&id,Some(published),&plan,BUDGET).unwrap();
        let new_pages=remaining(&new_query,first(&new_query),n);
        let old_hit=exact(&current,&reader,n-1,block);
        assert_eq!(search_plan(&next,&reader,&request).merge(vec![delayed]).unwrap_err(),search::Error::WrongBatch);
        assert!(verify::verify(&current,&reader,"R03",&old_args,&old_honey,BUDGET).unwrap());
        assert!(matches!(verify::verify(&next,&reader,"R03",&args,&old_honey,BUDGET),
            Err(verify::Error::Mismatch(Mismatch::Release))));
        assert_ne!(old_honey,new_honey);
        assert_ne!(old_object,object);
        assert_eq!(proof(&current,&reader,n-1,block).0,old_honey);
        eprintln!("{}",json!({"case":"native_churn","source_only":source_only,
            "round":if source_only {None}else{Some((n-1)*10)},"changed_files":changed,"first_file":block*100,
            "parent":parent,"head":published.release,"fingerprint":new_target.fingerprint,
            "old_pages":old_pages,"new_pages":new_pages,"old_search":old_hit,"new_search":hit,
            "old_source_sha256":old_object,"source_sha256":object,
            "old_honey_sha256":sha(&old_honey),"honey_sha256":sha(&new_honey),
            "before_publish":"NO_RELEASE","stale_search":"WrongBatch","stale_honey":"Release",
            "stage_us":staged.as_micros(),"commit_us":commit_us,"ready_us":ready.as_micros()}));
        drop(old_query);
        drop(new_query);
        current=next;
    }
    assert_eq!(count,800);
    let trace=remaining(&long,first_page,0);
    assert_eq!(proof(&root,&reader,0,0),root_honey);
    assert!(Graph::load(root.package(&reader).unwrap()).reverse.successors(&20_000).copied().eq([0]));
    assert_eq!(store.current(&reader).unwrap().as_deref(),Some("11"));
    eprintln!("{}",json!({"case":"native_churn","workload_sha256":sha(TRACE),"long_reader":trace,
        "head":"11","queries_checked":count,"transitions":11,"version_errors":0,"honey_errors":0}));
}
