use super::*;

#[test]
fn source_roles_review_decisions_and_verification_are_distinct() {
    let p = fixture(vec![
        row("rangeAtDoc", &[1, 2]),
        row("annotates", &[1, 0, 0]),
        row("annotates", &[1, 1, 1]),
        row("annotates", &[1, 2, 2]),
        row("contractRow", &[2, 3, 1, 4]),
        row("subjectOf", &[3, 1]),
        row("taskInput", &[0, 1]),
        row("candidateItem", &[0, 2, 3]),
        row("candidateItem", &[0, 3, 4]),
        row("published", &[0, 2]),
        row("rejected", &[1, 2]),
        row("published", &[1, 3]),
        row("verification", &[1, 0, 3, 2, 1, 1]),
        row("verification", &[2, 0, 3, 2, 4, 0]),
    ]);
    let q = query(&p);
    expect(&q, "R36", "[1,null]", &[&[1, 0], &[1, 1]]);
    expect(&q, "R37", "[3,null,null]", &[&[3, 1, 1]]);
    expect(&q, "R38", "[1,1,null]", &[&[1, 1, 3], &[1, 1, 4]]);
    expect(&q, "R38", "[1,2,null]", &[]);
    // The report ID retains the input domain even for opposing verdicts.
    expect(&q, "R39", "[null,3,null]", &[&[1, 3, 1], &[2, 3, 0]]);
    assert!(p.rows.contains(&row("verification", &[2, 0, 3, 2, 4, 0])));
}

#[test]
fn counterexamples_survive_an_open_domain_but_compatibility_does_not() {
    for complete in [false, true] {
        for tighten in [false, true] {
            for weaken in [false, true] {
                let mut rows = vec![
                    row("preCase", &[0, 1]),
                    row("preCase", &[0, 2]),
                    row("preCase", &[1, 2]),
                    row("postCase", &[0, 2, 0]),
                    row("postCase", &[1, 2, 0]),
                    row("preCase", &[1, 3]),
                    row("postCase", &[1, 3, 4]),
                ];
                if complete {
                    rows.push(row("completeDomain", &[0, 1]));
                }
                if !tighten {
                    rows.push(row("preCase", &[1, 1]));
                }
                if weaken {
                    rows.push(row("postCase", &[1, 2, 1]));
                }
                let p = fixture(rows);
                let q = query(&p);
                let mut witnesses: Vec<&[u64]> = Vec::new();
                if tighten {
                    witnesses.push(&[0, 1, 1]);
                }
                if weaken {
                    witnesses.push(&[0, 1, 2]);
                }
                expect(&q, "R72", "[0,1,null]", &witnesses);
                assert_eq!(
                    q.ask(r#"["atom","R41",0,1]"#),
                    Ok(complete && witnesses.is_empty())
                );
            }
        }
    }
}
