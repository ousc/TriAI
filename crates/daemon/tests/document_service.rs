//! Service integration with the same archived Git releases used by analysis.
//! The fixture supplies a trusted decision receipt. The standalone policy
//! cannot authorize a human review on its own.
#![cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]

#[path="../../analysis/tests/support/document_slots.rs"]
mod document_slots;

use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs,io::Write,os::unix::{fs::OpenOptionsExt,net::UnixStream},path::Path,time::Duration};
use triai_analysis::documents::{approvals::{Authority,Role},verifier::Reviewed};
use triai_core::{
    honey::Honey,
    package::{Approval,History,Nat,ObjectId,Package},
    session::Target,
    workspace::Snapshot,
};
use triai_daemon::{
    instance::Instance,service::{Policy,Service},
    protocol::{Hello,Request,Response,MAX_FRAME,VERSION},
    transport::{read_frame,write_frame},
};
use triai_store::catalog::Catalog;

fn digest(p:&Package)->String{
    format!("{:x}",Sha256::digest(serde_json::to_vec(p).unwrap()))
}

fn object<'a>(p:&'a Package,id:&ObjectId)->&'a [u8]{
    &p.objects.iter().find(|o|&o.0==id).unwrap().1
}

struct Audited {
    entry:Approval,
    bytes:[Vec<u8>;3],
    certificate:(ObjectId,Vec<u8>),
}

impl Authority for Audited {
    fn authorized(&self,p:&Package,role:Role,name:&str,id:&ObjectId,data:&[u8])->bool{
        matches!(p.release.as_str(),"before"|"after") && match (role,name){
            (Role::Proposer,"agent")=> (id==&self.entry.1 && data==self.bytes[0]) || (id==&self.entry.2 && data==self.bytes[1]),
            (Role::Reviewer,"reviewer")=>id==&self.entry.3 && data==self.bytes[2],
            (Role::Issuer,"issuer")=>id==&self.certificate.0 && data==self.certificate.1,
            _=>false
        }
    }
}

fn private(path:&Path,data:&[u8]) {
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).unwrap().write_all(data).unwrap();
}

