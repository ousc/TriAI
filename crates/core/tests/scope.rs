//! Differential tests between the point interpreter and target-local bulk lookup.
use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, values: &[u64]) -> Row {
    (
        name.to_owned(),
        values.iter().copied().map(Nat::from).collect(),
    )
}

fn lexical_world() -> Vec<Row> {
    let mut rows = vec![
        row("targetUnit", &[0, 0]),
        row("validTarget", &[0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 1]),
        row("scopeFile", &[0, 0]),
        row("scopeFile", &[1, 0]),
        row("scopeFile", &[2, 0]),
        row("scopeLink", &[0, 1, 1]),
        row("scopeLink", &[1, 1, 2]),
        row("lexical", &[0, 0, 1]),
        row("lexical", &[1, 1, 0]),
        row("lexical", &[2, 2, 0]),
        row("exported", &[1]),
        row("exported", &[2]),
        row("completeScope", &[0, 0]),
        row("baseClause", &[3, 2]),
        row("headToken", &[2, 0]),
        row("typeArgs", &[2, 4]),
        row("typeDecl", &[1]),
        row("typeDecl", &[2]),
    ];
    for id in 0..=2 {
        rows.push(row("rangeAt", &[id, 0, 0, 1]));
        rows.push(row("spelling", &[id, 1, 0]));
    }
    rows
}

fn compare(plan: &Plan, rows: &[Row], candidates: &[u64], binding: Option<u64>, base: Option<u64>) {
    let ids = [0, 1, 2, 3, 4].map(Nat::from);
    let evaluator = Evaluator::new(plan, &ids, rows, 2_000_000).unwrap();
    let index = evaluator.scope_index(&ids[0]).unwrap();
    let decls: Vec<_> = candidates.iter().copied().map(Nat::from).collect();
    assert_eq!(
        index.candidates(&ids[0]).cloned().collect::<Vec<_>>(),
        decls
    );
    assert_eq!(index.binding(&ids[0]), binding.map(Nat::from).as_ref());
    for decl in 1..=2 {
        let refs = index
            .references(&Nat::from(decl))
            .cloned()
            .collect::<Vec<_>>();
        let expected = if binding == Some(decl) {
            vec![Nat::from(0)]
        } else {
            vec![]
        };
        assert_eq!(refs, expected);
        for (relation, args, want) in [
            ("R09", [0, 0, decl], candidates.contains(&decl)),
            ("R10", [0, 0, decl], binding == Some(decl)),
            ("R11", [0, decl, 0], binding == Some(decl)),
        ] {
            assert_eq!(
                evaluator.member(relation, &args.map(Nat::from)),
                Ok(want),
                "{relation} {decl}"
            );
        }
        assert_eq!(
            evaluator.member("R15", &[0, 3, decl, 4].map(Nat::from)),
            Ok(base == Some(decl))
        );
    }
    let expected: Vec<_> = base
        .map(|parent| (Nat::from(parent), Nat::from(4)))
        .into_iter()
        .collect();
    assert_eq!(index.bases(&ids[3]).cloned().collect::<Vec<_>>(), expected);
    assert!(
        evaluator
            .scope_index(&ids[1])
            .unwrap()
            .candidates(&ids[0])
            .next()
            .is_none()
    );
}

#[test]
fn mutual_imports_tie_then_parameter_type_and_arity_select_unique_binding() {
    let plan = Plan::embedded().unwrap();
    let mut rows = lexical_world();
    compare(&plan, &rows, &[1], Some(1), Some(1));
    rows.push(row("scopeLink", &[2, 1, 1]));
    compare(&plan, &rows, &[1, 2], None, None);
    rows.extend([
        row("callArity", &[0, 1]),
        row("formalArity", &[1, 0]),
        row("formalArity", &[2, 1]),
    ]);
    compare(&plan, &rows, &[1, 2], Some(2), Some(2));
    rows.extend([row("expects", &[0, 0, 3]), row("parameterType", &[2, 0, 4])]);
    compare(&plan, &rows, &[1, 2], None, None);
    rows.push(row("parameterType", &[2, 0, 3]));
    compare(&plan, &rows, &[1, 2], Some(2), Some(2));
    rows.push(row("sealedType", &[2]));
    compare(&plan, &rows, &[1, 2], Some(2), None);
}

#[test]
fn scope_completeness_exports_and_namespace_gate_reverse_lookups() {
    let plan = Plan::embedded().unwrap();
    let mut rows = lexical_world();
    rows.retain(|r| r != &row("exported", &[1]));
    compare(&plan, &rows, &[2], Some(2), Some(2));
    rows.retain(|r| r.0 != "completeScope");
    compare(&plan, &rows, &[2], None, None);
    rows.retain(|r| r != &row("spelling", &[2, 1, 0]));
    rows.push(row("spelling", &[2, 1, 1]));
    compare(&plan, &rows, &[], None, None);
    let ids = [0, 1, 2, 3, 4].map(Nat::from);
    let limited = Evaluator::new(&plan, &ids, &rows, 1).unwrap();
    assert!(matches!(
        limited.scope_index(&ids[0]),
        Err(EvalError::Budget)
    ));
}
