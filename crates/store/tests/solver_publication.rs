//! One publication changes a return edge and withdraws a Horn seed. Exercise
//! the native reader, transaction, cache and replay against the same releases.
#![cfg(feature = "native")]

use lbug::{Database, SystemConfig};
use sha2::{Digest, Sha256};
use std::{path::Path, time::{Duration, Instant}};
use triai_core::{
    incremental::reuse::{Complete, Request, ReuseStats},
    interpreter::{EvalError, Evaluator},
    package::{Approval, EvidenceVerifier, History, Nat, ObjectId, Package, Row, Source},
    plan::Plan,
    session::{QueryKey, Target},
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog, Error, commit::{Native, query}},
    honey::verify::verify,
    incremental::Update,
};

const BUDGET: usize = 10_000_000;
struct Report;
impl EvidenceVerifier for Report {
    fn source(&self, package: &Package, source: &Source, excerpt: &[u8]) -> bool {
        source.4 == "report/1" && excerpt == serde_json::to_vec(&package.rows).unwrap()
    }
    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}
fn open(path: &Path) -> Native<Report> {
    let db = Database::new(path.join("solver.lbug"), SystemConfig::default()
        .buffer_pool_size(128 << 20).max_db_size(1 << 34).max_num_threads(2)
        .throw_on_wal_replay_failure(true)).unwrap();
    Native::open(db, Archive::open(path.join("bytes")).unwrap(), Report).unwrap()
}
fn row<const N: usize>(name: &str, xs: [u64; N]) -> Row {
    (name.into(), xs.map(Nat::from).to_vec())
}
fn package(old: bool) -> Package {
    let mut rows = vec![
        row("targetUnit",[256,256]), row("memberOf",[256,256]),
        row("buildPath",[256,256,256]), row("validTarget",[256]),
        row("fileIn",[256,256,256,256]), row("byteSize",[256,1]),
        row("rangeAt",[257,256,0,1]), row("rangeAt",[258,256,0,1]),
        row("rangeAt",[259,256,0,1]), row("tokenRole",[257,3]),
        row("enclosing",[257,256]), row("calleeName",[257,258]),
        row("lexical",[258,256,1]), row("lexical",[259,256,0]),
        row("spelling",[258,257,256]), row("spelling",[259,257,256]),
        row("completeScope",[256,258]), row("staticMethod",[259]),
        row("childAt",[257,0,260]), row("syntaxChild",[257,4,260]),
        // Enter 260 -> 256, evaluate the expression 256 -> 259, return to 261.
        row("formalAt",[259,0,256]), row("outputOf",[259,259]),
        row("tokenRole",[259,2]), row("pureRole",[2]), row("operandAt",[259,256]),
        row("inputOf",[256,260]), row("outputOf",[256,261]),
        // A second caller keeps a live return even after site 257 loses its slot.
        row("rangeAt",[262,256,0,1]), row("tokenRole",[262,3]),
        row("enclosing",[262,257]), row("calleeName",[262,258]),
        row("childAt",[262,0,263]), row("syntaxChild",[262,4,263]),
        row("returnSlot",[262,264]), row("inputOf",[257,263]), row("outputOf",[257,264]),
        // The positive witness expires at knowledge time 1. The negative
        // witness remains valid. A cycle cannot keep itself alive.
        row("asOf",[256,0,u64::from(!old)]), row("enabledIn",[256,256]),
        row("scopeOf",[256,256]), row("scopeOf",[257,256]),
        row("envelope",[256,0,2,0,1]), row("envelope",[257,0,2,0,2]),
        row("statement",[256,257,1]), row("statement",[257,259,0]),
        row("ruleHead",[256,258,258]), row("premise",[256,258,257]),
        row("ruleHead",[256,259,259]), row("premise",[256,259,258]),
        row("ruleHead",[256,257,257]), row("premise",[256,257,259]),
    ];
    if old { rows.push(row("returnSlot",[257,261])); }
    rows.sort_unstable();
    let release = if old { "a" } else { "b" };
    let origin = ObjectId::Name(format!("report-{release}"));
    let data = serde_json::to_vec(&rows).unwrap();
    let hi = Nat::from(data.len() as u64);
    Package {
        schema: "triai/1".into(), release: release.into(), parent: (!old).then(|| "a".into()),
        ids: (0..=4).chain(256..=264).map(Nat::from).collect(),
        dictionary: (256..=264).map(|id| (Nat::from(id),"fixture".into(),format!("[\"{id}\"]"))).collect(),
        objects: vec![(ObjectId::Number(256.into()), vec![b'x']), (origin.clone(), data)],
        sources: rows.iter().map(|r| (r.clone(), origin.clone(), 0.into(), hi.clone(), "report/1".into())).collect(),
        rows, approvals: vec![],
    }
}
fn expiry() -> Instant { Instant::now() + Duration::from_secs(300) }
fn target(generation: u64) -> Target { Target { generation, fingerprint: format!("target-{generation}") } }
fn key(atom: &Row) -> QueryKey {
    QueryKey { canonical: serde_json::to_string(atom).unwrap(), index_generation: 1 }
}
fn queries(old: bool) -> [(Row,bool); 14] {
    [
        (row("R26",[256,257,260,259,256]),true),
        (row("R27",[256,256,260,261]),old),
        (row("R27",[256,257,263,264]),true),
        (row("R28",[256,0,260,264]),false),
        (row("R28",[256,0,260,261]),old),
        (row("R28",[256,2,260,261]),false),
        (row("R28",[256,1,261,260]),old),
        (row("R28",[256,0,260,256]),false),
        (row("R28",[256,0,256,259]),true),
        (row("R28",[257,0,260,261]),false),
        (row("R45",[256,259,259]),old),
        (row("R46",[256,259,2]),true),
        (row("R47",[256,259]),old),
        (row("R78",[256,259]),old),
    ]
}
#[test]
fn failed_then_retried_update_replays_balanced_and_horn_answers() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = dir.path().join("bytes");
    std::fs::create_dir(&bytes).unwrap();
    let mut store = open(dir.path());
    let rules = format!("{:x}", Sha256::digest(include_bytes!("../../../tools/rules/plan.json")));
    let grant = store.connect("publisher".into()).unwrap();
    let mut history = History::default();
    let base = serde_json::to_vec(&package(true)).unwrap();
    let before = history.accept_verified(&base, &Report).unwrap();
    store.observe(target(0)).unwrap();
    store.init(&grant,&base,target(0),&rules).unwrap();
    let lease = store.pin(&grant,"a",&rules,expiry()).unwrap();
    let cached = queries(true).map(|(atom, expected)| {
        let slot = Complete::compute(&grant,key(&atom),&before,&atom.0,&atom.1,BUDGET).unwrap();
        assert_eq!(slot.evidence().projection().member,expected);
        slot
    });
    let after = package(false);
    let wire = serde_json::to_vec(&after).unwrap();
    store.observe(target(1)).unwrap();
    let update = || Update { parent: &lease, history: &history, verifier: &Report,
        rules: &rules, target: target(1), force_full: false };
    let failed = update().stage(&store,&grant,&wire).unwrap();
    // Remove only the unpublished report in this private temporary archive.
    let path = bytes.join(format!("{:x}",Sha256::digest(&after.objects[1].1)));
    assert_eq!(std::fs::read(&path).unwrap(),after.objects[1].1);
    std::fs::remove_file(path).unwrap();
    assert!(failed.commit(&mut store,&grant).is_err());
    assert_eq!(store.current(&grant).unwrap().as_deref(),Some("a"));
    assert_eq!(store.read(&grant,&lease).unwrap(),before);
    assert!(matches!(store.pin(&grant,"b",&rules,expiry()),Err(Error::NoRelease)));

    let retry = update().stage(&store,&grant,&wire).unwrap();
    let stale = update().stage(&store,&grant,&wire).unwrap();
    let committed = retry.commit(&mut store,&grant).unwrap();
    assert!(matches!(stale.commit(&mut store,&grant),Err(Error::Package(triai_core::package::Error::StaleParent))));
    assert_eq!(store.read(&grant,&lease).unwrap(),before);
    let snapshot = store.snapshot(&grant,"b",&rules,expiry()).unwrap();
    let actual = snapshot.package(&grant).unwrap();
    assert_eq!(actual,&after);
    let stats = ReuseStats::default();
    for (slot,(atom,expected)) in cached.iter().zip(queries(false)) {
        let request = Request { grant:&grant,context:key(&atom),rule:&atom.0,args:&atom.1,budget:BUDGET };
        let refreshed = slot.refresh(&committed,request,&stats).unwrap();
        let proof = refreshed.evidence();
        assert_eq!(proof.projection().member,expected);
        assert_eq!(proof.projection().release,"b");
        assert_eq!(verify(&snapshot,&grant,&atom.0,&atom.1,&proof.encode().unwrap(),BUDGET).unwrap(),expected);
        assert!(verify(&snapshot,&grant,&atom.0,&atom.1,&slot.evidence().encode().unwrap(),BUDGET).is_err());
    }
    let plan = Plan::embedded().unwrap();
    let a = Evaluator::new(&plan,&before.ids,&before.rows,BUDGET).unwrap();
    let b = Evaluator::new(&plan,&actual.ids,&actual.rows,BUDGET).unwrap();
    let snap = Nat::from(256);
    let claim = Nat::from(259);
    let old = a.snapshot_horn(&snap).unwrap();
    let new = b.snapshot_horn(&snap).unwrap();
    let mut steps = old.certificate(&&claim).unwrap();
    assert!(old.certifies(&steps,&&claim));
    assert!(!new.certifies(&steps,&&claim));
    assert!(new.certificate(&&claim).is_none());
    assert_eq!(steps.len(),2);
    steps.reverse();
    assert!(!old.certifies(&steps,&&claim));
    steps.reverse();
    steps[0].body.clear();
    assert!(!old.certifies(&steps,&&claim));

    drop(store);
    let reopened = open(dir.path());
    let reader = reopened.connect("reader".into()).unwrap();
    assert_eq!(reopened.current(&reader).unwrap().as_deref(),Some("b"));
    for (id,old) in [("a",true),("b",false)] {
        let view = reopened.reader(&reader,id,&rules,expiry()).unwrap();
        let atoms = queries(old).map(|(row,_)| row);
        assert!(matches!(view.batch(&atoms,0),Err(query::Error::Evaluation(EvalError::Budget))));
        let answers = view.batch(&atoms,BUDGET).unwrap();
        assert_eq!(answers.len(),atoms.len());
        for (answer,(atom,expected)) in answers.iter().zip(queries(old)) {
            assert_eq!(answer.release,id);
            assert_eq!(answer.atom,atom);
            assert_eq!(answer.route,query::Route::Interpreter);
            assert_eq!(answer.member,expected);
        }
    }
}
