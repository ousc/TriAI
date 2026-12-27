use triai_core::{
    package::{Nat, Package},
    query::{Error, Snapshot},
};

fn package() -> Package {
    Package::parse(
        br#"{"schema":"triai/1","release":"p17","parent":null,"ids":[0,1,2,3,4,10],
        "rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#,
    )
    .unwrap()
}

fn arity(relation: &str) -> Option<usize> {
    match relation {
        "R01" | "R03" => Some(3),
        "R04" | "helper" => Some(2),
        _ => None,
    }
}

fn equal(_: &str, args: &[Nat]) -> Result<bool, &'static str> {
    Ok(args[0] == args[1])
}

#[test]
fn pin_release_before_query_validation() {
    let package = package();
    assert_eq!(
        Snapshot::new("p18", Some(&package)).unwrap_err(),
        Error::NoRelease
    );
    assert_eq!(Snapshot::new("p17", None).unwrap_err(), Error::NoRelease);
    assert_eq!(
        Snapshot::new("p17", Some(&package)).unwrap().release(),
        "p17"
    );
}

#[test]
fn nested_witness_scopes_are_relative_and_restored() {
    let package = package();
    let snap = Snapshot::new("p17", Some(&package)).unwrap();
    let expr = r#"["witness",["both",
        ["witness",["both",["atom","R04",["var",1],2],["atom","R04",["var",0],10]]],
        ["absent",["atom","R04",["var",0],10]]]]"#;
    assert_eq!(snap.ask(expr, arity, equal), Ok(true));
    assert_eq!(
        snap.ask(r#"["witness",["atom","R04",["var",0],12]]"#, arity, equal),
        Ok(false)
    );
    assert_eq!(
        snap.ask(r#"["absent",["absent",["atom","R04",0,0]]]"#, arity, equal),
        Ok(true)
    );
}

#[test]
fn validate_all_branches_before_evaluating() {
    let package = package();
    let snap = Snapshot::new("p17", Some(&package)).unwrap();
    for bad in [
        r#"["either",["atom","R04",0,0],["atom","R04",["var",0],0]]"#,
        r#"["witness",["atom","R04",["var",1],0]]"#,
        r#"["witness",["var",0]]"#,
        r#"["atom","helper",1,1]"#,
        r#"["atom","R04",1]"#,
        r#"["atom","R04",0e0,1]"#,
        r#"["atom","R04",-0,1]"#,
        r#"["atom","R04",null,1]"#,
        r#"["both",[]]"#,
        r#"["missing",1]"#,
    ] {
        assert_eq!(
            snap.ask(bad, arity, |_, _| -> Result<bool, ()> {
                panic!("evaluated {bad}")
            }),
            Err(Error::BadQuery),
            "{bad}"
        );
    }
    let deep = format!(
        "{}{}{}",
        r#"["absent","#.repeat(150),
        r#"["atom","R04",0,1]"#,
        "]".repeat(150)
    );
    assert_eq!(snap.ask(&deep, arity, equal), Err(Error::BadQuery));
}

#[test]
fn preserve_large_out_of_domain_constants_and_short_circuit_dependencies() {
    let package = package();
    let snap = Snapshot::new("p17", Some(&package)).unwrap();
    let expr = r#"["either",["atom","R04",18446744073709551617,18446744073709551617],
                              ["atom","R01",0,1,2]]"#;
    assert_eq!(
        snap.parse(expr, arity)
            .unwrap()
            .atoms()
            .into_iter()
            .collect::<Vec<_>>(),
        ["R01", "R04"]
    );
    assert_eq!(
        snap.ask(expr, arity, |name, row| {
            assert_eq!(name, "R04");
            assert_eq!(row[0].to_string(), "18446744073709551617");
            equal(name, row)
        }),
        Ok(true)
    );
}

