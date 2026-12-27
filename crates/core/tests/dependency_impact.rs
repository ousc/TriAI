//! Synthetic repository adapter. Only the linked slot changes. Re-evaluate
//! incrementally refreshed answers against a separately imported full release.
use std::collections::BTreeMap;
use triai_core::{
    incremental::{
        CommitPlan,
        impact::{Input, Manifest, affected},
        reuse::{Complete, Request, ReuseStats},
    },
    package::{Approval, EvidenceVerifier, History, Nat, ObjectId, Package, Row, Source},
    plan::Plan,
    query::BoundQuery,
    session::{QueryKey, Sessions},
    workspace::{Error, Inputs, Mount, Revision, Selection, Snapshot},
};

fn workspace(branch: &str) -> Result<Snapshot, Error> {
    let fixture: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_str(include_str!(
        "../../../tests/scenarios/dependency-impact/slots.json"
    ))
    .unwrap();
    let mount = |repo: &str, name: &str| Mount {
        repository: repo.into(),
        selection: Selection::Branch(name.into()),
    };
    Inputs {
        workspace: "app".into(),
        root: mount("app", "main"),
        dependencies: [
            ("api".into(), mount("lib", branch)),
            ("tools".into(), mount("lib", "main")),
        ]
        .into(),
        producer: "compiler/1".into(),
        configuration: b"debug".to_vec(),
        coverage: b"full".to_vec(),
    }
    .resolve(|m| {
        let Selection::Branch(name) = &m.selection else {
            return None;
        };
        let commit = fixture.get(&m.repository)?.get(name)?.clone();
        Some(Revision {
            tree: commit.clone(),
            commit,
            parents: vec![],
            changes: BTreeMap::new(),
        })
    })
}

fn manifests(s: &Snapshot) -> BTreeMap<String, Option<Manifest>> {
    ["api", "tools"]
        .map(|slot| {
            let inputs = Manifest::from([
                ((Input::Source, "app".into()), s.root().commit.clone()),
                (
                    (Input::Dependency, slot.into()),
                    s.dependency(slot).unwrap().commit.clone(),
                ),
            ]);
            (slot.into(), Some(inputs))
        })
        .into()
}

fn r<const N: usize>(name: &str, args: [u64; N]) -> Row {
    (name.into(), args.map(Nat::from).to_vec())
}

// Stable IDs scoped to this fixture. app=256, lib=257, request=258,
// reference=259, call=260, main/dev declarations=261/262.
fn linked(s: &Snapshot) -> Vec<Row> {
    let (rev, decl) = match s.dependency("api").unwrap().commit.as_bytes()[0] {
        b'b' => (263, 261),
        b'c' => (264, 262),
        _ => panic!("unresolved dependency"),
    };
    vec![
        r("refAt", [256, 258, 257, rev]),
        r("treeOf", [rev, rev]),
        r("picked", [256, 258, rev]),
        r("rangeAt", [decl, 256, 0, 1]),
        r("lexical", [decl, 256, 0]),
        r("spelling", [decl, 258, 256]),
        r("staticMethod", [decl]),
    ]
}

fn full(s: &Snapshot) -> Vec<Row> {
    let mut rows = vec![
        r("rootModule", [256, 256]),
        r("requires", [256, 258, 257]),
        r("packageRepo", [257, 257]),
        r("exposed", [256, 257]),
        r("targetUnit", [256, 256]),
        r("validTarget", [256]),
        r("memberOf", [256, 256]),
        r("buildPath", [256, 256, 256]),
        r("fileIn", [256, 256, 256, 256]),
        r("byteSize", [256, 1]),
        r("rangeAt", [259, 256, 0, 1]),
        r("rangeAt", [260, 256, 0, 1]),
        r("lexical", [259, 256, 1]),
        r("spelling", [259, 258, 256]),
        r("completeScope", [256, 259]),
        r("enclosing", [260, 256]),
        r("calleeName", [260, 259]),
        r("tokenRole", [260, 3]),
    ];
    rows.extend(linked(s));
    rows.sort();
    rows
}

