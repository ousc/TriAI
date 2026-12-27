//! Fixed logical worlds, without compiler or storage adapters. The labels in
//! these fixtures are local natural numbers, not serialized package IDs.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn fact(name: &str, values: &[u64]) -> Row {
    (
        name.to_owned(),
        values.iter().copied().map(Nat::from).collect(),
    )
}

fn build() -> Vec<Row> {
    vec![
        fact("refAt", &[0, 0, 1, 2]),
        fact("refAt", &[0, 1, 1, 3]),
        fact("refAt", &[0, 2, 1, 4]),
        fact("treeOf", &[2, 5]),
        fact("treeOf", &[3, 6]),
        fact("parentAt", &[3, 0, 2]),
        fact("packageRepo", &[7, 1]),
        fact("requires", &[8, 1, 7]),
        fact("requires", &[9, 2, 7]),
        fact("picked", &[0, 1, 2]),
        fact("picked", &[0, 2, 3]),
        fact("fileIn", &[5, 4, 1, 8]),
        fact("byteSize", &[8, 6]),
        fact("rangeAt", &[5, 4, 6, 6]),
        fact("rangeAt", &[6, 4, 0, 7]),
        fact("rangeAt", &[7, 4, 5, 4]),
        fact("targetUnit", &[0, 1]),
        fact("targetUnit", &[1, 1]),
        fact("validTarget", &[0]),
        fact("validTarget", &[1]),
        fact("memberOf", &[1, 4]),
        fact("buildPath", &[1, 4, 3]),
        fact("requiresFlag", &[3, 1, 1]),
        fact("requiresFlag", &[3, 2, 2]),
        fact("optionAt", &[0, 1, 1]),
        fact("optionAt", &[0, 2, 2]),
        fact("optionAt", &[1, 1, 1]),
    ]
}

fn verify(rows: &[Row], cases: &[(&str, &[u64], bool)]) {
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=9).map(Nat::from).collect();
    let solver = Evaluator::new(&plan, &ids, rows, 1_000_000).unwrap();
    for (name, args, expected) in cases {
        let params: Vec<_> = args.iter().copied().map(Nat::from).collect();
        assert_eq!(
            solver.member(name, &params),
            Ok(*expected),
            "{name} {args:?}"
        );
    }
}

#[test]
fn locked_revisions_use_request_slots_and_verified_file_ranges() {
    let mut rows = build();
    verify(
        &rows,
        &[
            ("R01", &[0, 1, 2], true),
            ("R01", &[0, 1, 4], false),
            ("R02", &[0, 8, 7, 2], true),
            ("R02", &[0, 8, 7, 3], false),
            ("R02", &[0, 9, 7, 3], true),
            ("R02", &[0, 9, 7, 2], false),
            ("R03", &[3, 0, 2], true),
            ("R03", &[3, 1, 6], true),
            ("R03", &[2, 2, 8], true),
            ("R03", &[3, 2, 8], false),
            ("R03", &[2, 0, 5], false),
            ("R04", &[4, 5], true),
            ("R04", &[4, 6], false),
            ("R04", &[4, 7], false),
            ("R05", &[0, 4], true),
            ("R05", &[1, 4], false),
        ],
    );
    // A second fully satisfied path is sufficient even with the first disabled.
    rows.push(fact("buildPath", &[1, 4, 8]));
    verify(&rows, &[("R05", &[1, 4], true), ("R05", &[2, 4], false)]);
}

#[test]
fn same_span_different_roles_and_all_successor_kinds() {
    let mut rows = build();
    for id in 0..=3 {
        rows.push(fact("rangeAt", &[id, 4, 0, 1]));
    }
    rows.extend([
        fact("lexical", &[0, 1, 0]),
        fact("lexical", &[1, 1, 1]),
        fact("lexical", &[2, 1, 2]),
        fact("scopeFile", &[1, 4]),
        fact("scopeLink", &[1, 0, 2]),
        fact("scopeLink", &[1, 1, 3]),
        fact("scopeLink", &[1, 2, 4]),
        fact("bodyScope", &[7, 1]),
        fact("syntaxChild", &[0, 2, 6]),
        fact("syntaxChild", &[1, 2, 6]),
        fact("enclosing", &[3, 7]),
        fact("enclosing", &[2, 7]),
        fact("tokenRole", &[3, 3]),
        fact("tokenRole", &[2, 1]),
        fact("childAt", &[3, 1, 8]),
        fact("childAt", &[3, 0, 9]),
        fact("syntaxChild", &[3, 4, 8]),
        fact("fallsThrough", &[3]),
        fact("adjacentStmt", &[3, 0]),
        fact("branchArm", &[3, 1]),
        fact("jumpTo", &[3, 6]),
        fact("labelDef", &[6, 2]),
        fact("raises", &[3, 4]),
        fact("handler", &[3, 4, 5]),
        fact("handler", &[3, 7, 6]),
        fact("branchArm", &[1, 2]),
    ]);
    verify(
        &rows,
        &[
            ("R07", &[0, 1, 0], true),
            ("R07", &[0, 1, 1], true),
            ("R07", &[0, 1, 2], false),
            ("R08", &[0, 1, 2], true),
            ("R08", &[0, 1, 3], true),
            ("R08", &[0, 1, 4], false),
            ("R12", &[0, 7, 0], true),
            ("R12", &[0, 7, 1], false),
            ("R13", &[0, 0, 6], true),
            ("R13", &[0, 1, 6], false),
            ("R14", &[0, 7, 3], true),
            ("R14", &[0, 7, 2], false),
            ("R20", &[0, 3, 3], true),
            ("R20", &[1, 3, 3], false),
            ("R21", &[0, 3, 1, 8], true),
            ("R21", &[0, 3, 0, 8], false),
            ("R21", &[0, 3, 0, 9], false),
            ("R22", &[0, 3, 0], true),
            ("R22", &[0, 3, 1], true),
            ("R22", &[0, 3, 2], true),
            ("R22", &[0, 3, 5], true),
            ("R22", &[0, 3, 6], false),
            ("R22", &[0, 1, 2], false),
            ("R22", &[1, 3, 0], false),
        ],
    );
}
