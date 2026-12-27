//! Small logical projections. Each ID has a role local to this fixture.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (
        name.to_owned(),
        args.iter().copied().map(Nat::from).collect(),
    )
}

fn check(rows: &[Row], cases: &[(&str, &[u64], bool)]) {
    let plan = Plan::embedded().unwrap();
    let domain = [0, 1, 2, 3, 4, 5].map(Nat::from);
    let ev = Evaluator::new(&plan, &domain, rows, 3_000_000).unwrap();
    for &(rule, args, expected) in cases {
        assert_eq!(
            ev.member(rule, &row(rule, args).1),
            Ok(expected),
            "{rule} {args:?}"
        );
    }
}

#[test]
fn independent_validity_and_recording_clocks_keep_prior_attestations() {
    // A: valid [1,4), learned 2, withdrawn 5. B: contrary view in context 1.
    // The second concept reviewer disagrees starting at knowledge time 3.
    let mut rows = vec![
        row("envelope", &[0, 1, 4, 2, 5]),
        row("statement", &[0, 3, 1]),
        row("scopeOf", &[0, 0]),
        row("mappingRecord", &[0, 1, 2, 1]),
        row("envelope", &[1, 1, 4, 3, 5]),
        row("statement", &[1, 3, 0]),
        row("scopeOf", &[1, 1]),
        row("mappingRecord", &[1, 1, 2, 0]),
        row("asOf", &[0, 0, 2]),
        row("asOf", &[1, 1, 1]),
        row("asOf", &[2, 1, 2]),
        row("asOf", &[3, 3, 3]),
        row("asOf", &[4, 4, 3]),
        row("asOf", &[5, 3, 5]),
    ];
    for snap in 0..=5 {
        rows.push(row("enabledIn", &[snap, 0]));
    }
    check(
        &rows,
        &[
            ("R42", &[0, 0, 3, 1], false),
            ("R42", &[1, 0, 3, 1], false),
            ("R42", &[2, 0, 3, 1], true),
            ("R42", &[3, 0, 3, 1], true),
            ("R42", &[4, 0, 3, 1], false),
            ("R42", &[5, 0, 3, 1], false),
            ("R43", &[2, 3], true),
            ("R43", &[5, 3], false),
            ("R42", &[3, 1, 3, 0], true),
            ("R46", &[3, 3, 1], true),
            ("R46", &[3, 3, 3], false),
            ("R46", &[5, 3, 0], true),
            ("R58", &[2, 1, 2], true),
            ("R58", &[3, 1, 2], false),
            ("R73", &[2, 1, 2], false),
            ("R73", &[3, 1, 2], true),
            ("R73", &[5, 1, 2], false),
        ],
    );
    rows.push(row("enabledIn", &[3, 1]));
    check(
        &rows,
        &[("R46", &[3, 3, 3], true), ("R46", &[2, 3, 1], true)],
    );
}

#[test]
fn rule_premises_belong_to_one_snapshot_and_one_head() {
    // Ledger: axiom 0, rule 1: 0 -> 1, rule 2: 0 AND 3 -> 2.
    let mut rows = vec![
        row("ruleHead", &[0, 0, 0]),
        row("ruleHead", &[0, 1, 1]),
        row("premise", &[0, 1, 0]),
        row("ruleHead", &[0, 2, 2]),
        row("premise", &[0, 2, 0]),
        row("premise", &[0, 2, 3]),
        row("ruleHead", &[1, 3, 3]),
        row("premise", &[1, 1, 3]),
    ];
    check(
        &rows,
        &[
            ("R45", &[0, 1, 1], true),
            ("R47", &[0, 1], true),
            ("R45", &[0, 2, 2], false),
            ("R47", &[0, 2], false),
            ("R45", &[0, 1, 2], false),
            ("R47", &[1, 3], true),
        ],
    );
    // Corrupted export assigns the unmet premise to the wrong rule.
    rows[5] = row("premise", &[0, 1, 3]);
    check(
        &rows,
        &[("R45", &[0, 1, 1], false), ("R45", &[0, 2, 2], true)],
    );
}

#[test]
fn migration_advice_is_per_occurrence_and_directed_revision_pair() {
    let mut rows = vec![
        row("baseline", &[0, 0]),
        row("proposed", &[0, 1]),
        row("manifestAt", &[0, 0]),
        row("manifestAt", &[1, 1]),
        row("asOf", &[1, 1, 1]),
        row("envelope", &[0, 0, 2, 0, 2]),
        row("judgement", &[0, 0, 2, 1, 3, 1]),
        row("judgement", &[0, 0, 2, 1, 4, 1]),
        row("judgement", &[0, 1, 2, 0, 3, 0]), // denial on the reverse comparison
        row("migrationAdvice", &[0, 0, 0, 3, 1]),
        row("targetUnit", &[0, 0]),
        row("validTarget", &[0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 3]),
        row("completeScope", &[0, 0]),
        row("completeScope", &[0, 1]),
    ];
    for id in 0..=2 {
        rows.push(row("rangeAt", &[id, 0, id, id + 1]));
        rows.push(row("spelling", &[id, 1, 0]));
        rows.push(row("lexical", &[id, 0, u64::from(id != 2)]));
    }
    check(
        &rows,
        &[
            ("R11", &[0, 2, 0], true),
            ("R11", &[0, 2, 1], true),
            ("R49", &[0, 2, 3, 1], true),
            ("R49", &[0, 2, 3, 0], false),
            ("R83", &[0, 0, 3], true),
            ("R83", &[0, 1, 3], false),
            ("R83", &[0, 0, 4], false),
        ],
    );
    rows.push(row("migrationAdvice", &[0, 0, 1, 3, 1]));
    rows.push(row("migrationAdvice", &[0, 0, 0, 3, 0]));
    check(
        &rows,
        &[("R83", &[0, 1, 3], true), ("R83", &[0, 0, 3], false)],
    );
}
