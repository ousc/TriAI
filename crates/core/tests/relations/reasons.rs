use super::*;

#[test]
fn valid_and_known_windows_are_independently_half_open() {
    for valid in 0..=4 {
        for known in 0..=4 {
            let p = fixture(vec![
                row("asOf", &[0, valid, known]),
                row("envelope", &[0, 1, 3, 2, 4]),
                row("statement", &[0, 1, 1]),
                row("scopeOf", &[0, 2]),
                row("scopeOf", &[1, 3]),
                row("enabledIn", &[0, 3]),
            ]);
            let q = query(&p);
            let visible = (1..3).contains(&valid) && (2..4).contains(&known);
            assert_eq!(q.ask(r#"["atom","R42",0,0,1,1]"#), Ok(visible));
            // The enabled scope belongs to a different source.
            expect(&q, "R43", "[0,1]", &[]);
            expect(&q, "R46", "[0,1,null]", &[&[0, 1, 0]]);
        }
    }
}

#[test]
fn opposing_sources_keep_their_own_polarity_and_quote_identity() {
    for state in 0..=3 {
        let mut rows = vec![
            row("asOf", &[0, 1, 1]),
            row("enabledIn", &[0, 0]),
            row("statement", &[0, 1, 1]),
            row("decisionObject", &[1, 2]),
            row("adopted", &[1, 0]),
            row("considered", &[1, 1]),
            row("arguesAgainst", &[0, 4, 1, 1]),
            row("rangeAtDoc", &[2, 0]),
            row("releaseNo", &[0, 1]),
            row("docRange", &[0, 0, 2]),
            row("directQuote", &[2, 3]),
            row("dependsOn", &[1, 4]),
        ];
        for ev in 0..=4 {
            rows.push(row("envelope", &[ev, 1, 2, 1, 2]));
            rows.push(row("scopeOf", &[ev, 0]));
        }
        if state & 1 != 0 {
            for ev in [1, 2, 3] {
                rows.push(row("reasonStatement", &[ev, 1, 0, 3, 1]));
                rows.push(row("statement", &[ev, 3, 1]));
            }
            // Event 3 agrees but cannot identify the original passage.
            rows.push(row("quotedAt", &[1, 2]));
            rows.push(row("quotedAt", &[2, 2]));
        }
        if state & 2 != 0 {
            rows.push(row("reasonStatement", &[4, 1, 0, 3, 0]));
            rows.push(row("statement", &[4, 3, 0]));
        }
        let p = fixture(rows);
        let q = query(&p);
        expect(&q, "R46", "[0,3,null]", &[&[0, 3, state]]);
        expect(&q, "R79", "[0,1,0,3,null]", &[&[0, 1, 0, 3, state]]);
        expect(&q, "R67", "[0,1,null,null]", &[&[0, 1, 1, 4]]);
        if state == 1 {
            expect(
                &q,
                "R80",
                "[0,2,1,0,3,2,null]",
                &[&[0, 2, 1, 0, 3, 2, 1], &[0, 2, 1, 0, 3, 2, 2]],
            );
            expect(&q, "R62", "[0,2,1,0,3,null]", &[&[0, 2, 1, 0, 3, 2]]);
        } else {
            expect(&q, "R80", "[0,2,1,0,3,2,null]", &[]);
            expect(&q, "R62", "[0,2,1,0,3,null]", &[]);
        }
    }
}

#[test]
fn only_refuted_assumptions_trigger_reconsideration() {
    for state in 0..=3 {
        let mut rows = vec![
            row("asOf", &[0, 1, 1]),
            row("enabledIn", &[0, 1]),
            row("statement", &[0, 1, 1]),
            row("decisionObject", &[1, 2]),
            row("adopted", &[1, 0]),
            row("reasonStatement", &[0, 1, 0, 3, 1]),
            row("quotedAt", &[0, 2]),
            row("rangeAtDoc", &[2, 0]),
            row("releaseNo", &[0, 1]),
            row("docRange", &[0, 0, 2]),
            row("directQuote", &[2, 3]),
            row("dependsOn", &[1, 4]),
        ];
        for ev in 0..=2 {
            rows.push(row("envelope", &[ev, 0, 2, 0, 2]));
            rows.push(row("scopeOf", &[ev, 1]));
        }
        if state & 1 != 0 {
            rows.push(row("statement", &[1, 4, 1]));
        }
        if state & 2 != 0 {
            rows.push(row("statement", &[2, 4, 0]));
        }
        let p = fixture(rows);
        let q = query(&p);
        expect(&q, "R46", "[0,4,null]", &[&[0, 4, state]]);
        assert_eq!(q.ask(r#"["atom","R74",0,2,1,2]"#), Ok(state == 2));
    }
}
