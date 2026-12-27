//! Real database kill/reopen test. Only the child has the workspace open
//! when the parent terminates it at the chosen transaction boundary.
use lbug::{Database, SystemConfig};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use triai_core::{
    package::{Approval, EvidenceVerifier, Package, Source},
    session::Target,
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog, commit::Native},
};

struct Fixture;
impl EvidenceVerifier for Fixture {
    fn source(&self, _: &Package, source: &Source, part: &[u8]) -> bool {
        source.4 == "fixture" && part == b"a"
    }
    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}

fn package(id: &str, parent: Option<&str>) -> Vec<u8> {
    let row = json!(["typeDecl", [if parent.is_none() { 256 } else { 257 }]]);
    let var = json!(["typeVariable", [256]]);
    let value: Value = json!({
        "schema":"triai/1","release":id,"parent":parent,"ids":[0,1,2,3,4,256,257],
        "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"]],
        "rows":[row,var],"objects":[[id,"YQ=="]],"sources":[[row,id,0,1,"fixture"],[var,id,0,1,"fixture"]],"approvals":[]
    });
    serde_json::to_vec(&value).unwrap()
}

fn open(path: &Path) -> Native<Fixture> {
    open_with(path, Fixture)
}

fn open_with<V: EvidenceVerifier + Send + Sync>(path: &Path, verifier: V) -> Native<V> {
    let db = Database::new(
        path.join("recovery.lbug"),
        SystemConfig::default()
            .max_num_threads(2)
            .max_db_size(1 << 34)
            .buffer_pool_size(128 << 20)
            .throw_on_wal_replay_failure(true),
    )
    .unwrap();
    Native::open(db, Archive::open(path.join("objects")).unwrap(), verifier).unwrap()
}

fn target(generation: u64) -> Target {
    Target {
        generation,
        fingerprint: generation.to_string(),
    }
}

fn crash_writer(path: &Path, point: &str) {
    let store = open(path);
    let grant = store.connect("writer".into()).unwrap();
    let genesis = point.starts_with("Genesis");
    let (id, parent, generation) = if genesis { ("a", None, 1) } else { ("b", Some("a"), 2) };
    store.observe(target(generation)).unwrap();
    let staged = store
        .stage(&grant, &package(id, parent), target(generation), "v")
        .unwrap();
    let stop = |at: &str| {
        if point.strip_prefix("Genesis").unwrap_or(point) == at {
            std::fs::write(path.join("ready.tmp"), point).unwrap();
            std::fs::rename(path.join("ready.tmp"), path.join("ready")).unwrap();
            loop {
                std::thread::park();
            }
        }
    };
    stop("Objects");
    store
        .publish_observed(&grant, staged, |at| stop(&format!("{at:?}")))
        .unwrap();
    panic!("did not stop at {point}");
}

#[test]
fn kill_and_reopen() {
    if let Some(path) = std::env::var_os("TRIAI_KILL_WORKSPACE") {
        return crash_writer(Path::new(&path), &std::env::var("TRIAI_KILL_AT").unwrap());
    }
    for point in ["GenesisHead", "GenesisDurable", "Objects", "Partition", "Release", "Head", "Durable"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        std::fs::create_dir(path.join("objects")).unwrap();
        if !point.starts_with("Genesis") {
            let mut store = open(path);
            let grant = store.connect("writer".into()).unwrap();
            store.observe(target(1)).unwrap();
            store
                .init(&grant, &package("a", None), target(1), "v")
                .unwrap();
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "kill_and_reopen", "--nocapture"])
            .env("TRIAI_KILL_WORKSPACE", path)
            .env("TRIAI_KILL_AT", point)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !path.join("ready").exists() {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("writer exited at {point}: {status}");
            }
            if start.elapsed() > Duration::from_secs(45) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("writer failed to reach {point}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let recovery = Instant::now();
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        assert_eq!(std::fs::read_to_string(path.join("ready")).unwrap(), point);
        if point.starts_with("Genesis") {
            check_genesis(path, point == "GenesisDurable");
            continue;
        }
        let store = open(path);
        let reader = store.connect("reader".into()).unwrap();
        let visible = if point == "Durable" { "b" } else { "a" };
        assert_eq!(
            store.current(&reader).unwrap().as_deref(),
            Some(visible),
            "{point}"
        );
        let expiry = Instant::now() + Duration::from_secs(60);
        let lease = store.pin(&reader, visible, "v", expiry).unwrap();
        let result = store.read(&reader, &lease).unwrap();
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            serde_json::from_slice::<Value>(&package(visible, (visible == "b").then_some("a")))
                .unwrap()
        );
        let digest=checked_query(&result);
        eprintln!("{}",json!({"fault":point,"visible":visible,"sha256":digest,
            "ready_us":recovery.elapsed().as_micros(),"probe":"R17"}));
        if visible == "a" {
            assert!(store.pin(&reader, "b", "v", expiry).is_err());
            // The same key must be reusable. This catches orphaned physical
            // partitions even if the public release pointer hid them.
            store.observe(target(2)).unwrap();
            let retry = store
                .stage(&reader, &package("b", Some("a")), target(2), "v")
                .unwrap();
            store.publish(&reader, retry).unwrap();
        }
    }
}

