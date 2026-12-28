//! The internal authenticated Frame protocol and public explain pages are
//! different transports. Exercise each against independent pinned answers.
#![cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]

use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{
    fs,io::Write,os::unix::{fs::{OpenOptionsExt,PermissionsExt},net::UnixStream},
    path::Path,sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant},
};
use triai_core::{
    honey::{Honey,explain,stream::{Body,Channel,Error as StreamError,Frame}},
    package::{Approval,EvidenceVerifier,History,Nat,Package,Source},
    session::{Revision,Sessions,Target},
};
use triai_daemon::{
    instance::Instance,protocol::{Error,Hello,Request,Response,VERSION,MAX_FRAME},
    service::{Policy,Service},transport::{read_frame,write_frame},
};
use triai_store::{
    archive::Archive,catalog::{Catalog,commit::Native},
    honey::{reads::export,verify::{Error as VerifyError,Mismatch,verify}},
};

const BUDGET:usize=2_000_000;
const FRAME:u32=16*1024;
const SOURCE:[u8;8192]=[0xf3;8192];

fn args()->[Nat;3]{[256,257,258].map(Nat::from)}

fn release(old:bool)->Vec<u8>{
    let rows=if old{json!([["refAt",[256,256,257,258]],["treeOf",[258,256]]])}else{json!([])};
    let sources:Vec<_>=rows.as_array().unwrap().iter()
        .map(|row|json!([row,"capture",0,SOURCE.len(),"fixture/1"])).collect();
    let (name,parent)=if old{("a",None)}else{("b",Some("a"))};
    serde_json::to_vec(&json!({
        "schema":"triai/1","release":name,"parent":parent,"rows":rows,"sources":sources,
        "ids":[0,1,2,3,4,256,257,258],
        "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"],[258,"symbol","[\"c\"]"]],
        "objects":[["capture",STANDARD.encode(SOURCE)]],"approvals":[]
    })).unwrap()
}

struct Verified;
impl EvidenceVerifier for Verified{
    fn source(&self,_:&Package,s:&Source,bytes:&[u8])->bool{
        s.4=="fixture/1" && bytes==SOURCE
    }
    fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}

fn target(n:u64)->Target{Target{generation:n,fingerprint:format!("inputs-{n}")}}
fn expiry()->Instant{Instant::now()+Duration::from_secs(90)}

