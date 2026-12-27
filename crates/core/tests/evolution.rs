use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn r<const N: usize>(name: &str, args: [u64; N]) -> Row {
    (name.into(), args.map(Nat::from).to_vec())
}

fn comparison() -> Vec<Row> {
    vec![
        r("baseline", [0, 0]),
        r("proposed", [0, 1]),
        r("manifestAt", [0, 0]),
        r("manifestAt", [1, 1]),
        r("asOf", [1, 1, 1]),
        r("envelope", [0, 0, 2, 0, 2]),
        r("envelope", [1, 0, 2, 0, 1]),
        r("judgement", [0, 0, 0, 1, 3, 1]),
        r("validTarget", [0]),
        r("targetUnit", [0, 0]),
        r("memberOf", [0, 0]),
        r("buildPath", [0, 0, 0]),
        r("fileIn", [0, 0, 0, 0]),
        r("byteSize", [0, 1]),
        r("rangeAt", [0, 0, 0, 1]),
        r("rangeAt", [1, 0, 0, 1]),
        r("lexical", [0, 0, 0]),
        r("lexical", [1, 0, 1]),
        r("spelling", [0, 1, 0]),
        r("spelling", [1, 1, 0]),
        r("completeScope", [0, 1]),
    ]
}

#[test]
fn split_requires_unique_live_advice_and_honors_declaration_veto() {
    let plan = Plan::embedded().unwrap();
    let reference = Plan::parse(include_str!("../../../tools/rules/plan.json")).unwrap();
    let ids = [0, 1, 2, 3, 4].map(Nat::from);
    let yes = r("migrationAdvice", [0, 0, 1, 3, 1]);
    let no = r("migrationAdvice", [0, 0, 1, 3, 0]);
    let other = r("migrationAdvice", [0, 0, 1, 4, 1]);
    let expired = r("migrationAdvice", [1, 0, 1, 4, 1]);
    let veto = r("judgement", [0, 0, 0, 1, 3, 0]);
    for (extras, expected) in [
        (vec![], [false, false, true]),
        (vec![no.clone()], [false, false, true]),
        (vec![yes.clone(), expired], [true, false, false]),
        (vec![yes.clone(), other], [false, true, false]),
        (vec![yes.clone(), no], [false, true, false]),
        (vec![yes, veto], [false, false, false]),
    ] {
        let mut rows = comparison();
        rows.extend([
            r("judgement", [0, 0, 0, 1, 4, 1]),
            r("judgement", [0, 0, 1, 1, 2, 1]),
            r("completeScope", [1, 2]),
        ]);
        rows.extend(extras);
        let e = Evaluator::new(&plan, &ids, &rows, 10_000_000).unwrap();
        let point = Evaluator::new(&reference, &ids, &rows, 10_000_000).unwrap();
        for site in &ids {
            let args = [ids[0].clone(), site.clone()];
            let expected = point.member("R53", &args).unwrap();
            assert_eq!(e.member("R53", &args), Ok(expected));
        }
        let out = e.evolution(&ids[0]).unwrap();
        assert_eq!(
            [
                out.suggested.get(&ids[1]) == Some(&ids[3]),
                out.conflicts.contains(&ids[1]),
                out.missing.contains(&ids[1])
            ],
            expected
        );
        assert_eq!(out.lost_bindings.contains(&ids[1]), expected[0]);
        assert_eq!(e.member("R83", &[0, 1, 3].map(Nat::from)), Ok(expected[0]));
        for (name, want) in [
            ("R84", expected[1]),
            ("R85", expected[2]),
            ("R53", expected[0]),
        ] {
            assert_eq!(e.member(name, &ids[..2]), Ok(want));
        }
    }
}

#[test]
fn impact_page_and_summary_use_the_same_budget_on_a_39_element_domain() {
    use triai_core::{interpreter::EvalError, package::Package, query::{BoundQuery, Error}};
    let plan = Plan::embedded().unwrap();
    let mut rows = vec![
        r("baseline", [266,264]), r("proposed", [266,265]), r("weights", [266,1,1,1,2]),
        r("manifestAt", [264,262]), r("manifestAt", [265,263]),
        r("validTarget", [264]), r("targetUnit", [264,267]),
        r("memberOf", [267,272]), r("buildPath", [267,272,273]),
        r("fileIn", [262,272,273,274]), r("byteSize", [274,4]),
        r("rangeAt", [268,272,0,1]), r("rangeAt", [269,272,2,3]),
        r("lexical", [268,273,1]), r("lexical", [269,273,0]),
        r("spelling", [268,275,273]), r("spelling", [269,275,273]),
        r("completeScope", [264,268]), r("completeScope", [265,271]),
        r("asOf", [265,1,1]), r("envelope", [276,0,2,0,2]),
        r("judgement", [276,264,269,265,277,1]), r("judgement", [276,264,268,265,271,1]),
    ];
    rows.sort();
    let mut p = Package {
        release: "test".into(), schema: "triai/1".into(), parent: None,
        ids: (0..=4).chain(256..=289).map(Nat::from).collect(), rows,
        objects: vec![], dictionary: vec![], sources: vec![], approvals: vec![],
    };
    let expression = r#"["atom","R53",266,268]"#;
    let interrupted = BoundQuery::new("test",Some(&p),&plan,2).unwrap();
    for _ in 0..2 {
        assert_eq!(interrupted.ask(expression),Err(Error::Evaluation(EvalError::Budget)));
    }
    let list = BoundQuery::new("test",Some(&p),&plan,2_000_000).unwrap();
    assert_eq!(list.select("R53","[266,null]").unwrap(),vec![vec![Nat::from(266), Nat::from(268)]]);
    let summary = BoundQuery::new("test",Some(&p),&plan,2_000_000).unwrap();
    let (member, reads) = summary.ask_with_reads(expression).unwrap();
    assert!(member && reads.contains("judgement") && !reads.contains("completeDomain"));
    p.release = "veto".into();
    p.rows.push(r("judgement", [276,264,268,265,271,0]));
    p.rows.sort();
    let veto = BoundQuery::new("veto",Some(&p),&plan,2_000_000).unwrap();
    assert_eq!(veto.ask(expression),Ok(false));
}