// The first Head is inserted into an empty table, unlike subsequent updates.
// Losing the acknowledgement must neither create a second genesis nor make
// a rolled-back partition block retry of the exact same release.
fn check_genesis(path: &Path, durable: bool) {
    let mut store = open(path);
    let grant = store.connect("writer".into()).unwrap();
    assert_eq!(store.current(&grant).unwrap().as_deref(), durable.then_some("a"));
    let expires = Instant::now()+Duration::from_secs(60);
    if !durable {
        assert!(matches!(store.pin(&grant,"a","v",expires),Err(triai_store::catalog::Error::NoRelease)));
        store.observe(target(1)).unwrap();
        assert_eq!(store.init(&grant,&package("a",None),target(1),"v").unwrap(),"a");
    }
    store.observe(target(2)).unwrap();
    for (parent,expected) in [(None,"STALE_PARENT"),(Some("a"),"DUPLICATE_RELEASE")] {
        let error=store.stage(&grant,&package("a",parent),target(2),"v").err().unwrap();
        assert_eq!(error.code(),expected);
    }
    drop(store);
    let reopened=open(path);
    let reader=reopened.connect("reader".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(),Some("a"));
    let lease=reopened.pin(&reader,"a","v",expires).unwrap();
    assert_eq!(lease.revision(&reader).unwrap().target,target(1));
    assert_eq!(reopened.read(&reader,&lease).unwrap(),Package::parse(&package("a",None)).unwrap());
}