#[test]
fn transport_frames_verify_against_separately_pinned_catalog(){
    let root=tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("objects")).unwrap();
    let db=lbug::Database::new(root.path().join("native.lbug"),lbug::SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128<<20).max_db_size(1<<34)
        .throw_on_wal_replay_failure(true)).unwrap();
    let mut store=Native::open(db,Archive::open(root.path().join("objects")).unwrap(),Verified).unwrap();
    let owner=store.connect("writer".into()).unwrap();
    let rules=format!("{:x}",Sha256::digest(include_bytes!("../../../tools/rules/plan.json")));
    store.observe(target(1)).unwrap();
    store.init(&owner,&release(true),target(1),&rules).unwrap();
    let first=store.snapshot(&owner,"a",&rules,expiry()).unwrap();
    let proof=export(&first,&owner,"R01",&args(),BUDGET).unwrap();
    let canonical=proof.encode().unwrap();
    assert!(canonical.len()>SOURCE.len());
    let mut sessions=Sessions::default();
    sessions.observe(target(1)).unwrap();
    sessions.publish(None,Revision{id:"a".into(),rules:rules.clone(),target:target(1)}).unwrap();
    let grant=sessions.connect("read/w".into());
    let lease=sessions.open(&grant,Some("a"),expiry()).unwrap();
    let stop=AtomicBool::new(false);
    let size=canonical.len();
    let mut first_frames=Vec::new();
    for chunk in [257,1024,3072] {
        let channel=Channel::new(&lease,&grant,&stop,11,chunk,size).unwrap();
        let (mut tx,mut rx)=UnixStream::pair().unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        tx.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
        let restored=std::thread::scope(|threads|{
            let sender=threads.spawn(||{
                channel.send(&proof,|frame|{
                    write_frame(&mut tx,&frame,FRAME).map_err(|_|StreamError::Delivery)
                })
            });
            let mut terminal=false;
            let frames=std::iter::from_fn(||{
                if terminal{return None}
                let frame:Frame=read_frame(&mut rx,FRAME).unwrap();
                match &frame.body {
                    Body::Data(b)=>assert!(b.len()<=chunk),
                    Body::End{total,sha256}=>{
                        assert_eq!(*total as usize,size);
                        assert_eq!(*sha256,<[u8;32]>::from(Sha256::digest(&canonical)));
                        terminal=true;
                    }
                }
                if chunk==257{first_frames.push(frame.clone());}
                Some(frame)
            });
            let received=channel.receive(frames);
            sender.join().unwrap().unwrap();
            received.unwrap()
        });
        let wire=restored.encode().unwrap();
        assert_eq!(wire,canonical);
        assert!(verify(&first,&owner,"R01",&args(),&wire,BUDGET).unwrap());
    }
    store.observe(target(2)).unwrap();
    let staged=store.stage(&owner,&release(false),target(2),&rules).unwrap();
    store.publish(&owner,staged).unwrap();
    let second=store.snapshot(&owner,"b",&rules,expiry()).unwrap();
    assert!(matches!(verify(&second,&owner,"R01",&args(),&canonical,BUDGET),
        Err(VerifyError::Mismatch(Mismatch::Release))));
    assert!(verify(&first,&owner,"R01",&args(),&canonical,BUDGET).unwrap());
    let second_proof=export(&second,&owner,"R01",&args(),BUDGET).unwrap();
    sessions.observe(target(2)).unwrap();
    sessions.publish(Some("a"),Revision{id:"b".into(),rules,target:target(2)}).unwrap();
    let other=sessions.open(&grant,Some("b"),expiry()).unwrap();
    let mut foreign=Vec::new();
    Channel::new(&other,&grant,&stop,11,257,size).unwrap().send(&second_proof,|frame|{
        foreign.push(frame);Ok(())
    }).unwrap();
    let receiver=Channel::new(&lease,&grant,&stop,11,257,size).unwrap();
    let reject=|frames:Vec<Frame>,reason|{
        assert_eq!(receiver.receive(frames).unwrap_err(),reason);
    };
    let mut missing=first_frames.clone();
    missing.remove(1);
    reject(missing,StreamError::Order);
    let mut reordered=first_frames.clone();
    reordered.swap(0,1);
    reject(reordered,StreamError::Order);
    let mut repeated=first_frames.clone();
    repeated.insert(1,first_frames[0].clone());
    reject(repeated,StreamError::Order);
    let mut mixed=first_frames.clone();
    mixed[1]=foreign[1].clone();
    reject(mixed,StreamError::Binding);
    let mut altered=first_frames.clone();
    if let Body::Data(data)=&mut altered[1].body {data[0]^=1;}
    reject(altered,StreamError::Integrity);
    let mut incomplete=first_frames.clone();
    incomplete.pop();
    reject(incomplete,StreamError::Incomplete);
    let bounded=Channel::new(&lease,&grant,&stop,11,257,size-1).unwrap();
    assert_eq!(bounded.receive(first_frames.clone()).unwrap_err(),StreamError::Limit);
    let cancelled=first_frames.iter().cloned().inspect(|f|{
        if f.index==2{stop.store(true,Ordering::Release);}
    });
    assert_eq!(receiver.receive(cancelled).unwrap_err(),StreamError::Cancelled);
    stop.store(false,Ordering::Release);
    sessions.revoke(&grant);
    assert!(matches!(receiver.receive(first_frames),Err(StreamError::Session(_))));
    assert!(matches!(read_frame::<Frame>(&mut (FRAME+1).to_be_bytes().as_slice(),FRAME),Err(Error::BadFrame)));
}

fn private(path:&Path,bytes:&[u8]){
    fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
        .open(path).unwrap().write_all(bytes).unwrap();
}

struct Client {
    stream:UnixStream,
    limit:u32,
}
impl Client{
    fn connect(root:&Path,limit:u32)->Self{
        let mut stream=Instance::connect(root).unwrap().into_stream();
        stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        write_frame(&mut stream,&Hello{protocol:VERSION,max_frame:limit},MAX_FRAME).unwrap();
        let hello:Hello=read_frame(&mut stream,limit).unwrap();
        assert_eq!(hello.max_frame,limit);
        Self{stream,limit}
    }
    fn page(&mut self,release:&str,cursor:Option<&str>)->Result<Value,Error>{
        self.page_for(release,cursor,"258")
    }
    fn page_for(&mut self,release:&str,cursor:Option<&str>,revision:&str)->Result<Value,Error>{
        let mut args=json!({"workspace":"w","release":release,"view":"replay",
            "subject":{"relation":"R01","args":["256","257",revision]}});
        if let Some(token)=cursor{args["cursor"]=json!(token);}
        write_frame(&mut self.stream,&Request{id:"proof".into(),op:"explain".into(),args},self.limit)?;
        match read_frame::<Response>(&mut self.stream,self.limit)?{
            Response::Failure{error,..}=>Err(error),
            Response::Success{result,..}=>{
                assert_eq!(result["workspace"],"w");
                assert_eq!(result["release"],release);
                assert_eq!(result["result"]["view"],"replay");
                Ok(result["result"].clone())
            }
        }
    }
}

