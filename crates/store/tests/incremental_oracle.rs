//! Run with --features native --test incremental_oracle. Both cache paths
//! receive the same accepted package, independent of the physical query reader.
#![cfg(feature = "native")]

use lbug::{Database, SystemConfig};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::atomic::Ordering, time::{Duration, Instant}};
use triai_core::{
    incremental::{CommitPlan, Patch, Projection, reuse::{Complete, Request, ReuseStats}},
    package::{Approval, EvidenceVerifier, History, Nat, Package, Row, Source},
    session::{QueryKey, Target},
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog, Error, commit::Native},
    honey::verify::verify,
    incremental::Update,
};

const BUDGET: usize = 5_000_000;

struct Trusted;
impl EvidenceVerifier for Trusted {
    fn source(&self, _: &Package, s: &Source, bytes: &[u8]) -> bool {
        s.4 == "extract/1" && bytes == b"a"
    }
    fn approval(&self, p: &Package, _: &Approval, i: &[u8], r: &[u8], d: &[u8]) -> bool {
        let rejected = p.rows.iter().any(|row| row.0 == "rejected");
        i == b"i" && r == b"r" && d == if rejected { b"n" } else { b"y" }
    }
}

fn open(dir: &Path) -> Native<Trusted> {
    let db = Database::new(dir.join("history.lbug"), SystemConfig::default()
        .buffer_pool_size(128 << 20).max_db_size(1 << 34).max_num_threads(2)
        .throw_on_wal_replay_failure(true)).unwrap();
    Native::open(db, Archive::open(dir.join("bytes")).unwrap(), Trusted).unwrap()
}

