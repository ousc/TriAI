#![cfg(all(feature="native",feature="search-text",target_os="linux",target_arch="x86_64"))]

//! A host-supplied Tantivy reader behind the actual private socket and release catalog.
use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{
    collections::{BTreeMap,BTreeSet},fs,io::Write,
    os::unix::{fs::{DirBuilderExt,OpenOptionsExt},net::UnixStream},path::Path,
    sync::{Arc,Mutex,mpsc},time::Duration,
};
use triai_core::{
    package::{History,ObjectId,Package},search::{self,Batch,Index,Mode,TextConfig,VectorConfig},
    session::Target,
};
use triai_daemon::{
    instance::Instance,
    protocol::{Error,Hello,MAX_FRAME,Permission,Request,Response,Scope,VERSION,local::{LocalInput,LocalOutput}},
    retrieval::{Search,source},service::{Policy,SearchProvider,Service},transport::{read_frame,write_frame},
};
use triai_search::{catalog::Catalog as IndexCatalog,chunks::{Corpus,Kind,Span},text::{TOKENIZER,Text}};
use triai_store::catalog::Catalog;

const OLD:&str="先知\r\n旧版 调用链";
const NEW:&str="先知\r\n新版 调用链";

fn package(release:&str,parent:Option<&str>,doc:&str)->Vec<u8>{
    let row=json!(["treeOf",[256,257]]);
    let object=format!("doc-{release}");
    serde_json::to_vec(&json!({
        "schema":"triai/1","release":release,"parent":parent,"ids":[0,1,2,3,4,256,257],
        "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"]],
        "rows":[row],"objects":[[object,STANDARD.encode(doc)],["guard",STANDARD.encode("未授权内容")]],
        "sources":[[row,object,0,doc.len(),"fixture/1"]],"approvals":[]
    })).unwrap()
}

fn digest(p:&Package)->String{format!("{:x}",Sha256::digest(serde_json::to_vec(p).unwrap()))}

fn corpus(p:&Package,len:usize)->Corpus{
    let scope=search::Scope{
        workspace:"w".into(),release:p.release.clone(),rules:p.schema.clone(),
        build:"build".into(),manifest:digest(p),
    };
    Corpus::build(&scope,p,"split-v1",5,[Span{
        entity:256.into(),kind:Kind::Document,object:ObjectId::Name(format!("doc-{}",p.release)),
        lo:0,hi:len,
    }]).unwrap()
}

fn config(c:&Corpus)->TextConfig{
    TextConfig{tokenizer:TOKENIZER.into(),chunker:c.chunker().into(),generation:"one".into()}
}

enum Intercept {
    Save,
    Delayed(Box<Batch>),
    Pause(mpsc::Sender<()>,mpsc::Receiver<()>),
}

struct Provider {
    catalog:IndexCatalog,
    corpora:BTreeMap<String,Corpus>,
    intercept:Mutex<Option<Intercept>>,
}
impl Provider {
    fn build(&self,release:&str){
        let c=&self.corpora[release];
        Text::build(&self.catalog,c,&config(c)).unwrap();
    }
}