#[test]
fn interrupted_lookup_is_not_a_negative_answer() {
    let package = package();
    let snap = Snapshot::new("p17", Some(&package)).unwrap();
    assert_eq!(
        snap.ask(r#"["absent",["atom","R04",0,0]]"#, arity, |_, _| Err(
            "timeout"
        )),
        Err(Error::Evaluation("timeout"))
    );
    assert_eq!(
        snap.select("R04", "[null,null]", arity, |_, row| {
            if row[0] == 1.into() {
                Err("cancelled")
            } else {
                Ok(true)
            }
        }),
        Err(Error::Evaluation("cancelled"))
    );
}

#[test]
fn select_independent_nulls_numeric_order_and_keyset_pages() {
    let package = package();
    let snap = Snapshot::new("p17", Some(&package)).unwrap();
    let matches = |_: &str, row: &[Nat]| Ok::<_, ()>(row[0] < row[2]);
    let all = snap
        .select("R01", "[null,999,null]", arity, matches)
        .unwrap();
    assert_eq!(all.len(), 15);
    assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(all[4], [0.into(), 999.into(), 10.into()]);
    let mut cursor = None;
    let mut rows = Vec::new();
    loop {
        let page = snap
            .select_page(
                "R01",
                "[null,999,null]",
                arity,
                matches,
                cursor.as_deref(),
                3,
            )
            .unwrap();
        assert_eq!(page.rows.len(), 3);
        rows.extend(page.rows);
        if page.next.is_none() {
            break;
        }
        cursor = page.next;
    }
    assert_eq!(rows, all);
    assert_eq!(
        snap.select("R04", "[9,9]", arity, equal).unwrap(),
        vec![vec![9.into(), 9.into()]]
    );
    assert!(
        snap.select("R04", "[9,null]", arity, equal)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn reject_bad_selectors_and_cursor_shapes() {
    let package = package();
    let snap = Snapshot::new("p17", Some(&package)).unwrap();
    for args in ["[1]", "[0,1,2]", "[1.5,null]", r#"[["var",0],0]"#] {
        assert_eq!(snap.select("R04", args, arity, equal), Err(Error::BadQuery));
    }
    assert_eq!(
        snap.select_page("R04", "[null,1]", arity, equal, None, 0),
        Err(Error::BadQuery)
    );
    for cursor in [
        vec![0.into()],
        vec![0.into(), 2.into()],
        vec![9.into(), 1.into()],
    ] {
        assert_eq!(
            snap.select_page("R04", "[null,1]", arity, equal, Some(&cursor), 1),
            Err(Error::BadQuery)
        );
    }
}

use triai_core::{interpreter::EvalError, plan::Plan, query::BoundQuery};

#[test]
fn bound_request_orders_errors_and_retains_complete_reads() {
    let plan = Plan::embedded().unwrap();
    let base = package();
    let ask = |release, query: &str, budget| {
        BoundQuery::new(release, Some(&base), &plan, budget)?.ask(query)
    };
    assert_eq!(ask("p18", "bad", 0).unwrap_err().code(), "NO_RELEASE");
    assert_eq!(ask("p17", "bad", 0).unwrap_err().code(), "BAD_QUERY");
    assert_eq!(
        ask("p17", r#"["absent",["atom","R01",0,1,2]]"#, 0),
        Err(Error::Evaluation(EvalError::Budget))
    );
    let bound = BoundQuery::new("p17", Some(&base), &plan, 1000).unwrap();
    let (value, reads) = bound
        .ask_with_reads(
            r#"["either",["absent",["atom","R01",0,1,2]],["witness",["atom","R04",0,["var",0]]]]"#,
        )
        .unwrap();
    assert!(value);
    assert_eq!(
        reads,
        ["refAt", "treeOf", "byteSize", "fileIn", "rangeAt"].into()
    );
}

#[test]
fn bound_membership_and_paging_cannot_mix_releases() {
    let plan = Plan::embedded().unwrap();
    let old = package();
    let mut new = old.clone();
    new.release = "p18".to_owned();
    new.rows = vec![
        ("refAt".into(), [0, 0, 1, 2].map(Nat::from).to_vec()),
        ("treeOf".into(), [2, 3].map(Nat::from).to_vec()),
    ];
    assert!(matches!(
        BoundQuery::new("p17", Some(&new), &plan, 500),
        Err(Error::NoRelease)
    ));
    let a = BoundQuery::new("p17", Some(&old), &plan, 10_000).unwrap();
    let b = BoundQuery::new("p18", Some(&new), &plan, 10_000).unwrap();
    let query = r#"["atom","R01",0,1,2]"#;
    assert_eq!(b.release(), "p18");
    assert!(b.ask(query).unwrap());
    assert!(!a.ask(query).unwrap());
    assert!(a.select("R01", "[0,1,null]").unwrap().is_empty());
    let page = b.select_page("R01", "[0,1,null]", None, 1).unwrap();
    assert_eq!(page.rows, vec![[0, 1, 2].map(Nat::from).to_vec()]);
    assert!(page.next.is_none());
}

#[test]
fn sparse_pages_resume_from_returned_keys_with_an_independent_limit() {
    let p = package();
    let snap = Snapshot::new("p17", Some(&p)).unwrap();
    let sparse = |_: &str, r: &[Nat]| -> Result<bool, ()> {
        Ok(r[0] == r[2] || (r[0] == 2.into() && r[2] == 10.into()))
    };
    let pattern = "[null,42,null]";
    let whole = snap.select("R01", pattern, arity, sparse).unwrap();
    assert_eq!(whole.len(), 7);
    assert_eq!(whole[2], [2.into(), 42.into(), 2.into()]);
    assert_eq!(whole[3], [2.into(), 42.into(), 10.into()]);
    let mut cursor = None;
    let mut joined = Vec::new();
    for (limit, count) in [(2, 2), (4, 4), (3, 1)] {
        let page = snap
            .select_page("R01", pattern, arity, sparse, cursor.as_deref(), limit)
            .unwrap();
        assert_eq!(page.rows.len(), count);
        if count == limit {
            assert_eq!(page.next.as_ref(), page.rows.last());
        } else {
            assert!(page.next.is_none());
        }
        cursor = page.next;
        joined.extend(page.rows);
    }
    assert_eq!(joined, whole);
    let tail = snap
        .select_page(
            "R01",
            pattern,
            arity,
            sparse,
            Some(whole.last().unwrap()),
            1,
        )
        .unwrap();
    assert!(tail.rows.is_empty() && tail.next.is_none());
    for invalid in [[2, 41, 2], [2, 42, 9], [9, 42, 10]] {
        assert_eq!(
            snap.select_page(
                "R01",
                pattern,
                arity,
                sparse,
                Some(&invalid.map(Nat::from)),
                3
            ),
            Err(Error::BadQuery)
        );
    }
}

#[test]
fn bound_and_empty_pages_never_mint_a_continuation() {
    let p = package();
    let snap = Snapshot::new("p17", Some(&p)).unwrap();
    let sole = snap
        .select_page("R04", "[9,9]", arity, equal, None, 1)
        .unwrap();
    assert_eq!(sole.rows, vec![vec![9.into(), 9.into()]]);
    assert!(sole.next.is_none());
    let after = snap
        .select_page(
            "R04",
            "[9,9]",
            arity,
            |_, _| -> Result<bool, ()> { panic!("bound row was already consumed") },
            Some(&sole.rows[0]),
            1,
        )
        .unwrap();
    assert!(after.rows.is_empty() && after.next.is_none());
    for pattern in ["[9,null]", "[9,10]"] {
        let empty = snap
            .select_page("R04", pattern, arity, equal, None, 1)
            .unwrap();
        assert!(empty.rows.is_empty() && empty.next.is_none());
    }
}
