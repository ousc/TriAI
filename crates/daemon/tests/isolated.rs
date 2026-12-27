#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};
use triai_core::{
    honey::Honey,
    package::Package,
    session::{Grant, Revision, Sessions, Target},
};
use triai_daemon::{
    protocol::{Error, Permission, Scope},
    reader::{Job, Operation, Reply},
};
use triai_store::catalog::{self, Candidate, Catalog, ReadLease};

struct Fixture(Package);
impl Catalog for Fixture {
    type Staged = ();
    fn stage(&self, _: &Grant, _: &[u8], _: Target, _: &str) -> catalog::Result<Candidate<()>> {
        unreachable!()
    }
    fn commit(&mut self, _: &Grant, _: Candidate<()>) -> catalog::Result<String> {
        unreachable!()
    }
    fn read(&self, g: &Grant, lease: &ReadLease) -> catalog::Result<Package> {
        assert_eq!(lease.revision(g)?.id, self.0.release);
        Ok(self.0.clone())
    }
}

#[test]
fn query_and_replay_under_kernel_filter() {
    let store = Fixture(
        Package::parse(
            br#"{"schema":"triai/1","release":"r","parent":null,
        "ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#,
        )
        .unwrap(),
    );
    let mut ws = Sessions::default();
    let target = Target {
        generation: 1,
        fingerprint: "f".into(),
    };
    ws.observe(target.clone()).unwrap();
    ws.publish(
        None,
        Revision {
            id: "r".into(),
            rules: "triai/1".into(),
            target,
        },
    )
    .unwrap();
    let grant = ws.connect("read-replay".into());
    let lease = ReadLease::pin(
        &ws,
        &grant,
        "r",
        "triai/1",
        Instant::now() + Duration::from_secs(60),
    )
    .unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_triai-reader"));
    let scope = Scope {
        workspace: "w",
        permissions: &BTreeSet::from([Permission::Read, Permission::Replay]),
    };
    let run = |op| {
        Job::prepare(&store, &grant, &lease, &scope, op, 100_000)
            .unwrap()
            .run(exe, &grant)
    };
    assert!(matches!(
        run(Operation::Ask(r#"["atom","R01",0,1,2]"#.into())).unwrap(),
        Reply::Member(false)
    ));
    let explain = || Operation::Explain {
        relation: "R01".into(),
        args: vec![0.into(), 1.into(), 2.into()],
    };
    let Reply::Honey(encoded) = run(explain()).unwrap() else {
        panic!()
    };
    let honey = Honey::decode(encoded.as_bytes()).unwrap();
    assert!(
        !honey
            .verify_against(&store.0, "R01", &[0.into(), 1.into(), 2.into()], 100_000)
            .unwrap()
    );
    for unsafe_query in [
        r#"["source","../../outside"]"#,
        r#"["write",1]"#,
        r#"["fetch","https://invalid"]"#,
    ] {
        assert!(matches!(
            run(Operation::Ask(unsafe_query.into())),
            Err(Error::BadQuery)
        ));
    }
    let read_only = Scope {
        workspace: "w",
        permissions: &BTreeSet::from([Permission::Read]),
    };
    assert!(matches!(
        Job::prepare(&store, &grant, &lease, &read_only, explain(), 100_000),
        Err(Error::Forbidden)
    ));
}

fn pinned() -> (Sessions,Grant,ReadLease) {
    let mut sessions=Sessions::default();
    let target=Target{generation:1,fingerprint:"fixture".into()};
    sessions.observe(target.clone()).unwrap();
    sessions.publish(None,Revision{id:"r".into(),target,rules:"triai/1".into()}).unwrap();
    let grant=sessions.connect("read".into());
    let lease=ReadLease::pin(&sessions,&grant,"r","triai/1",Instant::now()+Duration::from_secs(30)).unwrap();
    (sessions,grant,lease)
}

fn wire(op:&str,args:serde_json::Value)->Operation {
    Operation::Wire{request:triai_daemon::protocol::Request{id:"1".into(),op:op.into(),args},after:None}
}

#[test]
fn reject_management_external_inputs_and_foreign_pins_before_catalog_access(){
    use serde_json::json;
    struct NoRead;
    impl Catalog for NoRead {
        type Staged=();
        fn stage(&self,_:&Grant,_:&[u8],_:Target,_:&str)->catalog::Result<Candidate<()>> {unreachable!()}
        fn commit(&mut self,_:&Grant,_:Candidate<()>)->catalog::Result<String>{unreachable!()}
        fn read(&self,_:&Grant,_:&ReadLease)->catalog::Result<Package>{panic!("unauthorized catalog read")}
    }
    let (sessions,grant,lease)=pinned();
    let broad=Scope{workspace:"w",permissions:&BTreeSet::from([
        Permission::Read,Permission::Replay,Permission::Manage,Permission::Propose,
    ])};
    let rejected=|operation,expected| {
        assert!(matches!(Job::prepare(&NoRead,&grant,&lease,&broad,operation,500),
                         Err(error) if error==expected));
    };
    for op in ["source","repository_sync","commit","cancel","init","explain","restore","model"] {
        rejected(wire(op,json!({"workspace":"w","release":"r"})),Error::Forbidden);
    }
    rejected(wire("context",json!({"workspace":"other"})),Error::Forbidden);
    rejected(wire("context",json!({"workspace":"w","release":"old"})),Error::NoRelease);
    for key in ["path","command","model","url","grant","credentials"] {
        let mut args=json!({"workspace":"w","release":"r"});
        args[key]=json!("../../outside");
        rejected(wire("context",args),Error::BadQuery);
    }
    rejected(wire("query",json!({"workspace":"w","release":"r","request":{
        "op":"select","relation":"R01","args":["0","1",null],"cursor":"foreign"
    }})),Error::BadCursor);
    rejected(Operation::Explain{relation:"treeOf".into(),args:vec![0.into(),1.into()]},Error::BadQuery);
    let replay_only=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Replay])};
    assert!(matches!(Job::prepare(&NoRead,&grant,&lease,&replay_only,
        Operation::Explain{relation:"R01".into(),args:vec![0.into(),1.into(),2.into()]},500),Err(Error::Forbidden)));
    let other=sessions.connect("read".into());
    assert!(matches!(Job::prepare(&NoRead,&other,&lease,&broad,
        wire("context",json!({})),500),Err(Error::Forbidden)));
}

