//! Offline restore from immutable packages and a separately retained patch log.
//! Run with --features native --test recovery.
#![cfg(feature = "native")]

use lbug::{Database, SystemConfig};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, time::{Duration, Instant}};
use triai_core::{
    honey,
    incremental::Patch,
    package::{Allocation, Approval, EvidenceVerifier, History, Nat, ObjectId, Package, Source},
    session::{Grant, Target},
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog, Error, commit::{Boundary, Native}},
    honey::{reads::export, verify::verify},
    incremental::Update,
    restore::{chain::{Cause, Commit, Plan}, promote::Promotion, replay::Step},
};

const BUDGET: usize = 5_000_000;

struct Offline;

impl EvidenceVerifier for Offline {
    fn source(&self, _: &Package, s: &Source, bytes: &[u8]) -> bool {
        s.4 == "fixture/1" && bytes == b"why"
    }
    fn approval(&self, _: &Package, _: &Approval, input: &[u8], response: &[u8], decision: &[u8]) -> bool {
        input == b"i" && response == b"r" && decision == b"y"
    }
}

fn rules() -> String {
    format!("{:x}", Sha256::digest(include_bytes!("../../../tools/rules/plan.json")))
}

fn target(generation: u64) -> Target {
    Target { generation, fingerprint: format!("restore-{generation}") }
}

fn expiry() -> Instant { Instant::now() + Duration::from_secs(120) }

fn open(root: &Path) -> Native<Offline> {
    let db = Database::new(root.join("index.lbug"), SystemConfig::default()
        .buffer_pool_size(128 << 20).max_db_size(1 << 34).max_num_threads(2)
        .throw_on_wal_replay_failure(true)).unwrap();
    let bytes = root.join("bytes");
    std::fs::create_dir_all(&bytes).unwrap();
    Native::open(db, Archive::open(bytes).unwrap(), Offline).unwrap()
}

