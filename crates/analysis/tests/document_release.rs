//! Replay a real Markdown revision, a code-only publication, and a later
//! withdrawal without access to a repository, parser or model at replay time.
use serde_json::json;
use std::collections::BTreeMap;
use triai_analysis::documents::{
    Revision,
    claims, decisions,
    proposals::Request,
    recheck::{Kind, Probe, Subscription, Work},
    verifier::{Ledger,Reviewed},
};
use triai_core::{
    honey::{Honey, explain},
    incremental::{Patch, Projection},
    interpreter::Evaluator,
    package::{Approval,EvidenceVerifier,History,Package,Source,identity_key},
    plan::Plan,
};

const BUDGET: usize = 100_000_000;
#[path="support/document_slots.rs"]
mod document_slots;
use document_slots::{add,key,review_candidate,rows,save};

struct Pinned<'a>(&'a [Vec<u8>]);
impl EvidenceVerifier for Pinned<'_> {
    fn source(&self,p:&Package,_:&Source,_:&[u8])->bool{
        self.0.contains(&serde_json::to_vec(p).unwrap())
    }
    fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}

fn validate(log:&[Vec<u8>],ledgers:&[Ledger])->bool{
    assert_eq!(log.len(),ledgers.len());
    Reviewed::replay(Pinned(log),&document_slots::Host,log.iter().map(Vec::as_slice).zip(ledgers)).is_ok()
}

