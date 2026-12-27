//! Compiler captures with independently assigned names, scopes and argument order.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

const REPORT: &str = r#"{
  "types": [[4,"pkg","Pair"],[6,"pkg","T"],[7,"left","State"],[8,"right","State"]],
  "variables": [0,1,5,7,8],
  "literals": [[0,4],[7,7],[8,8]],
  "equalities": [[0,5]],
  "annotation": [3,6],
  "instance": [0,[7,8]],
  "signature": [1,[8,7]],
  "use_site": [2,[8,7]]
}"#;

#[derive(Deserialize)]
struct Capture {
    types: Vec<(u64, String, String)>,
    variables: Vec<u64>,
    literals: Vec<[u64; 2]>,
    equalities: Vec<[u64; 2]>,
    annotation: [u64; 2],
    instance: (u64, Vec<u64>),
    signature: (u64, Vec<u64>),
    use_site: (u64, Vec<u64>),
}

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn expected(report: &Capture) -> Vec<Row> {
    let mut facts = vec![row("renderedType", &report.annotation)];
    facts.extend(report.types.iter().map(|t| row("typeDecl", &[t.0])));
    facts.extend(report.variables.iter().map(|v| row("typeVariable", &[*v])));
    facts.extend(report.literals.iter().map(|v| row("literalType", v)));
    facts.extend(report.equalities.iter().map(|v| row("sameType", v)));
    for (name, (owner, types)) in [
        ("instanceArg", &report.instance),
        ("parameterType", &report.signature),
        ("expects", &report.use_site),
    ] {
        for (slot, ty) in types.iter().enumerate() {
            facts.push(row(name, &[*owner, slot as u64, *ty]));
        }
    }
    facts.sort();
    facts
}

#[test]
fn distinct_nominal_types_and_positional_instantiation() {
    let source: Capture = serde_json::from_str(REPORT).unwrap();
    assert_eq!(source.types[2].2, source.types[3].2);
    assert_ne!(source.types[2].1, source.types[3].1);
    let mut actual = vec![
        row("typeDecl", &[4]),
        row("typeDecl", &[6]),
        row("typeDecl", &[7]),
        row("typeDecl", &[8]),
        row("typeVariable", &[0]),
        row("typeVariable", &[1]),
        row("typeVariable", &[5]),
        row("typeVariable", &[7]),
        row("typeVariable", &[8]),
        row("literalType", &[0, 4]),
        row("literalType", &[7, 7]),
        row("literalType", &[8, 8]),
        row("sameType", &[0, 5]),
        row("renderedType", &[3, 6]),
        row("instanceArg", &[0, 0, 7]),
        row("instanceArg", &[0, 1, 8]),
        row("parameterType", &[1, 0, 8]),
        row("parameterType", &[1, 1, 7]),
        row("expects", &[2, 0, 8]),
        row("expects", &[2, 1, 7]),
    ];
    actual.sort();
    let truth = expected(&source);
    assert_eq!(actual, truth);
    let context = [
        row("validTarget", &[0]),
        row("targetUnit", &[0, 0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 1]),
        row("rangeAt", &[1, 0, 0, 1]),
        row("rangeAt", &[2, 0, 0, 1]),
        row("lexical", &[1, 0, 0]),
        row("lexical", &[2, 0, 1]),
        row("spelling", &[1, 1, 0]),
        row("spelling", &[2, 1, 0]),
        row("completeScope", &[0, 2]),
        row("bodyScope", &[4, 0]),
        row("memberUse", &[5, 0, 2]),
        row("syntaxChild", &[1, 2, 3]),
        row("typeParameter", &[4, 6, 1]),
    ];
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=8).map(Nat::from).collect();
    let solve = |facts: &[Row]| {
        let mut all = context.to_vec();
        all.extend_from_slice(facts);
        Evaluator::new(&plan, &ids, &all, 5_000_000).unwrap()
    };
    let ev = solve(&actual);
    for (expr, ty) in [(0, 4), (1, 6), (5, 4), (7, 7), (8, 8)] {
        for candidate in [4, 6, 7, 8] {
            assert_eq!(
                ev.member("R17", &[0, expr, candidate].map(Nat::from)),
                Ok(candidate == ty)
            );
        }
    }
    assert!(ev.member("R10", &[0, 2, 1].map(Nat::from)).unwrap());
    assert!(ev.member("R16", &[0, 5, 8].map(Nat::from)).unwrap());
    assert!(!ev.member("R16", &[0, 5, 7].map(Nat::from)).unwrap());
    for (name, relation, query) in [
        ("instanceArg", "R16", [0, 5, 8]),
        ("parameterType", "R10", [0, 2, 1]),
        ("expects", "R10", [0, 2, 1]),
    ] {
        let mut swapped = actual.clone();
        for (table, fields) in &mut swapped {
            if table == name {
                fields[1] = if fields[1] == Nat::from(0) {
                    1.into()
                } else {
                    0.into()
                };
            }
        }
        swapped.sort();
        assert_ne!(swapped, truth);
        assert!(
            !solve(&swapped)
                .member(relation, &query.map(Nat::from))
                .unwrap()
        );
    }
    actual.push(row("sameType", &[7, 8]));
    assert!(!truth.contains(actual.last().unwrap()));
    assert!(
        !solve(&actual)
            .member("R17", &[0, 0, 4].map(Nat::from))
            .unwrap()
    );
}
