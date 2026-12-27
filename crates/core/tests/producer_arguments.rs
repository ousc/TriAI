//! C++20: the receiver is a separate expression even when the selected
//! member is static. Defaults are expanded at each site, in formal order.
use std::collections::BTreeSet;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

const SOURCE: &str = concat!(
    "struct A { static int f(int x, int y = 7, int z = 8); };\n",
    "int g(A a) { auto h = [&]{ return a.f(a.f(1), 2, 3); }; return h(); }\n"
);

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

// Outer and inner call expressions 1/2, identifier tokens 3/4, qualifier
// expressions 5/6, static declaration 7, enclosing lambda 8, function g 9.
fn facts() -> Vec<Row> {
    vec![
        row("formalArity", &[7, 3]),
        row("formalAt", &[7, 0, 10]),
        row("formalAt", &[7, 1, 11]),
        row("formalAt", &[7, 2, 12]),
        row("callArity", &[3, 3]),
        row("callArity", &[4, 3]),
        row("calleeName", &[1, 3]),
        row("calleeName", &[2, 4]),
        row("childAt", &[1, 0, 2]),
        row("childAt", &[1, 1, 13]),
        row("childAt", &[1, 2, 14]),
        row("childAt", &[2, 0, 15]),
        row("childAt", &[2, 1, 16]),
        row("childAt", &[2, 2, 17]),
        row("enclosing", &[1, 8]),
        row("enclosing", &[2, 8]),
        row("receiverAt", &[1, 5]),
        row("receiverAt", &[2, 6]),
        row("memberUse", &[18, 5, 3]),
        row("memberUse", &[19, 6, 4]),
        row("returnSlot", &[1, 20]),
        row("returnSlot", &[2, 21]),
        row("tokenRole", &[1, 3]),
        row("tokenRole", &[2, 3]),
    ]
}

fn archive() -> Vec<Row> {
    let parameters = SOURCE
        .split_once("int f(")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0;
    let mut expected = Vec::new();
    let mut defaults = Vec::new();
    for (i, param) in parameters.split(", ").enumerate() {
        let declarator = param.strip_prefix("int ").unwrap();
        let (name, default) = declarator
            .split_once(" = ")
            .map_or((declarator, None), |(n, d)| (n, Some(d)));
        let id = match name {
            "x" => 10,
            "y" => 11,
            "z" => 12,
            _ => panic!("unknown formal"),
        };
        expected.push(row("formalAt", &[7, i as u64, id]));
        defaults.push(default);
    }
    expected.push(row("formalArity", &[7, defaults.len() as u64]));
    let lambda = SOURCE
        .split_once("[&]{ return ")
        .unwrap()
        .1
        .split_once("; }")
        .unwrap()
        .0;
    for (offset, _) in lambda.match_indices("a.f(") {
        let (site, ref_id, receiver, member, result) = match offset {
            0 => (1, 3, 5, 18, 20),
            4 => (2, 4, 6, 19, 21),
            _ => panic!("unexpected call site"),
        };
        expected.extend([
            row("calleeName", &[site, ref_id]),
            row("enclosing", &[site, 8]),
            row("receiverAt", &[site, receiver]),
            row("memberUse", &[member, receiver, ref_id]),
            row("returnSlot", &[site, result]),
            row("tokenRole", &[site, 3]),
        ]);
        // Only top-level commas split this site's argument list.
        let mut depth = 0;
        let mut start = offset + 4;
        let mut actual = Vec::new();
        for (i, byte) in lambda.bytes().enumerate().skip(start) {
            match byte {
                b'(' => depth += 1,
                b')' | b',' if depth == 0 => {
                    actual.push(lambda[start..i].trim());
                    if byte == b')' {
                        break;
                    }
                    start = i + 1;
                }
                b')' => depth -= 1,
                _ => {}
            }
        }
        for d in defaults.iter().skip(actual.len()) {
            actual.push(d.expect("missing required slot"));
        }
        expected.push(row("callArity", &[ref_id, actual.len() as u64]));
        for (i, arg) in actual.iter().enumerate() {
            let id = match *arg {
                "a.f(1)" => 2,
                "2" => 13,
                "3" => 14,
                "1" => 15,
                "7" => 16,
                "8" => 17,
                _ => panic!("unknown actual"),
            };
            expected.push(row("childAt", &[site, i as u64, id]));
        }
    }
    expected.sort();
    expected
}

