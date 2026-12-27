//! The verifier here recognizes a fixed archive of decisions. Authentication
//! of reviewers and issuance of coverage certificates belong to the importer.
use triai_core::{
    interpreter::Evaluator,
    package::{
        Approval, Error, EvidenceVerifier, History, Nat, ObjectId, Package, Source, identity_key,
    },
    plan::Plan,
    query::Snapshot,
};

fn key(name: &str) -> ObjectId {
    ObjectId::Name(name.into())
}

struct Fixture;

impl EvidenceVerifier for Fixture {
    fn source(&self, p: &Package, src: &Source, excerpt: &[u8]) -> bool {
        match (src.0.0.as_str(), src.0.1.as_slice()) {
            ("published" | "rejected", [_, item]) => {
                *item == Nat::from(259)
                    && p.approvals.iter().any(|entry| entry.3 == src.1)
                    && excerpt
                        == if src.0.0 == "published" {
                            PUBLISH
                        } else {
                            WITHDRAW
                        }
            }
            _ => src.1 == key("manifest") && excerpt == b"manifest",
        }
    }

    fn approval(
        &self,
        _: &Package,
        entry: &Approval,
        input: &[u8],
        response: &[u8],
        decision: &[u8],
    ) -> bool {
        entry.0 == Nat::from(262)
            && input == b"fragment 258"
            && response == b"item 259"
            && (decision == PUBLISH || decision == WITHDRAW)
    }
}

const PUBLISH: &[u8] = b"reviewer A: publish 259";
const WITHDRAW: &[u8] = b"reviewer B: withdraw 259";

fn fixture(phase: usize) -> Package {
    let release = ["original", "untagged", "withdrawn"][phase];
    let snap = [261, 263, 264][phase];
    let withdrawn = phase == 2;
    let decision = if withdrawn { WITHDRAW } else { PUBLISH };
    let object = key(if withdrawn { "withdraw" } else { "publish" });
    let mut dictionary: Vec<_> = [
        "claim", "document", "fragment", "item", "label", "snapshot", "task",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, kind)| {
        (
            Nat::from(256 + i as u64),
            kind.to_owned(),
            identity_key(&[kind, "v", "1"]),
        )
    })
    .collect();
    for i in 0..phase {
        dictionary.push((
            Nat::from(263 + i as u64),
            "snapshot".into(),
            identity_key(&["snapshot", "v", &(i + 2).to_string()]),
        ));
    }
    let mut rows = vec![
        ("candidateAt", vec![snap, 258, 256, 259]),
        ("candidateItem", vec![262, 259, 256]),
        ("category", vec![snap, 260]),
        ("completeCandidates", vec![snap, 258, 256]),
        ("docRange", vec![257, 1, 4]),
        ("rangeAtDoc", vec![258, 257]),
        ("releaseNo", vec![snap, phase as u64 + 1]),
        ("taskInput", vec![262, 258]),
        (
            if withdrawn { "rejected" } else { "published" },
            vec![snap, 259],
        ),
    ];
    if phase != 1 {
        rows.push(("tagAt", vec![259, 260]));
    }
    rows.sort();
    let sources: Vec<Source> = rows
        .into_iter()
        .map(|(name, args)| {
            let (id, len) = match name {
                "published" | "rejected" => (object.clone(), decision.len()),
                _ => (key("manifest"), 8),
            };
            (
                (name.into(), args.into_iter().map(Nat::from).collect()),
                id,
                0.into(),
                Nat::from(len as u64),
                "fixture/1".into(),
            )
        })
        .collect();
    Package {
        schema: "triai/1".into(),
        release: release.into(),
        parent: [None, Some("original"), Some("untagged")][phase].map(str::to_owned),
        ids: (0..=4)
            .map(Nat::from)
            .chain(dictionary.iter().map(|d| d.0.clone()))
            .collect(),
        dictionary,
        rows: sources.iter().map(|s| s.0.clone()).collect(),
        sources,
        approvals: vec![(262.into(), key("input"), key("response"), object.clone())],
        objects: vec![
            (key("manifest"), b"manifest".to_vec()),
            (key("input"), b"fragment 258".to_vec()),
            (key("response"), b"item 259".to_vec()),
            (object, decision.to_vec()),
        ],
    }
}

fn answers(p: &Package, snap: u64) -> [bool; 3] {
    let plan = Plan::embedded().unwrap();
    let view = Snapshot::new(&p.release, Some(p)).unwrap();
    let ev = Evaluator::new(&plan, &p.ids, &p.rows, 2_000_000).unwrap();
    [
        format!(r#"["atom","R61",{snap},258,260,256]"#),
        format!(r#"["atom","R68",{snap},259,256]"#),
        format!(r#"["atom","R69",{snap},258,256]"#),
    ]
    .map(|q| {
        view.ask(
            &q,
            |name| plan.arity(name),
            |name, args| ev.member(name, args),
        )
        .unwrap()
    })
}

#[test]
fn archived_withdrawal_replays_independently_of_label_changes() {
    let log = [0, 1, 2].map(|i| serde_json::to_vec(&fixture(i)).unwrap());
    let mut history = History::default();
    let mut replay = History::default();
    let old = history.accept_verified(&log[0], &Fixture).unwrap();
    let no_label = history.accept_verified(&log[1], &Fixture).unwrap();
    for missing_record in [false, true] {
        let mut invalid = fixture(2);
        if missing_record {
            invalid.approvals.clear();
        } else {
            invalid.objects.pop();
        }
        assert_eq!(
            history.accept_verified(&serde_json::to_vec(&invalid).unwrap(), &Fixture),
            Err(Error::BadSource)
        );
        assert_eq!(history.head(), Some("untagged"));
    }
    let new = history.accept_verified(&log[2], &Fixture).unwrap();
    for (i, (package, snap, expected)) in [
        (old, 261, [true, false, false]),
        (no_label, 263, [false, false, false]),
        (new, 264, [false, true, true]),
    ]
    .into_iter()
    .enumerate()
    {
        let restored = replay.accept_verified(&log[i], &Fixture).unwrap();
        assert_eq!(package, restored);
        assert_eq!(answers(&package, snap), expected, "{}", package.release);
        assert_eq!(answers(&restored, snap), expected, "{}", restored.release);
    }
    assert_eq!(history.allocations(), replay.allocations());
}
