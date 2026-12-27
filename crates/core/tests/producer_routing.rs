//! Frozen deployment manifests and independently recorded virtual maps.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Route {
    operation: u64,
    sender: u64,
    receiver: u64,
    gate: u64,
}
#[derive(Deserialize)]
struct Gate {
    gate: u64,
    context: u64,
    enabled: bool,
    evidence: String,
}
#[derive(Deserialize)]
struct Deployment {
    deployment: u64,
    contexts: Vec<[u64; 2]>,
    routes: Vec<Route>,
    emits: Vec<[u64; 2]>,
    accepts: Vec<[u64; 2]>,
    gates: Vec<Gate>,
}
#[derive(Deserialize)]
struct Mapping {
    instance: u64,
    object: u64,
    generation: u64,
    base: u64,
    offset: u64,
    length: u64,
}
#[derive(Deserialize)]
struct Access {
    instance: u64,
    endpoint: u64,
    address: u64,
    size: u64,
    write: bool,
}
#[derive(Deserialize)]
struct Regions {
    context: u64,
    owners: Vec<[u64; 2]>,
    mappings: Vec<Mapping>,
    accesses: Vec<Access>,
}

const DEPLOYMENTS: &str = r#"[
 {"deployment":1,"contexts":[[0,1]],"routes":[{"operation":0,"sender":0,"receiver":1,"gate":2}],
  "emits":[[0,0]],"accepts":[[1,0]],"gates":[{"gate":2,"context":0,"enabled":true,"evidence":"prod.flags"}]},
 {"deployment":2,"contexts":[[1,2]],"routes":[{"operation":0,"sender":0,"receiver":1,"gate":2}],
  "emits":[[0,1]],"accepts":[[1,1]],"gates":[{"gate":2,"context":1,"enabled":false,"evidence":"dev.flags"}]}
]"#;
const REGIONS: &str = r#"{
 "context":0,"owners":[[1,1],[1,2]],
 "mappings":[
   {"instance":0,"object":1,"generation":1,"base":4096,"offset":0,"length":2},
   {"instance":1,"object":1,"generation":1,"base":8192,"offset":0,"length":2},
   {"instance":2,"object":1,"generation":2,"base":4096,"offset":0,"length":2}],
 "accesses":[
   {"instance":0,"endpoint":2,"address":4096,"size":1,"write":true},
   {"instance":1,"endpoint":1,"address":8193,"size":1,"write":false},
   {"instance":1,"endpoint":2,"address":8192,"size":2,"write":false},
   {"instance":2,"endpoint":0,"address":4096,"size":1,"write":false}]
}"#;
const PROJECTION: &str = r#"[
 ["accepts",[1,0]],["accepts",[1,1]],["emits",[0,0]],["emits",[0,1]],
 ["gateValue",[2,0,1]],["gateValue",[2,1,0]],["inDeployment",[0,1]],["inDeployment",[1,2]],
 ["readRegion",[0,1,2,0,1,0]],["readRegion",[1,1,1,1,2,0]],["readRegion",[2,1,1,0,2,0]],
 ["regionOwner",[0,1,1]],["regionOwner",[0,1,2]],["route",[1,0,0,1,2]],["route",[2,0,0,1,2]],
 ["writeRegion",[2,1,1,0,1,0]]
]"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archive() -> Vec<Row> {
    let mut rows = Vec::new();
    for d in serde_json::from_str::<Vec<Deployment>>(DEPLOYMENTS).unwrap() {
        for pair in d.contexts {
            assert_eq!(pair[1], d.deployment);
            rows.push(row("inDeployment", &pair));
        }
        for e in d.emits {
            rows.push(row("emits", &e));
        }
        for e in d.accepts {
            rows.push(row("accepts", &e));
        }
        for g in d.gates {
            assert!(!g.evidence.is_empty());
            rows.push(row("gateValue", &[g.gate, g.context, u64::from(g.enabled)]));
        }
        for r in d.routes {
            rows.push(row(
                "route",
                &[d.deployment, r.operation, r.sender, r.receiver, r.gate],
            ));
        }
    }
    let r: Regions = serde_json::from_str(REGIONS).unwrap();
    for [obj, generation] in r.owners {
        rows.push(row("regionOwner", &[r.context, obj, generation]));
    }
    for a in r.accesses {
        let m = r
            .mappings
            .iter()
            .find(|m| {
                m.instance == a.instance
                    && m.base <= a.address
                    && a.address + a.size <= m.base + m.length
            })
            .unwrap();
        let start = a.address - m.base + m.offset;
        rows.push(row(
            if a.write { "writeRegion" } else { "readRegion" },
            &[
                a.endpoint,
                m.object,
                m.generation,
                start,
                start + a.size,
                r.context,
            ],
        ));
    }
    rows.sort();
    rows
}

#[test]
fn route_gates_and_half_open_ranges_are_context_local() {
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=2).map(Nat::from).collect();
    let reference = archive();
    let expected: Vec<Row> = serde_json::from_str(PROJECTION).unwrap();
    assert_eq!(expected, reference);
    for fault in ["none", "borrowed", "reverse", "expanded", "reused", "owner"] {
        let mut rows = expected.clone();
        match fault {
            "borrowed" => rows[5].1[2] = rows[4].1[2].clone(),
            "reverse" => rows[13].1.swap(2, 3),
            "expanded" => rows[15].1[4] = 2.into(),
            "reused" => rows[8].1[2] = 1.into(),
            "owner" => rows[11].1[0] = 1.into(),
            _ => {}
        }
        assert_eq!(rows == reference, fault == "none");
        rows.extend([
            row("annotation", &[0, 0]),
            row("annotation", &[1, 1]),
            row("protocolTag", &[0, 0, 0]),
            row("protocolTag", &[1, 0, 1]),
            row("descriptor", &[0, 1, 0, 0, 1]),
            row("endpointSpec", &[0, 1, 0, 0, 1]),
            row("endpointSpec", &[1, 1, 0, 0, 1]),
        ]);
        let eval = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
        for (args, connected) in [
            ([0, 1, 0], fault != "reverse"),
            ([0, 1, 1], fault == "borrowed"),
            ([1, 0, 0], false),
            ([2, 1, 0], fault == "expanded"),
            ([2, 0, 0], fault == "reused"),
            ([2, 2, 0], fault != "owner"),
        ] {
            assert_eq!(
                eval.member("R33", &row("", &args).1),
                Ok(connected),
                "{fault}: {args:?}"
            );
        }
    }
}
