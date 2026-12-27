//! Fixed ids/rows projections. Each fixture has its own four-value domain.
//! The evaluator consumes facts after extraction and authorization.

use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn ids(values: &[u64]) -> Vec<Nat> {
    values.iter().copied().map(Nat::from).collect()
}

fn row(name: &str, values: &[u64]) -> Row {
    (name.into(), ids(values))
}

fn check(plan: &Plan, rows: &[Row], expected: &[(&str, &[u64], bool)]) {
    let domain = ids(&[0, 1, 2, 3]);
    let ev = Evaluator::new(plan, &domain, rows, 1_000_000).unwrap();
    for &(rule, args, result) in expected {
        assert_eq!(
            ev.member(rule, &ids(args)),
            Ok(result),
            "{rule}{args:?}, rows={rows:?}"
        );
    }
}

#[test]
fn document_range_end_is_exclusive_and_missing_coverage_is_unknown() {
    let plan = Plan::embedded().unwrap();
    let mut rows = vec![
        row("docRange", &[2, 1, 2]),
        row("releaseNo", &[0, 1]),
        row("releaseNo", &[1, 2]),
    ];
    check(
        &plan,
        &rows,
        &[
            ("R55", &[2, 0, 1], true),
            ("R55", &[2, 1, 1], false),
            ("R55", &[2, 1, 0], false),
            ("R55", &[2, 1, 2], true),
        ],
    );
    rows.push(row("completeRanges", &[2]));
    check(
        &plan,
        &rows,
        &[
            ("R55", &[2, 1, 0], true),
            ("R55", &[2, 1, 2], false),
            ("R55", &[2, 3, 2], true), // snapshot 3 has no release number
        ],
    );
}

#[test]
fn mapping_denial_only_blocks_the_matching_object_while_visible() {
    let plan = Plan::embedded().unwrap();
    // All snapshots refer to valid time 1. The denial is known only in [1,2).
    let mut rows = vec![
        row("asOf", &[0, 1, 0]),
        row("asOf", &[1, 1, 1]),
        row("asOf", &[2, 1, 2]),
        row("envelope", &[0, 0, 3, 0, 3]),
        row("envelope", &[1, 0, 3, 1, 2]),
        row("mappingRecord", &[0, 2, 3, 1]),
        row("mappingRecord", &[0, 2, 0, 1]),
        row("mappingRecord", &[1, 2, 3, 0]),
    ];
    let expected: &[(&str, &[u64], bool)] = &[
        ("R58", &[0, 2, 3], true),
        ("R73", &[0, 2, 3], false),
        ("R58", &[1, 2, 3], false),
        ("R73", &[1, 2, 3], true),
        ("R58", &[1, 2, 0], true),
        ("R73", &[1, 2, 0], false),
        ("R58", &[2, 2, 3], true),
        ("R73", &[2, 2, 3], false),
    ];
    check(&plan, &rows, expected);
    rows.reverse();
    check(&plan, &rows, expected);
}

fn classified_fragment() -> Vec<Row> {
    vec![
        row("rangeAtDoc", &[1, 3]),
        row("docRange", &[3, 0, 2]),
        row("releaseNo", &[0, 0]),
        row("releaseNo", &[1, 1]),
        row("taskInput", &[0, 1]),
        row("candidateItem", &[0, 3, 2]),
        row("tagAt", &[3, 1]),
        row("category", &[0, 1]),
        row("category", &[1, 1]),
        row("published", &[0, 3]),
    ]
}

#[test]
fn published_label_is_not_a_mapping_and_rejection_does_not_rewrite_history() {
    let plan = Plan::embedded().unwrap();
    let mut rows = classified_fragment();
    rows.extend([
        row("candidateAt", &[0, 1, 2, 3]),
        row("candidateAt", &[1, 1, 2, 3]),
        row("rejected", &[1, 3]),
    ]);
    check(
        &plan,
        &rows,
        &[
            ("R61", &[0, 1, 1, 2], true),
            ("R58", &[0, 1, 2], false),
            ("R68", &[0, 3, 2], false),
            ("R61", &[1, 1, 1, 2], false),
            ("R68", &[1, 3, 2], true),
            ("R69", &[1, 1, 2], false), // no complete candidate set
        ],
    );
}