fn package(release: &str, parent: Option<&str>, rows: Vec<Row>) -> Vec<u8> {
    let object = ObjectId::Number(256.into());
    let p = Package {
        schema: "triai/1".into(),
        release: release.into(),
        parent: parent.map(str::to_owned),
        ids: (0..=4).chain(256..=264).map(Nat::from).collect(),
        dictionary: (256..=264)
            .map(|id| (Nat::from(id), "fixture".into(), format!("[\"{id}\"]")))
            .collect(),
        objects: vec![(object.clone(), b"x".to_vec())],
        sources: rows
            .iter()
            .map(|r| {
                (
                    r.clone(),
                    object.clone(),
                    0.into(),
                    1.into(),
                    "fixture/1".into(),
                )
            })
            .collect(),
        rows,
        approvals: vec![],
    };
    serde_json::to_vec(&p).unwrap()
}

struct Fixture;
impl EvidenceVerifier for Fixture {
    fn source(&self, _: &Package, s: &Source, bytes: &[u8]) -> bool {
        s.4 == "fixture/1" && bytes == b"x"
    }
    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}

#[test]
fn slot_change_relinks_only_its_consumers_and_keeps_pinned_honey() {
    const BUDGET: usize = 20_000_000;
    let (a, b) = (workspace("main").unwrap(), workspace("dev").unwrap());
    assert_eq!(a.root(), b.root());
    assert_eq!(a.dependency("tools"), b.dependency("tools"));
    assert_ne!(a.fingerprint(), b.fingerprint());
    assert_eq!(
        affected(&manifests(&a), &manifests(&b)),
        ["api".to_owned()].into()
    );
    let mut history = History::default();
    let old = history
        .accept_verified(&package("a", None, full(&a)), &Fixture)
        .unwrap();
    let plan = Plan::embedded().unwrap();
    let pinned = BoundQuery::new("a", Some(&old), &plan, BUDGET).unwrap();
    let removed = linked(&a);
    let mut changed = old.rows.clone();
    changed.retain(|row| !removed.contains(row));
    changed.extend(linked(&b));
    changed.sort();
    let update = CommitPlan::prepare(
        &history,
        &old,
        &package("b", Some("a"), changed),
        ("v", "v"),
        false,
        &Fixture,
    )
    .unwrap();
    let rebuilt = history
        .accept_verified(&package("b", Some("a"), full(&b)), &Fixture)
        .unwrap();
    assert_eq!(update.candidate(), &rebuilt);
    let fresh = BoundQuery::new("b", Some(&rebuilt), &plan, BUDGET).unwrap();
    let sessions = Sessions::default();
    let grant = sessions.connect("app".into());
    let stats = ReuseStats::default();
    for (rule, values, before, after) in [
        ("R02", vec![256, 256, 257, 263], true, false),
        ("R02", vec![256, 256, 257, 264], false, true),
        ("R06", vec![256, 257], true, true),
        ("R10", vec![256, 259, 261], true, false),
        ("R10", vec![256, 259, 262], false, true),
        ("R19", vec![256, 256, 261], true, false),
        ("R19", vec![256, 256, 262], false, true),
    ] {
        let atom = format!(
            r#"["atom","{rule}",{}]"#,
            values
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",")
        );
        let args = values.into_iter().map(Nat::from).collect::<Vec<_>>();
        let context = QueryKey {
            canonical: atom.clone(),
            index_generation: 1,
        };
        let cached = Complete::compute(&grant, context.clone(), &old, rule, &args, BUDGET).unwrap();
        let child = cached
            .refresh(
                &update,
                Request {
                    grant: &grant,
                    context,
                    rule,
                    args: &args,
                    budget: BUDGET,
                },
                &stats,
            )
            .unwrap();
        assert_eq!(fresh.ask(&atom), Ok(after));
        assert_eq!(pinned.ask(&atom), Ok(before));
        for (entry, package, want) in [(&cached, &old, before), (&child, &rebuilt, after)] {
            assert_eq!(entry.evidence().projection().release, package.release);
            assert_eq!(
                entry
                    .evidence()
                    .verify_against(package, rule, &args, BUDGET),
                Ok(want)
            );
        }
    }
    assert!(matches!(workspace("missing"),Err(Error::Unresolved(m)) if m.repository=="lib"));
    assert_eq!(history.head(), Some("b"));
}
