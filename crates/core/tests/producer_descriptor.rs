//! Version-qualified identifiers supplied by the protocol dictionary.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Operation {
    service: u64,
    verb: u64,
    path: u64,
    version: u64,
}
#[derive(Deserialize)]
struct Binding {
    endpoint: u64,
    attribute: u64,
    operation: u64,
    direction: String,
}
#[derive(Deserialize)]
struct Rpc {
    binding: Binding,
    descriptor: Operation,
    endpoint_spec: Operation,
}
#[derive(Deserialize)]
struct Record {
    protocol: u64,
    group: u64,
    slots: Vec<[u64; 2]>,
}
#[derive(Deserialize)]
struct Mapping {
    sender: u64,
    receiver: u64,
    field: u64,
    target: u64,
}
#[derive(Deserialize)]
struct Archive {
    rpc: Vec<Rpc>,
    records: Vec<Record>,
    mappings: Vec<Mapping>,
}

const SOURCE: &str = r#"{
  "rpc":[
    {"binding":{"instance":0,"endpoint":0,"attribute":0,"operation":0,"direction":"send"},
     "descriptor":{"service":2,"verb":1,"path":0,"version":1},
     "endpoint_spec":{"service":2,"verb":1,"path":0,"version":1}},
    {"binding":{"instance":1,"endpoint":1,"attribute":1,"operation":0,"direction":"receive"},
     "descriptor":{"service":2,"verb":1,"path":0,"version":1},
     "endpoint_spec":{"service":2,"verb":1,"path":0,"version":1}},
    {"binding":{"instance":2,"endpoint":2,"attribute":2,"operation":1,"direction":"receive"},
     "descriptor":{"service":2,"verb":1,"path":0,"version":2},
     "endpoint_spec":{"service":2,"verb":1,"path":0,"version":2}}
  ],
  "records":[{"protocol":0,"group":0,"slots":[[2,0]]},{"protocol":1,"group":1,"slots":[[2,1]]}],
  "mappings":[{"sender":0,"receiver":1,"field":0,"target":2}]
}"#;

const PROJECTION: &str = r#"[
  ["descriptor",[0,2,1,0,1]],["descriptor",[1,2,1,0,2]],
  ["endpointSpec",[0,2,1,0,1]],["endpointSpec",[1,2,1,0,1]],["endpointSpec",[2,2,1,0,2]],
  ["fieldMapping",[0,1,0,2]],["fieldSlot",[0,2,0]],["fieldSlot",[1,2,1]],
  ["protocolTag",[0,0,0]],["protocolTag",[1,0,1]],["protocolTag",[2,1,1]],
  ["recordBody",[0,0]],["recordBody",[1,1]]
]"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archive() -> Vec<Row> {
    let data: Archive = serde_json::from_str(SOURCE).unwrap();
    let mut rows = Vec::new();
    for rpc in data.rpc {
        let b = rpc.binding;
        let role = match b.direction.as_str() {
            "send" => 0,
            "receive" => 1,
            _ => panic!("unknown direction"),
        };
        rows.push(row("protocolTag", &[b.attribute, b.operation, role]));
        for (name, id, op) in [
            ("descriptor", b.operation, rpc.descriptor),
            ("endpointSpec", b.endpoint, rpc.endpoint_spec),
        ] {
            rows.push(row(name, &[id, op.service, op.verb, op.path, op.version]));
        }
    }
    for rec in data.records {
        rows.push(row("recordBody", &[rec.protocol, rec.group]));
        for [number, field] in rec.slots {
            rows.push(row("fieldSlot", &[rec.group, number, field]));
        }
    }
    for m in data.mappings {
        rows.push(row(
            "fieldMapping",
            &[m.sender, m.receiver, m.field, m.target],
        ));
    }
    rows.sort();
    rows.dedup();
    rows
}

#[test]
fn independent_versions_roles_and_wire_numbers() {
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=2).map(Nat::from).collect();
    let reference = archive();
    let expected: Vec<Row> = serde_json::from_str(PROJECTION).unwrap();
    assert_eq!(expected, reference);
    for fault in [
        "none",
        "version",
        "position",
        "direction",
        "target",
        "group",
    ] {
        let mut rows = expected.clone();
        match fault {
            "version" => rows[3].1[4] = 2.into(),
            "position" => rows[6].1[1] = 0.into(),
            "direction" => rows[9].1[2] = 0.into(),
            "target" => rows[5].1[3] = 1.into(),
            "group" => rows[11].1[1] = 1.into(),
            _ => {}
        }
        assert_eq!(rows == reference, fault == "none");
        rows.extend([
            row("annotation", &[0, 0]),
            row("annotation", &[1, 1]),
            row("annotation", &[2, 2]),
            row("inDeployment", &[0, 1]),
            row("route", &[1, 0, 0, 1, 0]),
            row("gateValue", &[0, 0, 1]),
            row("emits", &[0, 0]),
            row("accepts", &[1, 0]),
            row("sendsField", &[0, 0, 0]),
            row("readsField", &[1, 2]),
        ]);
        let eval = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
        assert_eq!(
            eval.member("R29", &row("", &[1, 0, 1]).1),
            Ok(fault != "direction")
        );
        assert_eq!(
            eval.member("R30", &row("", &[0, 0, 2]).1),
            Ok(!matches!(fault, "position" | "group"))
        );
        assert_eq!(eval.member("R30", &row("", &[1, 1, 2]).1), Ok(true));
        assert_eq!(eval.member("R30", &row("", &[1, 0, 2]).1), Ok(false));
        assert_eq!(
            eval.member("R32", &row("", &[1, 0, 1]).1),
            Ok(!matches!(fault, "direction" | "version"))
        );
        assert_eq!(eval.member("R32", &row("", &[2, 1, 1]).1), Ok(true));
        // R35 uses existence of a slot. Only R30 checks its actual wire number.
        assert_eq!(
            eval.member("R35", &row("", &[0, 1]).1),
            Ok(matches!(fault, "none" | "position")),
            "{fault}"
        );
    }
}
