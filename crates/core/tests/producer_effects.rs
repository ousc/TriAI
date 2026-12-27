//! Hand-labelled projected control-flow, points-to and protocol captures.
//! Allocation cardinality and unconditionality have different producers.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

const CONTROL: &str = r#"{"function":0,"entry":0,"result":3,"exit":4,
    "falling_roles":[1],"exceptions":[[0,2]]}"#;
const HEAP: &str = r#"[[1,1,"one"],[2,2,"many"]]"#;
const ACCESSES: &str = r#"[
    [0,"write",1,4,"conditional"],[0,"write",2,4,"conditional"],
    [1,"write",1,4,"conditional"],[2,"write",2,4,"always"],
    [3,"read",1,4,"always"],[3,"read",2,4,"always"]
]"#;
const WIRE: &str = r#"{"sender":0,"sent_field":4,"consumer":3,"read_field":2}"#;

#[derive(Deserialize)]
struct Control {
    function: u64,
    entry: u64,
    result: u64,
    exit: u64,
    falling_roles: Vec<u64>,
    exceptions: Vec<[u64; 2]>,
}

#[derive(Deserialize)]
struct Wire {
    sender: u64,
    sent_field: u64,
    consumer: u64,
    read_field: u64,
}

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn projected() -> Vec<Row> {
    let c: Control = serde_json::from_str(CONTROL).unwrap();
    let wire: Wire = serde_json::from_str(WIRE).unwrap();
    let mut facts = vec![
        row("inputOf", &[c.function, c.entry]),
        row("outputOf", &[c.function, c.result]),
        row("exitOf", &[0, c.exit]),
        row("sendsField", &[wire.sender, 0, wire.sent_field]),
        row("readsField", &[wire.consumer, wire.read_field]),
    ];
    facts.extend(
        c.falling_roles
            .iter()
            .map(|role| row("fallsThrough", &[*role])),
    );
    facts.extend(c.exceptions.iter().map(|pair| row("raises", pair)));
    for (origin, object, count) in serde_json::from_str::<Vec<(u64, u64, String)>>(HEAP).unwrap() {
        facts.push(row("allocation", &[origin, object]));
        if count == "one" {
            facts.push(row("singletonObject", &[object]));
        }
    }
    type Access = (u64, String, u64, u64, String);
    for (op, mode, value, field, guard) in serde_json::from_str::<Vec<Access>>(ACCESSES).unwrap() {
        let write = match mode.as_str() {
            "write" => 1,
            "read" => 0,
            _ => panic!("unexpected access"),
        };
        facts.push(row("operand", &[op, write, value, field]));
        if write == 1 && guard == "always" {
            facts.push(row("unconditional", &[op]));
        }
    }
    facts.sort();
    facts
}

#[test]
fn a_kill_needs_independent_proof_of_both_singleton_and_unconditional_write() {
    let mut actual = vec![
        row("allocation", &[1, 1]),
        row("allocation", &[2, 2]),
        row("singletonObject", &[1]),
        row("exitOf", &[0, 4]),
        row("inputOf", &[0, 0]),
        row("outputOf", &[0, 3]),
        row("raises", &[0, 2]),
        row("fallsThrough", &[1]),
        row("unconditional", &[2]),
        row("operand", &[0, 1, 1, 4]),
        row("operand", &[0, 1, 2, 4]),
        row("operand", &[1, 1, 1, 4]),
        row("operand", &[2, 1, 2, 4]),
        row("operand", &[3, 0, 1, 4]),
        row("operand", &[3, 0, 2, 4]),
        row("sendsField", &[0, 0, 4]),
        row("readsField", &[3, 2]),
    ];
    actual.sort();
    let truth = projected();
    assert_eq!(actual, truth);
    let mut context = vec![
        row("validTarget", &[0]),
        row("targetUnit", &[0, 0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 1]),
        row("handler", &[0, 2, 4]),
        row("recordBody", &[0, 1]),
        row("fieldSlot", &[1, 3, 4]),
        row("inDeployment", &[0, 1]),
        row("regionOwner", &[0, 2, 0]),
        row("writeRegion", &[0, 2, 0, 0, 1, 0]),
        row("readRegion", &[3, 2, 0, 0, 1, 0]),
        row("fieldMapping", &[0, 3, 4, 2]),
    ];
    for op in 0..4 {
        context.extend([
            row("rangeAt", &[op, 0, 0, 1]),
            row("tokenRole", &[op, 1]),
            row("adjacentStmt", &[op, op + 1]),
        ]);
    }
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=4).map(Nat::from).collect();
    let solve = |facts: &[Row]| {
        let mut rows = context.clone();
        rows.extend_from_slice(facts);
        Evaluator::new(&plan, &ids, &rows, 10_000_000).unwrap()
    };
    let ev = solve(&actual);
    for (rule, args, want) in [
        ("R22", &[0, 0, 4][..], true),
        ("R22", &[0, 0, 1], true),
        ("R22", &[0, 1, 4], false),
        ("R23", &[0, 0, 3], true),
        ("R23", &[0, 0, 4], false),
        ("R24", &[0, 3, 0, 1, 4], true),
        ("R24", &[0, 3, 1, 1, 4], false),
        ("R27", &[0, 0, 0, 3], true),
        ("R27", &[0, 0, 3, 0], false),
        ("R35", &[4, 3], true),
        ("R35", &[2, 0], false),
    ] {
        assert_eq!(
            ev.member(rule, &row(rule, args).1),
            Ok(want),
            "{rule} {args:?}"
        );
    }
    for (invented, object) in [
        (row("unconditional", &[1]), 1),
        (row("singletonObject", &[2]), 2),
    ] {
        assert!(!truth.contains(&invented));
        let mut forged = actual.clone();
        forged.push(invented);
        let wrong = solve(&forged);
        for obj in [1, 2] {
            let args = [0, 0, 3, obj, 4].map(Nat::from);
            assert!(ev.member("R25", &args).unwrap());
            assert_eq!(wrong.member("R25", &args), Ok(obj != object));
        }
    }
}
