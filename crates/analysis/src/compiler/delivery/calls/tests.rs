use super::super::{Error, Kind, Pinned, Sidecar};
use crate::{
    compiler::bridge::Accepted,
    projection::{Error as Invalid, fixture::data},
    publish::{Policy, prepare},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use triai_core::package::{History, Nat, identity_key};

// Called with the two independently pinned before.cj / before.ets fixtures.
pub(crate) fn check_delivery(
    pinned: &Pinned<'_>, accepted: &Accepted, source: &[u8], declaration: usize, policy: &Policy,
) {
    let text = std::str::from_utf8(source).unwrap();
    let site = text.rfind("lookup(id)").unwrap();
    let node = |id: u64, start: usize, width: usize|
        json!({"id":id, "span":{"start":start,"end":start+width}});
    let events = [
        json!({"Method":{
            "declaration":node(1,declaration,6),"slot":null,"static_dispatch":true,
            "concrete":true,"parameters":[[node(2,declaration+7,2),3]]
        }}),
        json!({"Call":{
            "owner":4,"site":node(5,site,10),"reference":node(6,site,6),"receiver":null,
            "written_count":1,"expanded":[{"value":node(7,site+7,2),"ty":3,"written_position":0}]
        }}),
    ];
    let mut wire: Value = serde_json::from_slice(&data(accepted.archive(), &events)).unwrap();
    wire["events"][0]["span"] = json!({"start":declaration,"end":declaration+9});
    wire["events"][1]["span"] = json!({"start":site,"end":site+10});
    let dictionary = (1u64..=7).map(|id| (
        Nat::from(id), ("symbol".into(), identity_key(&["calls", &id.to_string()])),
    )).collect::<BTreeMap<_, _>>();
    let run = |input: &Value, dictionary: &BTreeMap<_, _>, authorized: bool| {
        let raw = serde_json::to_vec(input).unwrap();
        let view = Sidecar { kind: Kind::Calls, raw: &raw, dictionary };
        pinned.project(accepted, view, |_, s| {
            authorized && s.kind == Kind::Calls && s.raw == raw && s.dictionary == dictionary
        })
    };
    assert!(matches!(run(&wire, &dictionary, false), Err(Error::Unauthorized)));
    let delivered = run(&wire, &dictionary, true).unwrap();
    let package = prepare(&History::default(), "calls", policy, &delivered.captures).unwrap();
    for name in ["formalAt","formalArity","staticMethod","enclosing","calleeName","syntaxChild",
                 "callArity","childAt","parameterType","expects"] {
        assert_eq!(package.sources.iter().filter(|s| s.0.0 == name).count(), 2);
    }
    assert!(!package.rows.iter().any(|r| r.0 == "completeScope"));
    let mut invalid = dictionary.clone();
    invalid.insert(7.into(), dictionary[&Nat::from(2)].clone());
    assert!(matches!(run(&wire, &invalid, true), Err(Error::Projection(Invalid::Inconsistent))));
    invalid.remove(&Nat::from(7));
    assert!(matches!(run(&wire, &invalid, true), Err(Error::Package(_))));
    let mut broken = wire.clone();
    broken["events"][1]["event"]["Call"]["expanded"][0]["written_position"] = json!(1);
    assert!(matches!(run(&broken, &dictionary, true), Err(Error::Projection(Invalid::Inconsistent))));
    let mut broken = wire.clone();
    broken["events"][1]["event"]["Call"]["reference"]["span"]["start"] = json!(0);
    assert!(matches!(run(&broken, &dictionary, true), Err(Error::Projection(Invalid::InvalidSpan))));
    let mut broken = wire.clone();
    broken["events"][1]["event"]["Call"].as_object_mut().unwrap().remove("expanded");
    assert!(matches!(run(&broken, &dictionary, true), Err(Error::Projection(Invalid::InvalidBytes))));
    let mut broken = wire.clone();
    broken["events"][0]["event"]["Method"]["completeScope"] = json!(true);
    assert!(matches!(run(&broken, &dictionary, true), Err(Error::Projection(Invalid::InvalidBytes))));
    wire["events"][1]["event"]["Call"]["expanded"] = Value::Null;
    let partial = run(&wire, &dictionary, true).unwrap();
    let report = partial.checked.report();
    assert!(report.diagnostics.iter().any(|d| d.message == "incomplete argument expansion"));
    assert!(!report.facts.iter().any(|((name, _), _)| matches!(name.as_str(),
        "callArity" | "childAt" | "syntaxChild" | "expects")));
}