impl SearchProvider for Provider{
    fn search(&self,p:&Package,scope:&Scope<'_>,req:&Request,authorization:&str)->Result<Value,Error>{
        if !p.objects.is_empty()||!p.sources.is_empty()||!p.approvals.is_empty(){
            return Err(Error::Forbidden);
        }
        let c=self.corpora.get(&p.release).ok_or(Error::NoRelease)?;
        let cfg=config(c);
        let vector=VectorConfig{
            model:"offline".into(),tokenizer:"offline".into(),chunker:c.chunker().into(),
            dimensions:2,distance:"cosine".into(),generation:"one".into(),
        };
        let mode=match req.args["mode"].as_str(){
            Some("text")=>Mode::Text,Some("hybrid")=>Mode::Hybrid,
            Some("vector")=>Mode::Vector,Some("exact")=>Mode::Exact,_=>return Err(Error::BadQuery),
        };
        let request=search::Request{
            text:req.args["text"].as_str().ok_or(Error::BadQuery)?,mode,authorization,window:"first",
            limit:u8::try_from(req.args["limit"].as_u64().unwrap_or(100)).map_err(|_|Error::BadQuery)?,
        };
        let reader=match mode{
            Mode::Text|Mode::Hybrid=>Text::open(&self.catalog,c,&cfg).ok(),
            _=>None,
        };
        let state=if reader.is_some(){Index::Ready(c.scope().clone(),cfg.clone())}else{Index::Missing};
        let labels=p.dictionary.iter().map(|(id,_,label)|(id.clone(),label.clone())).collect();
        Search{package:p,index:c.scope(),text:(&cfg,&state),vector:(&vector,&Index::Missing),labels:&labels}
            .run(scope,&request,|job|{
                let (batch,_)=reader.as_ref().ok_or(Error::IndexNotReady)?
                    .search(job,request.text).map_err(|_|Error::Internal)?;
                let action=self.intercept.lock().unwrap().take();
                match action{
                    Some(Intercept::Save)=>{
                        *self.intercept.lock().unwrap()=Some(Intercept::Delayed(Box::new(Batch{
                            job:batch.job.clone(),coverage:batch.coverage,ranked:batch.ranked.clone(),
                        })));
                    }
                    Some(Intercept::Delayed(old))=>return Ok(*old),
                    Some(Intercept::Pause(start,resume))=>{
                        start.send(()).map_err(|_|Error::Cancelled)?;
                        resume.recv_timeout(Duration::from_secs(10)).map_err(|_|Error::Timeout)?;
                    }
                    None=>{}
                }
                Ok(batch)
            })
    }
}