fn checked_query(package:&Package)->String {
    use sha2::{Digest,Sha256};
    use triai_core::{plan::Plan,query::BoundQuery};
    let plan=Plan::embedded().unwrap();
    let q=BoundQuery::new(&package.release,Some(package),&plan,10_000).unwrap();
    for ty in [256,257] {
        let atom=format!(r#"["atom","R17",256,256,{ty}]"#);
        assert_eq!(q.ask(&atom),Ok((package.release=="a")== (ty==256)));
    }
    format!("{:x}",Sha256::digest(serde_json::to_vec(package).unwrap()))
}

#[test]
fn generation_fence_before_and_after_same_parent_race() {
    use std::sync::Barrier;
    use triai_core::session::Grant;
    use triai_store::catalog::{Candidate,Error,commit::Prepared};

    let dir=tempfile::tempdir().unwrap();
    let path=dir.path();
    std::fs::create_dir(path.join("objects")).unwrap();
    let gates=Gates::default();
    let mut store=open_with(path,gates.clone());
    let writer=store.connect("initial".into()).unwrap();
    store.observe(target(1)).unwrap();
    store.init(&writer,&package("a",None),target(1),"v").unwrap();
    let expiry=Instant::now()+Duration::from_secs(120);
    let reader=store.connect("reader".into()).unwrap();
    let old=store.pin(&reader,"a","v",expiry).unwrap();
    let digest=checked_query(&store.read(&reader,&old).unwrap());
    let check_old=|| {
        let begin=Instant::now();
        let prior=store.read(&reader,&old).unwrap();
        assert_eq!(prior.release,"a");
        assert_eq!(old.revision(&reader).unwrap().target,target(1));
        assert_eq!(checked_query(&prior),digest);
        begin.elapsed().as_micros()
    };

    type Attempt=(Grant,Candidate<Prepared>,Duration);
    let stage=|id:&str,generation| {
        let grant=store.connect(id.into()).unwrap();
        let begin=Instant::now();
        let data=store.stage(&grant,&package(id,Some("a")),target(generation),"v").unwrap();
        (grant,data,begin.elapsed())
    };
    let publish=|(grant,data,stage_time):Attempt| {
        let id=data.package.release.clone();
        let generation=data.target.generation;
        let mut phases=Vec::new();
        let start=Instant::now();
        let result=store.publish_observed(&grant,data,|boundary|{
            phases.push((format!("{boundary:?}"),start.elapsed().as_micros()));
        });
        let end=Instant::now();
        eprintln!("{}",json!({"release":id,"parent":"a","generation":generation,
            "stage_us":stage_time.as_micros(),"commit_us":end.duration_since(start).as_micros(),
            "boundaries_us":phases,"outcome":result.as_deref().unwrap_or_else(|err|err.code())}));
        if result.is_err() {assert!(phases.is_empty(),"failure reached a write boundary");}
        if let Ok(release)=&result {assert_eq!(release,&id)}
        (result,end)
    };

    store.observe(target(2)).unwrap();
    let paused=stage("paused",2);
    let late=stage("late",2);
    let paused_gate=gates.arm("paused");
    let late_gate=gates.arm("late");
    let winner=std::thread::scope(|scope|{
        let paused_job=scope.spawn(||publish(paused));
        let late_job=scope.spawn(||publish(late));
        let resume_paused=paused_gate.recv_timeout(TIMEOUT).unwrap();
        let resume_late=late_gate.recv_timeout(TIMEOUT).unwrap();
        // Both writers passed preflight with a valid parent and generation.
        let switch=Instant::now();
        store.observe(target(3)).unwrap();
        let switch_us=switch.elapsed().as_micros();
        assert!(matches!(store.observe(target(2)),Err(Error::StaleTarget)));
        let conflict=Target{generation:3,fingerprint:"different".into()};
        assert!(matches!(store.observe(conflict),Err(Error::StaleTarget)));
        resume_paused.send(()).unwrap();
        assert!(matches!(paused_job.join().unwrap().0,Err(Error::StaleTarget)));
        assert_eq!(store.current(&reader).unwrap().as_deref(),Some("a"));

        let left=stage("b",3);
        let right=stage("c",3);
        let left_gate=gates.arm("b");
        let right_gate=gates.arm("c");
        let barrier=Barrier::new(2);
        let compete=|candidate| {
            barrier.wait();
            publish(candidate)
        };
        let (outcomes,reader_us,release)=std::thread::scope(|pair|{
            let first=pair.spawn(||compete(left));
            let second=pair.spawn(||compete(right));
            let resume_left=left_gate.recv_timeout(TIMEOUT).unwrap();
            let resume_right=right_gate.recv_timeout(TIMEOUT).unwrap();
            let reader_us=check_old();
            let release=Instant::now();
            resume_left.send(()).unwrap();
            resume_right.send(()).unwrap();
            ([first.join().unwrap(),second.join().unwrap()],reader_us,release)
        });
        let waits=outcomes.each_ref().map(|(_,end)|end.duration_since(release).as_micros());
        let [left,right]=outcomes.map(|(result,_)|result);
        let (winner,failed)=match (left,right) {
            (Ok(id),Err(e))|(Err(e),Ok(id))=>(id,e),
            other=>panic!("expected one winner: {other:?}"),
        };
        assert_eq!(failed.code(),"STALE_PARENT");
        assert_eq!(store.current(&reader).unwrap().as_deref(),Some(winner.as_str()));
        let resumed=Instant::now();
        resume_late.send(()).unwrap();
        let (late_result,end)=late_job.join().unwrap();
        assert_eq!(late_result.unwrap_err().code(),"STALE_PARENT");
        eprintln!("{}",json!({"fault":"same_parent","winner":winner,"parent":"a","generation":3,
            "switch_us":switch_us,"reader_release":"a","reader_while_paused_us":reader_us,
            "after_resume_us":{"b":waits[0],"c":waits[1],"late":end.duration_since(resumed).as_micros()}}));
        winner
    });
    assert_eq!(store.current(&reader).unwrap(),Some(winner.clone()));
    let reader_after_us=check_old();
    drop(old);
    drop(store);

    let start=Instant::now();
    let restored=open(path);
    let grant=restored.connect("reader".into()).unwrap();
    assert_eq!(restored.current(&grant).unwrap(),Some(winner.clone()));
    assert!(matches!(restored.observe(target(2)),Err(Error::StaleTarget)));
    for id in ["paused","late","b","c"] {
        if id!=winner {assert!(matches!(restored.pin(&grant,id,"v",expiry),Err(Error::NoRelease)))}
    }
    let pin=restored.pin(&grant,&winner,"v",expiry).unwrap();
    assert_eq!(pin.revision(&grant).unwrap().target,target(3));
    let latest=restored.read(&grant,&pin).unwrap();
    assert_eq!(latest.parent.as_deref(),Some("a"));
    assert_eq!(latest.release,winner);
    let head_digest=checked_query(&latest);
    let root=restored.pin(&grant,"a","v",expiry).unwrap();
    let prior=restored.read(&grant,&root).unwrap();
    assert!(prior.parent.is_none());
    assert_eq!(checked_query(&prior),digest);
    eprintln!("{}",json!({"fault":"reopened_chain","chain":["a",winner],
        "reopen_and_verify_us":start.elapsed().as_micros(),"old_reader_us":reader_after_us,
        "probe":"R17","old_sha256":digest,"head_sha256":head_digest}));
}

// Arm only after staging. A verifier runs during publish's immutable manifest
// restore, between the optimistic check and the final locked transaction.
use std::{collections::BTreeMap,sync::{Arc,Mutex,mpsc}};
const TIMEOUT:Duration=Duration::from_secs(45);
type Resume=mpsc::Sender<()>;
#[derive(Default,Clone)]
struct Gates(Arc<Mutex<BTreeMap<String,mpsc::Sender<Resume>>>>);

impl Gates {
    fn arm(&self,id:&str)->mpsc::Receiver<Resume>{
        let (notify,ready)=mpsc::channel();
        assert!(self.0.lock().unwrap().insert(id.to_owned(),notify).is_none());
        ready
    }
}

impl EvidenceVerifier for Gates {
    fn source(&self,p:&Package,s:&Source,part:&[u8])->bool{
        let gate=self.0.lock().unwrap().remove(&p.release);
        if let Some(notify)=gate {
            let (resume,wait)=mpsc::channel();
            if notify.send(resume).is_err() || wait.recv_timeout(TIMEOUT).is_err() {return false}
        }
        Fixture.source(p,s,part)
    }
    fn approval(&self,p:&Package,a:&Approval,i:&[u8],r:&[u8],d:&[u8])->bool{
        Fixture.approval(p,a,i,r,d)
    }
}

/// An existing content key can still be readable while another Windows
/// process denies the writable handle required by FlushFileBuffers. This
/// exercises the real retry path during staging, before a candidate exists.
#[cfg(windows)]
#[test]
fn windows_readable_but_write_locked_original_blocks_staging() {
    use sha2::{Digest,Sha256};
    use std::{fs,os::windows::fs::OpenOptionsExt};

    let root=tempfile::tempdir().unwrap();
    let path=root.path();
    let objects=path.join("objects");
    fs::create_dir(&objects).unwrap();
    let mut store=open(path);
    let manager=store.connect("publisher".into()).unwrap();
    store.observe(target(1)).unwrap();
    store.init(&manager,&package("a",None),target(1),"v").unwrap();
    store.observe(target(2)).unwrap();
    let original=objects.join(format!("{:x}",Sha256::digest(b"a")));
    let inventory=||fs::read_dir(&objects).unwrap().map(|e|e.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();
    let before=inventory();
    const READ_AND_DELETE:u32=1|4;
    let guard=fs::File::options().read(true).share_mode(READ_AND_DELETE).open(&original).unwrap();
    assert_eq!(fs::read(&original).unwrap(),b"a");
    let denied=fs::File::options().read(true).write(true).open(&original).unwrap_err();
    assert_eq!(denied.raw_os_error(),Some(32)); // ERROR_SHARING_VIOLATION
    let input=package("b",Some("a"));
    let error=store.stage(&manager,&input,target(2),"v").err().unwrap();
    let triai_store::catalog::Error::Storage(cause)=error else {
        panic!("expected a filesystem failure during staging");
    };
    let Some(triai_store::archive::ArchiveError::Sync(sync))=cause.downcast_ref() else {
        panic!("failed outside the retry barrier: {cause:?}");
    };
    assert_eq!(sync.raw_os_error(),Some(32));
    assert_eq!(inventory(),before);
    assert_eq!(store.current(&manager).unwrap().as_deref(),Some("a"));
    drop(store);

    // Reopening and reading an acknowledged release requires no write handle.
    let store=open(path);
    let writer=store.connect("retry".into()).unwrap();
    let expires=Instant::now()+Duration::from_secs(60);
    let prior=store.pin(&writer,"a","v",expires).unwrap();
    let saved=store.read(&writer,&prior).unwrap();
    assert_eq!(saved,Package::parse(&package("a",None)).unwrap());
    assert!(matches!(store.pin(&writer,"b","v",expires),Err(triai_store::catalog::Error::NoRelease)));
    drop(guard);
    store.observe(target(2)).unwrap();
    let retry=store.stage(&writer,&input,target(2),"v").unwrap();
    assert_eq!(store.publish(&writer,retry).unwrap(),"b");
    assert_eq!(store.read(&writer,&prior).unwrap(),saved);
    drop(store);
    let reopened=open(path);
    let reader=reopened.connect("reader".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(),Some("b"));
    let latest=reopened.pin(&reader,"b","v",expires).unwrap();
    assert_eq!(reopened.read(&reader,&latest).unwrap().parent.as_deref(),Some("a"));
    assert_eq!(fs::read(original).unwrap(),b"a");
}
