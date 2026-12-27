use triai_core::incremental::{Decision::*, Footprint, Patch, Projection};
use triai_core::package::{Error, Nat, Package, Row};
use triai_core::query::Snapshot;

const SAME_RULES: Option<(&str, &str)> = Some(("digest-a", "digest-a"));

fn ids() -> Vec<Nat> {
    (0..4_u64).map(Nat::from).collect()
}

fn row(table: &str, xs: &[u64]) -> Row {
    (
        table.to_owned(),
        xs.iter().copied().map(Nat::from).collect(),
    )
}

fn patch(remove: Vec<Row>, insert: Vec<Row>) -> Patch {
    Patch {
        ids: ids(),
        remove,
        insert,
    }
}

#[test]
fn all_atomic_footprints_match_the_reverse_catalog() {
    let plan: serde_json::Value =
        serde_json::from_str(include_str!("../../../tools/rules/plan.json")).unwrap();
    let tables = plan["tables"].as_array().unwrap();
    assert_eq!(tables.len(), 162);
    for i in 1..=85 {
        let name = format!("R{i:02}");
        let footprint = Footprint::from_atoms([name.as_str()]).unwrap();
        let expected = tables
            .iter()
            .filter(|table| {
                table["readers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x == &name)
            })
            .map(|table| table["name"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(*footprint.tables(), expected, "{name}");
    }
    for invalid in [vec![], vec!["R00"], vec!["R01", "R86"], vec!["docYes"]] {
        assert!(Footprint::from_atoms(invalid).is_err());
    }
}

#[test]
fn negatives_witnesses_and_skipped_branches_keep_their_reads() {
    let package = Package::parse(
        br#"{"schema":"triai/1","release":"p","parent":null,
        "ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#,
    )
    .unwrap();
    let snapshot = Snapshot::new("p", Some(&package)).unwrap();
    let query = r#"["either",["absent",["atom","R01",0,0,1]],
        ["witness",["both",["atom","R68",0,["var",0],1],["atom","R69",0,1,["var",0]]]]]"#;
    let plan = triai_core::plan::Plan::embedded().unwrap();
    let question = snapshot.parse(query, |name| plan.arity(name)).unwrap();
    let reads = Footprint::from_atoms(question.atoms()).unwrap();
    let mut visits = 0;
    let value = snapshot
        .ask(
            query,
            |name| plan.arity(name),
            |name, _| {
                assert_eq!(name, "R01");
                visits += 1;
                Ok::<bool, ()>(false)
            },
        )
        .unwrap();
    assert!(value);
    assert_eq!(visits, 1);
    let db = Projection::new(ids(), vec![]).unwrap();
    for fact in [
        row("refAt", &[0, 0, 0, 1]),
        row("completeCandidates", &[0, 1, 2]),
        row("docRange", &[1, 0, 2]),
        row("rejected", &[0, 1]),
    ] {
        let (_, change) = db.apply(patch(vec![], vec![fact])).unwrap();
        assert_eq!(change.decision(&reads, SAME_RULES), Recompute);
    }
}

#[test]
fn delete_before_insert_and_conservative_dirty_set() {
    let old = row("treeOf", &[1, 0]);
    let new = row("treeOf", &[1, 1]);
    let db = Projection::new(ids(), vec![old.clone()]).unwrap();
    let reads = Footprint::from_atoms(["R01"]).unwrap();
    let (next, change) = db
        .apply(patch(vec![old.clone()], vec![new.clone(), new.clone()]))
        .unwrap();
    assert_eq!(next.rows(), std::slice::from_ref(&new));
    assert_eq!(db.rows(), std::slice::from_ref(&old));
    assert_eq!(change.decision(&reads, SAME_RULES), Recompute);
    let (same, change) = next
        .apply(patch(vec![old, new.clone()], vec![new]))
        .unwrap();
    assert_eq!(same, next);
    assert_eq!(change.dirty().len(), 1);
    assert!(change.dirty().contains("treeOf"));
    assert_eq!(change.decision(&reads, SAME_RULES), Recompute);
    let (_, change) = next
        .apply(patch(vec![row("refAt", &[1, 1, 1, 1])], vec![]))
        .unwrap();
    assert_eq!(change.decision(&reads, SAME_RULES), Recompute);
}

#[test]
fn reuse_only_answers_under_identical_rules_and_domain() {
    let db = Projection::new(ids(), vec![]).unwrap();
    let reads = Footprint::from_atoms(["R69"]).unwrap();
    // Retained source, new source, or no changes: none can authorize old honey.
    for insert in [vec![], vec![row("typeDecl", &[1])]] {
        let (_, change) = db.apply(patch(vec![], insert)).unwrap();
        assert_eq!(change.decision(&reads, SAME_RULES), ReuseAnswerRefreshHoney);
        for fingerprints in [None, Some(("", "")), Some(("digest-a", "digest-b"))] {
            assert_eq!(change.decision(&reads, fingerprints), Recompute);
        }
    }
    let mut changed = patch(vec![], vec![]);
    changed.ids[3] = 4.into();
    let (next, change) = db.apply(changed).unwrap();
    assert_eq!(db.ids().len(), next.ids().len());
    assert_eq!(change.decision(&reads, SAME_RULES), Recompute);
}

#[test]
fn invalid_successor_preserves_the_parent() {
    let old = row("treeOf", &[1, 0]);
    let db = Projection::new(ids(), vec![old.clone()]).unwrap();
    let mut unordered = patch(vec![], vec![]);
    unordered.ids.swap(2, 3);
    for invalid in [
        unordered,
        patch(vec![old.clone()], vec![row("refAt", &[0])]),
        patch(vec![], vec![row("treeOf", &[1, 1])]),
        patch(vec![], vec![row("typeDecl", &[4])]),
        patch(
            vec![],
            vec![row("pending", &[0, 1]), row("finished", &[0, 1])],
        ),
    ] {
        assert_eq!(db.apply(invalid), Err(Error::InvalidBase));
        assert_eq!(db.rows(), std::slice::from_ref(&old));
    }
}

#[test]
fn cached_absence_matches_full_recomputation_after_every_step() {
    let tree = row("treeOf", &[1, 0]);
    let binding = row("refAt", &[0, 0, 0, 1]);
    let moved = row("refAt", &[0, 0, 0, 2]);
    let mut db = Projection::new(ids(), vec![tree.clone()]).unwrap();
    let reads = Footprint::from_atoms(["R01"]).unwrap();
    // Absent R01(0,0,1) on this fixture with just one branch and tree.
    let absent = |p: &Projection| !(p.rows().contains(&tree) && p.rows().contains(&binding));
    let mut cached = absent(&db);
    for (delta, expected) in [
        (patch(vec![], vec![binding.clone()]), false),
        (patch(vec![], vec![row("typeDecl", &[1])]), false),
        (patch(vec![binding.clone()], vec![moved]), true),
    ] {
        let (next, change) = db.apply(delta).unwrap();
        if change.decision(&reads, SAME_RULES) == Recompute {
            cached = absent(&next);
        }
        assert_eq!(cached, expected);
        assert_eq!(cached, absent(&next));
        db = next;
    }
}

use serde_json::json;
use triai_core::incremental::CommitPlan;
use triai_core::package::{Approval, EvidenceVerifier, History, Source};

struct Fixture;
impl EvidenceVerifier for Fixture {
    fn source(&self, _: &Package, source: &Source, excerpt: &[u8]) -> bool {
        source.4 == "fixture/1" && excerpt == b"x"
    }
    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}
fn candidate() -> serde_json::Value {
    json!({"schema":"triai/1","release":"r2","parent":"demo","ids":[0,1,2,3,4],
        "rows":[],"sources":[],"approvals":[],"objects":[],"dictionary":[]})
}

#[test]
fn preview_requires_a_complete_successor_without_mutating_head() {
    let mut h = History::default();
    let p = h
        .accept(include_bytes!("../../../fixtures/packages/minimal.json"))
        .unwrap();
    let plan = |v: serde_json::Value, rules: (&str, &str), force| {
        CommitPlan::prepare(
            &h,
            &p,
            &serde_json::to_vec(&v).unwrap(),
            rules,
            force,
            &Fixture,
        )
    };
    let reads = Footprint::from_atoms(["R01"]).unwrap();
    let next = plan(candidate(), ("a", "a"), false).unwrap();
    assert_eq!(next.candidate().release, "r2");
    assert_eq!(next.patch().ids, p.ids);
    assert!(next.changes().dirty().is_empty());
    assert_eq!(next.decision(&reads), ReuseAnswerRefreshHoney);
    for (rules, force) in [(("a", "b"), false), (("a", "a"), true)] {
        assert_eq!(
            plan(candidate(), rules, force).unwrap().decision(&reads),
            Recompute
        );
    }
    for field in [
        "ids",
        "sources",
        "objects",
        "rows",
        "dictionary",
        "approvals",
    ] {
        let mut v = candidate();
        v.as_object_mut().unwrap().remove(field);
        assert_eq!(plan(v, ("a", "a"), false).unwrap_err(), Error::BadPackage);
    }
    let mut v = candidate();
    v["parent"] = json!("stale");
    v["release"] = json!("demo");
    assert_eq!(plan(v, ("a", "a"), false).unwrap_err(), Error::StaleParent);
    assert_eq!(h.head(), Some("demo"));
    assert_eq!(h.allocations().len(), 1);
}

fn release(label: &str, parent: Option<&str>, sources: &[&str]) -> Vec<u8> {
    let rows = if sources.is_empty() {
        json!([])
    } else {
        json!([["typeDecl", [256]]])
    };
    let src: Vec<_> = sources
        .iter()
        .map(|s| json!([["typeDecl", [256]], s, 0, 1, "fixture/1"]))
        .collect();
    let objects: Vec<_> = sources.iter().map(|s| json!([s, "eA=="])).collect();
    serde_json::to_vec(&json!({"schema":"triai/1","release":label,"parent":parent,
 "ids":[0,1,2,3,4,256],"dictionary":[[256,"decl","[\"fixture\"]"]],
 "rows":rows,"sources":src,"objects":objects,"approvals":[]}))
    .unwrap()
}
#[test]
fn changes_aggregate_sources_and_preserve_independent_history() {
    let mut h = History::default();
    let parent = h
        .accept_verified(&release("base", None, &["a", "b"]), &Fixture)
        .unwrap();
    for (names, withdrawals, additions, deletions) in [
        (vec!["a"], 1, 0, 0),
        (vec![], 2, 0, 1),
        (vec!["a", "c"], 1, 1, 0),
        (vec!["c", "d"], 2, 2, 0),
    ] {
        let p = CommitPlan::prepare(
            &h,
            &parent,
            &release("next", Some("base"), &names),
            ("r", "r"),
            false,
            &Fixture,
        )
        .unwrap();
        assert_eq!(p.contributions().withdrawn.len(), withdrawals);
        assert_eq!(p.contributions().added.len(), additions);
        assert_eq!(p.patch().remove.len(), deletions);
        assert!(p.patch().insert.is_empty());
        assert_eq!(p.changes().dirty().len(), deletions);
    }
    assert_eq!(h.head(), Some("base"));
}

#[test]
fn error_priority_preserves_active_history() {
    let mut h = History::default();
    let parent = h
        .accept(include_bytes!("../../../fixtures/packages/minimal.json"))
        .unwrap();
    let mut v = candidate();
    v["rows"] = json!([["typeDecl", [999]]]);
    v["ids"] = json!([1, 2, 3, 4]);
    v["objects"] = json!([["o", "eA=="]]);
    v["sources"] = json!([[["typeDecl", [999]], "o", 0, 2, "fixture/1"]]);
    v["extra"] = json!(true);
    let reject = |v: &serde_json::Value| {
        CommitPlan::prepare(
            &h,
            &parent,
            &serde_json::to_vec(v).unwrap(),
            ("a", "a"),
            false,
            &Fixture,
        )
        .unwrap_err()
    };
    assert_eq!(reject(&v), Error::BadPackage);
    v.as_object_mut().unwrap().remove("extra");
    assert_eq!(reject(&v), Error::BadSource);
    v["sources"][0][3] = json!(1);
    assert_eq!(reject(&v), Error::InvalidBase);
    assert_eq!(h.head(), Some("demo"));
}

#[test]
fn reuse_requires_same_session_and_rebinds_the_source() {
    use std::sync::atomic::Ordering;
    use triai_core::{
        incremental::reuse::{Complete, Request, ReuseStats},
        session::{QueryKey, Sessions},
    };
    let sessions = Sessions::default();
    let grant = sessions.connect("scope".into());
    let other = sessions.connect("scope".into());
    let mut history = History::default();
    let base = history
        .accept_verified(&release("base", None, &["a"]), &Fixture)
        .unwrap();
    let input = release("next", Some("base"), &["b"]);
    let plan =
        |force| CommitPlan::prepare(&history, &base, &input, ("r", "r"), force, &Fixture).unwrap();
    let key = QueryKey {
        canonical: "workspace".into(),
        index_generation: 1,
    };
    let params = vec![Nat::from(256); 4];
    let rule = "R15";
    let stats = ReuseStats::default();
    assert!(Complete::compute(&grant, key.clone(), &base, rule, &params, 0).is_err());
    let entry = Complete::compute(&grant, key.clone(), &base, rule, &params, 100000).unwrap();
    let request = |grant| Request {
        grant,
        context: key.clone(),
        rule,
        args: &params,
        budget: 0,
    };
    let child = plan(false);
    let new = entry.refresh(&child, request(&grant), &stats).unwrap();
    let p = new.evidence().projection();
    assert_eq!(p.release, "next");
    assert!(!p.sources.is_empty());
    assert_ne!(p.sources, entry.evidence().projection().sources);
    assert_eq!(
        new.evidence()
            .verify_against(child.candidate(), rule, &params, 100000),
        Ok(p.member)
    );
    assert!(entry.refresh(&child, request(&other), &stats).is_err());
    assert!(entry.refresh(&plan(true), request(&grant), &stats).is_err());
    let mut changed = request(&grant);
    changed.context.index_generation += 1;
    assert!(entry.refresh(&child, changed, &stats).is_err());
    assert_eq!(stats.refreshed.load(Ordering::Relaxed), 1);
    assert_eq!(stats.recomputed.load(Ordering::Relaxed), 3);
}