#[test]
fn disappearance_binding_loss_and_contract_impact_have_independent_certificates() {
    let plan = Plan::embedded().unwrap();
    let ids = [0, 1, 2, 3].map(Nat::from);
    for mask in 0..16 {
        let mut rows = comparison();
        rows.extend([r("occurrenceKey", [0, 1]), r("preCase", [0, 0])]);
        if mask & 1 != 0 {
            rows.push(r("completeOccurrenceMap", [0]));
        }
        if mask & 2 != 0 {
            rows.extend([
                r("judgement", [0, 0, 1, 1, 2, 1]),
                r("occurrenceKey", [1, 2]),
            ]);
        }
        if mask & 4 != 0 {
            rows.push(r("completeScope", [1, 2]));
        }
        if mask & 8 != 0 {
            rows.push(r("completeDomain", [0, 3]));
        }
        let e = Evaluator::new(&plan, &ids, &rows, 2_000_000).unwrap();
        let out = e.evolution(&ids[0]).unwrap();
        let lost = mask & 6 == 6;
        let removed = mask & 3 == 1;
        let impacted = mask & 8 != 0;
        assert_eq!(out.removed.contains(&ids[1]), removed);
        assert_eq!(out.lost_bindings.contains(&ids[1]), lost);
        assert_eq!(
            out.contract_impact
                .contains(&(0.into(), 3.into(), 1.into())),
            impacted
        );
        assert_eq!(e.member("R53", &ids[..2]), Ok(lost));
        assert_eq!(e.member("R70", &ids[..2]), Ok(removed));
        assert_eq!(e.member("R71", &[0, 0, 3, 1].map(Nat::from)), Ok(impacted));
    }
}

#[test]
fn references_follow_the_mapped_fragment_and_mapped_object() {
    let plan = Plan::embedded().unwrap();
    let ids = [0, 1, 2, 3, 4].map(Nat::from);
    for mask in 0..16 {
        let mut rows = comparison();
        rows.extend([
            r("releaseNo", [0, 0]),
            r("releaseNo", [1, 1]),
            r("docRange", [0, 0, 1]),
            r("docRange", [1, 1, 2]),
            r("rangeAtDoc", [1, 0]),
            r("rangeAtDoc", [2, 1]),
            r("textRef", [1, 1]),
            r("textRef", [2, 2]),
            r("linkToken", [2, 4]),
            r("sectionAnchor", [1, 4, 3]),
            r("judgement", [0, 0, 1, 1, 2, 1]),
        ]);
        if mask & 1 != 0 {
            rows.push(r("sectionAnchor", [1, 4, 4]));
        }
        if mask & 2 != 0 {
            rows.push(r("completeDocRefs", [1, 2]));
        }
        if mask & 4 != 0 {
            rows.push(r("completeOccurrenceMap", [0]));
        }
        if mask & 8 != 0 {
            rows.retain(|r| r.0 != "judgement" || r.1[2] != ids[1]);
        }
        let ev = Evaluator::new(&plan, &ids, &rows, 2_000_000).unwrap();
        for (snap, frag, obj, want) in [
            (0, 1, 0, true),
            (0, 2, 3, false),
            (1, 2, 3, mask & 1 == 0),
            (1, 2, 4, false),
        ] {
            let refs = ev.document_references(&Nat::from(snap)).unwrap();
            assert_eq!(refs.contains(&(frag.into(), obj.into())), want);
            assert_eq!(
                ev.member("R56", &[snap, frag, obj].map(Nat::from)),
                Ok(want)
            );
        }
        let expected = mask == 7;
        let out = ev.evolution(&ids[0]).unwrap();
        assert_eq!(
            out.lost_references.contains(&(1.into(), 0.into())),
            expected
        );
        assert_eq!(ev.member("R75", &[0, 1, 0].map(Nat::from)), Ok(expected));
    }
}
