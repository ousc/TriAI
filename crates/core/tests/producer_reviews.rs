//! Independently recorded model responses and human decisions. One historical
//! release remains queryable after a withdrawal in the following release.
use triai_core::{
    interpreter::Evaluator,
    package::{
        Approval, Error, EvidenceVerifier, History, Nat, ObjectId, Package, Row, Source,
        identity_key,
    },
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}
fn key(name: &str) -> ObjectId {
    ObjectId::Name(name.into())
}

const PUBLISH: &[u8] = b"reviewer A accepts 265 in 256";
const WITHDRAW: &[u8] = b"reviewer B withdraws 265 in 257";
const REJECT: &[u8] = b"reviewer C rejects 266";

struct Archive;
impl EvidenceVerifier for Archive {
    fn source(&self, p: &Package, src: &Source, bytes: &[u8]) -> bool {
        let (table, args) = &src.0;
        match table.as_str() {
            "published" | "rejected" => {
                let task = if args[1] == Nat::from(265) { 261 } else { 262 };
                p.approvals
                    .iter()
                    .any(|a| a.0 == Nat::from(task) && a.3 == src.1)
                    && p.objects
                        .iter()
                        .any(|(id, object)| *id == src.1 && object.as_slice() == bytes)
                    && (table == "published") == (task == 261 && p.release == "old")
            }
            _ => src.1 == key("manifest") && bytes == b"manifest",
        }
    }
    fn approval(
        &self,
        p: &Package,
        a: &Approval,
        input: &[u8],
        response: &[u8],
        decision: &[u8],
    ) -> bool {
        input == b"fragment 263"
            && ((a.0 == Nat::from(261)
                && response == b"model proposes 265"
                && decision
                    == if p.release == "old" {
                        PUBLISH
                    } else {
                        WITHDRAW
                    })
                || (a.0 == Nat::from(262)
                    && response == b"model proposes 266"
                    && decision == REJECT))
    }
}

fn fixture(withdraw: bool) -> Package {
    let snap = if withdraw { 257 } else { 256 };
    let (status, record, decision) = if withdraw {
        ("rejected", "withdraw", WITHDRAW)
    } else {
        ("published", "publish", PUBLISH)
    };
    let mut rows = vec![
        row("finished", &[snap, 258]),
        row("failedTask", &[snap, 259]),
        row("pending", &[snap, 260]),
        row("finished", &[snap, 261]),
        row("finished", &[snap, 262]),
        row("taskInput", &[258, 271]),
        row("taskInput", &[259, 271]),
        row("taskInput", &[260, 263]),
        row("taskInput", &[261, 263]),
        row("taskInput", &[262, 263]),
        row("candidateItem", &[261, 265, 264]),
        row("candidateItem", &[262, 266, 264]),
        row("candidateItem", &[260, 269, 264]),
        row("candidateAt", &[snap, 263, 264, 265]),
        row("candidateAt", &[snap, 263, 264, 266]),
        row("candidateAt", &[snap, 263, 264, 269]),
        row("tagAt", &[265, 267]),
        row("category", &[snap, 267]),
        row(status, &[snap, 265]),
        row("rejected", &[snap, 266]),
        row("rangeAtDoc", &[263, 268]),
        row("docRange", &[268, 0, 2]),
        row("releaseNo", &[snap, 1]),
        row("completeCandidates", &[snap, 263, 264]),
    ];
    rows.sort();
    let mut p = Package {
        schema: "triai/1".into(),
        release: (if withdraw { "new" } else { "old" }).into(),
        parent: withdraw.then(|| "old".into()),
        ids: (0..=4).chain(256..=271).map(Nat::from).collect(),
        dictionary: (256..=271)
            .map(|i| {
                (
                    Nat::from(i),
                    "review".into(),
                    identity_key(&["review", &i.to_string()]),
                )
            })
            .collect(),
        rows,
        sources: vec![],
        objects: vec![
            (key("manifest"), b"manifest".to_vec()),
            (key("input"), b"fragment 263".to_vec()),
            (key("left"), b"model proposes 265".to_vec()),
            (key("right"), b"model proposes 266".to_vec()),
            (key(record), decision.to_vec()),
            (key("reject"), REJECT.to_vec()),
        ],
        approvals: vec![
            (261.into(), key("input"), key("left"), key(record)),
            (262.into(), key("input"), key("right"), key("reject")),
        ],
    };
    for fact in &p.rows {
        let (id, len) = match fact.0.as_str() {
            "published" | "rejected" if fact.1[1] == Nat::from(265) => (record, decision.len()),
            "rejected" => ("reject", REJECT.len()),
            _ => ("manifest", 8),
        };
        p.sources.push((
            fact.clone(),
            key(id),
            0.into(),
            Nat::from(len as u64),
            "archive/1".into(),
        ));
    }
    p
}

