use serde_json::json;
use std::collections::BTreeSet;
use triai_analysis::documents::{
    ReviewInput, Revision,
    approvals::{self, Authority, Role},
    candidates::Scope,
    proposals::{Attempt, Request, State},
    verifier::{Certificate,Ledger},
};
use triai_core::{package::{History, Nat, ObjectId, Package, Source, identity_key},workspace::snapshot::Publication};
#[path = "git_slots.rs"]
mod git_slots;

pub(super) struct Host;
impl Authority for Host {
    fn authorized(&self, _: &Package, role: Role, name: &str, _: &ObjectId, _: &[u8]) -> bool {
        matches!(
            (role, name),
            (Role::Proposer, "agent") | (Role::Reviewer, "reviewer") | (Role::Issuer, "issuer")
        )
    }
}
pub(super) fn key(s: &str) -> ObjectId {
    ObjectId::Name(s.into())
}
pub(super) fn add(p: &mut Package, src: impl IntoIterator<Item = Source>) {
    for source in src {
        p.rows.push(source.0.clone());
        p.sources.push(source);
    }
    p.rows.sort();
    p.rows.dedup();
    p.sources.sort();
    p.sources.dedup();
    p.objects.sort();
    p.objects.dedup();
}
pub(super) fn rows(p: &mut Package, name: &str, records: Vec<(&str, Vec<Nat>)>) {
    let bytes = serde_json::to_vec(&records).unwrap();
    let len = bytes.len();
    p.objects.push((key(name), bytes));
    add(
        p,
        records.into_iter().map(|(table, args)| {
            (
                (table.into(), args),
                key(name),
                0.into(),
                Nat::from(len as u64),
                "workspace/1".into(),
            )
        }),
    );
}
pub(super) fn save(p: &mut Package, h: &mut History, log: &mut Vec<Vec<u8>>) {
    p.dictionary.sort();
    p.ids = (0..=4)
        .map(Nat::from)
        .chain(p.dictionary.iter().map(|i| i.0.clone()))
        .collect();
    let bytes = serde_json::to_vec(&p).unwrap();
    assert_eq!(h.accept(&bytes).unwrap(), *p);
    log.push(bytes);
}

pub(super) fn review_candidate(
    p: &mut Package,
    h: &History,
    prior_review: Option<(&Package, &Nat)>,
    request: &Request,
    snap: &Nat,
    claim: &Nat,
    action: &str,
) -> (Nat,Ledger) {
    let (parent, previous) = prior_review.unzip();
    let attempts = [Attempt {
        key: "attempt-1".into(),
        response: serde_json::to_vec(&json!([{"claim":claim,"label":request.categories[0].0}]))
            .unwrap(),
    }];
    let keys = request.keys(&attempts).unwrap();
    let ids = h
        .allocate(
            p.dictionary
                .iter()
                .map(|r| (r.1.clone(), r.2.clone()))
                .chain(keys),
        )
        .unwrap();
    // Document and fragment sort before the newly allocated item and task.
    for original in &p.dictionary {
        assert!(ids.contains(original));
    }
    p.dictionary = ids;
    let batch = request
        .freeze(snap, State::Finished, &attempts, |kind, k| {
            p.dictionary
                .iter()
                .find(|r| r.1 == kind && r.2 == k)
                .map(|r| r.0.clone())
        })
        .unwrap();
    p.objects.extend(batch.objects);
    add(p, batch.sources);
    let item = batch.responses[0].2[0].clone();
    let response = batch.responses[0].1.clone();
    let scope = Scope {
        snapshot: snap.clone(),
        fragment: request.fragment.clone(),
        claim: claim.clone(),
    };
    let group = scope.clone()
        .freeze(p, &BTreeSet::from([batch.task.clone()]), "review/1")
        .unwrap();
    let cert = key(&format!("scope-{}", p.release));
    p.objects.push((cert.clone(), group.bytes().to_vec()));
    let attestation = group.attest(p, "issuer", &cert, &Host).unwrap();
    add(p, group.members().cloned().chain([attestation]));
    let decision = serde_json::to_vec(&json!({"action":action,"previous":previous,
        "reviewer":"reviewer","proposer":"agent","fragment":request.fragment,
        "task":batch.task,"item":item,"claim":claim,"snapshot":snap,
        "input":batch.input,"response":response}))
    .unwrap();
    p.objects.push((key(action), decision));
    let approval = (batch.task, batch.input, response, key(action));
    p.approvals.push(approval.clone());
    let review = ReviewInput {
        snapshot: snap.clone(),
        fragment: request.fragment.clone(),
        claim: claim.clone(),
        item: item.clone(),
        approval,
    };
    let ledger=Ledger{
        certificates:vec![Certificate{
            issued_in:p.release.clone(),scope,tasks:BTreeSet::from([review.approval.0.clone()]),
            producer:"review/1".into(),issuer:"issuer".into(),object:cert,
        }],
        reviews:vec![review]
    };
    let result = approvals::project(p, parent, &ledger.reviews, &Host).unwrap();
    add(p, result);
    (item,ledger)
}

