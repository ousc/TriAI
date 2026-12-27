//! Linux process-level release check. Build examples/sync_desktop separately
//! without native features; pass its absolute path and approved digest using
//! TRIAI_TEST_SYNC_DESKTOP and TRIAI_TEST_SYNC_DESKTOP_SHA256. Only the test
//! owns the temporary Git source, isolated mirror and the two grant files.
#![cfg(all(target_os="linux",feature="native",feature="repository-sync"))]

use serde_json::json;
use sha2::{Digest,Sha256};
use std::{
    collections::BTreeMap,env,fs,io::{self,Write},
    os::unix::fs::{OpenOptionsExt,PermissionsExt},
    path::{Path,PathBuf},process::Command,sync::Arc,thread,time::{Duration,Instant},
};
use triai_analysis::workspace::{
    capture::File,mirror::GitMirror,sync_build::{Builder,FileSizes,FileSizeVerifier},
};
use triai_core::{
    package::{EvidenceVerifier,Package},
    workspace::{Inputs,Mount,Selection},
};
use triai_daemon::{protocol::Error,repository_sync::{
    Status,fleet::{Fleet,Startup},pipeline::Destination,registry::Registry,
}};
use triai_store::{archive::Archive,catalog::{Catalog,commit::Native}};

#[path = "sync_release/directory.rs"]
mod directory;

const BEFORE:[&[u8];2]=[
    include_bytes!("../../../fixtures/languages/cangjie/before.cj"),
    include_bytes!("../../../fixtures/languages/arkts/before.ets"),
];
const AFTER:[&[u8];2]=[
    include_bytes!("../../../fixtures/languages/cangjie/after.cj"),
    include_bytes!("../../../fixtures/languages/arkts/after.ets"),
];
const FILES:[&str;2]=["atlas.cj","atlas.ets"];
const WAIT:Duration=Duration::from_secs(60);

fn files()->Vec<File>{
    let mut approved:Vec<_>=FILES.iter().chain(directory::RENAMES.iter())
        .map(|name|File{slot:None,path:name.as_bytes().to_owned()}).collect();
    approved.push(File{slot:Some("api".into()),path:b"private/api.ets".to_vec()});
    approved
}
fn private(path:&Path,data:&[u8]){
    fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
        .open(path).unwrap().write_all(data).unwrap();
}

fn desktop(root:&Path)->(PathBuf,String){
    let source=PathBuf::from(env::var_os("TRIAI_TEST_SYNC_DESKTOP").expect("standalone desktop path"));
    let approved=env::var("TRIAI_TEST_SYNC_DESKTOP_SHA256").expect("approved desktop digest");
    assert!(source.is_absolute()&&source.is_file()&&!source.is_symlink());
    let exe=root.join("sync-desktop-fixture");
    fs::copy(source,&exe).unwrap();
    fs::set_permissions(&exe,fs::Permissions::from_mode(0o500)).unwrap();
    let mut hash=Sha256::new();
    io::copy(&mut fs::File::open(&exe).unwrap(),&mut hash).unwrap();
    assert_eq!(format!("{:x}",hash.finalize()),approved);
    private(&root.join(".sync-test"),b"test");
    (exe,approved)
}

fn receipt(fleet:&mut Fleet,root:&Path,name:&str,commit:&str)->String{
    let end=Instant::now()+WAIT;
    let bytes=loop{
        match fs::read(root.join(name)){
            Ok(bytes)=>break bytes,
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>panic!("receipt {name} failed: {e}"),
        }
        assert!(Instant::now()<end,"no desktop receipt {name}");
        match fleet.wait_desktop("repo",Duration::from_millis(20)){
            Err(Error::Timeout)=>{},
            exit=>panic!("desktop exited before receipt {name}: {exit:?}"),
        }
    };
    let status:Status=serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status.workspace,"ws");
    assert_eq!(status.repository,"repo");
    assert_eq!(status.default_tracking.as_deref(),Some("trunk"));
    assert_eq!(status.branches.len(),1);
    assert_eq!(status.failure,None);
    let branch=&status.branches[0];
    assert_eq!(branch.tracking,"trunk");
    assert_eq!(branch.profile,"standard");
    assert_eq!(branch.dependencies,"base");
    assert_eq!(branch.remote_commit.as_deref(),Some(commit));
    assert_eq!(branch.published_commit.as_deref(),Some(commit));
    assert_eq!(branch.failure,None);
    assert!(branch.last_success.is_some()&&!branch.missing);
    if name=="second.json"{assert_eq!(status.interval_seconds,1)}
    branch.release.clone().unwrap()
}

