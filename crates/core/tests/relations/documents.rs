use super::*;

#[test]
fn only_effective_replacements_and_normative_clauses_keep_their_original_spans() {
    let p = fixture(vec![
        row("releaseNo", &[0, 1]),
        row("releaseNo", &[1, 2]),
        row("docRange", &[0, 0, 1]),
        row("docRange", &[1, 1, 2]),
        row("completeRanges", &[0]),
        row("asOf", &[0, 1, 1]),
        row("asOf", &[1, 1, 1]),
        row("replacement", &[2, 1, 0]),
        row("replacement", &[2, 1, 1]),
        row("envelope", &[2, 1, 2, 0, 2]),
        row("rangeAtDoc", &[3, 1]),
        row("clauseSpan", &[0, 3]),
        row("contractRow", &[1, 0, 2, 4]),
        row("subjectOf", &[0, 4]),
        row("normative", &[0]),
        row("clauseSpan", &[1, 3]),
        row("contractRow", &[1, 1, 2, 4]),
        row("subjectOf", &[1, 4]),
        row("normative", &[2]),
        row("contractRow", &[1, 2, 2, 4]),
        row("subjectOf", &[2, 4]),
    ]);
    let q = query(&p);
    expect(&q, "R55", "[0,0,null]", &[&[0, 0, 0]]);
    expect(&q, "R55", "[1,0,null]", &[&[1, 0, 1]]);
    expect(&q, "R55", "[1,1,null]", &[&[1, 1, 2]]);
    expect(&q, "R55", "[0,2,null]", &[&[0, 2, 2]]);
    expect(&q, "R63", "[0,null,null]", &[&[0, 1, 0]]);
    expect(&q, "R63", "[1,1,0]", &[]);
    expect(&q, "R60", "[0,3,4,null]", &[&[0, 3, 4, 0]]);
    expect(&q, "R60", "[1,3,4,null]", &[]);
}

#[test]
fn a_denial_blocks_a_mapping_only_while_it_is_visible() {
    let p = fixture(vec![
        row("asOf", &[0, 1, 0]),
        row("asOf", &[1, 1, 1]),
        row("asOf", &[2, 1, 2]),
        row("mappingRecord", &[0, 1, 2, 1]),
        row("envelope", &[0, 0, 3, 0, 3]),
        row("mappingRecord", &[1, 1, 2, 0]),
        row("envelope", &[1, 0, 3, 1, 2]),
        row("mappingRecord", &[1, 1, 3, 0]),
    ]);
    let q = query(&p);
    expect(&q, "R58", "[null,1,2]", &[&[0, 1, 2], &[2, 1, 2]]);
    expect(&q, "R73", "[null,1,2]", &[&[1, 1, 2]]);
    expect(&q, "R73", "[null,1,3]", &[]);
}

#[test]
fn code_only_changes_reopen_old_and_current_claims_for_tracked_fragments() {
    let mut rows = pair();
    rows.extend([
        row("releaseNo", &[0, 0]),
        row("releaseNo", &[1, 1]),
        row("docRange", &[1, 0, 2]),
        row("rangeAtDoc", &[3, 1]),
        row("taskInput", &[4, 3]),
        row("candidateItem", &[4, 0, 1]),
        row("candidateItem", &[4, 1, 2]),
        row("tagAt", &[0, 2]),
        row("tagAt", &[1, 2]),
        row("category", &[0, 2]),
        row("category", &[1, 2]),
        row("published", &[0, 0]),
        row("rejected", &[1, 0]),
        row("published", &[1, 1]),
        row("queryStep", &[0, 4]),
        row("probe", &[4, 0, 4]),
        row("tracks", &[0, 3]),
        row("attributeAt", &[0, 3, 2]),
        row("attributeAt", &[1, 3, 2]),
        row("attributeAt", &[0, 4, 0]),
    ]);
    let p = fixture(rows.clone());
    let q = query(&p);
    expect(&q, "R61", "[0,3,2,null]", &[&[0, 3, 2, 1]]);
    expect(&q, "R61", "[1,3,2,null]", &[&[1, 3, 2, 2]]);
    expect(&q, "R64", "[0,3,null]", &[&[0, 3, 1], &[0, 3, 2]]);
    // Closing the code delta removes both review requests.
    rows.push(row("attributeAt", &[1, 4, 0]));
    expect(&query(&fixture(rows)), "R64", "[0,3,null]", &[]);
}
