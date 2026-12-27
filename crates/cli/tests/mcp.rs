//! Test peer for the standard-stream boundary. Not a product-client record.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

struct Peer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Peer {
    fn start(store: Option<&std::path::Path>) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_triai"));
        cmd.arg("mcp")
            .env_remove("TRIAI_STORE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = store {
            cmd.env("TRIAI_STORE", path);
        }
        let mut child = cmd.spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut peer = Self {
            child,
            input,
            output,
        };
        let init = peer.request(
            1,
            "initialize",
            json!({
                "protocolVersion":"2025-06-18","capabilities":{},
                "clientInfo":{"name":"triai-test-peer","version":"1"}
            }),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(init["result"]["capabilities"]["tools"].is_object());
        peer.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        peer
    }
    fn send(&mut self, message: Value) {
        writeln!(self.input, "{message}").unwrap();
        self.input.flush().unwrap();
    }
    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        let mut reply = String::new();
        self.output.read_line(&mut reply).unwrap();
        let reply: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], id);
        reply
    }
    fn finish(self) {
        drop(self.input);
        let output = self.child.wait_with_output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(self.output.lines().next().is_none());
    }
}

#[test]
fn list_only_read_tools_and_distinguish_business_from_protocol_errors() {
    let mut peer = Peer::start(None);
    let list = peer.request(2, "tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);
    for (tool, op) in tools.iter().zip(triai_cli::client::TOOLS) {
        assert_eq!(tool["name"], format!("triai_{op}"));
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["openWorldHint"], false);
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert_eq!(tool["outputSchema"]["type"], "object");
    }
    let unknown = peer.request(
        3,
        "tools/call",
        json!({"name":"triai_commit","arguments":{}}),
    );
    assert_eq!(unknown["error"]["code"], -32602);
    let denied = peer.request(
        4,
        "tools/call",
        json!({"name":"triai_context","arguments":{"authorized":true}}),
    );
    assert_eq!(denied["result"]["isError"], true);
    let offline = peer.request(
        5,
        "tools/call",
        json!({"name":"triai_context","arguments":{}}),
    );
    assert_eq!(offline["result"]["isError"], true);
    assert_eq!(offline["result"]["content"][0]["text"], "UNAVAILABLE");
    peer.finish();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod support;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn pinned_samples_match_cli_contract_including_empty_and_negative() {
    use triai_daemon::protocol::Response;
    let pairs: Vec<Value> =
        serde_json::from_str(include_str!("../../../integrations/v1/requests.json")).unwrap();
    let mut expected = pairs.clone().into_iter();
    let endpoint = support::Endpoint::serve(pairs.len(), move |req| {
        let pair = expected.next().unwrap();
        assert_eq!(pair["request"]["params"]["arguments"], req.args);
        assert_eq!(
            pair["request"]["params"]["name"],
            format!("triai_{}", req.op)
        );
        Response::Success {
            id: req.id,
            result: pair["expected"].clone(),
        }
    });
    let mut peer = Peer::start(Some(&endpoint.root));
    for (i, pair) in pairs.into_iter().enumerate() {
        let reply = peer.request(
            i as u64 + 2,
            "tools/call",
            pair["request"]["params"].clone(),
        );
        let result = &reply["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["structuredContent"], pair["expected"]);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            pair["expected"]
        );
    }
    peer.finish();
    endpoint.finish();
}

#[cfg(any(target_os="linux",target_os="macos"))]
#[test]
fn same_request_id_on_two_proxies_cancels_only_one_local_waiter(){
    use std::{io::Read,sync::mpsc::channel,time::Duration};
    use triai_daemon::{protocol::Response,transport::accept};
    let (started,ready)=channel();
    let (closed,done)=channel();
    let mut first=true;
    let endpoint=support::Endpoint::serve_stream(2,move|mut peer|{
        let (mut r,mut w)=accept(peer.try_clone().unwrap(),peer.try_clone().unwrap(),true,|_|{}).unwrap();
        let req=r.receive().unwrap();
        if first {
            first=false;
            started.send(()).unwrap();
            let mut b=[0];
            assert_eq!(peer.read(&mut b).unwrap(),0);
            closed.send(()).unwrap();
        } else {
            w.respond(&Response::Success{id:req.id,result:json!({"workspace":"fixture","release":"old","rule_version":"triai/1","targets":[],"snapshots":[],"changes":[]})}).unwrap();
        }
    });
    let mut a=Peer::start(Some(&endpoint.root));
    let mut b=Peer::start(Some(&endpoint.root));
    let request=json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"triai_context","arguments":{}}});
    a.send(request.clone());
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    b.send(request);
    a.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2,"reason":"user cancelled"}}));
    done.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut line=String::new();
    a.output.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["result"]["content"][0]["text"],"CANCELLED");
    a.finish();
    line.clear();
    b.output.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["result"]["structuredContent"]["release"],"old");
    b.finish();
    endpoint.finish();
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
#[ignore = "requires TRIAI_TEST_DAEMON pointing to the native binary next to triai-reader"]
fn live_daemon_handshake_paging_and_offline_replay(){
    use base64::{Engine,engine::general_purpose::STANDARD};
    use sha2::{Digest,Sha256};
    use std::{fs,os::unix::fs::{DirBuilderExt,OpenOptionsExt},path::PathBuf};
    use triai_core::{honey::Honey,package::{ObjectId,Package,Nat,identity_key}};

    struct Host(PathBuf,Option<Child>);
    impl Drop for Host{
        fn drop(&mut self){
            if let Some(mut daemon)=self.1.take(){
                let _=daemon.kill();
                let _=daemon.wait();
            }
            let _=fs::remove_dir_all(&self.0);
        }
    }
    let daemon=PathBuf::from(std::env::var_os("TRIAI_TEST_DAEMON").expect("native daemon path"));
    assert!(daemon.is_absolute() && daemon.with_file_name("triai-reader").is_file());
    let root=std::env::temp_dir().join(format!("tri-实测-{}",std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let mut host=Host(root.clone(),None);
    let mut p=Package::parse(include_bytes!("../../../fixtures/packages/minimal.json")).unwrap();
    p.release="demo-attach".into();
    let facts:&[(&str,&[u64])]=&[
        ("refAt",&[256,260,257,258]),("refAt",&[256,261,257,259]),
        ("treeOf",&[258,262]),("treeOf",&[259,263]),
        ("manifestAt",&[264,262]),("manifestAt",&[265,263]),
        ("baseline",&[266,264]),("proposed",&[266,265]),
        ("weights",&[266,1,1,1,2]),("validTarget",&[267]),
        // Scope 273 binds the use at 268 to 269. The invocation belongs to
        // 270. In 265 the mapped use 271 has a closed, empty lookup scope.
        ("validTarget",&[264]),("targetUnit",&[264,267]),
        ("memberOf",&[267,272]),("buildPath",&[267,272,273]),
        ("fileIn",&[262,272,273,274]),("byteSize",&[274,4]),
        ("rangeAt",&[268,272,0,1]),("rangeAt",&[269,272,2,3]),
        ("lexical",&[268,273,1]),("lexical",&[269,273,0]),
        ("spelling",&[268,275,273]),("spelling",&[269,275,273]),
        ("completeScope",&[264,268]),("staticMethod",&[269]),
        ("calleeName",&[268,268]),("tokenRole",&[268,3]),("enclosing",&[268,270]),
        ("asOf",&[265,1,1]),("envelope",&[276,0,2,0,2]),
        ("judgement",&[276,264,269,265,277,1]),("judgement",&[276,264,268,265,271,1]),
        ("completeScope",&[265,271]),
        // Same run and object, two observed writes. Only 281 has a closed
        // chain through receive 280 back to send 279.
        ("eventRow",&[278,279,0,283,0]),("eventRow",&[278,280,1,284,1]),
        ("eventRow",&[278,281,0,285,2]),("eventRow",&[278,282,0,285,2]),
        ("parentInput",&[280,286,287,279]),("parentInput",&[281,286,288,280]),
        ("closedGroup",&[280,286]),("closedGroup",&[281,286]),
        ("correlation",&[278,279,280,287]),("correlation",&[278,280,281,288]),
        ("observation",&[281,285,289,1,1]),("observation",&[282,285,289,1,1]),
    ];
    p.ids.extend((256..=289).map(Nat::from));
    p.dictionary=(256..=289).map(|n|(Nat::from(n),"fixture".into(),identity_key(&["fixture",&n.to_string()]))).collect();
    p.rows=facts.iter().map(|(name,a)|(name.to_string(),a.iter().copied().map(Nat::from).collect())).collect();
    p.rows.sort();
    let source=ObjectId::Name("synthetic-manifest".into());
    p.objects=vec![(source.clone(),b"fixture".to_vec()),(ObjectId::Number(274.into()),b"f f\n".to_vec())];
    p.sources=p.rows.iter().map(|row|(row.clone(),source.clone(),0.into(),7.into(),"fixture/1".into())).collect();
    let initial=serde_json::to_vec(&p).unwrap();
    assert_eq!(Package::parse(&initial).unwrap(),p);
    let digest=format!("{:x}",Sha256::digest(&initial));
    let policy=json!({"workspace":"fixture","replay":true,"approved":{"demo-attach":digest}});
    for (name,bytes) in [("initial.json",initial),("policy.json",serde_json::to_vec(&policy).unwrap())]{
        let mut file=fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(root.join(name)).unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    }

    let launch=|host:&mut Host|{
        let mut server=Command::new(&daemon).current_dir(&host.0)
            .env("TRIAI_STORE",&host.0).env("TRIAI_WORKSPACE","fixture")
            .stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        let output=server.stdout.take().unwrap();
        host.1=Some(server);
        let mut ready=String::new();
        BufReader::new(output).read_line(&mut ready).unwrap();
        assert_eq!(ready.trim(),"READY");
    };
    launch(&mut host);
    let invoke=|op:&str,args:&Value|{
        let raw=Command::new(env!("CARGO_BIN_EXE_triai")).env("TRIAI_STORE",&root).current_dir(&root)
            .args([op,"--json",&args.to_string()]).output().unwrap();
        assert!(raw.status.success(),"{}",String::from_utf8_lossy(&raw.stderr));
        serde_json::from_slice::<Value>(&raw.stdout).unwrap()
    };
    let mut a=Peer::start(Some(&root));
    let mut b=Peer::start(Some(&root));
    let denied=|peer:&mut Peer,op:&str,args:&Value,reason:&str|{
        let reply=peer.request(999,"tools/call",json!({"name":format!("triai_{op}"),"arguments":args}));
        let result=&reply["result"];
        assert_eq!(result["isError"],true);
        assert_eq!(result["content"][0]["text"],reason);
        assert_eq!(result["content"].as_array().unwrap().len(),1);
        assert!(result.get("structuredContent").is_none());
    };
    let mut seq=1;
    let mut call=|peer:&mut Peer,op:&str,args:&Value|{
        seq+=1;
        let reply=peer.request(seq,"tools/call",json!({"name":format!("triai_{op}"),"arguments":args}));
        let result=&reply["result"];
        assert_eq!(result["isError"],false,"{op}: {}",result["content"][0]["text"]);
        assert_eq!(serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),result["structuredContent"]);
        result["structuredContent"].clone()
    };
    let context=call(&mut a,"context",&json!({}));
    assert_eq!(context,invoke("context",&json!({})));
    assert_eq!(context["release"],"demo-attach");
    let scoped=|mut args:Value|{
        args["workspace"]=context["workspace"].clone();
        args["release"]=context["release"].clone();
        args
    };
    let ask=scoped(json!({"request":{"op":"ask","query":["atom","R01","256","257","258"]}}));
    let confirmed=call(&mut a,"query",&ask);
    assert_eq!(confirmed["result"]["member"],true);
    assert_eq!(confirmed,invoke("query",&ask));
    let mut select=scoped(json!({"request":{"op":"select","relation":"R01","args":["256","257",null],"limit":1}}));
    let page=call(&mut a,"query",&select);
    assert_eq!(page["result"]["rows"],json!([["256","257","258"]]));
    let cursor=page["result"]["next_cursor"].as_str().unwrap();
    select["request"]["cursor"]=json!(cursor);
    denied(&mut b,"query",&select,"BAD_CURSOR");
    let next=call(&mut a,"query",&select);
    assert_eq!(next["result"]["rows"],json!([["256","257","259"]]));
    assert!(next["result"]["next_cursor"].is_null());
    let mut explain=scoped(json!({"subject":{"relation":"R01","args":["256","257","258"]},"view":"summary"}));
    let summary=call(&mut a,"explain",&explain);
    assert_eq!(summary["result"]["member"],true);
    assert_eq!(summary,invoke("explain",&explain));
    explain["subject"]=json!({"honey_id":summary["result"]["honey_id"]});
    explain["view"]=json!("replay");
    denied(&mut b,"explain",&explain,"BAD_QUERY");
    let mut archive=Vec::new();
    for index in 0..100 {
        let page=call(&mut a,"explain",&explain);
        assert_eq!(page["result"]["part"],index);
        archive.extend(STANDARD.decode(page["result"]["bytes_base64"].as_str().unwrap()).unwrap());
        if page["result"]["next_cursor"].is_null(){break}
        explain["cursor"]=page["result"]["next_cursor"].clone();
    }
    let honey=Honey::decode(&archive).unwrap();
    assert!(honey.verify_against(&p,"R01",&[256.into(),257.into(),258.into()],1_000_000).unwrap());
    a.finish();
    assert_eq!(call(&mut b,"query",&ask),confirmed);
    for (name,fields) in [
        ("search",json!({"mode":"exact","text":"missing"})),
        ("references",json!({"target":"267","declaration":"258"})),
        ("calls",json!({"target":"267","symbol":"258","direction":"incoming","scope":"direct"})),
        ("trace",json!({"run":"0","send":"1"})),
    ] {
        let args=scoped(fields);
        let answer=call(&mut b,name,&args);
        assert_eq!(answer["items"],json!([]));
        assert_eq!(invoke(name,&args),answer);
    }
    let exact=scoped(json!({"mode":"exact","text":identity_key(&["fixture","269"])}));
    let hit=call(&mut b,"search",&exact);
    assert_eq!(hit,invoke("search",&exact));
    assert_eq!(hit["items"][0]["entity"],"269");
    assert_eq!(hit["items"][0]["source"],"exact");
    for mode in ["text","vector","hybrid"]{
        let args=scoped(json!({"mode":mode,"text":"fixture"}));
        denied(&mut b,"search",&args,"INDEX_NOT_READY");
        let raw=Command::new(env!("CARGO_BIN_EXE_triai")).env("TRIAI_STORE",&root).current_dir(&root)
            .args(["search","--json",&args.to_string()]).output().unwrap();
        assert_eq!(raw.status.code(),Some(1));
        assert_eq!(raw.stderr,b"INDEX_NOT_READY\n");
        assert!(raw.stdout.is_empty());
    }
    for (name,fields,expected) in [
        ("references",json!({"target":"264","declaration":"269"}),json!([["R11","264","269","268"]])),
        ("calls",json!({"target":"264","symbol":"270","direction":"outgoing","scope":"direct"}),json!([["R18","264","268","269"]])),
        ("trace",json!({"run":"278","send":"279"}),json!([["R81","278","279","281","289"],["R82","278","279","282","289"]])),
        ("impact",json!({"change":"266"}),json!([["R53","266","268"]])),
    ]{
        let args=scoped(fields);
        let result=call(&mut b,name,&args);
        assert_eq!(invoke(name,&args),result);
        let items=result["items"].as_array().unwrap();
        let atoms=expected.as_array().unwrap();
        assert_eq!(items.len(),atoms.len(),"{name}");
        for (item,atom) in items.iter().zip(atoms){
            match name {
                "references"=>assert_eq!(item["reference"],"268"),
                "calls"=>assert_eq!(json!([item["caller"],item["site"],item["callee"]]),json!(["270","268","269"])),
                "impact"=>assert_eq!(item["old_use"],"268"),
                "trace"=>assert_eq!(json!([item["relation"],item["write"],item["object"]]),json!([atom[0],atom[3],atom[4]])),
                _=>unreachable!(),
            }
            let proof=call(&mut b,"explain",&scoped(json!({"subject":{"honey_id":item["honey_id"]},"view":"summary"})));
            assert_eq!(proof["result"]["member"],true);
            assert_eq!(proof["result"]["relation"],atom[0]);
            assert_eq!(proof["result"]["args"].as_array().unwrap().as_slice(),&atom.as_array().unwrap()[1..]);
        }
    }
    b.finish();
    let mut child=host.1.take().unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(honey.replay(1_000_000).unwrap());
    launch(&mut host);
    let mut reconnected=Peer::start(Some(&root));
    assert_eq!(call(&mut reconnected,"query",&ask),confirmed);
    let mut fresh=scoped(json!({"subject":{"relation":"R01","args":["256","257","258"]},"view":"summary"}));
    assert_eq!(call(&mut reconnected,"explain",&fresh),summary);
    fresh["subject"]=explain["subject"].clone();
    fresh["view"]=json!("replay");
    fs::remove_file(root.join("policy.json")).unwrap();
    denied(&mut reconnected,"explain",&fresh,"FORBIDDEN");
    reconnected.finish();
}