#[test]
fn negotiated_replay_pages_remain_bound_to_connection_and_release(){
    let root=tempfile::tempdir().unwrap();
    let path=root.path();
    fs::set_permissions(path,fs::Permissions::from_mode(0o700)).unwrap();
    let a=release(true);
    let b=release(false);
    let mut history=History::default();
    let old=history.accept(&a).unwrap();
    let new=history.accept(&b).unwrap();
    let digest=|p:&Package|format!("{:x}",Sha256::digest(serde_json::to_vec(p).unwrap()));
    private(&path.join("initial.json"),&a);
    let policy_path=path.join("policy.json");
    private(&policy_path,&serde_json::to_vec(&json!({"workspace":"w","replay":true,
        "approved":{"a":digest(&old),"b":digest(&new)}})).unwrap());
    let instance=Instance::acquire(path).unwrap();
    let policy=Policy::read(path,"w").unwrap();
    let service=Service::open(&instance,policy.clone(),policy,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
    let writer=service.catalog.connect("publish".into()).unwrap();
    let canonical=explain(&old,"R01",&args(),BUDGET).unwrap().encode().unwrap();
    let baseline=||fs::read_dir(path).unwrap().map(|entry|entry.unwrap().file_name()).collect::<std::collections::BTreeSet<_>>();
    std::thread::scope(|threads|{
        let serve=||service.serve_peer(instance.accept().unwrap()).unwrap();
        for limit in [1024,2048,4096] {
            threads.spawn(serve);
            let mut client=Client::connect(path,limit);
            let mut part=client.page("a",None).unwrap();
            let initial=part["next_cursor"].as_str().unwrap().to_owned();
            if limit==1024{
                let next=Target{generation:2,fingerprint:digest(&new)};
                service.catalog.observe(next.clone()).unwrap();
                let staged=service.catalog.stage(&writer,&b,next,"triai/1").unwrap();
                service.catalog.publish(&writer,staged).unwrap();
                assert_eq!(client.page("b",Some(&initial)),Err(Error::BadCursor));
                threads.spawn(serve);
                let mut foreign=Client::connect(path,limit);
                assert_eq!(foreign.page("a",Some(&initial)),Err(Error::BadCursor));
            }
            // A different subject on the original connection must neither
            // consume this token nor advance the authorized byte offset.
            assert_eq!(client.page_for("a",Some(&initial),"257"),Err(Error::BadCursor));
            let id=part["honey_id"].clone();
            let mut bytes=Vec::new();
            let mut index=0;
            loop {
                assert_eq!(part["part"],index);
                assert_eq!(part["honey_id"],id);
                let data=STANDARD.decode(part["bytes_base64"].as_str().unwrap()).unwrap();
                assert!(!data.is_empty() && data.len()<=(limit as usize-512)/2);
                assert!(data.len()<=canonical.len()-bytes.len());
                bytes.extend(data);
                let Some(cursor)=part["next_cursor"].as_str() else{break};
                index+=1;
                part=client.page("a",Some(cursor)).unwrap();
                if index==1{
                    assert_eq!(client.page("a",Some(&initial)),Err(Error::BadCursor));
                }
            }
            assert!(index>=2);
            assert_eq!(client.page("a",Some(&initial)),Err(Error::BadCursor));
            assert_eq!(bytes,canonical);
            let decoded=Honey::decode(&bytes).unwrap();
            assert!(decoded.verify_against(&old,"R01",&args(),BUDGET).unwrap());
            assert!(decoded.verify_against(&new,"R01",&args(),BUDGET).is_err());
        }
        // A dropped connection abandons its cursor. The next reader cannot
        // resume it and loses access immediately on policy revocation.
        let mut remaining=baseline();
        threads.spawn(serve);
        let abandoned=Client::connect(path,1024).page("a",None).unwrap();
        threads.spawn(serve);
        let mut reader=Client::connect(path,1024);
        assert_eq!(reader.page("a",abandoned["next_cursor"].as_str()),Err(Error::BadCursor));
        let first=reader.page("a",None).unwrap();
        fs::remove_file(&policy_path).unwrap();
        assert_eq!(reader.page("a",first["next_cursor"].as_str()),Err(Error::Forbidden));
        drop(reader);
        remaining.remove(std::ffi::OsStr::new("policy.json"));
        assert_eq!(baseline(),remaining);
    });
    service.catalog.revoke(&writer).unwrap();
}
