//! Replay the shared read surface with the packaged worker. The two peers
//! share a release but no connection state or client-side cache.
#![cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]

#[path="../../../apps/desktop/src-tauri/src/policy.rs"]
mod policy;
// Match local::position_pipe's headless target. Use the actual launcher's
// private publication and allowlist checks for both requests and replies.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "../../../apps/desktop/src-tauri/src/setup/bootstrap"]
mod setup {
    mod approvals;
    mod unix;

    pub(crate) fn archive_allowed(
        request: &serde_json::Value,
        response: Option<(&serde_json::Value, u64)>,
    ) -> bool {
        unix::archive_allowed(request, response)
    }
}
#[path="../../../apps/desktop/src-tauri/src/service/local.rs"]
mod local;

use serde_json::{Value,json};
use base64::{Engine,engine::general_purpose::STANDARD};
use sha2::{Sha256,Digest};
use std::{collections::BTreeSet,fs,io::Write,os::unix::{net::UnixStream,fs::{OpenOptionsExt,PermissionsExt}},time::Duration};
use triai_core::{honey::Honey,package::Package,plan::Plan};
use triai_daemon::{
    coverage::{Caller,Registry},instance::Instance,service::{Policy,Service},
    protocol::{Request,Response,Scope,Permission,Hello,MAX_FRAME,VERSION,Error},
    transport::{read_frame,write_frame},
};

enum Channel{
    Agent(UnixStream),
    Desktop(local::Bridge),
}
fn exchange(channel:&mut Channel,_:&Scope<'_>,request:&Request)->Result<Value,Error>{
    let response=match channel{
        Channel::Agent(socket)=>{
            write_frame(socket,request,MAX_FRAME).unwrap();
            read_frame::<Response>(socket,MAX_FRAME).unwrap()
        }
        Channel::Desktop(bridge)=>{
            let frame=serde_json::to_value(request).unwrap();
            serde_json::from_value(bridge.prepare_read(frame).unwrap()().unwrap()).unwrap()
        }
    };
    if response.id()!=request.id{return Err(Error::BadFrame)}
    match response{
        Response::Success{result,..}=>Ok(result),
        Response::Failure{error,..}=>Err(error),
    }
}

// The service may finish the operation before processing its cancellation.
// Match both frames by ID and require the acknowledgement to agree with the
// actual outcome. Never turn an unrelated successful reply into a cancel hit.
fn interrupt(channel:&mut Channel,_:&Scope<'_>,cancel:&Request)->Result<Value,Error>{
    let Channel::Agent(socket)=channel else{return Err(Error::Forbidden)};
    let target=Request{id:cancel.args["request_id"].as_str().unwrap().into(),op:"context".into(),
        args:json!({"workspace":"w","release":"a"})};
    write_frame(socket,&target,MAX_FRAME).unwrap();
    write_frame(socket,cancel,MAX_FRAME).unwrap();
    let first=read_frame::<Response>(socket,MAX_FRAME).unwrap();
    let second=read_frame::<Response>(socket,MAX_FRAME).unwrap();
    let (ack,reply)=if first.id()==cancel.id{(first,second)}else{(second,first)};
    let Response::Success{id,result}=ack else{return Err(Error::BadFrame)};
    if id!=cancel.id||reply.id()!=target.id{return Err(Error::BadFrame)}
    match reply{
        Response::Failure{error:Error::Cancelled,..} if result["cancelled"]==true=>Ok(result),
        Response::Success{result:context,..} if result["cancelled"]==false
            &&context["workspace"]=="w"&&context["release"]=="a"=>Ok(result),
        _=>Err(Error::BadFrame),
    }
}