#[test]
fn isolated_wire_and_honey_use_the_same_archive_and_revocation_stops_prepared_work(){
    use serde_json::json;
    let (mut sessions,grant,lease)=pinned();
    let store=Fixture(Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,
        "ids":[0,1,2,3,4,256,257,258],
        "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"],[258,"symbol","[\"c\"]"]],
        "rows":[["refAt",[256,256,257,258]],["treeOf",[258,256]]],
        "objects":[["proof","YQ=="],["unrelated","bm90LXJlYWQ="]],
        "sources":[[["refAt",[256,256,257,258]],"proof",0,1,"fixture/1"],
                   [["treeOf",[258,256]],"proof",0,1,"fixture/1"]],"approvals":[]}"#).unwrap());
    let exe=Path::new(env!("CARGO_BIN_EXE_triai-reader"));
    let scope=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read,Permission::Replay])};
    let ask=||wire("query",json!({"workspace":"w","release":"r","request":{
        "op":"ask","query":["atom","R01","256","257","258"]
    }}));
    let prepare=|op|Job::prepare(&store,&grant,&lease,&scope,op,100_000).unwrap();
    let Reply::Wire{value,next,issued}=prepare(ask()).run(exe,&grant).unwrap() else{panic!()};
    assert_eq!(value,json!({"workspace":"w","release":"r","result":{"op":"ask","member":true}}));
    assert!(next.is_none()&&issued.is_empty());
    let args=vec![256.into(),257.into(),258.into()];
    let Reply::Honey(data)=prepare(Operation::Explain{relation:"R01".into(),args:args.clone()})
        .run(exe,&grant).unwrap() else{panic!()};
    let proof=Honey::decode(data.as_bytes()).unwrap();
    assert!(proof.verify_against(&store.0,"R01",&args,100_000).unwrap());
    let decoded:serde_json::Value=serde_json::from_str(&data).unwrap();
    assert_eq!(decoded["projection"]["objects"],json!([["proof","YQ=="]]));
    assert!(matches!(Job::prepare_checked(&store,&grant,&lease,&scope,ask(),100_000,|_|false),
                     Err(Error::Forbidden)));
    assert!(matches!(prepare(ask()).run(Path::new("../triai-reader"),&grant),Err(Error::Forbidden)));
    let pending=prepare(ask());
    sessions.revoke(&grant);
    assert!(matches!(pending.run(exe,&grant),Err(Error::Forbidden)));
}

#[test]
fn worker_rejects_regular_files_and_socket_redirection_without_reading_or_writing(){
    use std::{fs,os::{fd::OwnedFd,unix::net::UnixStream},process::{Command,Stdio}};
    let tmp=tempfile::tempdir().unwrap();
    let path=tmp.path().join("fixture");
    fs::write(&path,b"unchanged").unwrap();
    let run=|stdin:Stdio,stdout:Stdio|{
        let result=Command::new(env!("CARGO_BIN_EXE_triai-reader"))
            .env_clear().current_dir("/").stdin(stdin).stdout(stdout)
            .stderr(Stdio::piped()).output().unwrap();
        assert_eq!(result.status.code(),Some(77));
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    };
    run(fs::File::open(&path).unwrap().into(),Stdio::piped());
    run(Stdio::piped(),fs::OpenOptions::new().write(true).open(&path).unwrap().into());
    assert_eq!(fs::read(&path).unwrap(),b"unchanged");
    let (a,b)=UnixStream::pair().unwrap();
    run(Stdio::piped(),Stdio::from(OwnedFd::from(a)));
    run(Stdio::from(OwnedFd::from(b)),Stdio::piped());
}

#[test]
fn raw_worker_envelope_cannot_smuggle_source_bytes_or_extra_provider_fields(){
    use serde_json::json;
    use std::{io::Write,process::{Command,Stdio}};
    let mut input=json!({
        "protocol":1,"workspace":"w","release":"r","rules":"triai/1",
        "operation":{"Ask":"[\"atom\",\"R01\",0,1,2]"},"budget":100,
        "ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]
    });
    let check=|value:&serde_json::Value,code:&str|{
        let mut child=Command::new(env!("CARGO_BIN_EXE_triai-reader"))
            .env_clear().current_dir("/").stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(&serde_json::to_vec(value).unwrap()).unwrap();
        let out=child.wait_with_output().unwrap();
        assert!(out.status.success()&&out.stderr.is_empty());
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap(),json!({"Err":code}));
    };
    input["objects"]=json!([["unexpected",[1,2,3]]]);
    check(&input,"FORBIDDEN");
    input["objects"]=json!([]);
    input["model"]=json!("unexpected");
    check(&input,"BAD_FRAME");
}