fn connect(root:&Path)->UnixStream{
    let mut socket=Instance::connect(root).unwrap().into_stream();
    socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    write_frame(&mut socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
    assert_eq!(read_frame::<Hello>(&mut socket,MAX_FRAME).unwrap().protocol,VERSION);
    socket
}

fn call(s:&mut UnixStream,op:&str,args:Value)->Value{
    write_frame(s,&Request{id:"docs".into(),op:op.into(),args},MAX_FRAME).unwrap();
    match read_frame::<Response>(s,MAX_FRAME).unwrap(){
        Response::Success{result,..}=>result,
        Response::Failure{error,..}=>panic!("{op} failed: {error:?}"),
    }
}

fn check(s:&mut UnixStream,p:&Package,cases:&[(&str,Vec<Nat>,bool)]){
    for (rule,args,want) in cases{
        let terms:Vec<_>=args.iter().map(ToString::to_string).collect();
        let request=json!({"workspace":"w","release":p.release,"view":"summary","subject":{"relation":rule,"args":terms}});
        let summary=call(s,"explain",request);
        assert_eq!(summary["release"],p.release);
        assert_eq!(summary["result"]["member"],*want,"{rule} @ {}",p.release);
        let mut export=json!({"workspace":"w","release":p.release,"view":"replay",
            "subject":{"honey_id":summary["result"]["honey_id"]}});
        let mut bytes=Vec::new();
        loop {
            let page=call(s,"explain",export.clone());
            assert_eq!(page["release"],p.release);
            bytes.extend(STANDARD.decode(page["result"]["bytes_base64"].as_str().unwrap()).unwrap());
            let next=&page["result"]["next_cursor"];
            if next.is_null(){break;}
            export["cursor"]=next.clone();
        }
        let proof=Honey::decode(&bytes).unwrap();
        assert_eq!(proof.verify_against(p,rule,args,2_000_000),Ok(*want));
    }
}

#[test]
fn pinned_git_documents_keep_review_across_live_publication(){
    let document_slots::Releases{log,receipts,cases,ledgers}=document_slots::build();
    let mut history=History::default();
    let packages:Vec<_>=log.iter().map(|raw|history.accept(raw).unwrap()).collect();
    assert_eq!(packages.len(),3);
    for (p,(publication,commit)) in packages[1..].iter().zip(receipts){
        let manifest=object(p,&document_slots::key(&format!("manifest-{}",p.release)));
        let snapshot=Snapshot::restore(manifest,&publication).unwrap();
        assert_eq!(snapshot.dependency("live").unwrap().commit,commit);
    }

    let root=tempfile::tempdir().unwrap();
    let path=root.path();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path,fs::Permissions::from_mode(0o700)).unwrap();
    let approved:BTreeMap<_,_>=packages.iter().map(|p|(&p.release,digest(p))).collect();
    private(&path.join("initial.json"),&log[0]);
    private(&path.join("policy.json"),&serde_json::to_vec(&json!({"workspace":"w","replay":true,"approved":approved})).unwrap());
    let instance=Instance::acquire(path).unwrap();
    let policy=Policy::read(path,"w").unwrap();
    let before=&packages[1];
    let after=&packages[2];
    assert_eq!(before.approvals.len(),1);
    assert_eq!(before.approvals,after.approvals);
    assert!(before.verify_evidence(&policy).is_err());
    let entry=before.approvals[0].clone();
    let bytes=[&entry.1,&entry.2,&entry.3].map(|k|object(before,k).to_vec());
    assert_eq!(serde_json::from_slice::<Value>(&bytes[2]).unwrap()["action"],"reject");
    let cert=&ledgers[1].certificates[0].object;
    let authority=Audited{entry,bytes,certificate:(cert.clone(),object(before,cert).to_vec())};
    let audited=Reviewed::replay(policy.clone(),&authority,log.iter().map(Vec::as_slice).zip(&ledgers)).unwrap();
    before.verify_evidence(&audited).unwrap();
    after.verify_evidence(&audited).unwrap();
    let service=Service::open(&instance,policy,audited,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
    let writer=service.catalog.connect("writer".into()).unwrap();
    let publish=|i:usize|{
        let target=Target{generation:i as u64+1,fingerprint:digest(&packages[i])};
        service.catalog.observe(target.clone()).unwrap();
        let staged=service.catalog.stage(&writer,&log[i],target,"triai/1").unwrap();
        service.catalog.publish(&writer,staged).unwrap();
    };
    publish(1);
    std::thread::scope(|threads|{
        let serve=||service.serve_peer(instance.accept().unwrap()).unwrap();
        threads.spawn(serve);
        let mut first=connect(path);
        assert_eq!(call(&mut first,"context",json!({} ))["release"],"before");
        check(&mut first,before,&cases[0][..1]);
        publish(2);
        threads.spawn(serve);
        let mut second=connect(path);
        assert_eq!(call(&mut second,"context",json!({}))["release"],"after");
        check(&mut second,after,&cases[1]);
        check(&mut first,before,&cases[0]);
    });
    service.catalog.revoke(&writer).unwrap();
}

mod rebuild_review {
    use super::*;
    use document_slots::{add,key,rows,save};
    use std::{collections::BTreeSet,os::unix::fs::PermissionsExt};
    use triai_analysis::documents::{
        Revision,ReviewInput,approvals,candidates,
        proposals::{Attempt,Request as ProposalRequest,State},
        verifier::{Certificate,Ledger},
    };
    use triai_core::package::identity_key;
    use triai_daemon::{
        protocol::{Error,Permission,Scope,local::{LocalInput,LocalOutput}},
        review::{Actor,Archive,Decision,Proposal,Queue},
    };

    // The desktop submits opaque handles. The host, not the request, supplies
    // the reviewer's identity and the immutable bytes behind each handle.
    #[derive(Default)]
    struct Staged {
        proposals:BTreeMap<String,Proposal>,
        decisions:BTreeMap<String,(Decision,Vec<u8>,ReviewInput)>,
        committed:BTreeMap<String,Vec<u8>>,
    }

    impl Archive for Staged {
        fn proposal(&self,_:&str,_:&str,handle:&str)->Result<Proposal,Error>{
            self.proposals.get(handle).cloned().ok_or(Error::BadSource)
        }
        fn decision(&self,_:&str,_:&str,handle:&str)->Result<Decision,Error>{
            self.decisions.get(handle).map(|d|d.0.clone()).ok_or(Error::BadSource)
        }
        fn commit(&mut self,w:&str,r:&str,input:&Proposal,d:&Decision)->Result<String,Error>{
            let (expected,raw,_)=self.decisions.get(&d.object).ok_or(Error::BadSource)?;
            if w!="w" || r!="input" || expected!=d || self.proposals.get(&d.proposal)!=Some(input)
                || hash(raw)!=d.object || d.accept {
                return Err(Error::BadSource);
            }
            self.committed.insert(d.object.clone(),raw.clone());
            Ok(format!("rebuild-{}",d.object))
        }
    }

    fn hash(raw:&[u8])->String{format!("{:x}",Sha256::digest(raw))}

    fn decide(queue:&mut Queue,store:&mut Staged,handle:&str,waiting:&[&str])->ReviewInput{
        let permissions=BTreeSet::from([Permission::Manage,Permission::Propose]);
        let scope=Scope{workspace:"w",permissions:&permissions};
        let request=||LocalInput::ReviewDecide{workspace:"w".into(),release:"input".into(),
            revision:"doc/1".into(),decision:handle.into()};
        assert!(matches!(queue.handle(&scope,Actor::Agent,request(),store),Err(Error::Forbidden)));
        let answer=queue.handle(&scope,Actor::Human("reviewer"),request(),store).unwrap();
        let LocalOutput::ReviewDecide{job_id}=answer else{panic!()};
        assert_eq!(job_id,format!("rebuild-{handle}"));
        let pending=queue.handle(&scope,Actor::Human("reviewer"),LocalInput::ReviewQueue{
            workspace:"w".into(),release:"input".into(),cursor:None,
        },store).unwrap();
        let LocalOutput::ReviewQueue{candidates,release,next_cursor}=pending else{panic!()};
        assert_eq!(release,"input");
        assert!(next_cursor.is_none());
        assert_eq!(candidates,waiting);
        store.decisions[handle].2.clone()
    }

    fn record(p:&mut Package,store:&Staged,ledger:&mut Ledger,review:ReviewInput){
        let decision=&review.approval.3;
        let ObjectId::Name(handle)=decision else{panic!()};
        let raw=&store.committed[handle];
        assert_eq!(&hash(raw),handle);
        p.objects.push((decision.clone(),raw.clone()));
        p.approvals.push(review.approval.clone());
        p.approvals.sort();
        let sources=approvals::project(p,None,std::slice::from_ref(&review),&document_slots::Host).unwrap();
        add(p,sources);
        ledger.reviews.push(review);
    }

    fn publish_log(log:&[Vec<u8>],ledgers:&[Ledger],store:&Staged){
        let mut history=History::default();
        let packages:Vec<_>=log.iter().map(|b|history.accept(b).unwrap()).collect();
        let root=tempfile::tempdir().unwrap();
        let path=root.path();
        fs::set_permissions(path,fs::Permissions::from_mode(0o700)).unwrap();
        let approved:BTreeMap<_,_>=packages.iter().map(|p|(&p.release,digest(p))).collect();
        private(&path.join("initial.json"),&log[0]);
        private(&path.join("policy.json"),&serde_json::to_vec(&json!({
            "workspace":"w","replay":true,"approved":approved
        })).unwrap());
        let instance=Instance::acquire(path).unwrap();
        let policy=Policy::read(path,"w").unwrap();
        let verifier=Reviewed::replay(policy.clone(),&document_slots::Host,
            log.iter().map(Vec::as_slice).zip(ledgers)).unwrap();
        let service=Service::open(&instance,policy,verifier,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
        let writer=service.catalog.connect("rebuild".into()).unwrap();
        let publish=|i:usize|{
            let target=Target{generation:1+i as u64,fingerprint:digest(&packages[i])};
            service.catalog.observe(target.clone()).unwrap();
            let staged=service.catalog.stage(&writer,&log[i],target,"triai/1").unwrap();
            service.catalog.publish(&writer,staged).unwrap();
        };
        let a=&ledgers[3].reviews[0];
        let b=&ledgers[3].reviews[1];
        let queries=|all:bool|[
            ("R68",vec![a.snapshot.clone(),a.item.clone(),a.claim.clone()],true),
            ("R68",vec![b.snapshot.clone(),b.item.clone(),b.claim.clone()],all),
            ("R69",vec![a.snapshot.clone(),a.fragment.clone(),a.claim.clone()],all),
        ];
        publish(1);
        std::thread::scope(|threads|{
            threads.spawn(||service.serve_peer(instance.accept().unwrap()).unwrap());
            let mut socket=connect(path);
            for (i,p) in packages.iter().enumerate().skip(1) {
                if i>1{publish(i);}
                assert_eq!(call(&mut socket,"context",json!({}))["release"],p.release);
                check(&mut socket,p,&queries(i==3));
                let lease=service.catalog.pin(&writer,&p.release,"triai/1",std::time::Instant::now()+Duration::from_secs(60)).unwrap();
                let archived=service.catalog.read(&writer,&lease).unwrap();
                assert_eq!(digest(&archived),digest(p));
                assert_eq!(archived.approvals.len(),if i==3{2}else{1});
                for (_,_,_,decision) in &archived.approvals {
                    let ObjectId::Name(id)=decision else{panic!()};
                    let bytes=object(&archived,decision);
                    assert_eq!(&hash(bytes),id);
                    assert_eq!(bytes,store.committed[id].as_slice());
                }
            }
            check(&mut socket,&packages[1],&queries(false));
            check(&mut socket,&packages[2],&queries(false));
        });
        service.catalog.revoke(&writer).unwrap();
    }

    #[test]
    fn pending_then_certified_then_every_item_denied_rebuilds_offline(){
        let mut history=History::default();
        let mut log=Vec::new();
        let original=b"Stable reads.\n";
        let mut p=Revision{document:"guide.md",revision:"doc/1",producer:"md/1",original}
            .markdown(&history,"input").unwrap();
        let frag=p.rows[0].1[0].clone();
        let doc=p.rows[0].1[1].clone();
        let names=["snapshot","claim","design","contract"];
        let assigned=history.allocate(p.dictionary.iter().map(|r|(r.1.clone(),r.2.clone()))
            .chain(names.map(|s|("workspace".to_string(),identity_key(&[s]))))).unwrap();
        assert!(p.dictionary.iter().all(|d|assigned.contains(d)));
        let id=|s:&str|assigned.iter().find(|d|d.1=="workspace" && d.2==identity_key(&[s])).unwrap().0.clone();
        let snap=id("snapshot");
        let claim=id("claim");
        p.dictionary=assigned.clone();
        rows(&mut p,"document-range",vec![("releaseNo",vec![snap.clone(),1.into()]),
            ("docRange",vec![doc,1.into(),4.into()])]);
        save(&mut p,&mut history,&mut log);

        let mut categories=vec![(id("design"),"design".into()),(id("contract"),"contract".into())];
        categories.sort();
        let request=ProposalRequest{fragment:frag.clone(),fragment_bytes:original.to_vec(),
            model_version:"model/1".into(),prompt:b"classify".to_vec(),tools:b"[]".to_vec(),categories};
        let attempts=[Attempt{key:"attempt/1".into(),response:serde_json::to_vec(&json!([
            {"claim":claim,"label":id("design")},{"claim":claim,"label":id("contract")}
        ])).unwrap()}];
        p.dictionary.extend(history.allocate(request.keys(&attempts).unwrap()).unwrap());
        let batch=request.freeze(&snap,State::Finished,&attempts,|k,v|p.dictionary.iter()
            .find(|r|r.1==k && r.2==v).map(|r|r.0.clone())).unwrap();
        p.objects.extend(batch.objects);
        add(&mut p,batch.sources);
        let scope=candidates::Scope{snapshot:snap.clone(),fragment:frag.clone(),claim:claim.clone()};
        let tasks=BTreeSet::from([batch.task.clone()]);
        let mut queue=Queue::new("w".into(),"input".into(),"doc/1".into());
        let mut store=Staged::default();
        let mut handles=Vec::new();
        for (i,item) in batch.responses[0].2.iter().enumerate(){
            let handle=format!("candidate-{i}");
            let response=&batch.responses[0].1;
            let proposal=Proposal{revision:"doc/1".into(),task:batch.task.to_string(),fragment:frag.to_string(),
                claim:claim.to_string(),item:item.to_string(),input_object:hash(object(&p,&batch.input)),
                response_object:hash(object(&p,response))};
            store.proposals.insert(handle.clone(),proposal);
            let raw=serde_json::to_vec(&json!({"action":"reject","previous":null,"reviewer":"reviewer",
                "proposer":"agent","fragment":frag,"task":batch.task,"item":item,"claim":claim,
                "snapshot":snap,"input":batch.input,"response":response})).unwrap();
            let token=hash(&raw);
            let review=ReviewInput{snapshot:snap.clone(),fragment:frag.clone(),claim:claim.clone(),item:item.clone(),
                approval:(batch.task.clone(),batch.input.clone(),response.clone(),key(&token))};
            let decision=Decision{proposal:handle.clone(),reviewer:"reviewer".into(),object:token.clone(),accept:false};
            store.decisions.insert(token.clone(),(decision,raw,review));
            handles.push(token);
            queue.handle(&Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Propose])},Actor::Agent,
                LocalInput::Propose{workspace:"w".into(),release:"input".into(),proposal:handle},&mut store).unwrap();
        }
        assert_eq!(handles.len(),2);
        let mut ledger=Ledger::default();
        let mut ledgers=vec![ledger.clone()];
        p.parent=Some(p.release.clone());
        p.release="partial".into();
        let group=scope.clone().freeze(&p,&tasks,"review/1").unwrap();
        add(&mut p,group.members().cloned());
        let first=decide(&mut queue,&mut store,&handles[0],&["candidate-1"]);
        record(&mut p,&store,&mut ledger,first);
        save(&mut p,&mut history,&mut log);
        ledgers.push(ledger.clone());

        p.parent=Some(p.release.clone());
        p.release="certified".into();
        let mut base=p.clone();
        base.rows.retain(|r|r.0!="candidateAt");
        base.sources.retain(|r|r.0.0!="candidateAt");
        let group=scope.clone().freeze(&base,&tasks,"review/1").unwrap();
        let cert=key(&hash(group.bytes()));
        base.objects.push((cert.clone(),group.bytes().to_vec()));
        let signed=group.attest(&base,"issuer",&cert,&document_slots::Host).unwrap();
        add(&mut base,group.members().cloned().chain([signed]));
        p=base;
        ledger.certificates.push(Certificate{issued_in:p.release.clone(),scope,tasks,
            producer:"review/1".into(),issuer:"issuer".into(),object:cert});
        save(&mut p,&mut history,&mut log);
        ledgers.push(ledger.clone());

        p.parent=Some(p.release.clone());
        p.release="settled".into();
        let second=decide(&mut queue,&mut store,&handles[1],&[]);
        record(&mut p,&store,&mut ledger,second);
        save(&mut p,&mut history,&mut log);
        ledgers.push(ledger);
        drop(queue);
        // Rebuild a new catalog using only frozen bytes and the trusted ledger.
        publish_log(&log,&ledgers,&store);
    }
}
