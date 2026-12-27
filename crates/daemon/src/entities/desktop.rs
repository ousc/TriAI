//! Local desktop handlers bound to an already authenticated snapshot. Handles
//! are issued by the host for this grant and release. A request cannot supply
//! an archive path or use an object key as an implicit capability.
use super::Entities;
use crate::{
    coverage::Registry,
    protocol::{Error,Request,Scope,local::LocalInput},
    retrieval,
};
use serde_json::Value;
use std::collections::BTreeMap;
use triai_core::{package::ObjectId,plan::Plan,session::Grant};
use triai_store::catalog::{self,snapshot::Snapshot};

fn access(error:catalog::Error)->Error{
    match error {
        catalog::Error::Denied=>Error::Forbidden,
        catalog::Error::Expired=>Error::BadCursor,
        catalog::Error::NoRelease=>Error::NoRelease,
        _=>Error::BadSource,
    }
}

pub struct DesktopEntities<'a>{
    workspace:&'a str,
    grant:&'a Grant,
    snapshot:&'a Snapshot,
    plan:&'a Plan,
    handles:BTreeMap<String,ObjectId>,
}

impl<'a> DesktopEntities<'a>{
    pub fn new(
        workspace:&'a str,grant:&'a Grant,snapshot:&'a Snapshot,plan:&'a Plan,
        handles:BTreeMap<String,ObjectId>,
    )->Result<Self,Error>{
        let objects=snapshot.objects(grant).map_err(access)?;
        if workspace.trim().is_empty() || handles.iter().any(|(id,object)|id.trim().is_empty() || !objects.contains_key(object)){
            return Err(Error::Forbidden)
        }
        Ok(Self{workspace,grant,snapshot,plan,handles})
    }

    pub fn register(registry:&mut Registry<Self>)->Result<(),Error>{
        registry.register("source",Self::handle,"retrieval::source")?;
        registry.register("symbol",Self::handle,"Entities::symbols")
    }

    fn handle(&mut self,scope:&Scope<'_>,request:&Request)->Result<Value,Error>{
        if scope.workspace!=self.workspace {return Err(Error::Forbidden)}
        let package=self.snapshot.package(self.grant).map_err(access)?;
        let input=request.local_input(scope,|w,r|w==self.workspace && r==package.release,self.plan)?;
        let output=match input {
            source@LocalInput::Source{..}=>retrieval::source(scope,package,&self.handles,source)?,
            symbol@LocalInput::Symbol{..}=>Entities::new(self.workspace,package,self.plan)
                .symbols(scope,&[symbol])?.pop().ok_or(Error::BadFrame)?,
            _=>return Err(Error::BadQuery),
        };
        let mut encoded=serde_json::to_value(output).map_err(|_|Error::BadFrame)?;
        if encoded["op"]!=request.op || encoded["data"]["release"]!=package.release {
            return Err(Error::BadFrame)
        }
        // Recheck revocation/expiry after materializing the response.
        self.snapshot.lease().revision(self.grant).map_err(access)?;
        Ok(encoded["data"].take())
    }
}

#[cfg(all(test,feature="native"))]
mod tests {
    use super::*;
    use crate::{
        coverage::Caller,
        protocol::{Permission,Response,local::LocalOutput},
    };
    use base64::{Engine,engine::general_purpose::STANDARD};
    use lbug::{Database,SystemConfig};
    use serde_json::json;
    use std::{collections::BTreeSet,time::{Duration,Instant}};
    use triai_core::{
        package::{Approval,EvidenceVerifier,Package,Source},
        session::Target,
    };
    use triai_store::{archive::Archive,catalog::{Catalog,commit::Native}};

    struct Archived;
    impl EvidenceVerifier for Archived {
        fn source(&self,p:&Package,s:&Source,part:&[u8])->bool{
            s.4=="compiler/1" && matches!((p.release.as_str(),part),("a",b"\xe8\x9c\x9c")|("b",b"new"))
        }
        fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
    }
    fn bytes(id:&str,parent:Option<&str>,text:&str)->Vec<u8>{
        let row=json!(["rangeAt",[257,256,1,4]]);
        serde_json::to_vec(&json!({
            "schema":"triai/1","release":id,"parent":parent,
            "ids":[0,1,2,3,4,256,257],
            "dictionary":[[256,"file","[\"lib\"]"],[257,"symbol","[\"read\"]"]],
            "rows":[row],"objects":[[id,STANDARD.encode(text.as_bytes())]],
            "sources":[[row,id,1,4,"compiler/1"]],"approvals":[]
        })).unwrap()
    }