#[test]
fn markdown_approval_code_change_then_withdrawal_replay() {
    let mut history = History::default();
    let mut log = Vec::new();
    let revision = Revision {
        document: "guide.md",
        revision: "1",
        producer: "md/1",
        original: b"draft\n",
    };
    let mut draft = revision.markdown(&history, "draft").unwrap();
    let roles = [
        "before", "after", "review", "claim", "label", "code", "object", "decision", "choice",
        "reason", "support", "counter", "context", "probe", "step", "change",
    ];
    draft.dictionary = history
        .allocate(
            draft
                .dictionary
                .iter()
                .map(|r| (r.1.clone(), r.2.clone()))
                .chain(
                    roles
                        .iter()
                        .map(|role| ("workspace".to_owned(), identity_key(&[*role]))),
                ),
        )
        .unwrap();
    let values: BTreeMap<_, _> = roles
        .iter()
        .map(|&role| {
            let id = draft
                .dictionary
                .iter()
                .find(|r| r.1 == "workspace" && r.2 == identity_key(&[role]))
                .unwrap();
            (role, id.0.clone())
        })
        .collect();
    let id = |name: &str| values[name].clone();
    save(&mut draft, &mut history, &mut log);
    let revision = Revision {
        revision: "2",
        original: b"Stable reads.\r\n",
        ..revision
    };
    let mut accepted = revision.markdown(&history, "approved").unwrap();
    let doc = accepted.rows[0].1[1].clone();
    let frag = accepted.rows[0].1[0].clone();
    let object = accepted.objects[0].0.clone();
    assert_ne!(draft.rows[0].1[0], frag);
    accepted.dictionary.extend(
        draft
            .dictionary
            .iter()
            .filter(|r| r.1 == "workspace")
            .cloned(),
    );
    let request = Request {
        fragment: frag.clone(),
        fragment_bytes: revision.original.to_vec(),
        model_version: "model/1".into(),
        prompt: b"classify".to_vec(),
        tools: b"[]".to_vec(),
        categories: vec![(id("label"), "Design".into())],
    };
    let (item,approved) = review_candidate(
        &mut accepted,
        &history,
        None,
        &request,
        &id("before"),
        &id("claim"),
        "publish",
    );
    rows(
        &mut accepted,
        "v1",
        vec![
            ("releaseNo", vec![id("before"), 1.into()]),
            ("docRange", vec![doc, 1.into(), 4.into()]),
            ("asOf", vec![id("before"), 1.into(), 1.into()]),
            ("enabledIn", vec![id("before"), id("context")]),
            ("attributeAt", vec![id("before"), id("code"), id("before")]),
            ("manifestAt", vec![id("before"), id("before")]),
        ],
    );
    let ledger = json!({"snapshot":id("before"),"rules":[],"evidence":[
        {"id":id("support"),"scope":id("context"),"valid":[0,4],"known":[0,4],
        "statements":[[id("decision"),true]],"mappings":[]},
        {"id":id("counter"),"scope":id("context"),"valid":[0,4],"known":[2,4],
        "statements":[],"mappings":[]}
    ]});
    accepted
        .objects
        .push((key("ledger"), serde_json::to_vec(&ledger).unwrap()));
    let statements = claims::import(
        &accepted,
        &id("before"),
        &key("ledger"),
        "author/1",
        |_, _, _, _| true,
    )
    .unwrap();
    add(&mut accepted, statements);
    let reasons = json!({"decision":id("decision"),"object":id("object"),"adopted":id("choice"),
    "considered":[id("choice")],"dependencies":[],"objections":[],"reasons":[
        {"evidence":id("support"),"choice":id("choice"),"reason":id("reason"),"sign":true,
         "quote":{"object":object,"fragment":frag,"start":0,"end":13,"text":"Stable reads."}},
        {"evidence":id("counter"),"choice":id("choice"),"reason":id("reason"),"sign":false}
    ]});
    accepted
        .objects
        .push((key("reasons"), serde_json::to_vec(&reasons).unwrap()));
    let decision =
        decisions::import(&accepted, &key("reasons"), "author/1", |_, _, _, _| true).unwrap();
    add(&mut accepted, decision);
    save(&mut accepted, &mut history, &mut log);

    let mut code = accepted.clone();
    code.release = "code-only".into();
    code.parent = Some(accepted.release.clone());
    rows(
        &mut code,
        "code-diff",
        vec![
            ("baseline", vec![id("change"), id("before")]),
            ("proposed", vec![id("change"), id("after")]),
            (
                "weights",
                vec![id("change"), 1.into(), 1.into(), 1.into(), 2.into()],
            ),
            ("manifestAt", vec![id("after"), id("after")]),
            ("attributeAt", vec![id("after"), id("code"), id("after")]),
        ],
    );
    let subscription = Subscription {
        query: id("probe"),
        fragment: frag.clone(),
        probes: vec![Probe {
            step: id("step"),
            kind: Kind::Key,
            dependency: id("code"),
            hits: vec![id("before")],
        }],
    };
    let trace = subscription
        .capture(&id("change"), "reader/1", |_| unreachable!())
        .unwrap();
    code.objects.push(trace.object);
    add(&mut code, trace.sources);
    save(&mut code, &mut history, &mut log);
    let projection = Projection::new(accepted.ids.clone(), accepted.rows.clone()).unwrap();
    let insert = code
        .rows
        .iter()
        .filter(|r| !accepted.rows.contains(r))
        .cloned()
        .collect();
    let (updated, _) = projection
        .apply(Patch {
            ids: code.ids.clone(),
            remove: vec![],
            insert,
        })
        .unwrap();
    assert_eq!(updated.rows(), code.rows);
    let plan = Plan::embedded().unwrap();
    let evaluator = Evaluator::new(&plan, updated.ids(), updated.rows(), BUDGET).unwrap();
    let queue = Work::collect(
        &evaluator,
        &id("change"),
        &[subscription],
        &[(frag.clone(), id("claim"))],
        &[],
    )
    .unwrap();
    assert!(queue.claims.contains(&(frag.clone(), id("claim"))));

    let mut denied = code.clone();
    denied.release = "denied".into();
    denied.parent = Some(code.release.clone());
    let (withdrawn,withdrawal)=review_candidate(
            &mut denied,
            &history,
            Some((&code, &id("before"))),
            &request,
            &id("review"),
            &id("claim"),
            "withdraw"
        );
    assert_eq!(item,withdrawn);
    rows(
        &mut denied,
        "v3",
        vec![
            ("releaseNo", vec![id("review"), 3.into()]),
            ("asOf", vec![id("review"), 1.into(), 2.into()]),
            ("enabledIn", vec![id("review"), id("context")]),
        ],
    );
    save(&mut denied, &mut history, &mut log);
    let mut final_ledger=approved.clone();
    final_ledger.reviews.extend(withdrawal.reviews);
    final_ledger.certificates.extend(withdrawal.certificates);
    let ledgers=[Ledger::default(),approved.clone(),approved,final_ledger];
    assert!(validate(&log,&ledgers));

    let mut offline = History::default();
    let restored: Vec<_> = log.iter().map(|raw| offline.accept(raw).unwrap()).collect();
    for (index, original, snap, visible) in [
        (1, &accepted, id("before"), true),
        (3, &denied, id("review"), false),
    ] {
        for (rule, args, expected) in [
            (
                "R61",
                vec![snap.clone(), frag.clone(), id("label"), id("claim")],
                visible,
            ),
            (
                "R68",
                vec![snap.clone(), item.clone(), id("claim")],
                !visible,
            ),
            (
                "R62",
                vec![
                    snap.clone(),
                    id("object"),
                    id("decision"),
                    id("choice"),
                    id("reason"),
                    frag.clone(),
                ],
                visible,
            ),
        ] {
            let honey = explain(original, rule, &args, BUDGET).unwrap();
            let replay = Honey::decode(&honey.encode().unwrap()).unwrap();
            assert_eq!(
                replay.verify_against(&restored[index], rule, &args, BUDGET),
                Ok(expected)
            );
            if rule == "R62" && visible {
                assert_eq!(replay.projection().quotes, vec![id("support")]);
                assert!(
                    replay
                        .projection()
                        .sources
                        .iter()
                        .any(|s| s.0.0 == "directQuote"
                            && s.1 == object
                            && s.2 == 0.into()
                            && s.3 == 13.into())
                );
            }
        }
    }
    assert_eq!(offline.allocations(), history.allocations());
}

