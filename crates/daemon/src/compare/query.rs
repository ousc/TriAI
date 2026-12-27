//! Reference loader for Comparison::pin. The coordinator resolves immutable
//! release IDs into a single authorized change archive and two snapshot IDs.
use super::{Difference, Error};
use triai_core::{
    interpreter::EvalError,
    package::Nat,
    query::{BoundQuery, Error as QueryError},
};

pub fn differences(
    query: &BoundQuery<'_>,
    change: &Nat,
    snapshots: [&Nat; 2],
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<Vec<Difference>, Error> {
    let mut load = |name: &str, pattern: &str| {
        check()?;
        query
            .select(name, &format!("[{change},{pattern}]"))
            .map_err(|e| match e {
                QueryError::NoRelease => Error::NoRelease,
                QueryError::BadQuery => Error::BadQuery,
                QueryError::Evaluation(EvalError::Budget) => Error::Timeout,
                QueryError::Evaluation(_) => Error::InvalidBase,
            })
    };
    let pair = load("R48", "null,null")?;
    if pair.len() != 1 || &pair[0][1] != snapshots[0] || &pair[0][2] != snapshots[1] {
        return Err(Error::BadQuery);
    }
    let mut rows = vec![];
    for (rule, pattern) in [
        ("R50", "null,null"),
        ("R49", "null,null,null"),
        ("R53", "null"),
        ("R70", "null"),
        ("R71", "null,null,null"),
        ("R83", "null,null"),
        ("R84", "null"),
        ("R85", "null"),
    ] {
        for row in load(rule, pattern)? {
            let fact = match (rule, &row[1..]) {
                ("R50", [a, b]) => Difference::Candidate(a.clone(), b.clone()),
                ("R49", [a, b, sign]) if *sign <= Nat::from(1) => {
                    Difference::Judgement(a.clone(), b.clone(), *sign == Nat::from(1))
                }
                ("R53", [u]) => Difference::LostBinding(u.clone()),
                ("R70", [u]) => Difference::RemovedUse(u.clone()),
                ("R71", [a, b, u]) => Difference::Compatibility(a.clone(), b.clone(), u.clone()),
                ("R83", [u, b]) => Difference::Advice(u.clone(), b.clone()),
                ("R84", [u]) => Difference::Conflict(u.clone()),
                ("R85", [u]) => Difference::Unresolved(u.clone()),
                _ => return Err(Error::InvalidBase),
            };
            rows.push(fact);
        }
    }
    check()?;
    Ok(rows)
}

#[cfg(test)]
mod registry;

#[cfg(test)]
fn change_archive() -> triai_core::package::Package {
    use triai_core::package::Package;
    let mut package =
        Package::parse(include_bytes!("../../../../fixtures/packages/minimal.json")).unwrap();
    let facts: &[(&str, &[u64])] = &[
        ("baseline", &[0, 0]),
        ("proposed", &[0, 1]),
        ("manifestAt", &[0, 2]),
        ("manifestAt", &[1, 3]),
        ("asOf", &[1, 1, 1]),
        ("envelope", &[0, 0, 2, 0, 2]),
        ("judgement", &[0, 0, 0, 1, 2, 0]),
        ("declKind", &[0, 0, 1]),
        ("declKind", &[1, 1, 1]),
        ("declKind", &[1, 2, 1]),
        ("weights", &[0, 1, 1, 1, 2]),
        ("feature", &[0, 0, 3]),
        ("feature", &[0, 1, 4]),
        ("feature", &[1, 0, 3]),
        ("feature", &[1, 1, 4]),
        ("feature", &[2, 0, 3]),
        ("feature", &[2, 1, 4]),
    ];
    package.rows = facts
        .iter()
        .map(|(name, a)| (name.to_string(), a.iter().copied().map(Nat::from).collect()))
        .collect();
    package
}

#[test]
fn two_tied_candidates_and_an_independent_denial() {
    use triai_core::plan::Plan;
    let package = change_archive();
    let plan = Plan::embedded().unwrap();
    let q = BoundQuery::new("demo", Some(&package), &plan, 4_000_000).unwrap();
    let [old, new] = [0, 1].map(Nat::from);
    let expected = vec![
        Difference::Candidate(0.into(), 1.into()),
        Difference::Candidate(0.into(), 2.into()),
        Difference::Judgement(0.into(), 2.into(), false),
    ];
    assert_eq!(
        differences(&q, &0.into(), [&old, &new], || Ok(())).unwrap(),
        expected
    );
    assert_eq!(
        differences(&q, &0.into(), [&new, &old], || Ok(())),
        Err(Error::BadQuery)
    );
}
