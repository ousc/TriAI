use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn r<const N: usize>(name: &str, args: [u64; N]) -> Row {
    (name.into(), args.map(Nat::from).to_vec())
}

fn file() -> Vec<Row> {
    let mut rows = vec![
        r("validTarget", [0]),
        r("targetUnit", [0, 0]),
        r("memberOf", [0, 0]),
        r("buildPath", [0, 0, 0]),
        r("fileIn", [0, 0, 0, 0]),
        r("byteSize", [0, 1]),
    ];
    for id in 0..=7 {
        rows.push(r("rangeAt", [id, 0, 0, 1]));
    }
    rows
}

#[test]
fn member_parameter_is_local_to_its_owner_and_receiver() {
    let plan = Plan::embedded().unwrap();
    let ids = (0..=7).map(Nat::from).collect::<Vec<_>>();
    let mut rows = file();
    rows.extend([
        r("lexical", [1, 0, 0]),
        r("lexical", [2, 0, 1]),
        r("spelling", [1, 1, 0]),
        r("spelling", [2, 1, 0]),
        r("completeScope", [0, 2]),
        r("bodyScope", [4, 0]),
        r("syntaxChild", [1, 2, 3]),
        r("renderedType", [3, 6]),
        r("typeDecl", [4]),
        r("typeVariable", [1]),
        r("typeDecl", [6]),
        r("instanceArg", [0, 0, 3]),
        r("instanceArg", [0, 1, 7]),
        r("instanceArg", [5, 1, 5]),
        r("instanceArg", [7, 0, 7]),
        r("typeParameter", [5, 6, 0]),
    ]);
    for (access, receiver) in [(0, 0), (1, 5), (2, 7)] {
        rows.extend([
            r("typeVariable", [receiver]),
            r("literalType", [receiver, 4]),
            r("memberUse", [access, receiver, 2]),
        ]);
    }
    for generic in [false, true] {
        if generic {
            rows.push(r("typeParameter", [4, 6, 1]));
        }
        let ev = Evaluator::new(&plan, &ids, &rows, 10_000_000).unwrap();
        for (access, substitution) in [(0, Some(7)), (1, Some(5)), (2, None)] {
            let want = if generic { substitution } else { Some(6) };
            assert_eq!(
                ev.member_types(&ids[0], &Nat::from(access)).unwrap(),
                want.into_iter().map(Nat::from).collect()
            );
            for ty in [3, 5, 6, 7] {
                assert_eq!(
                    ev.member("R16", &[0, access, ty].map(Nat::from)),
                    Ok(Some(ty) == want)
                );
            }
        }
    }
}

// At target 0, function 4 calls a virtual slot on type 1 (derived from
// type 0). Function 3 calls static function 4 twice. Only those two static
// calls resolve at target 1.
fn methods() -> Vec<Row> {
    let mut rows = file();
    rows.extend([
        r("validTarget", [1]),
        r("targetUnit", [1, 0]),
        r("completeScope", [1, 6]),
        r("typeDecl", [0]),
        r("typeDecl", [1]),
        r("bodyScope", [0, 0]),
        r("bodyScope", [1, 1]),
        r("lexical", [0, 0, 0]),
        r("lexical", [2, 0, 0]),
        r("lexical", [3, 1, 0]),
        r("lexical", [4, 0, 0]),
        r("baseClause", [1, 2]),
        r("headToken", [2, 7]),
        r("typeArgs", [2, 0]),
        r("receiverAt", [0, 3]),
        r("typeVariable", [3]),
        r("literalType", [3, 1]),
        r("concrete", [2]),
        r("concrete", [3]),
        r("slotKey", [2, 5]),
        r("slotKey", [3, 5]),
        r("staticMethod", [4]),
        r("childAt", [0, 1, 7]),
        r("syntaxChild", [0, 4, 7]),
        r("formalAt", [3, 1, 6]),
        r("formalAt", [3, 0, 5]),
        r("formalAt", [2, 1, 4]),
        r("releaseNo", [0, 0]),
        r("releaseNo", [1, 1]),
        r("rangeAtDoc", [1, 2]),
        r("docRange", [2, 0, 1]),
        r("exampleSite", [1, 0]),
        r("exampleSite", [1, 1]),
    ]);
    for (site, owner, reference) in [(0, 4, 5), (1, 3, 6), (2, 3, 6)] {
        rows.extend([
            r("tokenRole", [site, 3]),
            r("enclosing", [site, owner]),
            r("calleeName", [site, reference]),
        ]);
    }
    for (reference, decl) in [(5, 2), (6, 4), (7, 0)] {
        rows.extend([
            r("lexical", [reference, 0, 1]),
            r("spelling", [reference, decl, 0]),
            r("spelling", [decl, decl, 0]),
            r("completeScope", [0, reference]),
        ]);
    }
    rows
}