fn private(path:&Path,bytes:&[u8]){
    fs::OpenOptions::new().mode(0o600).write(true).create_new(true).open(path).unwrap().write_all(bytes).unwrap();
}
fn connect(root:&Path)->UnixStream{
    let mut socket=Instance::connect(root).unwrap().into_stream();
    socket.set_read_timeout(Some(Duration::from_secs(25))).unwrap();
    write_frame(&mut socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
    assert_eq!(read_frame::<Hello>(&mut socket,MAX_FRAME).unwrap().protocol,VERSION);
    socket
}
fn send(s:&mut UnixStream,args:Value){
    use std::sync::atomic::{AtomicU64,Ordering};
    static NEXT:AtomicU64=AtomicU64::new(1);
    let id=NEXT.fetch_add(1,Ordering::Relaxed).to_string();
    write_frame(s,&Request{id,op:"search".into(),args},MAX_FRAME).unwrap();
}
#[track_caller]
fn receive(s:&mut UnixStream)->Result<Value,Error>{
    match read_frame::<Response>(s,MAX_FRAME).unwrap(){
        Response::Success{result,..}=>Ok(result),
        Response::Failure{error,..}=>Err(error),
    }
}
fn args(release:&str,mode:&str,text:&str)->Value{
    json!({"workspace":"w","release":release,"mode":mode,"text":text,"limit":5})
}
#[track_caller]
fn call(s:&mut UnixStream,args:Value)->Result<Value,Error>{
    send(s,args);
    receive(s)
}

#[test]
fn private_search_checks_owner_late_generation_and_revocation(){
    let tmp=tempfile::tempdir().unwrap();
    let root=tmp.path().join("host");
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let a=package("a",None,OLD);
    let b=package("b",Some("a"),NEW);
    let mut history=History::default();
    let old=history.accept(&a).unwrap();
    let new=history.accept(&b).unwrap();
    let policy_path=root.join("policy.json");
    private(&root.join("initial.json"),&a);
    private(&policy_path,&serde_json::to_vec(&json!({
        "workspace":"w","replay":false,"approved":{"a":digest(&old),"b":digest(&new)}
    })).unwrap());
    let provider=Arc::new(Provider{
        catalog:IndexCatalog::open(&tmp.path().join("text")).unwrap(),
        corpora:BTreeMap::from([("a".into(),corpus(&old,OLD.len())),("b".into(),corpus(&new,NEW.len()))]),
        intercept:Mutex::new(None),
    });
    provider.build("a");
    let instance=Instance::acquire(&root).unwrap();
    let p=Policy::read(&root,"w").unwrap();
    let svc=Service::open(&instance,p.clone(),p,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap()
        .with_search(provider.clone());
    std::thread::scope(|threads|{
        let serve=||svc.serve_peer(instance.accept().unwrap()).unwrap();
        threads.spawn(serve);
        let mut first=connect(&root);
        threads.spawn(serve);
        let mut second=connect(&root);
        let old_query=args("a","text","旧版");
        let mut wrong=old_query.clone();
        wrong["workspace"]=json!("other");
        assert_eq!(call(&mut first,wrong),Err(Error::Forbidden));
        let mut forged=old_query.clone();
        forged["authorization"]=json!("other");
        assert_eq!(call(&mut first,forged),Err(Error::BadQuery));
        *provider.intercept.lock().unwrap()=Some(Intercept::Save);
        let result=call(&mut first,old_query.clone()).unwrap();
        assert_eq!(result["coverage"],"complete");
        assert_eq!(result["items"][0]["entity"],"256");
        assert_eq!(result["items"][0]["source"],"text");
        assert!(!result.to_string().contains("旧版"));
        // Even an identical request on another socket cannot use this reply.
        assert_eq!(call(&mut second,old_query.clone()),Err(Error::Internal));
        assert_eq!(call(&mut second,old_query.clone()).unwrap(),result);
        assert_eq!(call(&mut first,args("a","text","未授权内容")).unwrap()["items"],json!([]));

        let writer=svc.catalog.connect("writer".into()).unwrap();
        let target=Target{generation:2,fingerprint:digest(&new)};
        svc.catalog.observe(target.clone()).unwrap();
        let staged=svc.catalog.stage(&writer,&b,target,"triai/1").unwrap();
        svc.catalog.publish(&writer,staged).unwrap();
        svc.catalog.revoke(&writer).unwrap();
        let new_query=args("b","text","新版");
        assert_eq!(call(&mut first,new_query.clone()),Err(Error::IndexNotReady));
        let partial=call(&mut first,args("b","hybrid","[\"a\"]")).unwrap();
        assert_eq!(partial["coverage"],"partial");
        assert_eq!(partial["items"][0]["source"],"exact");
        assert_eq!(call(&mut first,old_query.clone()).unwrap(),result);

        *provider.intercept.lock().unwrap()=Some(Intercept::Save);
        assert_eq!(call(&mut first,old_query).unwrap(),result);
        provider.build("b");
        let stale=args("b","text","旧版");
        assert_eq!(call(&mut first,stale.clone()),Err(Error::Internal));
        assert_eq!(call(&mut first,stale).unwrap()["items"],json!([]));
        let ready=call(&mut first,new_query.clone()).unwrap();
        assert_eq!(ready["release"],"b");
        assert_eq!(ready["items"][0]["entity"],"256");
        assert_eq!(call(&mut first,args("b","vector","新版")),Err(Error::IndexNotReady));

        // Withdraw the grant after the reader found a match and before delivery.
        let (start,started)=mpsc::channel();
        let (resume,wait)=mpsc::channel();
        *provider.intercept.lock().unwrap()=Some(Intercept::Pause(start,wait));
        send(&mut first,new_query);
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        fs::remove_file(policy_path).unwrap();
        resume.send(()).unwrap();
        assert_eq!(receive(&mut first),Err(Error::Forbidden));
    });
}

#[test]
fn cross_chunk_hit_requires_replay_permission_and_explicit_object(){
    let tmp=tempfile::tempdir().unwrap();
    let p=History::default().accept(&package("a",None,OLD)).unwrap();
    let c=corpus(&p,OLD.len());
    let catalog=IndexCatalog::open(tmp.path()).unwrap();
    let cfg=config(&c);
    let reader=Text::build(&catalog,&c,&cfg).unwrap();
    let job=search::Job{scope:c.scope().clone(),request:"local".into(),source:search::Source::Text(cfg)};
    let (_,hits)=reader.search(&job,"旧版 调用链").unwrap();
    let hit=&hits[0];
    assert!(hit.chunks.len()>1);
    assert_eq!(hit.lo,"先知\r\n".len());
    let handles=BTreeMap::from([("h".into(),ObjectId::Name("doc-a".into()))]);
    let input=|id:&str|LocalInput::Source{
        workspace:"w".into(),release:"a".into(),object_id:id.into(),
        offset:hit.lo.to_string(),length:(hit.hi-hit.lo).to_string(),
    };
    let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
    let replay=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read,Permission::Replay])};
    assert!(matches!(source(&read,&p,&handles,input("h")),Err(Error::Forbidden)));
    assert!(matches!(source(&replay,&p,&handles,input("guard")),Err(Error::Forbidden)));
    let LocalOutput::Source{release,chunk}=source(&replay,&p,&handles,input("h")).unwrap()else{panic!()};
    assert_eq!(release,"a");
    assert_eq!(STANDARD.decode(chunk).unwrap(),"旧版 调用链".as_bytes());
}