#[test]
fn shared_read_handlers_reply_on_both_production_channels(){
    let dir=tempfile::tempdir_in("/tmp").unwrap();
    let root=dir.path();
    fs::set_permissions(root,fs::Permissions::from_mode(0o700)).unwrap();
    let rows=json!([["baseline",[262,260]],["manifestAt",[260,259]],["manifestAt",[261,259]],
        ["proposed",[262,261]],["refAt",[256,256,257,258]],["treeOf",[258,259]],["validTarget",[260]],
        ["weights",[262,1,1,1,2]]]);
    let sources=rows.as_array().unwrap().iter().map(|r|json!([r,"proof",0,1,"fixture/1"])).collect::<Vec<_>>();
    let dictionary=(256..=262).map(|n|json!([n,"fixture",format!("[\"{n}\"]")])).collect::<Vec<_>>();
    let initial=serde_json::to_vec(&json!({"schema":"triai/1","release":"a","parent":null,
        "ids":[0,1,2,3,4,256,257,258,259,260,261,262],"dictionary":dictionary,
        "rows":rows,"objects":[["proof","YQ=="]],"sources":sources,"approvals":[]})).unwrap();
    let package=Package::parse(&initial).unwrap();
    let digest=format!("{:x}",Sha256::digest(serde_json::to_vec(&package).unwrap()));
    let policy=json!({"workspace":"w","replay":true,"approved":{"a":digest}});
    for (name,data) in [("initial.json",initial),("policy.json",serde_json::to_vec(&policy).unwrap())]{
        fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
            .open(root.join(name)).unwrap().write_all(&data).unwrap();
    }
    let instance=Instance::acquire(root).unwrap();
    let policy=Policy::read(root,"w").unwrap();
    let service=Service::open(&instance,policy.clone(),policy,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
    let plan=Plan::embedded().unwrap();
    let scope=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read,Permission::Replay])};
    let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
    let mut registry=Registry::<Channel>::catalog().unwrap();
    let probes=[
        ("context",json!({})),
        ("search",json!({"mode":"exact","text":"[\"256\"]"})),
        ("references",json!({"target":"260","declaration":"258"})),
        ("calls",json!({"target":"260","symbol":"258","scope":"direct","direction":"incoming"})),
        ("trace",json!({"run":"0","send":"1"})),
        ("impact",json!({"change":"262"})),
        ("query",json!({"request":{"op":"select","relation":"R01","args":["256","257",null]}})),
        ("explain",json!({"subject":{"relation":"R01","args":["256","257","258"]},"view":"summary"})),
    ];
    for (op,_) in &probes{
        assert!(policy::allows_operation(op));
        registry.register(op,exchange,"Service::serve_peer").unwrap();
    }
    registry.register("cancel",interrupt,"Service::serve_peer / Stop::cancel").unwrap();
    std::thread::scope(|threads|{
        instance.set_nonblocking(true).unwrap();
        let serve=||{
            let until=std::time::Instant::now()+Duration::from_secs(15);
            loop{
                match instance.accept(){
                    Ok(peer)=>break service.serve_peer(peer).unwrap(),
                    Err(e) if e.kind()==std::io::ErrorKind::WouldBlock&&std::time::Instant::now()<until=>
                        std::thread::sleep(Duration::from_millis(2)),
                    Err(e)=>panic!("read channel: {e}"),
                }
            }
        };
        let mut peer=Instance::connect(root).unwrap().into_stream();
        peer.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
        threads.spawn(serve);
        write_frame(&mut peer,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
        assert_eq!(read_frame::<Hello>(&mut peer,MAX_FRAME).unwrap().protocol,VERSION);
        let mut agent=Channel::Agent(peer);
        let mut desktop=Channel::Desktop(local::Bridge::configured(Some(root.into()),Some("w".into())));
        let mut serial=0;
        let mut next=||{serial+=1;serial.to_string()};
        let exists=|w:&str,r:&str|w=="w"&&r=="a";
        for (op,mut args) in probes{
            args["workspace"]=json!("w");
            if op!="context"{args["release"]=json!("a");}
            let mut req=Request{id:next(),op:op.into(),args};
            let Response::Success{result:expected,..}=registry.dispatch(&mut agent,Caller::Agent,&scope,&req,&plan,exists)
                .unwrap_or_else(|e|panic!("agent {op}: {e:?}")) else{panic!()};
            match op{
                "context"=>{threads.spawn(serve);}
                "search"=>assert_eq!(expected["items"][0]["entity"],"256"),
                "query"=>assert_eq!(expected["result"]["rows"],json!([["256","257","258"]])),
                "explain"=>{
                    // The desktop has not requested this atom. Even the same
                    // workspace and release cannot import another peer's ID.
                    let mut foreign=Request{id:next(),op:"explain".into(),args:json!({
                        "workspace":"w","release":"a","view":"summary",
                        "subject":{"honey_id":expected["result"]["honey_id"]}})};
                    assert_eq!(exchange(&mut desktop,&read,&foreign),Err(Error::BadQuery));
                    foreign.id=next();
                    foreign.args["view"]=json!("replay");
                    let Channel::Desktop(bridge)=&desktop else{panic!()};
                    assert!(matches!(bridge.prepare_read(serde_json::to_value(&foreign).unwrap()),Err("FORBIDDEN")));
                    assert!(matches!(registry.dispatch(&mut desktop,Caller::Desktop("honey"),&scope,&foreign,&plan,exists),
                        Err(Error::Forbidden)));
                }
                _=>{}
            }
            let callers=registry.report().find(|r|r.op==op).unwrap().required.clone();
            for caller in callers{
                if caller==Caller::Agent{continue}
                req.id=next();
                let Response::Success{result,..}=registry.dispatch(&mut desktop,caller,&read,&req,&plan,exists)
                    .unwrap_or_else(|e|panic!("{caller:?} {op}: {e:?}")) else{panic!()};
                assert_eq!(expected,result,"{caller:?} {op}");
            }
            if op=="explain"{
                assert_eq!(expected["result"]["member"],true);
                req.id=next();
                req.args["view"]=json!("replay");
                req.args["subject"]=json!({"honey_id":expected["result"]["honey_id"]});
                assert!(matches!(registry.dispatch(&mut agent,Caller::Agent,&read,&req,&plan,exists),Err(Error::Forbidden)));
                // A fresh peer has Replay permission but does not hold the
                // first peer's issued handle.
                let mut socket=Instance::connect(root).unwrap().into_stream();
                socket.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
                threads.spawn(serve);
                write_frame(&mut socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
                assert_eq!(read_frame::<Hello>(&mut socket,MAX_FRAME).unwrap().protocol,VERSION);
                let mut other=Channel::Agent(socket);
                assert!(matches!(registry.dispatch(&mut other,Caller::Agent,&scope,&req,&plan,exists),Err(Error::BadQuery)));
                drop(other);
                assert!(!registry.consumers()[&Caller::Agent].iter().find(|e|e.variant==Some("replay")).unwrap().observed);
                let mut bytes=Vec::new();
                for part in 0..100{
                    req.id=next();
                    let Response::Success{result,..}=registry.dispatch(&mut agent,Caller::Agent,&scope,&req,&plan,exists).unwrap()
                        else{panic!()};
                    let chunk=&result["result"];
                    assert_eq!(chunk["part"],part);
                    bytes.extend(STANDARD.decode(chunk["bytes_base64"].as_str().unwrap()).unwrap());
                    if chunk["next_cursor"].is_null(){break}
                    req.args["cursor"]=chunk["next_cursor"].clone();
                }
                let honey=Honey::decode(&bytes).unwrap();
                assert!(honey.verify_against(&package,"R01",&[256.into(),257.into(),258.into()],2_000_000).unwrap());
            }
        }
        let cancel=Request{id:next(),op:"cancel".into(),args:json!({"request_id":next()})};
        assert!(matches!(registry.dispatch(&mut agent,Caller::Agent,&scope,&cancel,&plan,exists),Err(Error::Forbidden)));
        assert!(matches!(registry.dispatch(&mut desktop,Caller::Desktop("tasks"),&scope,&cancel,&plan,exists),Err(Error::Forbidden)));
        registry.dispatch(&mut agent,Caller::Transport,&read,&cancel,&plan,exists).unwrap();
        // A second cancel after both frames were drained must be a no-op.
        let late=Request{id:next(),..cancel};
        assert_eq!(exchange(&mut agent,&read,&late).unwrap(),json!({"cancelled":false}));
        for (op,args) in [
            ("jobs",json!({"workspace":"w"})),
            ("repository_sync",json!({"workspace":"w","repository":"r","action":"status"})),
            ("context",json!({"workspace":"another"})),
        ]{
            let req=Request{id:next(),op:op.into(),args};
            assert_eq!(exchange(&mut agent,&scope,&req),Err(Error::Forbidden));
            let Channel::Desktop(bridge)=&desktop else{panic!()};
            assert!(matches!(bridge.prepare_read(serde_json::to_value(&req).unwrap()),Err("FORBIDDEN")));
        }
        let Channel::Desktop(bridge)=&desktop else{panic!()};
        let id=next();
        let queued=bridge.prepare_read(json!({"id":id,"op":"context","args":{"workspace":"w"}})).unwrap();
        bridge.prepare_cancel(id.clone()).unwrap()().unwrap();
        assert_eq!(queued().unwrap(),json!({"id":id,"error":"CANCELLED"}));
        let context=Request{id:next(),op:"context".into(),args:json!({"workspace":"w"})};
        assert_eq!(exchange(&mut agent,&read,&context).unwrap(),exchange(&mut desktop,&read,&context).unwrap());
        fs::remove_file(root.join("policy.json")).unwrap();
        let revoked=Request{id:next(),..context};
        assert_eq!(exchange(&mut agent,&read,&revoked),Err(Error::Forbidden));
        let Channel::Desktop(bridge)=&desktop else{panic!()};
        assert_eq!(bridge.prepare_read(serde_json::to_value(revoked).unwrap()).unwrap()(),Err("FORBIDDEN"));
        assert!(bridge.grant().is_none());
        drop(desktop);
        drop(agent);
    });
    let inventory=registry.consumers();
    assert_eq!(inventory[&Caller::Agent].len(),9);
    assert!(inventory[&Caller::Agent].iter().all(|entry|entry.observed));
    assert!(inventory[&Caller::Transport].iter().all(|entry|entry.observed));
    assert_eq!(inventory.iter().filter(|(caller,_)|matches!(caller,Caller::Desktop(_))).count(),12);
    for entry in inventory.values().flatten().filter(|entry|entry.response=="outputSchema"){
        assert!(entry.observed,"{:?} {}",entry.caller,entry.op);
    }
    // No privileged desktop operation can be inferred from the read tests.
    assert!(!registry.complete());
    println!("{}",registry.export().unwrap());
}
