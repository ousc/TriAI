use super::*;
use crate::{
    archive::Archive,
    catalog::{snapshot::Pin, staging::{Base, stage}},
};
use std::time::{Duration, Instant};
use triai_core::{
    package::{Approval, EvidenceVerifier, History, Row, Source},
    session::{Revision, Sessions, Target},
    workspace::{self, Inputs, Mount, Selection},
};

struct Verified;
impl EvidenceVerifier for Verified {
    fn source(&self, _: &Package, s: &Source, _: &[u8]) -> bool {
        s.4 == identity_key(&["inventory", "1"])
    }

    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}

fn fixture() -> (Package, Publication) {
    let mount = |repository: &str| Mount {
        repository: repository.into(),
        selection: Selection::Branch("main".into()),
    };
    let fixed = Inputs {
        workspace: "w".into(),
        root: mount("app"),
        dependencies: BTreeMap::from([("api".into(), mount("lib"))]),
        configuration: vec![1],
        coverage: vec![1],
        producer: "git".into(),
    }
    .resolve(|_| Some(workspace::Revision {
        commit: "a".repeat(64),
        tree: "b".repeat(64),
        parents: vec![],
        changes: BTreeMap::new(),
    }))
    .unwrap();
    let publication = Publication {
        release: "a".into(),
        target: workspace::Target { generation: 1, fingerprint: fixed.fingerprint() },
        runs: BTreeSet::new(),
        review_manifest: "empty/1".into(),
    };
    let raw = fixed.archive(&publication).unwrap();
    let original = b"never return these bytes".to_vec();
    let blob = digest(&original);
    let tags = [
        (None, "src/入口.cj"),
        (None, "src/nested/data"),
        (None, "notes"),
        (Some("api"), "private.ets"),
    ].map(|(slot, path)| serde_json::to_string(&(slot, path.as_bytes())).unwrap());
    let mut keys = vec![
        ("manifest".into(), digest(&raw)),
        ("target".into(), identity_key(&[fixed.fingerprint()])),
        ("tree".into(), identity_key(&[&fixed.root().tree])),
        ("blob".into(), blob.clone()),
    ];
    for tag in &tags {
        keys.push(("unit".into(), identity_key(&[tag])));
        keys.push(("path".into(), identity_key(&[tag])));
        keys.push(("file".into(), identity_key(&[tag, &blob])));
    }
    let dictionary = History::default().allocate(keys.clone()).unwrap();
    let ids: Vec<_> = keys.iter().map(|(kind, key)| {
        dictionary.iter().find(|(_, k, v)| k == kind && v == key).unwrap().0.clone()
    }).collect();
    let manifest = ObjectId::Number(ids[0].clone());
    let mut rows: Vec<Row> = vec![("validTarget".into(), vec![ids[1].clone()])];
    for unit in ids[4..].chunks_exact(3) {
        let (u, path, file) = (&unit[0], &unit[1], &unit[2]);
        rows.extend([
            ("targetUnit".into(), vec![ids[1].clone(), u.clone()]),
            ("memberOf".into(), vec![u.clone(), file.clone()]),
            ("buildPath".into(), vec![u.clone(), file.clone(), path.clone()]),
            ("fileIn".into(), vec![ids[2].clone(), file.clone(), path.clone(), ids[3].clone()]),
        ]);
    }
    rows.sort();
    let sources = rows.iter().map(|row| (
        row.clone(), manifest.clone(), 0.into(), (raw.len() as u64).into(),
        identity_key(&["inventory", "1"]),
    )).collect();
    let mut objects = vec![(manifest, raw), (ObjectId::Number(ids[3].clone()), original)];
    objects.sort();
    let mut domain: Vec<_> = (0..=4).map(Nat::from).chain(ids).collect();
    domain.sort();
    let package = Package {
        schema: "triai/1".into(), release: "a".into(), parent: None,
        ids: domain, rows, dictionary, objects, sources, approvals: vec![],
    };
    (package, publication)
}

