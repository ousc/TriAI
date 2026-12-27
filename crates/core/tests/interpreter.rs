use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{Nat, Package, Row},
    plan::Plan,
    query::Snapshot,
};
fn ids(raw: &[u64]) -> Vec<Nat> {
    raw.iter().copied().map(Nat::from).collect()
}
fn row(name: &str, raw: &[u64]) -> Row {
    (name.into(), ids(raw))
}

#[test]
fn current_review_through_query_api() {
    let plan = Plan::embedded().unwrap();
    // These are core projections, including contradictory rows forbidden by the package validator.
    let mut base=Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
    let mut hits = [0; 3];
    for sample in 0..400u64 {
        let states = [sample % 5, (sample / 5) % 5]; // absent, waiting, rejected, published, conflicting
        let flags = sample / 25;
        let version = 1 + (flags >> 3);
        let mut rows = vec![
            row("rangeAtDoc", &[1, 3]),
            row("docRange", &[3, 1, 2]),
            row("releaseNo", &[0, version]),
            row("completeRanges", &[3]),
        ];
        if flags & 4 != 0 {
            rows.push(row("completeCandidates", &[0, 1, 2]));
        }
        let mut denied = [false; 2];
        for (index, state) in states.iter().enumerate() {
            let item = index as u64;
            let sourced = flags & (1 << index) != 0;
            if sourced {
                rows.push(row("taskInput", &[3 - item, 1]));
                rows.push(row("candidateItem", &[3 - item, item, 2]));
            }
            if *state != 0 {
                rows.push(row("candidateAt", &[0, 1, 2, item]));
            }
            if *state >= 3 {
                rows.push(row("published", &[0, item]));
            }
            if *state == 2 || *state == 4 {
                rows.push(row("rejected", &[0, item]));
            }
            denied[index] = *state == 2 && sourced;
        }
        base.rows = rows;
        let snapshot = Snapshot::new("r", Some(&base)).unwrap();
        let ev = Evaluator::new(&plan, &base.ids, &base.rows, 100_000).unwrap();
        let all = version == 1
            && flags & 4 != 0
            && states != [0, 0]
            && (0..2).all(|i| states[i] == 0 || denied[i]);
        for (i, (atom, want)) in [
            (r#"["atom","R68",0,0,2]"#, denied[0]),
            (r#"["atom","R68",0,1,2]"#, denied[1]),
            (r#"["atom","R69",0,1,2]"#, all),
        ]
        .into_iter()
        .enumerate()
        {
            let value = snapshot
                .ask(atom, |n| plan.arity(n), |n, args| ev.member(n, args))
                .unwrap();
            assert_eq!(value, want, "sample {sample}, query {atom}");
            hits[i] += usize::from(value);
        }
    }
    assert_eq!(hits, [40, 40, 5]);
}

#[test]
fn applies_every_rule_in_a_minimal_world() {
    let plan = Plan::embedded().unwrap();
    let domain = ids(&[0, 1]);
    let ev = Evaluator::new(&plan, &domain, &[], 1_000_000).unwrap();
    for i in 1..=85 {
        let name = format!("R{i:02}");
        let args = vec![Nat::default(); plan.arity(&name).unwrap()];
        let value = ev.member(&name, &args).unwrap();
        assert_eq!(value, matches!(i, 28 | 46 | 79), "{name}");
    }
    let ev = Evaluator::new(&plan, &domain, &[], 1).unwrap();
    assert_eq!(ev.member("R01", &ids(&[0, 0, 1])), Err(EvalError::Budget));
}

#[test]
fn rooted_dependencies_and_nonempty_paths() {
    let plan = Plan::embedded().unwrap();
    let domain = ids(&[0, 1, 2, 3]);
    let rows = vec![
        row("rootModule", &[0, 1]),
        row("refAt", &[0, 0, 2, 3]),
        row("treeOf", &[3, 0]),
        row("packageRepo", &[2, 2]),
        row("requires", &[1, 0, 2]),
        row("picked", &[0, 0, 3]),
        row("exposed", &[1, 2]),
    ];
    let ev = Evaluator::new(&plan, &domain, &rows, 100_000).unwrap();
    assert!(ev.member("R06", &ids(&[0, 1])).unwrap());
    assert!(ev.member("R06", &ids(&[0, 2])).unwrap());
    assert!(!ev.member("R06", &ids(&[0, 3])).unwrap());
    assert!(!ev.member("R19", &ids(&[0, 1, 1])).unwrap());
}
