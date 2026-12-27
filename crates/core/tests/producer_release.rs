//! Release manifests, change request and matching policy are separate inputs.
//! Times are Unix microseconds. Other IDs are local to this logical fixture.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Release {
    snapshot: u64,
    manifest: u64,
    number: u64,
    build: u64,
    valid: u64,
    known: u64,
    context: u64,
    category: u64,
    attribute: [u64; 2],
}
const RELEASES: [&str; 2] = [
    r#"{"snapshot":1,"manifest":3,"number":41,"build":5,
        "valid":1700000000000000,"known":1700000000000001,
        "context":7,"category":1,"attribute":[3,5]}"#,
    r#"{"snapshot":2,"manifest":4,"number":42,"build":6,
        "valid":1700000000000020,"known":1700000000000023,
        "context":8,"category":2,"attribute":[3,6]}"#,
];
// Change request names manifests, not snapshot IDs or positions.
const CHANGE: &str = r#"{"change":0,"baseManifest":3,"proposedManifest":4}"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archive() -> Vec<Row> {
    let releases = RELEASES.map(|s| serde_json::from_str::<Release>(s).unwrap());
    let mut expected = vec![];
    for r in &releases {
        let s = r.snapshot;
        expected.extend([
            row("manifestAt", &[s, r.manifest]),
            row("releaseNo", &[s, r.number]),
            row("snapshotBuild", &[s, r.build]),
            row("asOf", &[s, r.valid, r.known]),
            row("enabledIn", &[s, r.context]),
            row("category", &[s, r.category]),
            row("attributeAt", &[s, r.attribute[0], r.attribute[1]]),
        ]);
    }
    let change: serde_json::Value = serde_json::from_str(CHANGE).unwrap();
    let id = change["change"].as_u64().unwrap();
    for (key, name) in [
        ("baseManifest", "baseline"),
        ("proposedManifest", "proposed"),
    ] {
        let manifest = change[key].as_u64().unwrap();
        let release = releases.iter().find(|r| r.manifest == manifest).unwrap();
        expected.push(row(name, &[id, release.snapshot]));
    }
    // spec/protocol.md §5, signature/body/scope are equally weighted.
    expected.push(row("weights", &[id, 1, 1, 1, 2]));
    expected.sort();
    expected
}

fn facts() -> Vec<Row> {
    let mut rows = vec![
        row("manifestAt", &[1, 3]),
        row("manifestAt", &[2, 4]),
        row("snapshotBuild", &[1, 5]),
        row("snapshotBuild", &[2, 6]),
        row("releaseNo", &[1, 41]),
        row("releaseNo", &[2, 42]),
        row("asOf", &[1, 1_700_000_000_000_000, 1_700_000_000_000_001]),
        row("asOf", &[2, 1_700_000_000_000_020, 1_700_000_000_000_023]),
        row("enabledIn", &[1, 7]),
        row("enabledIn", &[2, 8]),
        row("category", &[1, 1]),
        row("category", &[2, 2]),
        row("attributeAt", &[1, 3, 5]),
        row("attributeAt", &[2, 3, 6]),
        row("baseline", &[0, 1]),
        row("proposed", &[0, 2]),
        row("weights", &[0, 1, 1, 1, 2]),
    ];
    rows.sort();
    rows
}

#[test]
fn baseline_is_directed_and_attributes_are_snapshot_local() {
    let expected = archive();
    let mut rows = facts();
    assert_eq!(rows, expected);
    rows.extend([row("queryStep", &[7, 8]), row("probe", &[8, 0, 3])]);
    let plan = Plan::embedded().unwrap();
    let domain: Vec<_> = (0..=8)
        .chain([
            41,
            42,
            1_700_000_000_000_000,
            1_700_000_000_000_001,
            1_700_000_000_000_020,
            1_700_000_000_000_023,
        ])
        .map(Nat::from)
        .collect();
    let eval = Evaluator::new(&plan, &domain, &rows, 1_000_000).unwrap();
    assert!(eval.member("R48", &row("R48", &[0, 1, 2]).1).unwrap());
    assert!(!eval.member("R48", &row("R48", &[0, 2, 1]).1).unwrap());
    assert!(eval.member("R52", &row("R52", &[0, 7]).1).unwrap());
    assert!(!eval.member("R52", &row("R52", &[0, 6]).1).unwrap());

    rows.truncate(expected.len());
    for (name, args) in &mut rows {
        match name.as_str() {
            "baseline" => args[1] = Nat::from(2),
            "proposed" => args[1] = Nat::from(1),
            _ => {}
        }
    }
    let swapped = Evaluator::new(&plan, &domain, &rows, 1_000_000).unwrap();
    assert!(swapped.member("R48", &row("R48", &[0, 2, 1]).1).unwrap());
    let wrong: Vec<_> = rows.into_iter().filter(|r| !expected.contains(r)).collect();
    assert_eq!(wrong, [row("baseline", &[0, 2]), row("proposed", &[0, 1])]);
}

#[test]
fn identify_the_exact_column_contaminated_by_another_release() {
    let expected = archive();
    for (name, column, foreign) in [
        ("manifestAt", 1, 4),
        ("releaseNo", 1, 42),
        ("snapshotBuild", 1, 6),
        ("asOf", 1, 1_700_000_000_000_020),
        ("asOf", 2, 1_700_000_000_000_023),
        ("enabledIn", 1, 8),
        ("category", 1, 2),
        ("attributeAt", 2, 6),
        ("weights", 4, 3),
    ] {
        let mut rows = facts();
        let (_, values) = rows.iter_mut().find(|(table, _)| table == name).unwrap();
        values[column] = Nat::from(foreign);
        let mut errors = Vec::new();
        for ((table, actual), (source, target)) in rows.iter().zip(&expected) {
            assert_eq!(table, source);
            for (i, (a, b)) in actual.iter().zip(target).enumerate() {
                if a != b {
                    errors.push((table.as_str(), &actual[0], i));
                }
            }
        }
        let key = Nat::from(if name == "weights" { 0 } else { 1 });
        assert_eq!(errors, [(name, &key, column)]);
    }
}