struct Daemon(std::process::Child);
impl Drop for Daemon {
    fn drop(&mut self){
        let _=self.0.kill();
        let _=self.0.wait();
    }
}

fn launch(root:&Path)->Daemon{
    use std::{io::{BufRead,BufReader},process::{Command,Stdio}};
    let mut child=Daemon(Command::new(env!("CARGO_BIN_EXE_triai-daemon"))
        .env("TRIAI_STORE",root).env("TRIAI_WORKSPACE","w")
        .stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap());
    let output=child.0.stdout.take().unwrap();
    let (tx,rx)=mpsc::channel();
    std::thread::spawn(move||{
        let mut ready=String::new();
        let _=BufReader::new(output).read_line(&mut ready);
        let _=tx.send(ready);
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(55)).unwrap().trim(),"READY");
    child
}

#[test]
fn standalone_uses_only_policy_selected_spans_and_rechecks_on_restart(){
    let tmp=tempfile::tempdir().unwrap();
    let root=tmp.path().join("host");
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let input=package("a",None,OLD);
    private(&root.join("initial.json"),&input);
    let p=History::default().accept(&input).unwrap();
    let path=root.join("policy.json");
    let selection=json!({"release":"a","build":"build-a","spans":[{
        "entity":256,"kind":"document","object":"doc-a","lo":0,"hi":OLD.len()
    }]});
    let mut policy=json!({"workspace":"w","replay":false,"approved":{"a":digest(&p)},"text_search":[selection]});
    let replace=|policy:&Value|{
        let next=root.join("policy.next");
        private(&next,&serde_json::to_vec(policy).unwrap());
        fs::rename(next,&path).unwrap();
    };
    let mut invalid=selection.clone();
    invalid["release"]=json!("other");
    for entries in [json!([invalid]),json!([selection,selection]),json!([{"path":"/tmp"}])]{
        policy["text_search"]=entries;
        replace(&policy);
        assert!(matches!(Policy::read(&root,"w"),Err(Error::Forbidden)));
    }
    policy["text_search"]=json!([selection]);
    replace(&policy);
    let query=args("a","text","旧版");
    {
        let _daemon=launch(&root);
        let mut socket=connect(&root);
        let response=call(&mut socket,query.clone()).unwrap();
        assert_eq!(response["items"][0]["source"],"text");
        assert_eq!(response["items"][0]["entity"],"256");
        assert_eq!(call(&mut socket,args("a","text","未授权内容")).unwrap()["items"],json!([]));
        policy["text_search"][0]["spans"][0]["hi"]=json!("先知".len());
        replace(&policy);
        assert_eq!(call(&mut socket,query.clone()),Err(Error::Forbidden));
    }
    {
        let _daemon=launch(&root);
        let mut socket=connect(&root);
        assert_eq!(call(&mut socket,query.clone()).unwrap()["items"],json!([]));
        assert_eq!(call(&mut socket,args("a","text","先知")).unwrap()["items"][0]["entity"],"256");
        let index=root.join("search-text");
        fs::rename(index,root.join("unavailable")).unwrap();
        assert_eq!(call(&mut socket,query),Err(Error::IndexNotReady));
        let exact=call(&mut socket,args("a","exact","[\"a\"]")).unwrap();
        assert_eq!(exact["items"][0]["entity"],"256");
        let partial=call(&mut socket,args("a","hybrid","[\"a\"]")).unwrap();
        assert_eq!(partial["coverage"],"partial");
        assert_eq!(partial["items"][0]["source"],"exact");
    }
}