#[test]
fn expanded_arguments_are_joined_to_formals_by_site_and_index() {
    let mut rows = facts();
    rows.sort();
    assert_eq!(rows, archive());
    rows.extend([
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, SOURCE.len() as u64]),
        row("targetUnit", &[0, 0]),
        row("validTarget", &[0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("lexical", &[7, 0, 0]),
        row("spelling", &[7, 1, 0]),
        row("staticMethod", &[7]),
    ]);
    for (id, token) in [
        (1, "a.f(a.f(1), 2, 3)"),
        (2, "a.f(1)"),
        (3, "f(a"),
        (4, "f(1"),
        (7, "f(int"),
    ] {
        let lo = SOURCE.find(token).unwrap() as u64;
        let hi = lo + if id <= 2 { token.len() as u64 } else { 1 };
        rows.push(row("rangeAt", &[id, 0, lo, hi]));
    }
    for reference in [3, 4] {
        rows.extend([
            row("lexical", &[reference, 0, 1]),
            row("spelling", &[reference, 1, 0]),
            row("completeScope", &[0, reference]),
        ]);
    }
    for (site, args) in [(1, [2, 13, 14]), (2, [15, 16, 17])] {
        for arg in args {
            rows.push(row("syntaxChild", &[site, 4, arg]));
        }
    }
    let ids: Vec<_> = rows
        .iter()
        .flat_map(|r| r.1.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let plan = Plan::embedded().unwrap();
    let ev = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
    for (site, args) in [(1, [2, 13, 14]), (2, [15, 16, 17])] {
        assert!(ev.member("R14", &[0, 8, site].map(Nat::from)).unwrap());
        assert!(!ev.member("R14", &[0, 9, site].map(Nat::from)).unwrap());
        for (i, arg) in args.into_iter().enumerate() {
            assert!(
                ev.member("R21", &[0, site, i as u64, arg].map(Nat::from))
                    .unwrap()
            );
            assert!(
                ev.member("R26", &[0, site, arg, 7, 10 + i as u64].map(Nat::from))
                    .unwrap()
            );
            assert!(
                !ev.member("R26", &[0, 3 - site, arg, 7, 10 + i as u64].map(Nat::from))
                    .unwrap()
            );
        }
    }
}

#[test]
fn partial_captures_are_neither_compacted_nor_zero_arity() {
    let expected = archive();
    let mut partial = facts();
    partial.retain(|r| r != &row("childAt", &[2, 1, 16]));
    partial.sort();
    assert_ne!(partial, expected);
    assert!(partial.contains(&row("childAt", &[2, 2, 17])));
    for r in &mut partial {
        if r == &row("childAt", &[2, 2, 17]) {
            *r = row("childAt", &[2, 1, 17]);
        }
        if r == &row("callArity", &[4, 3]) {
            *r = row("callArity", &[4, 2]);
        }
    }
    let unexpected: Vec<_> = partial
        .iter()
        .filter(|r| !expected.contains(r))
        .cloned()
        .collect();
    assert_eq!(
        unexpected,
        [row("callArity", &[4, 2]), row("childAt", &[2, 1, 17])]
    );
    partial.retain(|(name, args)| !(name == "childAt" && args[0] == Nat::from(2)));
    let arity = partial
        .iter_mut()
        .find(|r| **r == row("callArity", &[4, 2]))
        .unwrap();
    *arity = row("callArity", &[4, 0]);
    assert!(!expected.contains(arity));
}