fn wire(step: u64) -> Vec<u8> {
    let release = format!("r{step}");
    let parent = step.checked_sub(1).map(|n| format!("r{n}"));
    let object = format!("origin-{step}");
    let mut rows: Vec<Row> = Vec::new();
    let mut add = |table: &str, args: &[u64]| {
        rows.push((table.into(), args.iter().copied().map(Nat::from).collect()));
    };
    add("treeOf", &[258, 259]);
    if step >= 1 {
        add("refAt", &[256, if step < 2 { 257 } else { 260 }, 261, 258]);
    }
    add("candidateAt", &[256, 257, 258, 259]);
    add("taskInput", &[260, 257]);
    if step != 5 { add("candidateItem", &[260, 259, 258]); }
    add(if step >= 3 { "rejected" } else { "published" }, &[256, 259]);
    if step < 4 { add("fullCapture", &[256, 257, 258, 259]); }
    rows.sort_unstable();
    let sources: Vec<_> = rows.iter().map(|r| json!([r, object, 0, 1, "extract/1"])).collect();
    let dictionary: Vec<_> = (256..=261).map(|id| json!([id,"fixture",format!(r#"["{id}"]"#)])).collect();
    let (decision, bytes) = if step >= 3 { ("withdraw", "bg==") } else { ("publish", "eQ==") };
    serde_json::to_vec(&json!({
        "schema":"triai/1","release":release,"parent":parent,
        "ids":[0,1,2,3,4,256,257,258,259,260,261],"dictionary":dictionary,"rows":rows,
        "objects":[[object,"YQ=="],["input","aQ=="],["response","cg=="],[decision,bytes]],
        "sources":sources,"approvals":[[260,"input","response",decision]]
    })).unwrap()
}

fn atom(rule: &str, args: &[u64]) -> Row {
    (rule.into(), args.iter().copied().map(Nat::from).collect())
}

fn key(row: &Row) -> QueryKey {
    QueryKey { canonical: serde_json::to_string(row).unwrap(), index_generation: 1 }
}

fn expiry() -> Instant { Instant::now() + Duration::from_secs(180) }
fn target(generation: u64) -> Target { Target { generation, fingerprint: format!("inputs-{generation}") } }

#[test]
fn first_hit_rename_withdrawal_negation_and_invalid_removal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("bytes")).unwrap();
    let mut store = open(dir.path());
    let rules = format!("{:x}", Sha256::digest(include_bytes!("../../../tools/rules/plan.json")));
    let grant = store.connect("oracle".into()).unwrap();
    let mut history = History::default();
    let mut parent = history.accept_verified(&wire(0), &Trusted).unwrap();
    store.observe(target(0)).unwrap();
    store.init(&grant, &wire(0), target(0), &rules).unwrap();
    let atoms = [
        atom("R01", &[256,261,258]),
        atom("R68", &[256,259,258]),
        atom("R65", &[256,257,258,259,0]),
        atom("R03", &[258,1,259]),
    ];
    let initial = || atoms.iter().map(|row| Complete::compute(&grant, key(row), &parent, &row.0, &row.1, BUDGET).unwrap()).collect::<Vec<_>>();
    let mut cached = initial();
    let mut forced = initial();
    assert_eq!(cached.iter().map(|item| item.evidence().projection().member).collect::<Vec<_>>(), [false, false, true, true]);
    let hits = ReuseStats::default();
    let full = ReuseStats::default();
    let mut accepted = vec![parent.clone()];
    for step in 1..=5 {
        let bytes = wire(step);
        // The test harness retains this exact prefix on first failure.
        eprintln!("step={step} input={}", std::str::from_utf8(&bytes).unwrap());
        let lease = store.pin(&grant, &parent.release, &rules, expiry()).unwrap();
        store.observe(target(step)).unwrap();
        let pending = Update {
            parent: &lease, history: &history, verifier: &Trusted, rules: &rules,
            target: target(step), force_full: false,
        }.stage(&store, &grant, &bytes);
        if step == 5 {
            assert!(matches!(pending, Err(Error::Package(triai_core::package::Error::BadPackage))));
            assert_eq!(store.current(&grant).unwrap(), Some(parent.release.clone()));
            assert_eq!(store.read(&grant, &lease).unwrap(), parent);
            assert_eq!(history.head(), Some("r4"));
            assert!(matches!(store.pin(&grant, "r5", &rules, expiry()), Err(Error::NoRelease)));
            break;
        }
        let no_cache = CommitPlan::prepare(&history, &parent, &bytes, (&rules, &rules), true, &Trusted).unwrap();
        let plan = pending.unwrap().commit(&mut store, &grant).unwrap();
        let next = history.accept_verified(&bytes, &Trusted).unwrap();
        let patch = plan.patch();
        let (applied, _) = Projection::new(parent.ids.clone(), parent.rows.clone()).unwrap()
            .apply(Patch { ids: patch.ids.clone(), remove: patch.remove.clone(), insert: patch.insert.clone() }).unwrap();
        assert_eq!(applied.rows(), next.rows);
        assert_eq!(applied.ids(), next.ids);
        assert_eq!(plan.candidate(), &next);
        assert_eq!(store.current(&grant).unwrap().as_deref(), history.head());
        assert_eq!(store.read(&grant, &lease).unwrap(), parent);
        let snapshot = store.snapshot(&grant, &next.release, &rules, expiry()).unwrap();
        assert_eq!(snapshot.package(&grant).unwrap(), &next);
        let reader = store.reader(&grant, &next.release, &rules, expiry()).unwrap();
        let physical = reader.batch(&atoms, BUDGET).unwrap();
        let expected = [step >= 1, step >= 3, step < 4, true];
        assert_eq!(physical.len(), atoms.len());
        for (i, row) in atoms.iter().enumerate() {
            let request = || Request { grant: &grant, context: key(row), rule: &row.0, args: &row.1, budget: BUDGET };
            cached[i] = cached[i].refresh(&plan, request(), &hits).unwrap();
            forced[i] = forced[i].refresh(&no_cache, request(), &full).unwrap();
            let proof = cached[i].evidence();
            assert_eq!(proof.projection(), forced[i].evidence().projection());
            assert_eq!(proof.projection().member, physical[i].member);
            assert_eq!(physical[i].member, expected[i]);
            assert_eq!(physical[i].release, next.release);
            assert_eq!(proof.projection().release, next.release);
            assert_eq!(verify(&snapshot, &grant, &row.0, &row.1, &proof.encode().unwrap(), BUDGET).unwrap(), expected[i]);
            if row.0 == "R03" {
                assert!(!proof.projection().sources.is_empty());
                assert!(proof.projection().sources.iter().all(|source| source.1 == triai_core::package::ObjectId::Name(format!("origin-{step}"))));
            }
        }
        parent = next;
        accepted.push(parent.clone());
    }
    assert!(hits.refreshed.load(Ordering::Relaxed) > 0);
    assert!(hits.recomputed.load(Ordering::Relaxed) > 0);
    assert_eq!(full.refreshed.load(Ordering::Relaxed), 0);
    assert_eq!(full.recomputed.load(Ordering::Relaxed), 16);
    drop(store);
    let reopened = open(dir.path());
    let reader = reopened.connect("reader".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(), Some("r4"));
    for expected in accepted {
        let lease = reopened.pin(&reader, &expected.release, &rules, expiry()).unwrap();
        assert_eq!(reopened.read(&reader, &lease).unwrap(), expected);
    }
}
