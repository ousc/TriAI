//! Frozen method table and ABI manifest for logical IDs, independently of R18/R31.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Method {
    owner: u64,
    id: u64,
    slot: Option<u64>,
    body: bool,
    is_static: bool,
}

const METHODS: &str = r#"[
    {"owner":0,"id":2,"slot":5,"body":true,"is_static":false},
    {"owner":1,"id":3,"slot":5,"body":true,"is_static":false},
    {"owner":0,"id":4,"slot":null,"body":true,"is_static":true}
]"#;
const SEALED: &[u64] = &[1];
const ABI: &str = r#"{"declaration":4,"symbol":6,"calling_convention":1,"args":3,"result":7}"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

#[test]
fn override_retains_slot_and_only_the_real_static_method_is_static() {
    let methods: Vec<Method> = serde_json::from_str(METHODS).unwrap();
    let abi: std::collections::BTreeMap<String, u64> = serde_json::from_str(ABI).unwrap();
    let mut expected = vec![row(
        "foreignSig",
        &[
            abi["declaration"],
            abi["symbol"],
            abi["calling_convention"],
            abi["args"],
            abi["result"],
        ],
    )];
    expected.extend(SEALED.iter().map(|id| row("sealedType", &[*id])));
    for m in &methods {
        if let Some(slot) = m.slot {
            expected.push(row("slotKey", &[m.id, slot]));
        }
        if m.is_static {
            expected.push(row("staticMethod", &[m.id]));
        }
        if m.body {
            expected.push(row("concrete", &[m.id]));
        }
    }
    expected.sort();
    let mut actual = vec![
        row("concrete", &[2]),
        row("concrete", &[3]),
        row("concrete", &[4]),
        row("staticMethod", &[4]),
        row("slotKey", &[2, 5]),
        row("slotKey", &[3, 5]),
        row("sealedType", &[1]),
        row("foreignSig", &[4, 6, 1, 3, 7]),
    ];
    actual.sort();
    assert_eq!(actual, expected);
    let mut context = vec![
        row("validTarget", &[0]),
        row("targetUnit", &[0, 0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 1]),
        row("typeDecl", &[0]),
        row("typeDecl", &[1]),
        row("bodyScope", &[0, 0]),
        row("bodyScope", &[1, 1]),
        row("lexical", &[0, 0, 0]),
        row("baseClause", &[1, 2]),
        row("headToken", &[2, 7]),
        row("typeArgs", &[2, 0]),
        row("tokenRole", &[0, 3]),
        row("tokenRole", &[1, 3]),
        row("enclosing", &[0, 3]),
        row("enclosing", &[1, 3]),
        row("calleeName", &[0, 5]),
        row("calleeName", &[1, 6]),
        row("receiverAt", &[0, 3]),
        row("typeVariable", &[3]),
        row("literalType", &[3, 1]),
        row("loaded", &[0, 4, 2]),
        row("exportSig", &[2, 6, 1, 3, 7]),
        row("debugOrigin", &[2, 6, 4]),
    ];
    for m in &methods {
        context.push(row("lexical", &[m.id, m.owner, 0]));
    }
    for id in 0..=7 {
        context.push(row("rangeAt", &[id, 0, 0, 1]));
    }
    for (reference, decl) in [(5, 2), (6, 4), (7, 0)] {
        context.extend([
            row("lexical", &[reference, 0, 1]),
            row("spelling", &[reference, decl, 0]),
            row("spelling", &[decl, decl, 0]),
            row("completeScope", &[0, reference]),
        ]);
    }
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=7).map(Nat::from).collect();
    let solve = |facts: &[Row]| {
        let mut rows = context.clone();
        rows.extend_from_slice(facts);
        Evaluator::new(&plan, &ids, &rows, 10_000_000).unwrap()
    };
    let ev = solve(&actual);
    assert!(ev.member("R15", &[0, 1, 0, 0].map(Nat::from)).unwrap());
    assert!(ev.member("R18", &[0, 0, 3].map(Nat::from)).unwrap());
    assert!(!ev.member("R18", &[0, 0, 2].map(Nat::from)).unwrap());
    assert!(ev.member("R18", &[0, 1, 4].map(Nat::from)).unwrap());
    assert!(ev.member("R31", &[0, 4, 4].map(Nat::from)).unwrap());
    for (extra, rule, args, want) in [
        (row("staticMethod", &[2]), "R18", &[0, 0, 2][..], true),
        (row("sealedType", &[0]), "R15", &[0, 1, 0, 0], false),
    ] {
        assert!(!expected.contains(&extra));
        let mut forged = actual.clone();
        forged.push(extra);
        assert_eq!(solve(&forged).member(rule, &row(rule, args).1), Ok(want));
    }
    actual.retain(|(name, _)| name != "foreignSig");
    actual.push(row("foreignSig", &[4, 6, 1, 3, 6]));
    actual.sort();
    assert_ne!(actual, expected);
    assert!(
        !solve(&actual)
            .member("R31", &[0, 4, 4].map(Nat::from))
            .unwrap()
    );
}