#[test]
fn dispatch_hides_only_a_concrete_override_of_the_same_slot() {
    let plan = Plan::embedded().unwrap();
    let ids = (0..=7).map(Nat::from).collect::<Vec<_>>();
    for (concrete, slot, want) in [(true, 5, 3), (false, 5, 2), (true, 6, 2)] {
        let mut rows = methods();
        rows.retain(|(name, v)| {
            !(v[0] == ids[3] && (name == "slotKey" || (!concrete && name == "concrete")))
        });
        rows.push(r("slotKey", [3, slot]));
        let ev = Evaluator::new(&plan, &ids, &rows, 20_000_000).unwrap();
        let calls = ev.call_index(&ids[0]).unwrap();
        for (site, method) in [(0, want), (1, 4), (2, 4)] {
            assert_eq!(
                calls.implementations[&Nat::from(site)],
                [Nat::from(method)].into()
            );
            for candidate in [2, 3, 4] {
                assert_eq!(
                    ev.member("R18", &[0, site, candidate].map(Nat::from)),
                    Ok(candidate == method)
                );
            }
        }
    }
}

#[test]
fn parallel_sites_and_reverse_closure_are_target_local() {
    let plan = Plan::embedded().unwrap();
    let ids = (0..=7).map(Nat::from).collect::<Vec<_>>();
    let ev = Evaluator::new(&plan, &ids, &methods(), 30_000_000).unwrap();
    for target in [0, 1] {
        let calls = ev.call_index(&Nat::from(target)).unwrap();
        assert_eq!(
            calls.sites[&(3.into(), 4.into())],
            [1.into(), 2.into()].into()
        );
        assert_eq!(calls.forward.successors(&ids[3]).count(), 1);
        assert_eq!(calls.sites.len(), if target == 0 { 2 } else { 1 });
        for caller in [2, 3, 4] {
            for callee in [2, 3, 4] {
                let want = if target == 0 {
                    caller != 2 && callee != 2
                } else {
                    (caller, callee) == (3, 4)
                };
                assert_eq!(calls.forward.reaches(&caller.into(), &callee.into()), want);
                assert_eq!(calls.reverse.reaches(&callee.into(), &caller.into()), want);
                assert_eq!(
                    ev.member("R19", &[target, caller, callee].map(Nat::from)),
                    Ok(want)
                );
            }
        }
    }
}

#[test]
fn examples_require_applicability_and_arguments_use_the_dispatched_method() {
    let plan = Plan::embedded().unwrap();
    let ids = (0..=7).map(Nat::from).collect::<Vec<_>>();
    let ev = Evaluator::new(&plan, &ids, &methods(), 20_000_000).unwrap();
    for target in [0, 1] {
        let calls = ev.call_index(&Nat::from(target)).unwrap();
        for (method, formal) in [(3, 6), (3, 5), (2, 4)] {
            let want = target == 0 && (method, formal) == (3, 6);
            assert_eq!(
                calls
                    .parameters
                    .contains(&(0.into(), 7.into(), method.into(), formal.into())),
                want
            );
            assert_eq!(
                ev.member("R26", &[target, 0, 7, method, formal].map(Nat::from)),
                Ok(want)
            );
        }
        for method in [2, 3, 4] {
            let want = target == 0 && method != 2;
            assert_eq!(calls.examples.contains(&(1.into(), method.into())), want);
            assert_eq!(
                ev.member("R57", &[target, 1, method].map(Nat::from)),
                Ok(want)
            );
        }
    }
}
