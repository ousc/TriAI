//! Fixed API specification, finite behavior table and independent validation
//! report. Each domain uses its own small local identity dictionary.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

// Document 1, binding 2. The note and the requirement are separate fragments.
const DOC: &str = "release [1,3)\nNOTE: open may read the index.\nMUST: open emits ready.\n";
const REPORT: &str = r#"{"report":3,"build":2,"clause":1,"method":0,"domain":3,"verdict":1}"#;
const CASES: &str = "contract,input,allowed\n0,0,0\n0,1,1\n1,1,01\n";

fn captured() -> Vec<Row> {
    vec![
        row("docRange", &[1, 1, 3]),
        row("annotates", &[0, 2, 0]),
        row("annotates", &[1, 2, 0]),
        row("clauseSpan", &[1, 1]),
        row("contractRow", &[1, 1, 1, 3]),
        row("subjectOf", &[1, 2]),
        row("normative", &[1]),
        row("expectsEffect", &[1, 2, 1]),
        row("verification", &[3, 2, 1, 0, 3, 1]),
        row("preCase", &[0, 0]),
        row("preCase", &[0, 1]),
        row("preCase", &[1, 1]),
        row("postCase", &[0, 0, 0]),
        row("postCase", &[0, 1, 1]),
        row("postCase", &[1, 1, 0]),
        row("postCase", &[1, 1, 1]),
    ]
}

fn archive() -> Vec<Row> {
    let mut rows = Vec::new();
    let mut lines = DOC.lines();
    let (lo, hi) = lines
        .next()
        .unwrap()
        .strip_prefix("release [")
        .unwrap()
        .strip_suffix(')')
        .unwrap()
        .split_once(',')
        .unwrap();
    rows.push(row(
        "docRange",
        &[1, lo.parse().unwrap(), hi.parse().unwrap()],
    ));
    for (index, line) in lines.enumerate() {
        let frag = index as u64;
        let (mode, body) = line.split_once(": ").unwrap();
        assert!(body.starts_with("open "));
        rows.push(row("annotates", &[frag, 2, 0]));
        if mode == "MUST" {
            assert_eq!(body, "open emits ready.");
            // Clause 1 is a postcondition (role 1) with formula 3.
            rows.extend([
                row("clauseSpan", &[1, frag]),
                row("contractRow", &[1, 1, 1, 3]),
                row("subjectOf", &[1, 2]),
                row("normative", &[1]),
                row("expectsEffect", &[1, 2, 1]),
            ]);
        }
    }
    let report: serde_json::Value = serde_json::from_str(REPORT).unwrap();
    let fields = ["report", "build", "clause", "method", "domain", "verdict"]
        .map(|key| report[key].as_u64().unwrap());
    rows.push(row("verification", &fields));
    for line in CASES.lines().skip(1) {
        let mut fields = line.split(',');
        let contract = fields.next().unwrap().parse().unwrap();
        let x = fields.next().unwrap().parse().unwrap();
        rows.push(row("preCase", &[contract, x]));
        for y in fields.next().unwrap().chars() {
            rows.push(row(
                "postCase",
                &[contract, x, u64::from(y.to_digit(10).unwrap())],
            ));
        }
    }
    rows.sort();
    rows
}

fn evaluate(rows: &[Row], queries: &[(&str, &[u64], bool)]) {
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=3).map(Nat::from).collect();
    let eval = Evaluator::new(&plan, &ids, rows, 2_000_000).unwrap();
    for &(name, args, want) in queries {
        assert_eq!(
            eval.member(name, &row(name, args).1),
            Ok(want),
            "{name}{args:?}"
        );
    }
}

#[test]
fn report_projection_cannot_detect_wrong_build_or_domain() {
    let expected = archive();
    let mut rows = captured();
    rows.sort();
    assert_eq!(rows, expected);
    for index in [1, 3, 4] {
        let mut wrong = rows.clone();
        wrong.iter_mut().find(|r| r.0 == "verification").unwrap().1[index] = 1.into();
        assert_ne!(wrong, expected);
        // R39 deliberately projects only report, clause and verdict.
        evaluate(&wrong, &[("R39", &[3, 1, 1], true)]);
    }
    rows.push(row("normative", &[0]));
    rows.sort();
    assert_ne!(rows, expected);
}

#[test]
fn shrinking_input_and_widening_output_have_distinct_witnesses() {
    let mut rows = captured();
    rows.push(row("completeDomain", &[0, 1]));
    evaluate(
        &rows,
        &[
            ("R72", &[0, 1, 0], true),
            ("R72", &[0, 1, 1], true),
            ("R72", &[0, 1, 2], false),
            ("R41", &[0, 1], false),
        ],
    );
    rows.retain(|r| *r != row("postCase", &[1, 1, 0]));
    evaluate(
        &rows,
        &[("R72", &[0, 1, 1], false), ("R72", &[0, 1, 0], true)],
    );
    rows.push(row("preCase", &[1, 0]));
    evaluate(&rows, &[("R41", &[0, 1], true)]);
    rows.retain(|r| r.0 != "completeDomain");
    rows.sort();
    assert_ne!(rows, archive());
    evaluate(&rows, &[("R41", &[0, 1], false)]);
}

#[test]
fn only_the_requirement_has_a_contract_and_a_matching_observation() {
    let mut rows = captured();
    rows.extend([
        row("rangeAtDoc", &[0, 1]),
        row("rangeAtDoc", &[1, 1]),
        row("releaseNo", &[0, 1]),
        row("releaseNo", &[1, 3]),
        row("completeRanges", &[1]),
        row("taskInput", &[0, 0]),
        row("candidateItem", &[0, 0, 0]),
        row("published", &[0, 0]),
        row("eventRow", &[0, 3, 0, 1, 0]),
        row("observation", &[3, 1, 2, 1, 0]),
        row("instanceBuild", &[1, 2]),
        row("snapshotBuild", &[0, 2]),
        row("asOf", &[0, 1, 1]),
        row("envelope", &[0, 0, 3, 0, 3]),
        row("statement", &[0, 1, 1]),
        row("scopeOf", &[0, 0]),
        row("enabledIn", &[0, 0]),
    ]);
    evaluate(
        &rows,
        &[
            ("R36", &[0, 2], true),
            ("R37", &[1, 2, 1], true),
            ("R37", &[0, 2, 1], false),
            ("R38", &[0, 2, 0], true),
            ("R39", &[3, 1, 1], true),
            ("R39", &[3, 0, 1], false),
            ("R40", &[3, 2, 1], true),
            ("R55", &[0, 0, 1], false),
            ("R55", &[1, 0, 1], true),
            ("R55", &[1, 1, 0], true),
            ("R60", &[0, 1, 2, 1], true),
            ("R60", &[0, 0, 2, 0], false),
            ("R60", &[1, 1, 2, 1], false),
            ("R59", &[0, 1, 3], true),
        ],
    );
    rows.iter_mut().find(|r| r.0 == "snapshotBuild").unwrap().1[1] = 3.into();
    evaluate(&rows, &[("R59", &[0, 1, 3], false)]);
}
