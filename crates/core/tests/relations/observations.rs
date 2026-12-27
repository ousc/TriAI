use super::*;

#[test]
fn capture_table_is_scoped_by_snapshot_run_instance_and_category() {
    for captured in [false, true] {
        for complete in [false, true] {
            let mut rows = vec![
                row("eventRow", &[0, 1, 0, 2, 2]),
                row("eventKey", &[1, 3]),
                row("coveredInstance", &[1, 2]),
                row("fullCapture", &[0, 0, 1, 4]),
                row("captured", &[1, 1]),
                row("coveredInstance", &[2, 0]),
            ];
            if captured {
                rows.push(row("captured", &[0, 1]));
            }
            if complete {
                rows.push(row("fullCapture", &[0, 0, 1, 3]));
            }
            let p = fixture(rows);
            let q = query(&p);
            let state = match (captured, complete) {
                (true, _) => 1,
                (false, true) => 0,
                _ => 2,
            };
            expect(&q, "R65", "[0,0,1,3,null]", &[&[0, 0, 1, 3, state]]);
            expect(&q, "R65", "[1,0,1,3,null]", &[&[1, 0, 1, 3, 1]]);
            expect(&q, "R65", "[0,1,1,3,null]", &[&[0, 1, 1, 3, 2]]);
            expect(&q, "R65", "[0,0,2,3,null]", &[&[0, 0, 2, 3, 2]]);
            expect(&q, "R65", "[0,0,1,4,null]", &[&[0, 0, 1, 4, 0]]);
        }
    }
}

#[test]
fn direct_parent_is_weaker_than_a_closed_joint_group() {
    let p = fixture(vec![
        row("eventRow", &[0, 0, 0, 0, 0]),
        row("eventRow", &[0, 1, 1, 0, 0]),
        row("eventRow", &[0, 2, 0, 1, 1]),
        row("eventRow", &[1, 3, 0, 0, 0]),
        row("parentInput", &[2, 0, 0, 0]),
        row("parentInput", &[2, 0, 1, 1]),
        row("parentInput", &[2, 1, 0, 0]),
        row("parentInput", &[2, 1, 1, 3]),
        row("parentInput", &[2, 2, 0, 0]),
        row("closedGroup", &[2, 0]),
        row("closedGroup", &[2, 1]),
        row("closedGroup", &[2, 3]),
    ]);
    let q = query(&p);
    expect(&q, "R34", "[2,0,null]", &[&[2, 0, 1]]);
    expect(&q, "R34", "[2,1,null]", &[&[2, 1, 0], &[2, 1, 1]]);
    expect(&q, "R66", "[2,null]", &[&[2, 0]]);
}

#[test]
fn only_observations_at_the_expected_build_and_instance_support_the_claim() {
    let p = fixture(vec![
        row("eventRow", &[0, 1, 0, 0, 2]),
        row("eventRow", &[0, 2, 0, 1, 2]),
        row("observation", &[1, 0, 2, 1, 4]),
        row("observation", &[1, 1, 2, 0, 4]),
        row("observation", &[2, 1, 2, 1, 4]),
        row("instanceBuild", &[0, 1]),
        row("instanceBuild", &[1, 2]),
        row("snapshotBuild", &[0, 1]),
        row("expectsEffect", &[3, 2, 1]),
        row("statement", &[1, 3, 1]),
        row("asOf", &[0, 0, 0]),
        row("envelope", &[1, 0, 1, 0, 1]),
        row("scopeOf", &[1, 1]),
        row("enabledIn", &[0, 1]),
    ]);
    let q = query(&p);
    expect(&q, "R40", "[1,2,null]", &[&[1, 2, 1]]);
    expect(&q, "R40", "[2,2,null]", &[&[2, 2, 1]]);
    expect(&q, "R59", "[0,3,null]", &[&[0, 3, 1]]);
}