pub(super) struct Releases {
    pub log: Vec<Vec<u8>>,
    pub ledgers:Vec<Ledger>,
    pub receipts: Vec<(Publication,String)>,
    pub cases: Vec<Vec<(&'static str,Vec<Nat>,bool)>>,
}

pub(super) fn build()->Releases {
    use git_slots::{Repo,scan};
    use triai_analysis::{
        documents::{markdown,references::{Anchor,Binding,FragmentInput,Missing}},
        git::repository::Registry,
        workspace::capture::{File,Producer},
    };
    use triai_core::workspace::Target;

    let (old,new) = {
        let app=Repo::new("guide");
        let lib=Repo::new("manual");
        app.commit("[open](live/api#Open)\n");
        let stable=lib.commit("# Open\n");
        lib.commit("# Open\n\nLive guide.\n");
        let mut registry=Registry::default();
        registry.grant("app",&app.0).unwrap();
        registry.grant("lib",&lib.0).unwrap();
        let old=scan(&registry,&stable);
        lib.commit("# Closed\n");
        (old,scan(&registry,&stable))
    };
    let readers=["compat","live"].map(|slot|Producer{
        name:slot.into(),version:"md/1".into(),
        files:BTreeSet::from([File{slot:None,path:b"api".to_vec()}]),
        slots:BTreeSet::from([slot.into()]),uses_configuration:false
    });
    assert_eq!(new.affected(&old,&readers).unwrap(),BTreeSet::from(["live".to_string()]));
    assert_eq!(old.snapshot().root(),new.snapshot().root());
    assert_eq!(new.source(Some("compat"),b"api"),Some(b"# Open\n".as_slice()));
    let mut history=History::default();
    let mut log=Vec::new();
    let revision=Revision{
        document:"app/api",revision:&old.snapshot().root().commit,producer:"md/1",
        original:old.source(None,b"api").unwrap(),
    };
    let mut base=revision.markdown(&history,"input").unwrap();
    let frag=base.rows[0].1[0].clone();
    let doc=base.rows[0].1[1].clone();
    let object=base.objects[0].0.clone();
    let names=["before","after","review","claim","label","liveDoc","token","qualified","ref","heading"];
    let allocated=history.allocate(base.dictionary.iter().map(|r|(r.1.clone(),r.2.clone()))
        .chain(names.iter().map(|name|("workspace".to_string(),identity_key(&[*name]))))).unwrap();
    assert!(base.dictionary.iter().all(|r|allocated.contains(r)));
    let id=|name:&str|allocated.iter().find(|r|r.1=="workspace" && r.2==identity_key(&[name])).unwrap().0.clone();
    base.dictionary=allocated.clone();
    save(&mut base,&mut history,&mut log);
    let request=Request{
        fragment:frag.clone(),fragment_bytes:revision.original.to_vec(),
        model_version:"model/1".into(),prompt:b"classify".to_vec(),tools:b"[]".to_vec(),
        categories:vec![(id("label"),"Design".into())],
    };
    // The reviewer rejects the same fragment and candidate once, independently
    // of which Git snapshot supplies its outbound link.
    base.release="before".into();
    base.parent=history.head().map(str::to_owned);
    let (item,ledger)=review_candidate(&mut base,&history,None,&request,&id("review"),&id("claim"),"reject");
    let mut receipts=Vec::new();
    for (capture,name,generation) in [(&old,"before",1u64),(&new,"after",2u64)] {
        let mut p=base.clone();
        p.release=name.into();
        p.parent=history.head().map(str::to_owned);
        let publication=Publication{
            release:p.release.clone(),review_manifest:"review/1".into(),runs:BTreeSet::new(),
            target:Target{generation,fingerprint:capture.snapshot().fingerprint()},
        };
        p.objects.push((key(&format!("manifest-{name}")),capture.snapshot().archive(&publication).unwrap()));
        assert_eq!(capture.source(None,b"api"),Some(revision.original));
        let live=capture.source(Some("live"),b"api").unwrap();
        let external=key(&capture.snapshot().dependency("live").unwrap().commit);
        p.objects.push((external.clone(),live.to_vec()));
        let headings=markdown::fragments(live).unwrap();
        add(&mut p,headings.into_iter().filter(|h|h.anchor.as_deref()==Some("Open")).map(|h|(
            ("sectionAnchor".into(),vec![id("liveDoc"),id("token"),id("heading")]),
            external.clone(),Nat::from(h.bytes.start as u64),Nat::from(h.bytes.end as u64),"md/1".into()
        )));
        rows(&mut p,&format!("ranges-{name}"),vec![
            ("releaseNo",vec![id(name),generation.into()]),
            ("releaseNo",vec![id("review"),3.into()]),
            ("docRange",vec![doc.clone(),0.into(),4.into()]),
        ]);
        let report=FragmentInput{
            package:&p,snapshot:&id(name),document:&doc,fragment:&frag,object:&object,
            span:0..revision.original.len(),producer:"md/1",
        }.extract(|link,_|{
            assert_eq!(link,"live/api#Open");
            Some(Binding{reference:id("ref"),code_bound:false,anchor:Some(Anchor{
                document:id("liveDoc"),token:id("token"),qualified:id("qualified")
            })})
        },None).unwrap();
        if name=="before" {assert!(report.unresolved.is_empty());}
        else {assert!(matches!(report.unresolved.as_slice(),[Missing::Link(_)]));}
        add(&mut p,report.sources);
        save(&mut p,&mut history,&mut log);
        receipts.push((publication,capture.snapshot().dependency("live").unwrap().commit.clone()));
    }
    let cases=["before","after"].into_iter().map(|name|vec![
        ("R56",vec![id(name),frag.clone(),id("heading")],name=="before"),
        ("R68",vec![id("review"),item.clone(),id("claim")],true),
        ("R61",vec![id("review"),frag.clone(),id("label"),id("claim")],false)
    ]).collect();
    Releases{log,receipts,cases,ledgers:vec![Ledger::default(),ledger.clone(),ledger]}
}
