//! Archived event headers, payloads and capture manifest. Correlations do not
//! supply parent roles. Attempts 0 and 1 independently reuse sequence 19.
use serde::Deserialize;
use std::collections::BTreeMap;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Observation {
    object: u64,
    effect: u64,
    value: u64,
}
#[derive(Deserialize)]
struct Parent {
    group: u64,
    role: u64,
    target: u64,
}
#[derive(Deserialize)]
struct Event {
    run: u64,
    instance: u64,
    attempt: u64,
    sequence: u64,
    stage: u64,
    key: u64,
    observations: Vec<Observation>,
    parents: Vec<Parent>,
}
#[derive(Deserialize)]
struct Link {
    run: u64,
    parent: u64,
    child: u64,
    role: u64,
}
#[derive(Deserialize)]
struct Archive {
    events: Vec<Event>,
    links: Vec<Link>,
    snapshot: u64,
    captured: Vec<u64>,
    scope: u64,
    instances: Vec<u64>,
}

const SOURCE: &str = r#"{
 "events":[
   {"run":0,"instance":0,"attempt":0,"sequence":19,"stage":0,"key":0,"parents":[],"observations":[]},
   {"run":0,"instance":0,"attempt":1,"sequence":19,"stage":0,"key":0,"parents":[],"observations":[]},
   {"run":0,"instance":1,"attempt":0,"sequence":20,"stage":1,"key":1,
    "parents":[{"group":0,"role":0,"target":0},{"group":0,"role":1,"target":3}],"observations":[]},
   {"run":0,"instance":2,"attempt":0,"sequence":21,"stage":2,"key":2,
    "parents":[{"group":0,"role":0,"target":1}],"observations":[{"object":0,"effect":1,"value":3}]}],
 "links":[{"run":0,"parent":0,"child":1,"role":0},{"run":0,"parent":3,"child":1,"role":1},
          {"run":0,"parent":1,"child":2,"role":0},{"run":0,"parent":3,"child":2,"role":0}],
 "snapshot":1,"captured":[0,1,2,3],"scope":2,"instances":[0,1,2]
}"#;
const PROJECTION: &str = r#"[
 ["captured",[1,0]],["captured",[1,1]],["captured",[1,2]],["captured",[1,3]],
 ["correlation",[0,0,1,0]],["correlation",[0,1,2,0]],["correlation",[0,3,1,1]],["correlation",[0,3,2,0]],
 ["coveredInstance",[2,0]],["coveredInstance",[2,1]],["coveredInstance",[2,2]],
 ["eventKey",[0,0]],["eventKey",[1,1]],["eventKey",[2,2]],["eventKey",[3,0]],
 ["eventRow",[0,0,0,0,0]],["eventRow",[0,1,0,1,1]],["eventRow",[0,2,0,2,2]],["eventRow",[0,3,1,0,0]],
 ["observation",[2,2,0,1,3]],
 ["parentInput",[1,0,0,0]],["parentInput",[1,0,1,3]],["parentInput",[2,0,0,1]]
]"#;
fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archive() -> Vec<Row> {
    let mut dictionary = BTreeMap::from([
        ((0, 0, 0, 19), 0),
        ((0, 0, 1, 19), 3),
        ((0, 1, 0, 20), 1),
        ((0, 2, 0, 21), 2),
    ]);
    let a: Archive = serde_json::from_str(SOURCE).unwrap();
    let mut rows = Vec::new();
    for e in a.events {
        let id = dictionary
            .remove(&(e.run, e.instance, e.attempt, e.sequence))
            .unwrap();
        rows.push(row(
            "eventRow",
            &[e.run, id, e.attempt, e.instance, e.stage],
        ));
        rows.push(row("eventKey", &[id, e.key]));
        for o in e.observations {
            rows.push(row(
                "observation",
                &[id, e.instance, o.object, o.effect, o.value],
            ));
        }
        for p in e.parents {
            rows.push(row("parentInput", &[id, p.group, p.role, p.target]));
        }
    }
    assert!(dictionary.is_empty());
    for l in a.links {
        rows.push(row("correlation", &[l.run, l.parent, l.child, l.role]));
    }
    for id in a.captured {
        rows.push(row("captured", &[a.snapshot, id]));
    }
    for inst in a.instances {
        rows.push(row("coveredInstance", &[a.scope, inst]));
    }
    rows.sort();
    rows
}

#[test]
fn attempts_parent_groups_and_observation_ownership() {
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=3).map(Nat::from).collect();
    let reference = archive();
    let expected: Vec<Row> = serde_json::from_str(PROJECTION).unwrap();
    assert_eq!(expected, reference);
    for fault in [
        "none",
        "attempt",
        "role",
        "instance",
        "capture",
        "scope",
        "run",
        "correlation",
    ] {
        let mut rows = expected.clone();
        match fault {
            "attempt" => rows[18].1[2] = 0.into(),
            "role" => rows[20].1[2] = 2.into(),
            "instance" => rows[19].1[1] = 1.into(),
            "capture" => rows[2].1[0] = 0.into(),
            "scope" => rows[10].1[0] = 0.into(),
            "run" => rows[18].1[0] = 1.into(),
            "correlation" => rows[5].1[3] = 1.into(),
            _ => {}
        }
        assert_eq!(rows == reference, fault == "none");
        rows.extend([row("closedGroup", &[1, 0]), row("closedGroup", &[2, 0])]);
        let eval = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
        assert_eq!(eval.member("R34", &row("", &[1, 1, 0]).1), Ok(true));
        assert_eq!(
            eval.member("R34", &row("", &[1, 1, 3]).1),
            Ok(fault != "run")
        );
        assert_eq!(eval.member("R34", &row("", &[2, 1, 3]).1), Ok(false));
        assert_eq!(
            eval.member("R40", &row("", &[2, 0, 1]).1),
            Ok(fault != "instance")
        );
        let hit = !matches!(fault, "capture" | "scope");
        assert_eq!(eval.member("R65", &row("", &[1, 0, 2, 2, 1]).1), Ok(hit));
        assert_eq!(eval.member("R65", &row("", &[1, 0, 2, 2, 2]).1), Ok(!hit));
        assert_eq!(eval.member("R66", &row("", &[1, 0]).1), Ok(fault != "run"));
        // Changing an attempt can leave the chain reachable. Only the
        // independent source comparison detects that loss of identity.
        let path = !matches!(fault, "role" | "instance" | "run" | "correlation");
        assert_eq!(
            eval.member("R81", &row("", &[0, 0, 2, 0]).1),
            Ok(path),
            "{fault}"
        );
    }
}
