//! Trace captured before inserting key 3. The range read had zero hits.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn trace() -> Vec<Row> {
    // (query, step, operation, key, returned count). Counts never gate recording.
    let log = [
        (0, 0, "get", 0, 1),
        (0, 1, "range", 2, 0),
        (1, 2, "rule", 1, 1),
    ];
    let mut rows = vec![];
    for (query, step, operation, key, _) in log {
        let kind = match operation {
            "get" => 0,
            "range" => 1,
            "rule" => 2,
            _ => unreachable!(),
        };
        rows.extend([
            row("queryStep", &[query, step]),
            row("probe", &[step, kind, key]),
        ]);
    }
    // Query 0 reviews fragment 1. Query 1 reviews another fragment.
    rows.extend([row("tracks", &[0, 1]), row("tracks", &[1, 2])]);
    // Keys in [3,4) are covered by range 2, independent of pre-change hits.
    for key in [0, 1, 3, 4] {
        if (3..4).contains(&key) {
            rows.push(row("rangeKey", &[2, key]));
        }
    }
    rows.sort();
    rows
}

fn outcomes(log: &[Row]) -> [bool; 6] {
    let mut rows = vec![
        row("baseline", &[0, 0]),
        row("proposed", &[0, 1]),
        row("manifestAt", &[0, 0]),
        row("manifestAt", &[1, 1]),
        row("attributeAt", &[1, 3, 1]),
        row("rangeAtDoc", &[1, 0]),
        row("docRange", &[0, 0, 2]),
        row("releaseNo", &[0, 0]),
        row("taskInput", &[0, 1]),
        row("candidateItem", &[0, 2, 3]),
        row("published", &[0, 2]),
        row("tagAt", &[2, 1]),
        row("category", &[0, 1]),
    ];
    rows.extend_from_slice(log);
    let plan = Plan::embedded().unwrap();
    let ids = [0, 1, 2, 3, 4].map(Nat::from);
    let ev = Evaluator::new(&plan, &ids, &rows, 2_000_000).unwrap();
    [
        ("R44", &[0, 0][..]),
        ("R44", &[0, 2]),
        ("R44", &[1, 1]),
        ("R52", &[0, 0]),
        ("R52", &[0, 1]),
        ("R64", &[0, 1, 3]),
    ]
    .map(|(r, args)| ev.member(r, &row(r, args).1).unwrap())
}

#[test]
fn new_key_invalidates_the_empty_probe_and_only_its_subscriber() {
    let expected = vec![
        row("probe", &[0, 0, 0]),
        row("probe", &[1, 1, 2]),
        row("probe", &[2, 2, 1]),
        row("queryStep", &[0, 0]),
        row("queryStep", &[0, 1]),
        row("queryStep", &[1, 2]),
        row("rangeKey", &[2, 3]),
        row("tracks", &[0, 1]),
        row("tracks", &[1, 2]),
    ];
    let log = trace();
    assert_eq!(log, expected);
    assert_eq!(outcomes(&log), [true, true, true, true, false, true]);
    for (missing, wrong, answer) in [
        (
            row("probe", &[1, 1, 2]),
            None,
            [true, false, true, false, false, false],
        ),
        (
            row("rangeKey", &[2, 3]),
            Some(row("rangeKey", &[2, 4])),
            [true, true, true, false, false, false],
        ),
        (
            row("tracks", &[0, 1]),
            Some(row("tracks", &[1, 1])),
            [true, true, true, true, false, false],
        ),
        (
            row("queryStep", &[0, 1]),
            Some(row("queryStep", &[1, 1])),
            [true, false, true, false, true, false],
        ),
    ] {
        let mut corrupted = log.clone();
        corrupted.retain(|r| *r != missing);
        corrupted.extend(wrong);
        assert_eq!(outcomes(&corrupted), answer, "{missing:?}");
    }
}
