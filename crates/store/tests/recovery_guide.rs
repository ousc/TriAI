//! Read-only restore drill for docs/recovery. No live catalogue is changed.
use std::collections::BTreeMap;
use triai_core::{
    honey::{Honey, explain},
    package::{History, Nat, ObjectId, Package},
    plan::Plan as Rules,
    query::BoundQuery,
};
use triai_store::{
    archive::Archive,
    restore::chain::{Cause, Commit, Plan},
};

fn snapshot(id: &str, parent: Option<&str>) -> Vec<u8> {
    let mut package = serde_json::json!({
        "schema":"triai/1","release":id,"parent":parent,"ids":[0,1,2,3,4,256,257,258,259,260,261],
        "dictionary":[[256,"branch","[\"main\"]"],[257,"repository","[\"archive\"]"],
                      [258,"revision","[\"archive\",\"r1\"]"],[259,"task","[\"review\"]"],
                      [260,"tree","[\"src\"]"],[261,"workspace","[\"demo\"]"]],
        "rows":[["treeOf",[258,260]]],
        "objects":[["source","YWJjDQo="],["input","YQ=="],["response","Yg=="],["decision","Yw=="]],
        "sources":[[["treeOf",[258,260]],"source",0,5,"fixture/1"]],
        "approvals":[[259,"input","response","decision"]]
    });
    if parent.is_some() {
        let fact = serde_json::json!(["refAt", [261, 256, 257, 258]]);
        package["rows"]
            .as_array_mut()
            .unwrap()
            .insert(0, fact.clone());
        package["sources"].as_array_mut().unwrap().insert(
            0,
            serde_json::json!([fact, "attachment", 0, 1, "fixture/1"]),
        );
        package["objects"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!(["attachment", "cg=="]));
    }
    serde_json::to_vec(&package).unwrap()
}

async fn save(a: &Archive, bytes: &[u8], p: &Package) -> Commit {
    let mut objects = BTreeMap::new();
    for (id, data) in &p.objects {
        objects.insert(id.clone(), a.put(data).await.unwrap());
    }
    Commit {
        release: p.release.clone(),
        rules: "fixture/1".into(),
        package: a.put(bytes).await.unwrap(),
        objects,
    }
}

fn answer(p: &Package) -> bool {
    let rules = Rules::embedded().unwrap();
    let q = BoundQuery::new(&p.release, Some(p), &rules, 500_000).unwrap();
    q.ask(r#"["atom","R01",261,257,258]"#).unwrap()
}

#[tokio::test]
async fn disconnected_restore_then_missing_object_and_wrong_parent() {
    let dir = tempfile::tempdir().unwrap();
    let first = snapshot("p0", None);
    let next = snapshot("p1", Some("p0"));
    let mut history = History::default();
    let base = history.accept(&first).unwrap();
    let current = history.accept(&next).unwrap();
    let args = [261, 257, 258].map(Nat::from);
    let honey = explain(&current, "R01", &args, 500_000)
        .unwrap()
        .encode()
        .unwrap();
    let (baseline, change) = {
        let a = Archive::open(dir.path()).unwrap();
        (
            save(&a, &first, &base).await,
            save(&a, &next, &current).await,
        )
    };
    let archive = Archive::open(dir.path()).unwrap();
    let recovery = Plan::build(
        &archive,
        History::default(),
        &baseline,
        std::slice::from_ref(&change),
        "fixture/1",
        "p1",
    )
    .await
    .unwrap();
    let [old, new] = recovery.entries() else {
        panic!("expected two snapshots")
    };
    assert!(!answer(&old.package));
    assert!(answer(&new.package));
    assert_eq!(new.raw.as_ref(), next.as_slice());
    assert_eq!(new.package.approvals, current.approvals);
    let source = ObjectId::Name("source".into());
    assert_eq!(
        archive
            .read(&change.objects[&source])
            .await
            .unwrap()
            .as_ref(),
        b"abc\r\n"
    );
    assert_eq!(
        Honey::decode(&honey)
            .unwrap()
            .verify_against(&new.package, "R01", &args, 500_000),
        Ok(true)
    );

    let mut wrong = change.clone();
    wrong.package = archive.put(&snapshot("p1", Some("unknown"))).await.unwrap();
    let mismatch = Plan::build(
        &archive,
        History::default(),
        &baseline,
        &[wrong],
        "fixture/1",
        "p1",
    )
    .await
    .unwrap_err();
    assert_eq!(mismatch.position, 1);
    assert_eq!(
        mismatch.cause,
        Cause::Package(triai_core::package::Error::StaleParent)
    );
    let missing = ObjectId::Name("attachment".into());
    std::fs::remove_file(dir.path().join(change.objects[&missing].key.as_str())).unwrap();
    let failure = Plan::build(
        &archive,
        History::default(),
        &baseline,
        &[change],
        "fixture/1",
        "p1",
    )
    .await
    .unwrap_err();
    assert_eq!(failure.code(), "REPLAY_MISMATCH");
    assert_eq!(failure.position, 1);
    assert_eq!(failure.cause, Cause::Object(missing));
    assert_eq!(history.head(), Some("p1"));
    assert!(answer(&current));
    assert!(!answer(&base));
}