    #[test]
    fn replay_source_and_symbol_on_a_retained_native_snapshot(){
        let root=tempfile::tempdir().unwrap();
        let objects=root.path().join("objects");
        std::fs::create_dir(&objects).unwrap();
        let db=Database::new(root.path().join("index.lbug"),SystemConfig::default()
            .max_num_threads(2).max_db_size(1<<34).buffer_pool_size(128<<20).throw_on_wal_replay_failure(true)).unwrap();
        let store=Native::open(db,Archive::open(objects).unwrap(),Archived).unwrap();
        let writer=store.connect("publisher".into()).unwrap();
        let reader=store.connect("desktop".into()).unwrap();
        let original="a蜜🙂\r\n";
        let target=Target{generation:1,fingerprint:"first".into()};
        store.observe(target.clone()).unwrap();
        let first=store.stage(&writer,&bytes("a",None,original),target,"triai/1").unwrap();
        store.publish(&writer,first).unwrap();
        let snapshot=store.snapshot(&reader,"a","triai/1",Instant::now()+Duration::from_secs(60)).unwrap();
        let target=Target{generation:2,fingerprint:"second".into()};
        store.observe(target.clone()).unwrap();
        let next=store.stage(&writer,&bytes("b",Some("a"),"bnew"),target,"triai/1").unwrap();
        store.publish(&writer,next).unwrap();
        assert_eq!(store.current(&reader).unwrap().as_deref(),Some("b"));

        let plan=Plan::embedded().unwrap();
        let handles=BTreeMap::from([("authorized-handle".into(),ObjectId::Name("a".into()))]);
        assert!(matches!(DesktopEntities::new("w",&writer,&snapshot,&plan,handles.clone()),Err(Error::Forbidden)));
        let mut state=DesktopEntities::new("w",&reader,&snapshot,&plan,handles).unwrap();
        let mut registry=Registry::catalog().unwrap();
        DesktopEntities::register(&mut registry).unwrap();
        let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
        let replay=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Replay])};
        let honey=Caller::Desktop("honey");
        let knowledge=Caller::Desktop("knowledge");
        let exists=|w:&str,r:&str| w=="w" && matches!(r,"a"|"b");
        let source=Request{id:"range".into(),op:"source".into(),args:json!({
            "workspace":"w","release":"a","object_id":"authorized-handle","offset":"1","length":"3"
        })};
        let symbol=Request{id:"label".into(),op:"symbol".into(),args:json!({
            "workspace":"w","release":"a","symbol":"257"
        })};
        for (caller,scope,request) in [
            (Caller::Agent,&replay,&source),(Caller::Agent,&read,&symbol),
            (honey,&read,&source),(knowledge,&replay,&symbol),
            (knowledge,&replay,&source),(honey,&read,&symbol),
        ] {
            assert!(matches!(registry.dispatch(&mut state,caller,scope,request,&plan,exists),Err(Error::Forbidden)));
        }
        for (field,value,error) in [
            ("object_id","a",Error::Forbidden),("offset","10",Error::BadSource),
            ("length","1048577",Error::BadQuery),("release","b",Error::NoRelease),
        ]{
            let mut bad=Request{id:field.into(),op:"source".into(),args:source.args.clone()};
            bad.args[field]=json!(value);
            assert_eq!(registry.dispatch(&mut state,honey,&replay,&bad,&plan,exists).unwrap_err(),error);
        }
        assert!(registry.consumers().values().flatten().all(|e|!e.observed));

        let response=registry.dispatch(&mut state,honey,&replay,&source,&plan,exists).unwrap();
        let LocalOutput::Source{release,chunk}=source.local_reply(response).unwrap() else{panic!()};
        assert_eq!(release,"a");
        assert_eq!(STANDARD.decode(chunk).unwrap(),"蜜".as_bytes());
        let response=registry.dispatch(&mut state,knowledge,&read,&symbol,&plan,exists).unwrap();
        let LocalOutput::Symbol{release,label,location}=symbol.local_reply(response).unwrap() else{panic!()};
        assert_eq!(release,"a");
        assert_eq!(label,r#"["read"]"#);
        assert_eq!(serde_json::from_str::<Value>(&location).unwrap(),json!({"file":"256","start":"1","end":"4"}));
        let inventory=registry.consumers();
        let actual=inventory.values().flatten().filter(|e|e.observed)
            .map(|e|(e.caller,e.op,e.handler)).collect::<BTreeSet<_>>();
        assert_eq!(actual,BTreeSet::from([
            (honey,"source",Some("retrieval::source")),(knowledge,"symbol",Some("Entities::symbols"))
        ]));
        assert!(!registry.complete());
        let report=registry.export().unwrap();
        assert!(!report.to_string().contains("authorized-handle"));
        println!("{report}");

        store.revoke(&reader).unwrap();
        for (caller,scope,request) in [(honey,&replay,&source),(knowledge,&read,&symbol)] {
            let answer:Result<Response,Error>=registry.dispatch(&mut state,caller,scope,request,&plan,exists);
            assert!(matches!(answer,Err(Error::Forbidden)));
        }
    }
}