fn check(p: &Package, snap: u64, published: bool) {
    let plan = Plan::embedded().unwrap();
    let eval = Evaluator::new(&plan, &p.ids, &p.rows, 3_000_000).unwrap();
    let member = |name: &str, args: &[u64]| eval.member(name, &row(name, args).1).unwrap();
    for (task, state) in [
        (258, 1),
        (259, 2),
        (260, 0),
        (261, if published { 3 } else { 1 }),
        (262, 1),
    ] {
        for code in 0..=3 {
            assert_eq!(
                member("R76", &[snap, task, code]),
                code == state,
                "task {task} state {code}"
            );
        }
        assert!(!member("R77", &[snap, task]));
    }
    assert_eq!(member("R61", &[snap, 263, 267, 264]), published);
    assert_eq!(member("R68", &[snap, 265, 264]), !published);
    assert!(member("R68", &[snap, 266, 264]));
    // Candidate 269 is pending, even after the other two decisions are negative.
    assert!(!member("R68", &[snap, 269, 264]));
    assert!(!member("R69", &[snap, 263, 264]));
}

#[test]
fn empty_failure_pending_rejection_and_withdrawal_are_distinct() {
    let mut history = History::default();
    let old = history
        .accept_verified(&serde_json::to_vec(&fixture(false)).unwrap(), &Archive)
        .unwrap();
    let new = history
        .accept_verified(&serde_json::to_vec(&fixture(true)).unwrap(), &Archive)
        .unwrap();
    check(&new, 257, false);
    check(&old, 256, true);
}

#[test]
fn corrupt_review_artifacts_never_publish() {
    let mut h = History::default();
    let mut wrong = fixture(false);
    let fact = wrong
        .rows
        .iter_mut()
        .find(|r| r.0 == "taskInput" && r.1[0] == Nat::from(261))
        .unwrap();
    fact.1[1] = Nat::from(271);
    let source = wrong
        .sources
        .iter_mut()
        .find(|s| s.0.0 == "taskInput" && s.0.1[0] == Nat::from(261))
        .unwrap();
    source.0 = fact.clone();
    assert_eq!(
        h.accept_verified(&serde_json::to_vec(&wrong).unwrap(), &Archive),
        Err(Error::BadPackage)
    );

    let mut both = fixture(false);
    both.rows.push(row("rejected", &[256, 265]));
    both.rows.sort();
    assert_eq!(
        h.accept_verified(&serde_json::to_vec(&both).unwrap(), &Archive),
        Err(Error::BadPackage)
    );
    let mut conflict = fixture(false);
    let fact = row("pending", &[256, 258]);
    conflict.rows.push(fact.clone());
    conflict.rows.sort();
    conflict.sources.push((
        fact,
        key("manifest"),
        0.into(),
        8.into(),
        "archive/1".into(),
    ));
    assert_eq!(
        h.accept_verified(&serde_json::to_vec(&conflict).unwrap(), &Archive),
        Err(Error::InvalidBase)
    );

    for i in [1, 2, 4] {
        let mut forged = fixture(false);
        // Preserve object length and structural validity. The verifier checks
        // input/response provenance and independent reviewer identity.
        forged.objects[i].1[0] = b'X';
        let bytes = serde_json::to_vec(&forged).unwrap();
        Package::parse(&bytes).unwrap();
        assert_eq!(h.accept_verified(&bytes, &Archive), Err(Error::BadSource));
    }
    // A separate object containing a model's own approval passes structural
    // checks; an authenticated human decision is still mandatory.
    let mut self_approved = fixture(false);
    let model = b"model approves 265";
    self_approved.objects[4].1 = model.to_vec();
    self_approved
        .sources
        .iter_mut()
        .find(|s| s.0.0 == "published")
        .unwrap()
        .3 = Nat::from(model.len() as u64);
    let bytes = serde_json::to_vec(&self_approved).unwrap();
    Package::parse(&bytes).unwrap();
    assert_eq!(h.accept_verified(&bytes, &Archive), Err(Error::BadSource));
    assert_eq!(h.head(), None);
}