fn exercise<V:EvidenceVerifier+Send+Sync+'static>(
    builder:Builder,make_verifier:impl FnOnce(Registry,&Path)->V,inspect:impl Fn(&Package,[&[u8];2]),
){
    let temp=tempfile::tempdir_in("/tmp").unwrap();
    let root=temp.path().canonicalize().unwrap();
    fs::set_permissions(&root,fs::Permissions::from_mode(0o700)).unwrap();
    let (exe,approved)=desktop(&root);
    let git=env::split_paths(&env::var_os("PATH").unwrap())
        .map(|p|p.join("git")).find(|p|p.is_absolute()&&p.is_file()).unwrap();
    let run=|dir:&str,args:&[&str]|{
        let result=Command::new(&git).current_dir(root.join(dir)).env_clear()
            .env("PATH","/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM","1").env("GIT_CONFIG_GLOBAL","/dev/null")
            .args(["-c","user.name=Fixture","-c","user.email=fixture@example.invalid",
                "-c","core.autocrlf=false"]).args(args).output().unwrap();
        assert!(result.status.success(),"fixture git {} failed",args[0]);
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    run("",&["init","-q","--template=","-b","main","user"]);
    fs::create_dir(root.join("user/src")).unwrap();
    let [a,b]=[BEFORE,AFTER].map(|contents|{
        for (name,bytes) in FILES.iter().zip(contents){
            fs::write(root.join("user").join(name),bytes).unwrap();
        }
        let [old,new]=directory::RENAMES.map(|path|root.join("user").join(path));
        if contents==BEFORE {
            fs::write(old,directory::arkts("lookupNested")).unwrap();
        } else {
            fs::rename(old,new).unwrap();
        }
        run("user",&["add","-A","--","atlas.cj","atlas.ets","src"]);
        run("user",&["commit","-qm","fixture"]);
        run("user",&["rev-parse","main"])
    });
    assert_ne!(a,b);
    run("",&["init","-q","--template=","-b","main","library"]);
    fs::create_dir(root.join("library/private")).unwrap();
    fs::write(root.join("library/private/api.ets"),directory::arkts("lookupDependency")).unwrap();
    run("library",&["add","private/api.ets"]);
    run("library",&["commit","-qm","library"]);
    let dependency=run("library",&["rev-parse","main"]);
    run("",&["clone","--bare","--no-hardlinks","--quiet","user","remote.git"]);
    run("remote.git",&["update-ref","refs/heads/main",&a]);
    fs::write(root.join("user/atlas.cj"),b"uncommitted draft").unwrap();
    let worktree=||["atlas.cj","atlas.ets",".git/HEAD",".git/refs/heads/main",".git/index"]
        .map(|name|fs::read(root.join("user").join(name)).unwrap());
    let before=worktree();

    let mut mirror=GitMirror::new(&git).unwrap();
    mirror.grant_file("repo",&root.join("remote.git"),&root.join("mirror.git")).unwrap();
    mirror.grant_local("library",&root.join("library")).unwrap();
    let mount=Mount{repository:"repo".into(),selection:Selection::Branch("main".into())};
    let lib=Mount{repository:"library".into(),selection:Selection::Commit(dependency.clone())};
    let inputs=Inputs{root:mount.clone(),workspace:"ws".into(),dependencies:BTreeMap::from([("api".into(),lib)]),
        configuration:b"standard".to_vec(),producer:"git".into(),coverage:b"tracked".to_vec()};
    let registry=root.join("registry.json");
    let mut policy=json!({
        "schema":"triai-repository-sync/1","workspace":"ws","repository":"repo",
        "interval_seconds":3600,"allow_sync":true,"desktop_sha256":approved,
        "recipes":[{"profile":"standard","dependencies":"base","inputs":inputs}],
    });
    private(&registry,&serde_json::to_vec(&policy).unwrap());
    let authority=Registry::load(&registry).unwrap();
    authority.authorize_sync(&registry).unwrap();
    let verifier=make_verifier(authority.clone(),&registry);
    let db=lbug::Database::new(root.join("catalog.lbug"),lbug::SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128<<20).max_db_size(1<<34)
        .throw_on_wal_replay_failure(true)).unwrap();
    let objects=root.join("objects");
    fs::create_dir(&objects).unwrap();
    let store=Arc::new(Native::open(db,Archive::open(objects).unwrap(),verifier).unwrap());
    let reader=store.connect("independent-reader".into()).unwrap();
    let target=Destination{store:store.clone(),grant:store.connect("publisher".into()).unwrap()};
    let targets=BTreeMap::from([(("trunk".into(),mount),target)]);
    let startup=Startup::pipeline(authority,registry.clone(),mirror,builder,targets,None);
    let mut fleet=Fleet::start(&root,"ws",vec![startup]).unwrap();
    assert!(fleet.running("repo"));
    assert!(!fleet.running("other"));
    assert_eq!(fleet.open_desktop("other",&exe),Err(Error::Forbidden));
    assert_eq!(store.current(&reader).unwrap(),None);

    // The first desktop queues and cancels a job, then records the new job's
    // cursor and exits while the timer is paused. Never share a client socket.
    fleet.open_desktop("repo",&exe).unwrap();
    assert!(fleet.wait_desktop("repo",WAIT).unwrap().success());
    fleet.close_desktop("repo").unwrap();
    let cursor:serde_json::Value=serde_json::from_slice(&fs::read(root.join("cursor.json")).unwrap()).unwrap();
    assert_eq!(cursor["after"],1);
    assert_ne!(cursor["cancelled"],cursor["active"]);
    assert_eq!(store.current(&reader).unwrap(),None);
    assert!(fleet.running("repo"));
    // Reacquire management through a fresh process and resume after the
    // acknowledged queue event. Only the new job may reach publication.
    fleet.open_desktop("repo",&exe).unwrap();
    let first=receipt(&mut fleet,&root,"first.json",&a);
    let resumed:serde_json::Value=serde_json::from_slice(&fs::read(root.join("resumed.json")).unwrap()).unwrap();
    assert_eq!(resumed["active"],cursor["active"]);
    assert_eq!(resumed["after"],cursor["after"]);
    assert_eq!(resumed["revision"],cursor["revision"]);
    assert_eq!(resumed["through"],6);
    assert_eq!(resumed["phases"],json!(["capturing","analyzing","merging","committing","completed"]));
    assert_eq!(store.current(&reader).unwrap().as_ref(),Some(&first));
    let expires=Instant::now()+Duration::from_secs(300);
    let old=store.pin(&reader,&first,"triai/1",expires).unwrap();
    let original=store.read(&reader,&old).unwrap();
    assert!(original.parent.is_none());
    inspect(&original,BEFORE);
    run("remote.git",&["update-ref","refs/heads/main",&b]);
    let second=receipt(&mut fleet,&root,"second.json",&b);
    assert_ne!(first,second);
    assert_eq!(store.current(&reader).unwrap().as_ref(),Some(&second));
    let new=store.pin(&reader,&second,"triai/1",expires).unwrap();
    let latest=store.read(&reader,&new).unwrap();
    assert_eq!(latest.parent.as_ref(),Some(&first));
    inspect(&latest,AFTER);
    assert_eq!(store.read(&reader,&old).unwrap(),original);

    // Withdraw only UI management. A subsequent force-update must still be
    // seen by the timer after the desktop has acknowledged disconnection.
    policy.as_object_mut().unwrap().remove("desktop_sha256");
    let next=root.join("registry.new");
    private(&next,&serde_json::to_vec(&policy).unwrap());
    fs::rename(next,&registry).unwrap();
    fleet.refresh().unwrap();
    assert!(fleet.wait_desktop("repo",Duration::from_secs(10)).unwrap().success());
    assert_eq!(fs::read(root.join("revoked.ok")).unwrap(),b"ok");
    fleet.close_desktop("repo").unwrap();
    assert_eq!(fleet.open_desktop("repo",&exe),Err(Error::Forbidden));
    assert!(fleet.running("repo"));
    run("remote.git",&["update-ref","refs/heads/main",&a]);
    let end=Instant::now()+WAIT;
    let third=loop{
        let current=store.current(&reader).unwrap().unwrap();
        if current!=second{break current}
        assert!(Instant::now()<end&&fleet.running("repo"),"headless timer did not publish");
        thread::sleep(Duration::from_millis(30));
    };
    assert_ne!(third,first);
    let tip=store.pin(&reader,&third,"triai/1",expires).unwrap();
    let restored=store.read(&reader,&tip).unwrap();
    assert_eq!(restored.parent.as_ref(),Some(&second));
    inspect(&restored,BEFORE);
    assert_eq!(store.read(&reader,&old).unwrap(),original);
    assert_eq!(store.read(&reader,&new).unwrap(),latest);
    assert_eq!(worktree(),before);
    fleet.shutdown().unwrap();
    for path in ["user","remote.git","mirror.git","library"]{
        fs::remove_dir_all(root.join(path)).unwrap();
    }
    let snapshots=[&first,&second,&third].map(|id|store.snapshot(&reader,id,"triai/1",expires).unwrap());
    directory::offline(&snapshots,&reader,&a,&b,&dependency,||store.revoke(&reader).unwrap());
    assert!(old.revision(&reader).is_err());
}

