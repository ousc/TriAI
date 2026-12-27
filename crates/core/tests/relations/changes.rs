use super::*;

#[test]
fn tied_candidates_do_not_imply_an_identity_judgement() {
    let mut rows = pair();
    rows.extend([
        row("declKind", &[0, 0, 1]),
        row("declKind", &[1, 1, 1]),
        row("declKind", &[1, 2, 1]),
        row("declKind", &[1, 3, 1]),
        row("declKind", &[1, 4, 2]),
        row("feature", &[0, 0, 1]),
        row("feature", &[0, 1, 2]),
        row("feature", &[1, 0, 1]),
        row("feature", &[1, 1, 2]),
        row("feature", &[2, 0, 1]),
        row("feature", &[2, 1, 2]),
        row("feature", &[2, 2, 2]),
        row("feature", &[3, 0, 1]),
        row("feature", &[3, 1, 3]),
        row("feature", &[4, 0, 1]),
        row("feature", &[4, 1, 2]),
        row("asOf", &[1, 1, 1]),
        row("envelope", &[1, 0, 2, 0, 2]),
        row("judgement", &[1, 0, 0, 1, 2, 1]),
        row("judgement", &[1, 0, 0, 1, 3, 0]),
        row("judgement", &[1, 1, 0, 0, 1, 1]),
    ]);
    let p = fixture(rows);
    let q = query(&p);
    expect(&q, "R48", "[0,null,null]", &[&[0, 0, 1]]);
    expect(
        &q,
        "R49",
        "[0,0,null,null]",
        &[&[0, 0, 2, 1], &[0, 0, 3, 0]],
    );
    // Candidate 3 shares one part and one missing part. Candidate 4 has a different kind.
    expect(&q, "R50", "[0,0,null]", &[&[0, 0, 1], &[0, 0, 2]]);
    let mut missing = p.clone();
    missing.rows.retain(|r| *r != row("manifestAt", &[1, 4]));
    let q = query(&missing);
    expect(&q, "R48", "[0,null,null]", &[]);
    expect(&q, "R49", "[0,0,2,1]", &[]);
    expect(&q, "R50", "[0,0,1]", &[]);
}

#[test]
fn support_changes_and_scope_flips_explain_their_own_sources() {
    let mut rows = pair();
    rows.extend([
        row("asOf", &[0, 0, 0]),
        row("asOf", &[1, 1, 0]),
        row("enabledIn", &[0, 0]),
        row("enabledIn", &[1, 0]),
        row("enabledIn", &[0, 1]),
        row("statement", &[0, 0, 1]),
        row("scopeOf", &[0, 1]),
        row("envelope", &[0, 0, 2, 0, 2]),
        row("statement", &[1, 1, 1]),
        row("scopeOf", &[1, 0]),
        row("envelope", &[1, 1, 2, 0, 2]),
        row("statement", &[2, 2, 1]),
        row("scopeOf", &[2, 0]),
        row("envelope", &[2, 0, 1, 0, 2]),
        row("statement", &[3, 2, 0]),
        row("scopeOf", &[3, 0]),
        row("envelope", &[3, 1, 2, 0, 2]),
        row("statement", &[4, 3, 1]),
        row("scopeOf", &[4, 0]),
        row("envelope", &[4, 0, 2, 0, 2]),
    ]);
    let p = fixture(rows);
    let q = query(&p);
    expect(
        &q,
        "R51",
        "[0,null,null]",
        &[&[0, 0, 0], &[0, 1, 1], &[0, 2, 2]],
    );
    expect(
        &q,
        "R54",
        "[0,null,null]",
        &[&[0, 0, 0], &[0, 1, 1], &[0, 2, 2], &[0, 2, 3]],
    );
}

#[test]
fn new_keys_wake_empty_range_reads_without_invalidating_other_queries() {
    let mut rows = pair();
    for (query, kind, dep) in [(0, 0, 4), (1, 1, 2), (2, 2, 3), (3, 1, 1), (4, 3, 4)] {
        rows.push(row("queryStep", &[query, query]));
        rows.push(row("probe", &[query, kind, dep]));
    }
    rows.extend([
        row("rangeKey", &[2, 4]),
        row("attributeAt", &[0, 3, 0]),
        row("attributeAt", &[1, 3, 1]),
    ]);
    let old = fixture(rows.clone());
    expect(&query(&old), "R52", "[0,null]", &[&[0, 2]]);
    rows.push(row("attributeAt", &[1, 4, 2]));
    let p = fixture(rows);
    let q = query(&p);
    expect(
        &q,
        "R44",
        "[null,null]",
        &[&[0, 4], &[1, 2], &[2, 3], &[3, 1]],
    );
    expect(&q, "R52", "[0,null]", &[&[0, 0], &[0, 1], &[0, 2]]);
}