#[test]
fn code_only_change_reopens_a_tracked_document_claim() {
    let plan = Plan::embedded().unwrap();
    let mut rows = classified_fragment();
    rows.extend([
        row("published", &[1, 3]),
        row("baseline", &[0, 0]),
        row("proposed", &[0, 1]),
        row("manifestAt", &[0, 2]),
        row("manifestAt", &[1, 3]),
        row("tracks", &[2, 1]),
        row("queryStep", &[2, 0]),
        row("probe", &[0, 0, 3]),
    ]);
    check(&plan, &rows, &[("R64", &[0, 1, 2], false)]);
    rows.push(row("attributeAt", &[1, 3, 2])); // new code attribute at key 3, fragment 1 unchanged
    check(
        &plan,
        &rows,
        &[
            ("R52", &[0, 2], true),
            ("R64", &[0, 1, 2], true),
            ("R64", &[0, 1, 3], false),
        ],
    );
}

fn decision() -> Vec<Row> {
    // Object 3, decision 1, option 2, reason 0, fragment 1.
    vec![
        row("rangeAtDoc", &[1, 2]),
        row("docRange", &[2, 0, 3]),
        row("releaseNo", &[0, 0]),
        row("releaseNo", &[1, 1]),
        row("asOf", &[0, 1, 0]),
        row("asOf", &[1, 1, 1]),
        row("decisionObject", &[1, 3]),
        row("adopted", &[1, 2]),
        row("statement", &[0, 1, 1]),
        row("envelope", &[0, 0, 3, 0, 3]),
        row("scopeOf", &[0, 2]),
        row("enabledIn", &[0, 2]),
        row("enabledIn", &[1, 2]),
        row("directQuote", &[1, 0]),
    ]
}

#[test]
fn reason_needs_the_same_evidence_for_the_quote_and_attestation() {
    let plan = Plan::embedded().unwrap();
    let mut rows = decision();
    rows.extend([
        row("reasonStatement", &[0, 1, 2, 0, 1]),
        row("quotedAt", &[1, 1]), // right fragment, wrong evidence
        row("quotedAt", &[0, 2]), // right evidence, wrong fragment
    ]);
    check(
        &plan,
        &rows,
        &[
            ("R79", &[0, 1, 2, 0, 1], true),
            ("R80", &[0, 3, 1, 2, 0, 1, 0], false),
            ("R62", &[0, 3, 1, 2, 0, 1], false),
        ],
    );
    rows.push(row("quotedAt", &[0, 1]));
    check(
        &plan,
        &rows,
        &[
            ("R80", &[0, 3, 1, 2, 0, 1, 0], true),
            ("R80", &[0, 3, 1, 2, 0, 1, 1], false),
            ("R62", &[0, 3, 1, 2, 0, 1], true),
        ],
    );
}

#[test]
fn conflicting_reason_is_withheld_only_after_rebuttal_arrives() {
    let plan = Plan::embedded().unwrap();
    let mut rows = decision();
    rows.extend([
        row("reasonStatement", &[0, 1, 2, 0, 1]),
        row("quotedAt", &[0, 1]),
        row("reasonStatement", &[1, 1, 2, 0, 0]),
        row("scopeOf", &[1, 2]),
        row("envelope", &[1, 0, 3, 1, 3]),
        row("reasonStatement", &[0, 1, 3, 0, 0]), // other option
    ]);
    check(
        &plan,
        &rows,
        &[
            ("R79", &[0, 1, 2, 0, 1], true),
            ("R79", &[0, 1, 2, 0, 3], false),
            ("R79", &[0, 1, 3, 0, 2], true),
            ("R79", &[0, 1, 2, 1, 0], true),
            ("R80", &[0, 3, 1, 2, 0, 1, 0], true),
            ("R62", &[0, 3, 1, 2, 0, 1], true),
            ("R46", &[1, 1, 1], true), // the decision itself remains supported
            ("R79", &[1, 1, 2, 0, 1], false),
            ("R79", &[1, 1, 2, 0, 3], true),
            ("R80", &[1, 3, 1, 2, 0, 1, 0], false),
            ("R62", &[1, 3, 1, 2, 0, 1], false),
        ],
    );
}