#[test]
fn slot_change_reparses_unchanged_document_and_preserves_rejection() {
    use triai_core::workspace::Snapshot;
    let document_slots::Releases{log,receipts,cases,ledgers}=document_slots::build();
    assert!(validate(&log,&ledgers));
    let mut missing=ledgers.clone();
    missing[2].reviews.clear();
    assert!(!validate(&log,&missing));
    let mut wrong=ledgers.clone();
    wrong[2].certificates[0].issuer="agent".into();
    assert!(!validate(&log,&wrong));
    let mut stale=ledgers.clone();
    stale[2].certificates[0].tasks.clear();
    assert!(!validate(&log,&stale));
    let mut altered=log.clone();
    let mut structural=History::default();
    structural.accept(&altered[0]).unwrap();
    structural.accept(&altered[1]).unwrap();
    let mut last=structural.preview(&altered[2],None).unwrap();
    for row in &mut last.rows{
        if row.0=="rejected"{row.0="published".into();}
    }
    for source in &mut last.sources{
        if source.0.0=="rejected"{source.0.0="published".into();}
    }
    last.rows.sort();
    last.sources.sort();
    altered[2]=serde_json::to_vec(&last).unwrap();
    structural.accept(&altered[2]).unwrap();
    assert!(!validate(&altered,&ledgers));
    let mut restored=History::default();
    restored.accept(&log[0]).unwrap();
    let mut approvals=None;
    for ((raw,(publication,commit)),queries) in log[1..].iter().zip(receipts).zip(cases) {
        let p=restored.accept(raw).unwrap();
        let archive=&p.objects.iter().find(|o|o.0==key(&format!("manifest-{}",p.release))).unwrap().1;
        let snapshot=Snapshot::restore(archive,&publication).unwrap();
        assert_eq!(snapshot.dependency("live").unwrap().commit,commit);
        assert_eq!(p.approvals.len(),1);
        assert_eq!(&p.approvals,approvals.get_or_insert_with(||p.approvals.clone()));
        for (rule,args,want) in queries {
            let honey=explain(&p,rule,&args,BUDGET).unwrap();
            assert_eq!(honey.verify_against(&p,rule,&args,BUDGET),Ok(want));
        }
    }
}
