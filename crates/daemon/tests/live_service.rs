#![cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]

use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{json,Value};
use sha2::{Sha256,Digest};
use std::{fs,io::Write,os::unix::{fs::{DirBuilderExt,OpenOptionsExt},net::UnixStream},path::{Path,PathBuf},time::Duration};
use triai_core::{honey::Honey,package::{History,Package},session::Target};
use triai_daemon::{
    instance::Instance,service::{Policy,Service},
    protocol::{Error,Hello,Request,Response,MAX_FRAME,VERSION},
    transport::{read_frame,write_frame},
};
use triai_store::catalog::Catalog;

struct Root(PathBuf);
impl Drop for Root{
    fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}
}
fn file(path:&Path,data:&[u8]){
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).unwrap().write_all(data).unwrap();
}
fn package(release:&str,parent:Option<&str>)->Vec<u8>{
    let rows=if parent.is_none(){
        json!([["refAt",[256,256,257,258]],["refAt",[256,257,257,259]],["treeOf",[258,256]],["treeOf",[259,257]]])
    }else{
        json!([["refAt",[256,256,257,258]],["treeOf",[258,256]]])
    };
    let sources:Vec<_>=rows.as_array().unwrap().iter().map(|row|json!([row,"proof",0,1,"fixture/1"])).collect();
    serde_json::to_vec(&json!({
        "schema":"triai/1","release":release,"parent":parent,"ids":[0,1,2,3,4,256,257,258,259],
        "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"],[258,"symbol","[\"c\"]"],[259,"symbol","[\"d\"]"]],
        "rows":rows,"objects":[["proof","YQ=="]],"sources":sources,"approvals":[]
    })).unwrap()
}
fn digest(p:&Package)->String{format!("{:x}",Sha256::digest(serde_json::to_vec(p).unwrap()))}
fn connect(root:&Path)->UnixStream{
    let mut socket=Instance::connect(root).unwrap().into_stream();
    socket.set_read_timeout(Some(Duration::from_secs(25))).unwrap();
    write_frame(&mut socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},MAX_FRAME).unwrap();
    assert_eq!(read_frame::<Hello>(&mut socket,MAX_FRAME).unwrap().protocol,VERSION);
    socket
}
fn send(s:&mut UnixStream,id:&str,op:&str,args:Value){
    write_frame(s,&Request{id:id.into(),op:op.into(),args},MAX_FRAME).unwrap();
}
fn call(s:&mut UnixStream,op:&str,args:Value)->Result<Value,Error>{
    send(s,"i",op,args);
    match read_frame::<Response>(s,MAX_FRAME).unwrap(){
        Response::Success{result,..}=>Ok(result),
        Response::Failure{error,..}=>Err(error)
    }
}

