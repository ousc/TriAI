//! Exercise real local transports and session grants without requiring a
//! native query engine. The separate live_service test covers evaluation.
#![cfg(any(windows,target_os="linux",target_os="macos"))]
use serde_json::json;
use std::{collections::BTreeMap,path::Path,time::{Instant,Duration}};
use triai_core::{plan::Plan,session::{Sessions,Revision,Target}};
use triai_daemon::{
    access::{Authority,Policy,Role},instance::Instance,
    protocol::{Hello,Request,Response,Error,VERSION,MAX_FRAME},
    transport::{accept,read_frame,write_frame},
};

fn client(root:&Path)->Response{
    let mut stream=Instance::connect(root).unwrap().into_stream();
    write_frame(&mut stream,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
    let hello=read_frame::<Hello>(&mut stream,MAX_FRAME).unwrap();
    assert_eq!(hello.protocol,VERSION);
    write_frame(&mut stream,&Request{id:"same".into(),op:"context".into(),args:json!({})},hello.max_frame).unwrap();
    read_frame(&mut stream,hello.max_frame).unwrap()
}

fn publish(db:&mut Sessions,id:&str,parent:Option<&str>,generation:u64){
    let target=Target{generation,fingerprint:id.into()};
    db.observe(target.clone()).unwrap();
    db.publish(parent,Revision{id:id.into(),rules:"triai/1".into(),target}).unwrap();
}

#[test]
fn real_connections_pin_distinct_heads_and_reject_foreign_grants(){
    let dir=tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(),std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let instance=Instance::acquire(dir.path()).unwrap();
    let mut sessions=BTreeMap::from([("w".to_owned(),Sessions::default())]);
    publish(sessions.get_mut("w").unwrap(),"old",None,1);
    let plan=Plan::embedded().unwrap();
    let mut authority=Authority::default();
    let attach=|authority:&mut Authority,sessions:&BTreeMap<String,Sessions>|{
        let peer=instance.accept().unwrap();
        let policy=Policy{role:Role::Reader,replay:false};
        #[cfg(windows)]
        authority.register_sid(peer.sid(),"w".into(),policy).unwrap();
        #[cfg(unix)]
        authority.register(peer.uid(),"w".into(),policy).unwrap();
        let access=authority.bind(&peer,None,sessions).unwrap();
        let pipe=peer.into_stream();
        let (mut reader,writer)=accept(pipe.try_clone().unwrap(),pipe,true,|_|{}).unwrap();
        let checked=access.admit(reader.receive().unwrap(),|_,_|false,&plan).unwrap();
        let lease=access.checked(&checked,|grant,scope,_|{
            sessions[scope.workspace].open(grant,None,Instant::now()+Duration::from_secs(30))
                .map_err(|_|Error::Forbidden)
        }).unwrap();
        (access,checked,lease,reader,writer)
    };
    std::thread::scope(|threads|{
        let first=threads.spawn(||client(dir.path()));
        let (mut a,ticket_a,old,_ra,mut wa)=attach(&mut authority,&sessions);
        publish(sessions.get_mut("w").unwrap(),"new",Some("old"),2);
        let second=threads.spawn(||client(dir.path()));
        let (b,ticket_b,new,_rb,mut wb)=attach(&mut authority,&sessions);
        assert!(!sessions.get_mut("w").unwrap().retire("old"));
        assert!(matches!(b.checked(&ticket_a,|_,_,_|Ok(())),Err(Error::Forbidden)));
        let answer_a=a.checked(&ticket_a,|grant,_,req|{
            let release=&old.read(grant,Instant::now()).unwrap().id;
            assert_eq!(release,"old");
            Ok(Response::Success{id:req.id.clone(),result:json!({"release":release})})
        }).unwrap();
        a.revoke();
        assert!(matches!(a.checked(&ticket_a,|_,_,_|Ok(())),Err(Error::Forbidden)));
        wa.respond(&Response::Failure{id:answer_a.id().into(),error:Error::Forbidden}).unwrap();
        let answer_b=b.checked(&ticket_b,|grant,_,req|{
            assert!(old.read(grant,Instant::now()).is_err());
            let release=&new.read(grant,Instant::now()).unwrap().id;
            Ok(Response::Success{id:req.id.clone(),result:json!({"release":release})})
        }).unwrap();
        wb.respond(&answer_b).unwrap();
        assert!(matches!(first.join().unwrap(),Response::Failure{error:Error::Forbidden,..}));
        assert!(matches!(second.join().unwrap(),Response::Success{result,..} if result["release"]=="new"));
        drop(old);
        assert!(sessions.get_mut("w").unwrap().retire("old"));
    });
}
