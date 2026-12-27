//! An ordinary peer can inspect a known R18 result but cannot promote its
//! handle to either a desktop source grant or a replay permission.
#![cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]

use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{fs,io::Write,os::unix::{fs::{OpenOptionsExt,PermissionsExt},net::UnixStream},time::Duration};
use triai_core::package::{Nat,ObjectId,Package,identity_key};
use triai_daemon::{
    instance::Instance,
    protocol::{Hello,MAX_FRAME,Request,VERSION},
    service::{Policy,Service},
    transport::{read_frame,write_frame},
};

const FILE:&[u8]=b"f f\n";
const PATH:&[u8]=b"/private/fixture/secret.cj";

fn approved_package()->Vec<u8>{
    let mut p=Package::parse(include_bytes!("../../../fixtures/packages/minimal.json")).unwrap();
    p.release="a".into();
    let facts:&[(&str,&[u64])]=&[
        ("validTarget",&[264]),("targetUnit",&[264,267]),
        ("memberOf",&[267,272]),("buildPath",&[267,272,273]),
        ("fileIn",&[262,272,273,274]),("byteSize",&[274,4]),
        ("rangeAt",&[268,272,0,1]),("rangeAt",&[269,272,2,3]),
        ("lexical",&[268,273,1]),("lexical",&[269,273,0]),
        ("spelling",&[268,275,273]),("spelling",&[269,275,273]),
        ("completeScope",&[264,268]),("staticMethod",&[269]),
        ("calleeName",&[268,268]),("tokenRole",&[268,3]),("enclosing",&[268,270]),
    ];
    p.ids.extend((256..=275).map(Nat::from));
    p.dictionary=(256..=275).map(|n|(Nat::from(n),"fixture".into(),identity_key(&["fixture",&n.to_string()]))).collect();
    p.rows=facts.iter().map(|(name,a)|(name.to_string(),a.iter().copied().map(Nat::from).collect())).collect();
    p.rows.sort();
    let source=ObjectId::Name("manifest".into());
    let blob=ObjectId::Number(274.into());
    p.objects=vec![(source.clone(),PATH.to_vec()),(blob.clone(),FILE.to_vec())];
    p.sources=p.rows.iter().map(|row|{
        let (id,len)=if row.0=="calleeName"{(&blob,FILE.len())}else{(&source,PATH.len())};
        (row.clone(),id.clone(),0.into(),Nat::from(len as u64),"fixture/1".into())
    }).collect();
    let bytes=serde_json::to_vec(&p).unwrap();
    assert_eq!(Package::parse(&bytes).unwrap(),p);
    bytes
}

fn exchange(socket:&mut UnixStream,id:&str,op:&str,args:Value)->Value{
    write_frame(socket,&Request{id:id.into(),op:op.into(),args},MAX_FRAME).unwrap();
    // Inspect the entire wire envelope, including unexpected error fields.
    let reply=read_frame::<Value>(socket,MAX_FRAME).unwrap();
    assert_eq!(reply["id"],id);
    let wire=reply.to_string();
    for secret in [FILE,PATH]{
        assert!(!wire.contains(&STANDARD.encode(secret)));
        assert!(!wire.contains(std::str::from_utf8(secret).unwrap().trim()));
    }
    reply
}

fn installation()->tempfile::TempDir{
    let dir=tempfile::tempdir_in("/tmp").unwrap();
    let root=dir.path();
    fs::set_permissions(root,fs::Permissions::from_mode(0o700)).unwrap();
    let initial=approved_package();
    let digest=format!("{:x}",Sha256::digest(&initial));
    let policy=json!({"workspace":"w","replay":false,"approved":{"a":digest}});
    for (name,data) in [("initial.json",initial),("policy.json",serde_json::to_vec(&policy).unwrap())]{
        fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
            .open(root.join(name)).unwrap().write_all(&data).unwrap();
    }
    dir
}

