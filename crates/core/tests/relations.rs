//! Ordinary relation comparisons via the release-bound public query API.
//! IDs 0..=4 are local to each projection. Only publication tests construct
//! full wire packages with a dictionary and archived sources.
use std::sync::LazyLock;
use triai_core::{
    package::{Nat, Package, Row},
    plan::Plan,
    query::BoundQuery,
};

#[path = "relations/changes.rs"]
mod changes;
#[path = "relations/contracts.rs"]
mod contracts;
#[path = "relations/documents.rs"]
mod documents;
#[path = "relations/observations.rs"]
mod observations;
#[path = "relations/reasons.rs"]
mod reasons;
#[path = "relations/reviews.rs"]
mod reviews;

fn ids(args: &[u64]) -> Vec<Nat> {
    args.iter().copied().map(Nat::from).collect()
}
fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), ids(args))
}
fn fixture(mut rows: Vec<Row>) -> Package {
    rows.sort();
    rows.dedup();
    Package {
        schema: "triai/1".into(),
        release: "fixture".into(),
        parent: None,
        ids: ids(&[0, 1, 2, 3, 4]),
        rows,
        dictionary: vec![],
        objects: vec![],
        sources: vec![],
        approvals: vec![],
    }
}
fn query(package: &Package) -> BoundQuery<'_> {
    static PLAN: LazyLock<Plan> = LazyLock::new(|| Plan::embedded().unwrap());
    BoundQuery::new(&package.release, Some(package), &PLAN, 10_000_000).unwrap()
}
fn expect(q: &BoundQuery<'_>, name: &str, args: &str, want: &[&[u64]]) {
    let rows: Vec<_> = want.iter().map(|v| ids(v)).collect();
    assert_eq!(q.select(name, args), Ok(rows), "{name} {args}");
}
fn pair() -> Vec<Row> {
    vec![
        row("baseline", &[0, 0]),
        row("proposed", &[0, 1]),
        row("manifestAt", &[0, 3]),
        row("manifestAt", &[1, 4]),
        row("weights", &[0, 1, 1, 1, 2]),
    ]
}