#[test]
fn publication_keeps_old_cursor_private_and_replay_verifiable(){
    let root=Root(std::env::temp_dir().join(format!("triai-live-{}",std::process::id())));
    fs::DirBuilder::new().mode(0o700).create(&root.0).unwrap();
    let a=package("a",None);
    let b=package("b",Some("a"));
    let mut h=History::default();
    let old=h.accept(&a).unwrap();
    let new=h.accept(&b).unwrap();
    let policy_path=root.0.join("policy.json");
    file(&root.0.join("initial.json"),&a);
    file(&policy_path,&serde_json::to_vec(&json!({"workspace":"w","replay":true,"approved":{"a":digest(&old),"b":digest(&new)}})).unwrap());
    let instance=Instance::acquire(&root.0).unwrap();
    assert!(Policy::read(&root.0,"wrong").is_err());
    let p=Policy::read(&root.0,"w").unwrap();
    let svc=Service::open(&instance,p.clone(),p,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
    std::thread::scope(|threads|{
        let serve=||svc.serve_peer(instance.accept().unwrap()).unwrap();
        threads.spawn(serve);
        let mut first=connect(&root.0);
        assert_eq!(call(&mut first,"context",json!({})).unwrap()["release"],"a");
        let mut args=json!({"workspace":"w","release":"a","request":{"op":"select","relation":"R01","args":["256","257",null],"limit":1}});
        let first_page=call(&mut first,"query",args.clone()).unwrap();
        assert_eq!(first_page["result"]["rows"],json!([["256","257","258"]]));
        args["request"]["cursor"]=first_page["result"]["next_cursor"].clone();
        let writer=svc.catalog.connect("writer".into()).unwrap();
        let target=Target{generation:2,fingerprint:digest(&new)};
        svc.catalog.observe(target.clone()).unwrap();
        let staged=svc.catalog.stage(&writer,&b,target,"triai/1").unwrap();
        svc.catalog.publish(&writer,staged).unwrap();
        svc.catalog.revoke(&writer).unwrap();
        threads.spawn(serve);
        let mut second=connect(&root.0);
        assert_eq!(call(&mut second,"context",json!({})).unwrap()["release"],"b");
        assert_eq!(call(&mut second,"query",args.clone()),Err(Error::BadCursor));
        assert_eq!(call(&mut first,"query",args.clone()).unwrap()["result"]["rows"],json!([["256","257","259"]]));
        assert_eq!(call(&mut first,"query",args),Err(Error::BadCursor));
        let replay=call(&mut first,"explain",json!({"workspace":"w","release":"a","view":"replay","subject":{"relation":"R01","args":["256","257","259"]}})).unwrap();
        let data=STANDARD.decode(replay["result"]["bytes_base64"].as_str().unwrap()).unwrap();
        let honey=Honey::decode(&data).unwrap();
        assert!(honey.verify_against(&old,"R01",&[256.into(),257.into(),259.into()],2_000_000).unwrap());
        send(&mut first,"active","context",json!({}));
        send(&mut first,"stop","cancel",json!({"request_id":"active"}));
        let mut replies=std::collections::BTreeMap::new();
        for _ in 0..2{
            let reply=read_frame::<Response>(&mut first,MAX_FRAME).unwrap();
            replies.insert(reply.id().to_owned(),reply);
        }
        let Response::Success{result,..}=&replies["stop"] else{panic!()};
        assert_eq!(result["cancelled"],matches!(replies["active"],Response::Failure{error:Error::Cancelled,..}));
        assert_eq!(call(&mut second,"context",json!({})).unwrap()["release"],"b");
        let policy = fs::read(&policy_path).unwrap();
        let parked = call(&mut second,"query",json!({"workspace":"w","release":"a",
            "request":{"op":"select","relation":"R01","args":["256","257",null],"limit":1}})).unwrap();
        assert!(parked["result"]["next_cursor"].is_string());
        assert_eq!(svc.catalog.live_pins().unwrap(),1);
        fs::remove_file(&policy_path).unwrap();
        assert_eq!(call(&mut first,"context",json!({})),Err(Error::Forbidden));
        file(&policy_path,&policy);
        assert_eq!(call(&mut second,"context",json!({})),Err(Error::Forbidden));
        for socket in [&mut first, &mut second] {
            assert_eq!(std::io::Read::read(socket, &mut [0u8]).unwrap(), 0);
        }
        threads.spawn(serve);
        let mut fresh=connect(&root.0);
        assert_eq!(call(&mut fresh,"context",json!({})).unwrap()["release"],"b");
    });
    assert_eq!(svc.catalog.live_pins().unwrap(),0);
    assert_eq!(svc.active_membership_readers(),0);
    println!("policy restored: retired sockets=2 EOF, fresh=b, live pins=1->0, membership readers=0");
}

// Hold the search adapter after the real catalog has checked and pinned the
// package. This lets cancellation race a known live operation without sleeps.
mod isolation {
    use super::*;
    use std::{
        collections::BTreeSet,
        sync::{Arc, mpsc},
        time::Instant,
    };
    use triai_daemon::{protocol::Scope, service::SearchProvider};

    const WAIT: Duration = Duration::from_secs(20);

    struct Entry {
        auth: String,
        lane: usize,
        entered: Instant,
        resume: mpsc::Sender<()>,
    }

    struct Gate {
        entered: mpsc::Sender<Entry>,
    }

    enum Dequeued {
        Search(usize),
        Pending,
        Expired,
        Reuse,
    }

    struct Observations {
        starts: mpsc::Receiver<Entry>,
        queue: mpsc::Receiver<(Dequeued, Duration)>,
    }

    impl Observations {
        // All checked replies have arrived. No control frame or failed
        // try_send should be recorded as a sample of the service queue.
        fn report<const N: usize>(
            &self,
            label: &str,
            dispatch_us: [u128; N],
            held: Option<Duration>,
        ) {
            let mut search = [None; N];
            let mut reuse = Vec::new();
            let mut pending = Vec::new();
            for (kind, wait) in self.queue.try_iter() {
                match kind {
                    Dequeued::Search(lane) => {
                        assert!(wait.as_micros() <= dispatch_us[lane]);
                        assert!(search[lane].replace(wait.as_nanos()).is_none());
                    }
                    Dequeued::Pending | Dequeued::Expired => {
                        assert!(wait >= held.expect("unexpected pending request"));
                        assert_eq!(pending.len(), if matches!(kind, Dequeued::Expired) { 1 } else { 0 });
                        pending.push(wait.as_nanos());
                    }
                    Dequeued::Reuse => reuse.push(wait.as_nanos()),
                }
            }
            assert_eq!(reuse.len(), N);
            assert_eq!(pending.len(), if held.is_some() { 2 } else { 0 });
            eprintln!("{label} isolation service_queue_ns_by_lane={:?} pending_then_timeout_queue_ns={pending:?} reuse_queue_ns_in_observation_order={reuse:?}",
                search.map(Option::unwrap));
        }
    }

    impl SearchProvider for Gate {
        fn search(&self, package: &Package, scope: &Scope<'_>, req: &Request, auth: &str)
            -> Result<Value, Error>
        {
            assert_eq!(scope.workspace, "w");
            assert_eq!(package.release, "a");
            assert!(!auth.is_empty());
            if req.args["text"] == "timeout" {
                return Err(Error::Timeout);
            }
            let (resume, wait) = mpsc::channel();
            let lane=req.args["limit"].as_u64().unwrap() as usize - 1;
            self.entered.send(Entry { auth:auth.to_owned(),lane,entered:Instant::now(),resume })
                .map_err(|_| Error::Cancelled)?;
            wait.recv_timeout(WAIT).map_err(|_| Error::Timeout)?;
            let hits: Vec<_> = package.dictionary.iter()
                .filter(|(_, _, label)| req.args["text"] == *label)
                .map(|(entity, kind, label)| json!({"entity":entity.to_string(),
                    "kind":kind,"label":label,"score":1.0,"source":"exact"}))
                .collect();
            Ok(json!({"workspace":scope.workspace,"release":package.release,
                       "coverage":"partial","next_cursor":null,"items":hits}))
        }
    }

    fn setup() -> (tempfile::TempDir, Instance, Service<Policy>, Observations) {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let root = dir.path().join("private");
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let bytes = package("a", None);
        file(&root.join("initial.json"), &bytes);
        file(&root.join("policy.json"), &serde_json::to_vec(&json!({
            "workspace":"w","replay":false,"approved":{"a":digest(&Package::parse(&bytes).unwrap())}
        })).unwrap());
        let instance = Instance::acquire(&root).unwrap();
        let policy = Policy::read(&root,"w").unwrap();
        let (entered, starts) = mpsc::channel();
        let (dequeued, queue) = mpsc::channel();
        let service = Service::open(&instance, policy.clone(), policy,
            env!("CARGO_BIN_EXE_triai-reader").into()).unwrap().with_search(Arc::new(Gate{entered}))
            .with_queue_observer(Arc::new(move |req, wait| {
                let event = match (req.op.as_str(), req.id.as_str()) {
                    ("search", "expired") => Dequeued::Expired,
                    ("search", _) => Dequeued::Search(req.args["limit"].as_u64().unwrap() as usize - 1),
                    ("query", "queued") => Dequeued::Pending,
                    ("query", "excess") => panic!("capacity rejection reached the worker"),
                    ("query", _) => Dequeued::Reuse,
                    _ => panic!("unexpected operation in the worker queue"),
                };
                dequeued.send((event, wait)).unwrap();
            }));
        (dir, instance, service, Observations { starts, queue })
    }

    fn search(lane: usize) -> Value {
        let label = ["a","b","c","d"][lane % 4];
        // Each lookup has one result. Vary the legal page limit to correlate
        // otherwise identical request IDs without exposing session grants.
        json!({"workspace":"w","release":"a","mode":"exact","text":format!("[\"{label}\"]"),"limit":lane+1})
    }

    fn ask(present: bool) -> Value {
        let tree = if present {"259"} else {"256"};
        json!({"workspace":"w","release":"a","request":{
            "op":"ask","query":["atom","R01","256","257",tree]
        }})
    }

    fn receive(socket: &mut UnixStream, id: &str) -> Result<Value,Error> {
        let reply:Response=read_frame(socket,MAX_FRAME).unwrap();
        assert_eq!(reply.id(),id);
        match reply {
            Response::Success{result,..}=>Ok(result),
            Response::Failure{error,..}=>Err(error),
        }
    }

    fn check_answer(value:&Value,present:bool) {
        assert_eq!(value,&json!({"workspace":"w","release":"a",
            "result":{"op":"ask","member":present}}));
    }

    fn check_hit(value:&Value,lane:usize) {
        assert_eq!(value["workspace"],"w");
        assert_eq!(value["release"],"a");
        assert_eq!(value["items"].as_array().unwrap().len(),1);
        assert_eq!(value["items"][0]["entity"],json!((256+lane%4).to_string()));
    }

    #[test]
    fn eight_peers_cancel_one_busy_and_reuse_the_same_sockets() {
        let (_dir, instance, service, observations) = setup();
        std::thread::scope(|scope| {
            let mut peers = Vec::new();
            for _ in 0..8 {
                scope.spawn(||service.serve_peer(instance.accept().unwrap()).unwrap());
                peers.push(connect(instance.root()));
            }
            let start = Instant::now();
            let mut submitted = [start;8];
            let mut queue = [None;8];
            for (lane, peer) in peers.iter_mut().enumerate() {
                submitted[lane]=Instant::now();
                send(peer, "shared", "search", search(lane));
            }
            let mut grants = BTreeSet::new();
            let mut resume = Vec::new();
            for _ in 0..peers.len() {
                let Entry{auth,lane,entered,resume:go} = observations.starts.recv_timeout(WAIT).unwrap();
                assert!(queue[lane].replace(entered.duration_since(submitted[lane]).as_micros()).is_none());
                assert!(grants.insert(auth));
                resume.push(go);
            }
            let entered = start.elapsed();
            // One running and two pending. The next rejection must concern
            // only this request. Control frames must still bypass the queue.
            let victim = &mut peers[0];
            send(victim, "queued", "query", ask(true));
            let mut timeout = search(0);
            timeout["text"] = json!("timeout");
            send(victim, "expired", "search", timeout);
            let excess = Instant::now();
            send(victim, "excess", "query", ask(false));
            assert_eq!(receive(victim, "excess"), Err(Error::Busy));
            let full = Instant::now();
            for (id, first) in [("stop",true),("again",false)] {
                send(victim, id, "cancel", json!({"request_id":"shared"}));
                assert_eq!(receive(victim,id).unwrap(),json!({"cancelled":first}));
            }
            let cancelled = start.elapsed();
            // Both pending requests were enqueued by the BUSY reply, and
            // the first operation cannot leave the provider before resume.
            let held = full.elapsed();
            for go in resume { go.send(()).unwrap(); }
            assert_eq!(receive(victim,"shared"),Err(Error::Cancelled));
            check_answer(&receive(victim,"queued").unwrap(),true);
            assert_eq!(receive(victim,"expired"),Err(Error::Timeout));
            for (lane, peer) in peers.iter_mut().enumerate().skip(1) {
                check_hit(&receive(peer,"shared").unwrap(),lane);
            }
            let drained = start.elapsed();
            // Reuse the original request ID on every original stream. No
            // orphaned response may be mistaken for the new boolean answer.
            let reuse=Instant::now();
            for (lane, peer) in peers.iter_mut().enumerate() {
                send(peer,"shared","query",ask(lane % 2 == 0));
            }
            for (lane, peer) in peers.iter_mut().enumerate() {
                check_answer(&receive(peer,"shared").unwrap(),lane % 2 == 0);
            }
            let reuse_elapsed = reuse.elapsed();
            let done = start.elapsed();
            let dispatch = queue.map(Option::unwrap);
            observations.report("native", dispatch, Some(held));
            eprintln!("native capacity running=1 pending=2 rejected=1 busy_round_trip_ns={} pending_lower_bound_ns={}",
                full.duration_since(excess).as_nanos(),held.as_nanos());
            eprintln!("native isolation dispatch_to_provider_us={dispatch:?} reuse_verified_per_s={:.2}",
                8.0/reuse_elapsed.as_secs_f64());
            eprintln!("native isolation peers=8 generation=1 id=shared cancel_lane=0 busy=1 timeout=1 entered_us={} cancelled_us={} drained_us={} reuse_done_us={}",
                entered.as_micros(),cancelled.as_micros(),drained.as_micros(),done.as_micros());
        });
    }

    // The external CLI is built independently, not a dependency of the
    // daemon package. Only the operator can supply its absolute path.
    struct Agent {
        child: std::process::Child,
        lines: mpsc::Receiver<String>,
    }

    impl Drop for Agent {
        fn drop(&mut self) {
            let _ = self.child.stdin.take();
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    impl Agent {
        fn start(exe:&Path,root:&Path)->Self {
            use std::{io::{BufRead,BufReader},process::{Command,Stdio}};
            let mut child=Command::new(exe).arg("mcp")
                .env("TRIAI_STORE",root).env("TRIAI_WORKSPACE","w")
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
                .spawn().unwrap();
            let out=child.stdout.take().unwrap();
            let (tx,lines)=mpsc::channel();
            let mut agent=Self{child,lines};
            std::thread::spawn(move||{
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(line).is_err(){break}
                }
            });
            agent.send(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":"2025-06-18","capabilities":{},
                "clientInfo":{"name":"isolation-test","version":"1"}
            }}));
            assert_eq!(agent.result(1)["protocolVersion"],"2025-06-18");
            agent.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
            agent
        }

        fn send(&mut self,msg:Value) {
            let input=self.child.stdin.as_mut().unwrap();
            writeln!(input,"{msg}").unwrap();
            input.flush().unwrap();
        }

        fn tool(&mut self,id:u32,op:&str,args:Value) {
            self.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
                "params":{"name":format!("triai_{op}"),"arguments":args}}));
        }

        fn result(&self,id:u32)->Value {
            let line=self.lines.recv_timeout(WAIT).unwrap();
            let msg:Value=serde_json::from_str(&line).unwrap();
            assert_eq!(msg["jsonrpc"],"2.0");
            assert_eq!(msg["id"],id);
            assert!(msg.get("error").is_none());
            msg["result"].clone()
        }
    }

    fn accept(instance:&Instance)->triai_daemon::instance::Peer {
        let deadline=Instant::now()+WAIT;
        loop {
            match instance.accept() {
                Ok(peer)=>return peer,
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<deadline =>
                    std::thread::sleep(Duration::from_millis(1)),
                Err(e)=>panic!("MCP connection: {e}"),
            }
        }
    }

    #[test]
    #[ignore = "requires TRIAI_TEST_CLI pointing to a trusted separately built triai binary"]
    fn twenty_mcp_clients_cancel_one_and_reuse_the_stdio_sessions() {
        let exe=PathBuf::from(std::env::var_os("TRIAI_TEST_CLI").unwrap());
        assert!(exe.is_absolute() && exe.is_file());
        let (_dir, instance, service, observations)=setup();
        instance.set_nonblocking(true).unwrap();
        let mut agents:Vec<_>=(0..20).map(|_|Agent::start(&exe,instance.root())).collect();
        let start=Instant::now();
        let mut submitted=[start;20];
        let mut queue=[None;20];
        let mut cancelled=None;
        // Establish lane zero first so the cancelled request is known to
        // occupy a live grant. The remaining agents submit before admission.
        agents[0].tool(2,"search",search(0));
        let mut grants=BTreeSet::new();
        let mut admission=Vec::new();
        let mut completion=Vec::new();
        // Match the production service's 16 concurrent execution slots.
        // The final four wait in the socket backlog. This measures client
        // isolation, not the standalone daemon's overflow rejection policy.
        for batch in [16,4] {
            std::thread::scope(|scope| {
                let mut resume=Vec::new();
                for _ in 0..batch {
                    let peer=accept(&instance);
                    let host=&service;
                    scope.spawn(move||host.serve_peer(peer).unwrap());
                    let Entry{auth,lane,entered,resume:go}=observations.starts.recv_timeout(WAIT).unwrap();
                    assert!(queue[lane].replace(entered.duration_since(submitted[lane]).as_micros()).is_none());
                    assert!(grants.insert(auth));
                    resume.push(go);
                    if grants.len()==1 {
                        for (i,agent) in agents.iter_mut().enumerate().skip(1) {
                            submitted[i]=Instant::now();
                            agent.tool(2,"search",search(i));
                        }
                    }
                }
                admission.push(start.elapsed().as_micros());
                if batch==16 {
                    agents[0].send(json!({"jsonrpc":"2.0","method":"notifications/cancelled",
                        "params":{"requestId":2,"reason":"isolation test"}}));
                    let failure=agents[0].result(2);
                    assert_eq!(failure["isError"],true);
                    assert_eq!(failure["content"][0]["text"],"CANCELLED");
                    assert!(failure["structuredContent"].is_null());
                    cancelled=Some(start.elapsed().as_micros());
                }
                for go in resume {go.send(()).unwrap()}
            });
            completion.push(start.elapsed().as_micros());
        }
        assert_eq!(grants.len(),20);
        for (lane,agent) in agents.iter().enumerate().skip(1) {
            let out=agent.result(2);
            assert_eq!(out["isError"],false);
            check_hit(&out["structuredContent"],lane);
        }
        let drained=start.elapsed();
        // The same twenty stdio sessions must return a new isolated reader
        // answer. Late output for request 2 would fail the ID check here.
        let reuse=Instant::now();
        for (base,group) in agents.chunks_mut(8).enumerate() {
            std::thread::scope(|scope| {
                for (lane,agent) in group.iter_mut().enumerate() {
                    agent.tool(3,"query",ask((base*8+lane)%2==0));
                }
                for _ in 0..group.len() {
                    let peer=accept(&instance);
                    let host=&service;
                    scope.spawn(move||host.serve_peer(peer).unwrap());
                }
                for (lane,agent) in group.iter().enumerate() {
                    let out=agent.result(3);
                    assert_eq!(out["isError"],false);
                    check_answer(&out["structuredContent"],(base*8+lane)%2==0);
                }
            });
        }
        let reuse_elapsed = reuse.elapsed();
        let done = start.elapsed();
        let dispatch = queue.map(Option::unwrap);
        observations.report("MCP", dispatch, None);
        eprintln!("MCP isolation dispatch_to_provider_us={dispatch:?} cancelled_us={} reuse_verified_per_s={:.2}",
            cancelled.unwrap(),20.0/reuse_elapsed.as_secs_f64());
        eprintln!("MCP isolation agents=20 batches=16+4 id=2 cancel_lane=0 admission_us={admission:?} service_done_us={completion:?} drained_us={} id=3 reuse_done_us={}",
            drained.as_micros(),done.as_micros());
    }
}