#[tokio::test]
async fn pinned_root_only_pages_and_revocation() {
    let (package, publication) = fixture();
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::open(temp.path()).unwrap();
    let history = History::default();
    let base = || Base { history: &history, parent: None, rules: "rules", verifier: &Verified };
    let bytes = serde_json::to_vec(&package).unwrap();
    let staged = stage(&archive, base(), &bytes).await.unwrap();
    let mut sessions = Sessions::default();
    let grant = sessions.connect("w".into());
    let target = Target { generation: 1, fingerprint: publication.target.fingerprint.clone() };
    sessions.observe(target.clone()).unwrap();
    sessions.publish(None, Revision { id: "a".into(), target, rules: "rules".into() }).unwrap();
    let expires = Instant::now() + Duration::from_secs(30);
    let pin = Pin::acquire(&sessions, &grant, "a", "rules", expires,
        |_| Ok(Arc::new(staged.manifest().clone()))).unwrap();
    let snapshot = pin.load(&grant, &archive, base()).await.unwrap();
    let commit = "a".repeat(64);
    for (w, r, c) in [("w", "lib", commit.as_str()), ("x", "app", &commit), ("w", "app", "main")] {
        assert!(snapshot.directory(&grant, &publication, w, r, c).is_err());
    }
    let foreign = sessions.connect("w".into());
    assert!(snapshot.directory(&foreign, &publication, "w", "app", &commit).is_err());
    let mut other = publication.clone();
    other.target.generation += 1;
    assert!(snapshot.directory(&grant, &other, "w", "app", &commit).is_err());
    let open = || snapshot.directory(&grant, &publication, "w", "app", &commit).unwrap();
    let view = open();
    let page = view.list("", None, 1).unwrap();
    assert_eq!(page.entries, [Entry { name: "notes".into(), directory: false }]);
    let cursor = page.next.as_ref().unwrap();
    assert!(open().list("", Some(cursor), 1).is_err());
    assert!(view.list("src", Some(cursor), 1).is_err());
    assert!(view.list("notes", None, 1).is_err());
    assert!(view.list("", None, 0).is_err());
    assert!(view.list("", None, 201).is_err());
    let newer = Target { generation: 2, fingerprint: "changed".into() };
    sessions.observe(newer.clone()).unwrap();
    sessions.publish(Some("a"), Revision { id: "b".into(), target: newer, rules: "rules".into() }).unwrap();
    let next = view.list("", Some(cursor), 1).unwrap();
    assert_eq!(next.entries, [Entry { name: "src".into(), directory: true }]);
    assert!(next.next.is_none());
    let nested = view.list("src", None, 200).unwrap();
    assert_eq!(nested.entries, [
        Entry { name: "nested".into(), directory: true },
        Entry { name: "入口.cj".into(), directory: false },
    ]);
    sessions.revoke(&grant);
    assert!(matches!(view.list("", Some(cursor), 1), Err(Error::Denied)));
}

#[test]
fn reject_malformed_paths_collisions_and_broken_links() {
    for bad in ["", "/root", "..", "a//b", "a/../b", "./file", "c:\\x", ".Git/config", "a\0b"] {
        assert!(Tree::default().add(bad).is_err());
    }
    for (one, two) in [("a", "a"), ("a", "a/b"), ("a/b", "a")] {
        let mut tree = Tree::default();
        tree.add(one).unwrap();
        assert!(tree.add(two).is_err());
    }
    let (mut p, publication) = fixture();
    let rejected = |p: &Package| inventory(p, &publication, "w", "app", &"a".repeat(64)).is_err();
    assert!(!rejected(&p));
    p.objects[0].1[0] ^= 1;
    assert!(rejected(&p));
    p.objects[0].1[0] ^= 1;
    p.sources.retain(|s| s.0.0 != "buildPath");
    assert!(rejected(&p));
}
