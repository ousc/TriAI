//! The signed decision and later review are independent of the evaluator.
//! Local IDs: decision 1 on object 3, adopted option 2, alternative 3,
//! reason 0, assumption 2. Evidence 1 is visible only after time 1.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

const ADR: &str = concat!(
    "Decision 1 on object 3\r\n",
    "Consider 2,3\r\n",
    "Adopt 2\r\n",
    "Because: readers retain one release.\r\n",
    "Against 3: long reads may mix releases.\r\n",
    "Requires 2\r\n",
    "Replaces document 0\r\n",
);
const REVIEW: &str = "Deny reason 0 for option 2 of decision 1";
const INFERENCE: &str = "Because: readers use less memory.";

fn capture() -> Vec<Row> {
    vec![
        row("decisionObject", &[1, 3]),
        row("considered", &[1, 2]),
        row("considered", &[1, 3]),
        row("adopted", &[1, 2]),
        row("dependsOn", &[1, 2]),
        row("arguesAgainst", &[0, 1, 1, 3]),
        row("replacement", &[0, 2, 0]),
        row("directQuote", &[1, 0]),
        row("quotedAt", &[0, 1]),
        row("reasonStatement", &[0, 1, 2, 0, 1]),
        row("reasonStatement", &[1, 1, 2, 0, 0]),
    ]
}

fn archive() -> Vec<Row> {
    let number = |s: &str| s.parse::<u64>().unwrap();
    let mut lines = ADR.lines();
    let (id, object) = lines
        .next()
        .unwrap()
        .strip_prefix("Decision ")
        .unwrap()
        .split_once(" on object ")
        .unwrap();
    let decision = number(id);
    let mut expected = vec![row("decisionObject", &[decision, number(object)])];
    for choice in lines
        .next()
        .unwrap()
        .strip_prefix("Consider ")
        .unwrap()
        .split(',')
    {
        expected.push(row("considered", &[decision, number(choice)]));
    }
    let adopted = number(lines.next().unwrap().strip_prefix("Adopt ").unwrap());
    expected.push(row("adopted", &[decision, adopted]));
    let quote = lines.next().unwrap();
    // Independently supplied byte range for fragment 1 (CRLF retained).
    let span = 47..83;
    assert_eq!(ADR.as_bytes().get(span.clone()), Some(quote.as_bytes()));
    assert_ne!(ADR.as_bytes().get(span), Some(INFERENCE.as_bytes()));
    assert_eq!(quote, "Because: readers retain one release.");
    expected.extend([
        row("directQuote", &[1, 0]),
        row("quotedAt", &[0, 1]),
        row("reasonStatement", &[0, decision, adopted, 0, 1]),
    ]);
    let (alternative, objection) = lines
        .next()
        .unwrap()
        .strip_prefix("Against ")
        .unwrap()
        .split_once(": ")
        .unwrap();
    assert_eq!(objection, "long reads may mix releases.");
    expected.push(row("arguesAgainst", &[0, 1, decision, number(alternative)]));
    let dependency = lines.next().unwrap().strip_prefix("Requires ").unwrap();
    expected.push(row("dependsOn", &[decision, number(dependency)]));
    let older = lines
        .next()
        .unwrap()
        .strip_prefix("Replaces document ")
        .unwrap();
    expected.push(row("replacement", &[0, 2, number(older)]));
    let (reason, rest) = REVIEW
        .strip_prefix("Deny reason ")
        .unwrap()
        .split_once(" for option ")
        .unwrap();
    let (choice, reviewed) = rest.split_once(" of decision ").unwrap();
    expected.push(row(
        "reasonStatement",
        &[1, number(reviewed), number(choice), number(reason), 0],
    ));
    expected.sort();
    expected
}

fn context(mut rows: Vec<Row>) -> Vec<Row> {
    rows.extend([
        row("rangeAtDoc", &[1, 2]),
        row("docRange", &[2, 0, 3]),
        row("statement", &[0, 1, 1]),
        row("statement", &[0, 2, 0]),
        row("envelope", &[0, 0, 3, 0, 3]),
        row("envelope", &[1, 0, 3, 1, 3]),
    ]);
    for snap in [0, 1] {
        rows.extend([
            row("asOf", &[snap, 1, snap]),
            row("releaseNo", &[snap, snap]),
            row("scopeOf", &[snap, 2]),
            row("enabledIn", &[snap, 2]),
        ]);
    }
    rows
}

fn check(rows: &[Row], queries: &[(&str, &[u64], bool)]) {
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
fn archived_reason_and_objection_survive_later_conflict() {
    let mut rows = capture();
    rows.sort();
    assert_eq!(rows, archive());
    check(
        &context(rows),
        &[
            ("R63", &[0, 2, 0], true),
            ("R63", &[0, 0, 2], false),
            ("R67", &[0, 1, 3, 1], true),
            ("R67", &[0, 1, 2, 1], false),
            ("R79", &[0, 1, 2, 0, 1], true),
            ("R79", &[1, 1, 2, 0, 3], true),
            ("R80", &[0, 3, 1, 2, 0, 1, 0], true),
            ("R80", &[0, 3, 1, 2, 0, 1, 1], false),
            ("R62", &[0, 3, 1, 2, 0, 1], true),
            ("R62", &[1, 3, 1, 2, 0, 1], false),
            ("R74", &[0, 1, 1, 3], true),
            ("R74", &[1, 1, 1, 3], false),
        ],
    );
}

#[test]
fn alternatives_and_unquoted_inferences_cannot_supply_author_text() {
    let mut rows = capture();
    rows.push(row("reasonStatement", &[0, 1, 3, 0, 1]));
    rows.sort();
    assert_ne!(rows, archive());
    check(
        &context(rows),
        &[
            ("R79", &[0, 1, 3, 0, 1], true),
            ("R80", &[0, 3, 1, 3, 0, 1, 0], false),
        ],
    );
    let mut rows = capture();
    rows.retain(|r| r.0 != "directQuote");
    assert!(!ADR.contains(INFERENCE));
    check(
        &context(rows.clone()),
        &[("R62", &[0, 3, 1, 2, 0, 1], false)],
    );
    // A forged link to a different fragment, even in the same revision.
    rows.push(row("directQuote", &[2, 0]));
    rows.sort();
    assert_ne!(rows, archive());
    let mut forged = context(rows);
    forged.push(row("rangeAtDoc", &[2, 2]));
    check(&forged, &[("R80", &[0, 3, 1, 2, 0, 2, 0], false)]);
}