fn wire(release: &str, parent: Option<&str>) -> Vec<u8> {
    let mut rows = vec![
        json!(["adopted",[257,258]]),json!(["asOf",[256,1,1]]),
        json!(["decisionObject",[257,259]]),json!(["directQuote",[260,261]]),
        json!(["docRange",[262,0,2]]),json!(["enabledIn",[256,264]]),
        json!(["envelope",[263,0,2,0,2]]),json!(["quotedAt",[263,260]]),
        json!(["rangeAtDoc",[260,262]]),json!(["reasonStatement",[263,257,258,261,1]]),
        json!(["releaseNo",[256,1]]),json!(["scopeOf",[263,264]]),
        json!(["statement",[263,257,1]]),json!(["taskInput",[257,260]]),
    ];
    if release != "c" { rows.insert(7, json!(["fullCapture",[256,257,258,260]])); }
    let origin = format!("origin-{release}");
    let sources: Vec<_> = rows.iter().map(|r| json!([r,origin,0,3,"fixture/1"])).collect();
    let last = if release == "c" {265} else {264};
    let dictionary: Vec<_> = (256..=last).map(|n| json!([n,"record",format!(r#"["{n}"]"#)])).collect();
    let ids: Vec<_> = (0..=4).chain(256..=last).collect();
    serde_json::to_vec(&json!({
        "schema":"triai/1", "release":release, "parent":parent, "ids":ids,
        "rows":rows, "dictionary":dictionary, "sources":sources,
        "objects":[[origin,"d2h5"],["in","aQ=="],["response","cg=="],["decision","eQ=="]],
        "approvals":[[257,"in","response","decision"]]
    })).unwrap()
}

struct Frozen {
    record: Commit,
    package: Package,
    allocation: Allocation,
    patch: Patch,
}

impl Frozen {
    fn step(&self) -> Step {
        Step {
            frozen: self.package.clone(),
            allocation: self.allocation.clone(),
            patch: Patch { ids: self.patch.ids.clone(), remove: self.patch.remove.clone(), insert: self.patch.insert.clone() },
        }
    }
}

fn prefix() -> History {
    let mut h = History::default();
    h.accept(&wire("a", None)).unwrap();
    h
}

async fn backup(archive: &Archive) -> Vec<Frozen> {
    let source = tempfile::tempdir().unwrap();
    let mut db = open(source.path());
    let grant = db.connect("backup".into()).unwrap();
    let mut history = History::default();
    let mut result = Vec::new();
    for (generation, id, parent) in [(1,"a",None), (2,"b",Some("a")), (3,"c",Some("b"))] {
        let input = wire(id, parent);
        let target = target(generation);
        db.observe(target.clone()).unwrap();
        let patch = if let Some(prev) = parent {
            let lease = db.pin(&grant, prev, &rules(), expiry()).unwrap();
            let plan = Update { parent: &lease, history: &history, verifier: &Offline, rules: &rules(), target, force_full: false }
                .stage(&db, &grant, &input).unwrap().commit(&mut db, &grant).unwrap();
            if id == "b" {
                assert!(plan.patch().insert.is_empty() && plan.patch().remove.is_empty());
                assert!(!plan.contributions().withdrawn.is_empty());
            }
            let p = plan.patch();
            Patch { ids:p.ids.clone(), remove:p.remove.clone(), insert:p.insert.clone() }
        } else {
            db.init(&grant, &input, target, &rules()).unwrap();
            let p = Package::parse(&input).unwrap();
            Patch { ids:p.ids, remove:vec![], insert:p.rows }
        };
        let expected = history.accept_verified(&input, &Offline).unwrap();
        let lease = db.pin(&grant, id, &rules(), expiry()).unwrap();
        let package = db.read(&grant, &lease).unwrap();
        assert_eq!(package, expected);
        let mut objects = BTreeMap::new();
        for (key, bytes) in &package.objects {
            objects.insert(key.clone(), archive.put(bytes).await.unwrap());
        }
        let record = Commit { release:id.into(), rules:rules(), package:archive.put(&input).await.unwrap(), objects };
        result.push(Frozen { record, package, allocation:history.allocations().last().unwrap().clone(), patch });
    }
    drop(db);
    // Only the exported bytes and log remain. All original database and
    // derived state are gone before the first recovery attempt.
    source.close().unwrap();
    result
}

async fn prepare(store: &Native<Offline>, grant: &Grant, backup: &Archive, frozen: &[Frozen]) -> Promotion {
    let plan = Plan::build(backup, prefix(), &frozen[1].record,
        std::slice::from_ref(&frozen[2].record), &rules(), "c").await.unwrap();
    Promotion::prepare(store, grant, target(2), &rules(), plan, frozen[1..].iter().map(Frozen::step)).unwrap()
}

fn initial(root: &Path) -> (Native<Offline>, Grant) {
    let mut db = open(root);
    let grant = db.connect("restore".into()).unwrap();
    db.observe(target(1)).unwrap();
    db.init(&grant, &wire("a", None), target(1), &rules()).unwrap();
    db.observe(target(2)).unwrap();
    (db, grant)
}

fn verify_all(store: &Native<Offline>, grant: &Grant, versions: &[Frozen]) {
    for frozen in versions {
        verify_version(store, grant, &frozen.package);
    }
}

fn verify_version(store: &Native<Offline>, grant: &Grant, package: &Package) -> BTreeMap<&'static str, String> {
    let snapshot = store.snapshot(grant, &package.release, &rules(), expiry()).unwrap();
    assert_eq!(snapshot.package(grant).unwrap(), package);
    let mut digests = BTreeMap::new();
    for (rule, args) in [
        ("R62", vec![256,259,257,258,261,260]),
        ("R65", vec![256,257,258,260,0]),
    ] {
        let args: Vec<_> = args.into_iter().map(Nat::from).collect();
        let proof = export(&snapshot, grant, rule, &args, BUDGET).unwrap();
        let reference = honey::explain(package, rule, &args, BUDGET).unwrap();
        let encoded = proof.encode().unwrap();
        assert_eq!(encoded, reference.encode().unwrap());
        let expected = rule == "R62" || package.release != "c";
        assert_eq!(proof.replay(BUDGET).unwrap(), expected);
        assert_eq!(verify(&snapshot, grant, rule, &args, &encoded, BUDGET).unwrap(), expected);
        if rule == "R62" { assert_eq!(proof.projection().quotes, vec![Nat::from(263)]); }
        if expected {
            let table = if rule == "R62" { "quotedAt" } else { "fullCapture" };
            let source = proof.projection().sources.iter().find(|s| s.0.0 == table).unwrap();
            assert_eq!(source.1, ObjectId::Name(format!("origin-{}", package.release)));
        }
        digests.insert(rule, format!("{:x}", Sha256::digest(&encoded)));
    }
    digests
}

#[tokio::test]
async fn publication_switch_collects_reader_honey_only_after_last_exit() {
    use triai_store::catalog::collect::Owner;

    let dir = tempfile::tempdir().unwrap();
    let (store, writer) = initial(dir.path());
    let archive = Archive::open(dir.path().join("bytes")).unwrap();
    let gc = store.collector();
    let args = [256, 259, 257, 258, 261, 260].map(Nat::from);
    let first = store.connect("first".into()).unwrap();
    let old = store.snapshot(&first, "a", &rules(), expiry()).unwrap();
    let proof = export(&old, &first, "R62", &args, BUDGET).unwrap();
    let bytes = proof.encode().unwrap();
    // The replay prefix remains authoritative. Only the exported proof is a
    // disposable archive object, and both readers must finish with it first.
    let building = gc.building().unwrap();
    let cached = archive.put(&bytes).await.unwrap();
    let first_pin = gc.pin(Owner::Reader, [&cached]).unwrap();
    drop(building);
    let candidate = store.stage(&writer, &wire("b", Some("a")), target(2), &rules()).unwrap();
    assert!(gc.sweep(gc.scan().unwrap()).unwrap().is_empty());
    let delayed = gc.scan().unwrap();
    let second = store.connect("second".into()).unwrap();
    let other = store.snapshot(&second, "a", &rules(), expiry()).unwrap();
    let last_pin = gc.pin(Owner::Reader, [&cached]).unwrap();
    assert_eq!(store.publish(&writer, candidate).unwrap(), "b");
    assert!(matches!(gc.sweep(delayed), Err(Error::StaleTarget)));
    assert!(gc.sweep(gc.scan().unwrap()).unwrap().is_empty());
    let current = store.snapshot(&writer, "b", &rules(), expiry()).unwrap();
    let read = archive.read(&cached).await.unwrap();
    assert!(verify(&old, &first, "R62", &args, &read, BUDGET).unwrap());
    assert!(verify(&current, &writer, "R62", &args, &read, BUDGET).is_err());
    drop((old, first_pin, first));
    assert!(gc.sweep(gc.scan().unwrap()).unwrap().is_empty());
    let read = archive.read(&cached).await.unwrap();
    assert!(verify(&other, &second, "R62", &args, &read, BUDGET).unwrap());
    assert_eq!(store.read(&second, other.lease()).unwrap().release, "a");
    drop((other, last_pin, second));
    let removed = gc.sweep(gc.scan().unwrap()).unwrap();
    assert_eq!(removed, vec![cached.key.clone()]);
    assert!(!dir.path().join("bytes").join(cached.key.as_str()).try_exists().unwrap());
    assert_eq!(store.read(&writer, current.lease()).unwrap().release, "b");
    drop((current, writer, store));
    let reopened = open(dir.path());
    let reader = reopened.connect("replay".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(), Some("b"));
    let base = reopened.snapshot(&reader, "a", &rules(), expiry()).unwrap();
    assert_eq!(export(&base, &reader, "R62", &args, BUDGET).unwrap().encode().unwrap(), bytes);
    eprintln!("{}", json!({"parent":"a","head":"b","rule":"R62",
        "readers_before_collection":2,"removed_after_last_exit":removed[0].as_str()}));
}

#[tokio::test]
async fn atomic_suffix_old_lease_and_restart() {
    let backup_dir = tempfile::tempdir().unwrap();
    let archive = Archive::open(backup_dir.path()).unwrap();
    let frozen = backup(&archive).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, grant) = initial(dir.path());
    let old = store.pin(&grant, "a", &rules(), expiry()).unwrap();
    for fail in [Boundary::Partition, Boundary::Release, Boundary::Head] {
        let mut counts = 0;
        let result = prepare(&store, &grant, &archive, &frozen).await.publish_observed(&store, &grant, |at| {
            if at == fail {
                counts += 1;
                if at == Boundary::Head || counts == 2 { return Err(Error::ReplayMismatch); }
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err().code(), "REPLAY_MISMATCH");
        assert_eq!(store.current(&grant).unwrap().as_deref(), Some("a"));
        for id in ["b","c"] { assert!(matches!(store.pin(&grant, id, &rules(), expiry()), Err(Error::NoRelease))); }
        let gc = store.collector();
        assert!(!gc.sweep(gc.scan().unwrap()).unwrap().is_empty());
        assert_eq!(store.read(&grant, &old).unwrap(), frozen[0].package);
    }
    let retained = prepare(&store, &grant, &archive, &frozen).await;
    assert_eq!(retained.publish(&store, &grant).unwrap(), "c");
    assert_eq!(store.read(&grant, &old).unwrap(), frozen[0].package);
    verify_all(&store, &grant, &frozen);
    drop(store);
    let reopened = open(dir.path());
    let reader = reopened.connect("reader".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(), Some("c"));
    verify_all(&reopened, &reader, &frozen);
}

#[tokio::test]
async fn concurrent_publication_and_corrupt_backup_cannot_replace_head() {
    let data = tempfile::tempdir().unwrap();
    let archive = Archive::open(data.path()).unwrap();
    let frozen = backup(&archive).await;
    let dir = tempfile::tempdir().unwrap();
    let (store, grant) = initial(dir.path());
    let wrong = prepare(&store, &grant, &archive, &frozen).await;
    let other = tempfile::tempdir().unwrap();
    let (foreign, foreign_grant) = initial(other.path());
    assert_eq!(wrong.publish(&foreign, &foreign_grant).unwrap_err().code(), "ACCESS_DENIED");
    let superseded = prepare(&store, &grant, &archive, &frozen).await;
    let winner = store.stage(&grant, &wire("rival",Some("a")), target(2), &rules()).unwrap();
    let prior = &frozen[0].package;
    let live = winner.package.clone();
    assert_eq!(prior.ids, live.ids);
    assert_eq!(prior.rows, live.rows);
    assert_eq!(prior.approvals, live.approvals);
    assert_ne!(prior.sources, live.sources);
    store.publish(&grant, winner).unwrap();
    assert_eq!(superseded.publish(&store, &grant).unwrap_err().code(), "STALE_PARENT");
    let before = [prior, &live].map(|package| verify_version(&store, &grant, package));
    assert_ne!(before[0]["R62"], before[1]["R62"]);
    assert_ne!(before[0]["R65"], before[1]["R65"]);
    let middle = &frozen[1].record;
    let path = data.path().join(middle.package.key.as_str());
    let original = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"broken").unwrap();
    let next = std::slice::from_ref(&frozen[2].record);
    let error = Plan::build(&archive, prefix(), middle, next, &rules(), "c").await.unwrap_err();
    assert_eq!((error.position,error.cause), (0,Cause::PackageObject));
    assert_eq!(store.current(&grant).unwrap().as_deref(), Some("rival"));
    std::fs::write(&path, original).unwrap();
    let key = ObjectId::Name("decision".into());
    std::fs::remove_file(data.path().join(middle.objects[&key].key.as_str())).unwrap();
    let error = Plan::build(&archive, prefix(), middle, next, &rules(), "c").await.unwrap_err();
    assert_eq!((error.position,error.cause), (0,Cause::Object(key)));
    assert_eq!(store.current(&grant).unwrap().as_deref(), Some("rival"));

    // No backup, previous connection, or in-memory index can supply the
    // retained answer. Verify both source identities against the reopened DB.
    drop((grant, store, archive));
    data.close().unwrap();
    let reopened = open(dir.path());
    let reader = reopened.connect("retained".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(), Some("rival"));
    for id in ["b", "c"] {
        assert!(matches!(reopened.pin(&reader, id, &rules(), expiry()), Err(Error::NoRelease)));
    }
    for (expected, original) in [prior, &live].into_iter().zip(before) {
        let release = &expected.release;
        let digests = verify_version(&reopened, &reader, expected);
        assert_eq!(digests, original);
        eprintln!("{}", json!({"retained_head":"rival", "release":release,
            "source":format!("origin-{release}"), "quote":263, "R65_state":0,
            "honey_sha256":digests}));
    }
}

#[tokio::test]
async fn empty_workspace_uses_only_verified_pinned_inputs() {
    let external = tempfile::tempdir().unwrap();
    let archive = Archive::open(external.path()).unwrap();
    let frozen = backup(&archive).await;
    let log: Vec<_> = frozen.iter().map(|item| item.record.clone()).collect();
    let root = tempfile::tempdir().unwrap();
    let db = open(root.path());
    let grant = db.connect("recover".into()).unwrap();
    db.observe(target(1)).unwrap();
    let plan = Plan::build(&archive, History::default(), &log[0], &log[1..], &rules(), "c").await.unwrap();
    let mut altered: Vec<_> = frozen.iter().map(Frozen::step).collect();
    altered[1].frozen.sources.clear();
    let error = Promotion::prepare(&db, &grant, target(1), &rules(), plan, altered).err().unwrap();
    assert_eq!(error.code(), "REPLAY_MISMATCH");
    assert_eq!(db.current(&grant).unwrap(), None);
    let plan = Plan::build(&archive, History::default(), &log[0], &log[1..], &rules(), "c").await.unwrap();
    let stale = Promotion::prepare(&db, &grant, target(1), &rules(), plan, frozen.iter().map(Frozen::step)).unwrap();
    db.observe(target(2)).unwrap();
    assert_eq!(stale.publish(&db, &grant).unwrap_err().code(), "STALE_TARGET");
    assert_eq!(db.current(&grant).unwrap(), None);
    let plan = Plan::build(&archive, History::default(), &log[0], &log[1..], &rules(), "c").await.unwrap();
    let ready = Promotion::prepare(&db, &grant, target(2), &rules(), plan, frozen.iter().map(Frozen::step)).unwrap();
    drop(archive);
    external.close().unwrap();
    assert_eq!(ready.publish(&db, &grant).unwrap(), "c");
    verify_all(&db, &grant, &frozen);
}

// Run the real publication loop in a separate process. The parent terminates
// it while the transaction is still in progress, bypassing rollback and Drop.
async fn parked_recovery(root: &Path, stop: &str) {
    let archive = Archive::open(root.join("external")).unwrap();
    let frozen = backup(&archive).await;
    let store = open(root);
    let grant = store.connect("recovery".into()).unwrap();
    store.observe(target(2)).unwrap();
    let ready = prepare(&store, &grant, &archive, &frozen).await;
    let park = |name: &str| {
        if name == stop {
            std::fs::write(root.join("ready"), name).unwrap();
            loop { std::thread::park(); }
        }
    };
    let mut release = 0;
    let head = ready.publish_observed(&store, &grant, |point| {
        if point == Boundary::Partition { release += 1; }
        park(&format!("{point:?}-{release}"));
        Ok(())
    }).unwrap();
    assert_eq!(head, "c");
    park("Committed");
    panic!("unreached checkpoint: {stop}");
}

fn interrupt_at(root: &Path, checkpoint: &str) {
    use std::process::{Command, Stdio};
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact","killed_suffix_recovery","--nocapture"])
        .env("TRIAI_RECOVERY_CHILD", root)
        .env("TRIAI_RECOVERY_CHECKPOINT", checkpoint)
        .stdin(Stdio::null()).spawn().unwrap();
    let start = Instant::now();
    while std::fs::read_to_string(root.join("ready")).ok().as_deref() != Some(checkpoint) {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("recovery exited before {checkpoint}: {status}");
        }
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("recovery stalled before {checkpoint}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
}

fn check_physical_partitions(root: &Path, committed: bool) {
    use lbug::{Connection, Value};
    let db = Database::new(root.join("index.lbug"), SystemConfig::default()
        .buffer_pool_size(128 << 20).max_db_size(1 << 34).max_num_threads(2)
        .throw_on_wal_replay_failure(true)).unwrap();
    let c = Connection::new(&db).unwrap();
    let expected = if committed { vec!["a","b","c"] } else { vec!["a"] };
    for table in ["CatalogHead","ReleaseRecord","IdentityFrame","Contributions","Fact","Keyed"] {
        let query = format!("MATCH (n:{table}) RETURN n.rev");
        let mut ids = Vec::new();
        for row in c.query(&query).unwrap() {
            let row = row.unwrap();
            let [Value::String(id)] = row.as_slice() else { panic!("malformed {table}") };
            ids.push(id.clone());
        }
        if table == "CatalogHead" {
            assert_eq!(ids, [if committed { "c" } else { "a" }]);
        } else {
            ids.sort();
            if matches!(table, "Fact" | "Keyed") { ids.dedup(); }
            assert_eq!(ids, expected, "{table} exposes a partial publication");
        }
    }
}

#[tokio::test]
async fn killed_suffix_recovery() {
    if let Some(root) = std::env::var_os("TRIAI_RECOVERY_CHILD") {
        let stop = std::env::var("TRIAI_RECOVERY_CHECKPOINT").unwrap();
        return parked_recovery(Path::new(&root), &stop).await;
    }
    let reference = tempfile::tempdir().unwrap();
    let source = Archive::open(reference.path()).unwrap();
    let frozen = backup(&source).await;
    for point in ["Partition-1","Release-1","Partition-2","Release-2","Head-2","Committed"] {
        let root = tempfile::tempdir().unwrap();
        let external = root.path().join("external");
        std::fs::create_dir(&external).unwrap();
        drop(initial(root.path()));
        interrupt_at(root.path(), point);
        // Rename the child's backup away before opening the database. No
        // successful read may depend on paths in that backup directory.
        std::fs::rename(external, root.path().join("detached")).unwrap();
        let committed = point == "Committed";
        check_physical_partitions(root.path(), committed);
        let db = open(root.path());
        let grant = db.connect("reader".into()).unwrap();
        let visible = if committed { "c" } else { "a" };
        assert_eq!(db.current(&grant).unwrap().as_deref(), Some(visible), "{point}");
        let gc = db.collector();
        let discarded = gc.sweep(gc.scan().unwrap()).unwrap();
        eprintln!("{}", json!({"checkpoint":point,"head":visible,"discarded":discarded.len()}));
        if committed {
            assert!(discarded.is_empty());
        } else {
            assert!(!discarded.is_empty());
            verify_all(&db, &grant, &frozen[..1]);
            for id in ["b","c"] {
                assert!(matches!(db.pin(&grant,id,&rules(),expiry()),Err(Error::NoRelease)));
            }
            // Reusing the same keys also checks the physical unique indexes.
            db.observe(target(2)).unwrap();
            let retry = prepare(&db, &grant, &source, &frozen).await;
            assert_eq!(retry.publish(&db, &grant).unwrap(), "c");
        }
        drop(db);
        let reopened = open(root.path());
        let grant = reopened.connect("reader".into()).unwrap();
        assert_eq!(reopened.current(&grant).unwrap().as_deref(), Some("c"));
        verify_all(&reopened, &grant, &frozen);
    }
}