#[test]
fn ordinary_peer_cannot_redeem_a_call_summary_for_source_or_replay(){
    #[cfg(feature="repository-sync")]
    if recovery::child(){return}
    let dir=installation();
    let root=dir.path();
    let instance=Instance::acquire(root).unwrap();
    let policy=Policy::read(root,"w").unwrap();
    let service=Service::open(&instance,policy.clone(),policy,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
    let socket=Instance::connect(root).unwrap().into_stream();
    socket.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
    let peer=instance.accept().unwrap();
    std::thread::scope(|threads|{
        threads.spawn(move||service.serve_peer(peer).unwrap());
        // Drop the socket before joining the server thread, including on panic.
        let mut socket=socket;
        write_frame(&mut socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
        assert_eq!(read_frame::<Hello>(&mut socket,MAX_FRAME).unwrap().protocol,VERSION);
        let calls=exchange(&mut socket,"1","calls",json!({"workspace":"w","release":"a",
            "target":"264","symbol":"270","direction":"outgoing","scope":"direct"}));
        let id=calls["result"]["items"][0]["honey_id"].as_str().unwrap();
        assert!(!id.is_empty());
        let args=json!(["264","268","269"]);
        let subject=json!({"honey_id":id});
        let summary=json!({"workspace":"w","release":"a","view":"summary","subject":subject});
        let before=exchange(&mut socket,"2","explain",summary.clone());
        assert_eq!(before["result"]["result"],json!({"member":true,"honey_id":id,
            "view":"summary","relation":"R18","args":args}));
        for (req,op,input) in [
            ("3","call_source",json!({"workspace":"w","repository":"app","release":"a","honey_id":id,"args":args})),
            ("4","explain",json!({"workspace":"w","release":"a","view":"replay","subject":subject})),
            ("5","explain",json!({"workspace":"w","release":"a","view":"replay",
                "subject":{"relation":"R18","args":args}})),
        ]{
            assert_eq!(exchange(&mut socket,req,op,input),json!({"id":req,"error":"FORBIDDEN"}));
        }
        assert_eq!(exchange(&mut socket,"6","explain",summary)["result"],before["result"]);
    });
}

#[cfg(feature="repository-sync")]
mod recovery{
    use super::*;
    use std::{env,io::Read,os::unix::net::UnixListener,path::Path,time::Instant};
    use triai_analysis::workspace::mirror::GitMirror;
    use triai_core::workspace::Inputs;
    use triai_daemon::{
        protocol::Error,
        repository_sync::{Selection,driver::Driver,fleet::Startup,port::Client,registry::Registry},
        service::launch_with_repositories,
    };

    const IMAGE:&str="desktop-source-probe";
    const WAIT:Duration=Duration::from_secs(45);
    const CALL:[&str;3]=["264","268","269"];

    // The production launcher executes the approved image without arguments.
    // Select the child by its private copy's name, even if FD inheritance fails.
    pub(super) fn child()->bool{
        env::current_exe().unwrap().file_name().unwrap()==IMAGE
    }

    fn signal(socket:&mut UnixStream,step:u8){
        let mut byte=[0];
        socket.read_exact(&mut byte).unwrap();
        assert_eq!(byte,[step]);
    }

    fn desktop(){
        let mut client=Client::inherited("w").unwrap();
        assert!(client.source_enabled());
        assert!(client.publications_enabled());
        assert_eq!(client.repository(),"app");
        let root=env::var_os("TRIAI_STORE").unwrap();
        let mut sync=UnixStream::connect(Path::new(&root).join("barrier")).unwrap();
        sync.set_read_timeout(Some(WAIT)).unwrap();
        let mut socket=Instance::connect(&root).unwrap().into_stream();
        socket.set_read_timeout(Some(WAIT)).unwrap();
        write_frame(&mut socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
        assert_eq!(read_frame::<Hello>(&mut socket,MAX_FRAME).unwrap().protocol,VERSION);
        let summary=exchange(&mut socket,"summary","explain",json!({"workspace":"w","release":"a",
            "view":"summary","subject":{"relation":"R18","args":CALL}}));
        let result=&summary["result"]["result"];
        assert_eq!(result["member"],true);
        let args=json!({"workspace":"w","repository":"app","release":"a",
            "honey_id":result["honey_id"],"args":CALL});
        let mut request=Request{id:"warm".into(),op:"call_source".into(),args:args.clone()};
        let mut expected=args;
        expected["offset"]=json!("0");
        expected["chunk"]=json!(STANDARD.encode(FILE));
        assert_eq!(client.source(&request).unwrap(),expected);
        // No reconnect, new handle, policy change or release switch.
        for (step,id) in [(1,"missing"),(2,"corrupt"),(3,"restored")]{
            sync.write_all(&[step]).unwrap();
            signal(&mut sync,step);
            request.id=id.into();
            let reply=client.source(&request);
            if step==3{assert_eq!(reply.unwrap(),expected)}
            else{assert_eq!(reply,Err(Error::BadSource))}
        }
    }

    #[test]
    fn same_desktop_connection_revalidates_the_archived_call_on_every_read(){
        if child(){return desktop()}
        let dir=installation();
        let root=dir.path();
        let image=root.join(IMAGE);
        fs::copy(env::current_exe().unwrap(),&image).unwrap();
        fs::set_permissions(&image,fs::Permissions::from_mode(0o700)).unwrap();
        let mut hash=Sha256::new();
        std::io::copy(&mut fs::File::open(&image).unwrap(),&mut hash).unwrap();
        let inputs=Inputs{workspace:"w".into(),root:Selection::Branch("main".into()).mount("app").unwrap(),
            dependencies:Default::default(),configuration:vec![1],producer:"fixture".into(),coverage:vec![1]};
        let registry=root.join("registry.json");
        let descriptor=json!({"schema":"triai-repository-sync/1","workspace":"w","repository":"app",
            "desktop_call_sources":[{"release":"a","digest":format!("{:x}",Sha256::digest(approved_package())),"calls":[CALL]}],
            "desktop_sha256":format!("{:x}",hash.finalize()),"interval_seconds":60,"allow_sync":true,
            "recipes":[{"profile":"standard","dependencies":"base","inputs":inputs}]});
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&registry).unwrap()
            .write_all(&serde_json::to_vec(&descriptor).unwrap()).unwrap();
        let startup=Startup::new(Registry::load(&registry).unwrap(),registry,|manager,auth|{
            Driver::start_authorized(manager,GitMirror::new(Path::new("/bin/true")).unwrap(),
                |_,_,_|panic!("no tracked inputs"),|_,_:()|panic!("no publication"),auth)
        });
        let reader=Path::new(env!("CARGO_BIN_EXE_triai-reader"));
        let mut host=launch_with_repositories(root,"w",reader,vec![startup]).unwrap();
        let object=root.join("objects").join(format!("{:x}",Sha256::digest(FILE)));
        assert_eq!(fs::read(&object).unwrap(),FILE);
        let saved=root.join("saved");
        // Only barrier bytes cross this socket. All source reads use the
        // inherited, authenticated port bound to the approved R18 tuple.
        let listener=UnixListener::bind(root.join("barrier")).unwrap();
        listener.set_nonblocking(true).unwrap();
        host.open_desktop_with_publications("app",&image).unwrap();
        let deadline=Instant::now()+WAIT;
        let mut sync=loop{
            match listener.accept(){
                Ok((s,_))=>break s,
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock&&Instant::now()<deadline=>{
                    assert_eq!(host.wait_desktop("app",Duration::from_millis(20)),Err(Error::Timeout));
                }
                Err(e)=>panic!("desktop barrier: {e}"),
            }
        };
        sync.set_nonblocking(false).unwrap();
        sync.set_read_timeout(Some(WAIT)).unwrap();
        signal(&mut sync,1);
        fs::rename(&object,&saved).unwrap();
        sync.write_all(&[1]).unwrap();
        signal(&mut sync,2);
        fs::write(&object,b"x x\n").unwrap();
        sync.write_all(&[2]).unwrap();
        signal(&mut sync,3);
        fs::rename(&saved,&object).unwrap();
        sync.write_all(&[3]).unwrap();
        assert!(host.wait_desktop("app",WAIT).unwrap().success());
        host.close_desktop("app").unwrap();
        let mut revoked=descriptor;
        revoked.as_object_mut().unwrap().remove("desktop_call_sources");
        fs::write(root.join("registry.json"),serde_json::to_vec(&revoked).unwrap()).unwrap();
        assert_eq!(host.open_desktop_with_publications("app",&image),Err(Error::Forbidden));
        assert!(host.repository_running("app"));
        host.shutdown().unwrap();
    }
}