#[test]
#[ignore="requires an independently built authorized desktop executable"]
fn file_sizes(){
    exercise(Builder::new(directory::Approved(FileSizes::new(files()))),|_,_|FileSizeVerifier,|package,contents|{
        assert_eq!(package.rows.iter().filter(|(table,_)|table=="byteSize").count(),4);
        for bytes in contents{
            let (id,_)=package.objects.iter().find(|(_,body)|body.as_slice()==bytes).unwrap();
            let triai_core::package::ObjectId::Number(blob)=id else{panic!("expected numbered blob")};
            assert!(package.rows.contains(&("byteSize".into(),vec![blob.clone(),(bytes.len() as u64).into()])));
        }
    })
}

#[test]
#[ignore="requires the approved standalone desktop and dual grammar bundle"]
fn cangjie_and_arkts(){
    use triai_analysis::{grammar::Tool,workspace::sync_language::{Languages,SyntaxVerifier}};
    let directory=PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").expect("trusted grammar directory"));
    let digest=env::var("TRIAI_GRAMMAR_SHA256").expect("approved manifest digest");
    let tool=Arc::new(Tool::bundle(&directory,&digest).unwrap());
    let builder=Builder::new(directory::Approved(Languages::new(tool.clone(),files())));
    exercise(builder,move|approved,path|{
        let path=path.to_owned();
        SyntaxVerifier::new(tool,files(),move||approved.authorize_sync(&path).is_ok())
    },|package,contents|{
        let count=|name:&str|package.rows.iter().filter(|(n,_)|n==name).count();
        assert_eq!(count("rangeAt"),16);
        assert_eq!(count("calleeName"),4);
        assert_eq!(count("tokenRole"),4);
        let expected:&[u8]=if contents==BEFORE{b"lookup"}else{b"lookupAt"};
        for bytes in contents{
            let (blob,_)=package.objects.iter().find(|(_,body)|body.as_slice()==bytes).unwrap();
            let mut calls=package.sources.iter().filter(|((table,_),id,_,_,_)|table=="calleeName"&&id==blob);
            let (_,_,lo,hi,_)=calls.next().unwrap();
            assert!(calls.next().is_none());
            let start=usize::try_from(&lo.0).unwrap();
            let end=usize::try_from(&hi.0).unwrap();
            assert_eq!(&bytes[start..end],expected);
        }
    })
}
