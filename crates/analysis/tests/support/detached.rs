//! Frozen projection oracle. These cases do not run a compiler or claim a
//! complete source-to-release integration test.
use triai_core::{
    incremental::{Patch, Projection},
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};
fn row<const N: usize>(name: &str, a: [u64; N]) -> Row {
    (name.into(), a.map(Nat::from).to_vec())
}
fn full(redirect: bool, chosen: u64, complete: bool) -> Projection {
    let mut rows = vec![
        row("targetUnit", [0, 0]),
        row("validTarget", [0]),
        row("memberOf", [0, 0]),
        row("buildPath", [0, 0, 0]),
        row("fileIn", [0, 0, 0, 0]),
        row("byteSize", [0, 1]),
        row("rangeAt", [1, 0, 0, 1]),
        row("lexical", [1, 0, 1]),
        row("spelling", [1, 0, 0]),
        row("scopeFile", [0, 0]),
        row("enclosing", [1, 0]),
        row("tokenRole", [1, 3]),
        row("calleeName", [1, 1]),
    ];
    for decl in [2, 3] {
        rows.extend([
            row("memberOf", [0, decl]),
            row("buildPath", [0, decl, 0]),
            row("fileIn", [decl, decl, 0, decl]),
            row("byteSize", [decl, 1]),
            row("rangeAt", [decl, decl, 0, 1]),
            row("lexical", [decl, decl, 0]),
            row("spelling", [decl, 0, 0]),
            row("exported", [decl]),
            row("staticMethod", [decl]),
        ]);
    }
    if redirect {
        rows.extend([row("scopeFile", [1, 0]), row("scopeLink", [0, 1, 1])]);
    }
    rows.push(row("scopeLink", [u64::from(redirect), 1, chosen]));
    if complete {
        rows.push(row("completeScope", [0, 1]));
    }
    Projection::new((0..=3).map(Nat::from).collect(), rows).unwrap()
}
fn replay(p: &Projection, selected: u64, complete: bool) {
    let plan = Plan::embedded().unwrap();
    let e = Evaluator::new(&plan, p.ids(), p.rows(), 3_000_000).unwrap();
    let index = e.scope_index(&0.into()).unwrap();
    assert!(index.candidates(&1.into()).eq([&Nat::from(selected)]));
    let calls = e.call_index(&0.into()).unwrap();
    for n in [2, 3] {
        let expected = n == selected && complete;
        let d = Nat::from(n);
        assert_eq!(index.binding(&1.into()) == Some(&d), expected);
        assert_eq!(index.references(&d).any(|r| r == &Nat::from(1)), expected);
        assert_eq!(
            calls
                .implementations
                .get(&1.into())
                .is_some_and(|set| set.contains(&d)),
            expected
        );
        assert_eq!(calls.forward.reaches(&0.into(), &d), expected);
    }
}
pub fn dependency_edit(reexport: bool) {
    let parent = full(reexport, 2, true);
    let before = serde_json::to_vec(&(parent.ids(), parent.rows())).unwrap();
    let scope = u64::from(reexport);
    let (next, changes) = parent
        .apply(Patch {
            ids: parent.ids().to_vec(),
            remove: vec![row("scopeLink", [scope, 1, 2])],
            insert: vec![row("scopeLink", [scope, 1, 3])],
        })
        .unwrap();
    assert_eq!(changes.dirty(), &["scopeLink".to_string()].into());
    assert_eq!(next, full(reexport, 3, true));
    replay(&next, 3, true);
    let (incomplete, _) = next
        .apply(Patch {
            ids: next.ids().to_vec(),
            remove: vec![row("completeScope", [0, 1])],
            insert: vec![],
        })
        .unwrap();
    assert_eq!(incomplete, full(reexport, 3, false));
    replay(&incomplete, 3, false);
    let (ids, rows): (Vec<Nat>, Vec<Row>) = serde_json::from_slice(&before).unwrap();
    replay(&Projection::new(ids, rows).unwrap(), 2, true);
}
