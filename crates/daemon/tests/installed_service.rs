//! Embedded installation lifecycle. The sync release suite exercises the
//! publishers; this suite holds the listener, reader and supervisors together.
#![cfg(all(feature="native",feature="repository-sync",target_os="linux",target_arch="x86_64"))]

use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{
    collections::BTreeMap,fs,io::{Read,Write},os::unix::fs::{OpenOptionsExt,PermissionsExt},
    path::{Path,PathBuf},time::Duration,
};
use triai_analysis::workspace::mirror::GitMirror;
use triai_core::{package::Package,workspace::Inputs};
use triai_daemon::{
    instance::Instance,protocol::{Error,Hello,MAX_FRAME,Request,Response,VERSION},
    repository_sync::{Selection,driver::Driver,fleet::Startup,registry::Registry},
    service::launch_with_repositories,transport::{read_frame,write_frame},
};

fn save(file:&Path,value:Value){
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(file).unwrap().write_all(&serde_json::to_vec(&value).unwrap()).unwrap();
}

fn registry(root:&Path,repo:&str)->PathBuf{
    let path=root.join(format!("{repo}.json"));
    let inputs=Inputs{workspace:"ws".into(),root:Selection::Branch("main".into()).mount(repo).unwrap(),
        dependencies:BTreeMap::new(),configuration:vec![1],producer:"fixture".into(),coverage:vec![1]};
    save(&path,json!({
        "schema":"triai-repository-sync/1","workspace":"ws","repository":repo,
        "interval_seconds":60,"allow_sync":true,
        "recipes":[{"profile":"standard","dependencies":"base","inputs":inputs}]
    }));
    path
}

fn idle(path:&Path)->Startup{
    Startup::new(Registry::load(path).unwrap(),path.to_owned(),|manager,auth|{
        let mirror=GitMirror::new(Path::new("/bin/true")).unwrap();
        Driver::start_authorized(manager,mirror,|_,_,_|panic!("no tracked inputs"),
            |_,_:()|panic!("no publication authorized"),auth)
    })
}

#[test]
fn lock_listener_and_fleet_share_one_installation_lifetime(){
    let dir=tempfile::tempdir_in("/tmp").unwrap();
    let root=dir.path();
    fs::set_permissions(root,fs::Permissions::from_mode(0o700)).unwrap();
    let initial=json!({"schema":"triai/1","release":"initial","parent":null,
        "ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]});
    let package=Package::parse(&serde_json::to_vec(&initial).unwrap()).unwrap();
    let digest=format!("{:x}",Sha256::digest(serde_json::to_vec(&package).unwrap()));
    save(&root.join("initial.json"),initial);
    save(&root.join("policy.json"),json!({"workspace":"ws","replay":false,"approved":{"initial":digest}}));
    let a=registry(root,"a");
    let b=registry(root,"b");
    let reader=Path::new(env!("CARGO_BIN_EXE_triai-reader"));
    let launch=|entries|launch_with_repositories(root,"ws",reader,entries);
    let failing=Startup::new(Registry::load(&b).unwrap(),b.clone(),|_,_|Err(Error::InvalidBase));
    assert!(matches!(launch(vec![idle(&a),failing]),Err(Error::InvalidBase)));
    assert!(Instance::connect(root).is_err());

    // A policy withdrawal during the last factory must abort readiness and
    // wake the still parked accept thread before releasing the instance.
    let policy=root.join("policy.json");
    let parked=policy.with_extension("parked");
    let source=policy.clone();
    let target=parked.clone();
    let withdrawal=Startup::new(Registry::load(&b).unwrap(),b.clone(),move|manager,auth|{
        fs::rename(source,target).unwrap();
        Driver::start_authorized(manager,GitMirror::new(Path::new("/bin/true")).unwrap(),
            |_,_,_|Ok(()),|_,_|panic!("no tracked inputs"),auth)
    });
    assert!(matches!(launch(vec![idle(&a),withdrawal]),Err(Error::Forbidden)));
    assert!(Instance::connect(root).is_err());
    fs::rename(parked,policy).unwrap();

    let mut host=launch(vec![idle(&a),idle(&b)]).unwrap();
    assert!(host.running()&&host.repository_running("a")&&host.repository_running("b"));
    assert!(Instance::acquire(root).is_err());
    assert_eq!(host.open_desktop("a",reader),Err(Error::Forbidden));
    let mut read=Instance::connect(root).unwrap().into_stream();
    read.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write_frame(&mut read,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
    assert_eq!(read_frame::<Hello>(&mut read,MAX_FRAME).unwrap().protocol,VERSION);
    // Both idle repositories must be able to rule out a branch match before
    // the service can consult its original catalog for an explicit release.
    let pinned=json!({"workspace":"ws","release":"initial"});
    write_frame(&mut read,&Request{id:"one".into(),op:"context".into(),args:pinned.clone()},MAX_FRAME).unwrap();
    assert!(matches!(read_frame::<Response>(&mut read,MAX_FRAME).unwrap(),
        Response::Success{id,result} if id=="one" && result==json!({
            "workspace":"ws","release":"initial","rule_version":"triai/1",
            "targets":[],"snapshots":[],"changes":[]
        })));
    let mut pending=Instance::connect(root).unwrap().into_stream();
    pending.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    fs::remove_file(a).unwrap();
    assert_eq!(host.refresh(),Err(Error::Forbidden));
    assert!(!host.repository_running("a")&&host.repository_running("b"));
    // The same connection must recheck the revoked selector. The remaining
    // repository does not become the default of this two-repository fleet.
    write_frame(&mut read,&Request{id:"two".into(),op:"context".into(),args:pinned},MAX_FRAME).unwrap();
    assert!(matches!(read_frame::<Response>(&mut read,MAX_FRAME).unwrap(),
        Response::Failure{id,error:Error::Forbidden} if id=="two"));
    write_frame(&mut read,&Request{id:"three".into(),op:"context".into(),args:json!({})},MAX_FRAME).unwrap();
    assert!(matches!(read_frame::<Response>(&mut read,MAX_FRAME).unwrap(),
        Response::Failure{id,error:Error::NoRelease} if id=="three"));
    host.shutdown().unwrap();
    // A queued, unaccepted socket is reset when the listener closes.
    match pending.read(&mut [0]) {
        Ok(0) => (),
        Err(e) if e.kind()==std::io::ErrorKind::ConnectionReset => (),
        other => panic!("pending connection remained open: {other:?}"),
    }
    assert_eq!(read.read(&mut [0]).unwrap(),0);
    assert!(Instance::connect(root).is_err());
    drop(launch(vec![idle(&b)]).unwrap());
    assert!(Instance::acquire(root).is_ok());
}
