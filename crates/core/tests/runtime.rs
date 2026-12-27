//! Small, synthetic ids/rows projections for protocol and runtime rules.
//! Each numeric domain is local to one fixture. These exercise the embedded
//! rules and interpreter, not an upstream collector or coverage issuer.

use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn values(ids: &[u64]) -> Vec<Nat> {
    ids.iter().copied().map(Nat::from).collect()
}

fn row(name: &str, ids: &[u64]) -> Row {
    (name.into(), values(ids))
}

fn check(plan: &Plan, domain: &[u64], rows: &[Row], queries: &[(&str, &[u64], bool)]) {
    let ids = values(domain);
    let ev = Evaluator::new(plan, &ids, rows, 5_000_000).unwrap();
    for &(name, args, expected) in queries {
        assert_eq!(
            ev.member(name, &values(args)),
            Ok(expected),
            "{name}{args:?}, rows={rows:?}"
        );
    }
}

#[test]
fn protocol_gate_deployment_and_mapped_read_must_agree() {
    let plan = Plan::embedded().unwrap();
    // Endpoint 0 produces operation 0 and field 0. Endpoint 1 consumes field 1.
    let base = [
        row("annotation", &[0, 0]),
        row("annotation", &[1, 1]),
        row("protocolTag", &[0, 0, 0]),
        row("protocolTag", &[1, 0, 1]),
        row("descriptor", &[0, 0, 1, 0, 1]),
        row("endpointSpec", &[0, 0, 1, 0, 1]),
        row("emits", &[0, 0]),
        row("accepts", &[1, 0]),
        row("inDeployment", &[0, 1]),
        row("recordBody", &[0, 0]),
        row("fieldSlot", &[0, 1, 0]),
        row("sendsField", &[0, 0, 0]),
        row("fieldMapping", &[0, 1, 0, 1]),
    ];
    for (deployment, gate, version, read, connected, consumed) in [
        (1, 1, 1, 1, true, true),
        (0, 1, 1, 1, false, false),
        (1, 0, 1, 1, false, false),
        (1, 1, 0, 1, false, false),
        (1, 1, 1, 0, true, false),
    ] {
        let mut rows = base.to_vec();
        rows.extend([
            row("route", &[deployment, 0, 0, 1, 0]),
            row("gateValue", &[0, 0, gate]),
            row("endpointSpec", &[1, 0, 1, 0, version]),
            row("readsField", &[1, read]),
        ]);
        check(
            &plan,
            &[0, 1],
            &rows,
            &[
                ("R29", &[0, 0, 0], true),
                ("R29", &[0, 0, 1], false),
                ("R29", &[1, 0, 1], true),
                ("R30", &[0, 0, 1], true),
                ("R30", &[0, 0, 0], false),
                ("R32", &[0, 0, 0], true),
                ("R32", &[1, 0, 1], version == 1),
                ("R32", &[1, 0, 0], false),
                ("R33", &[0, 1, 0], connected),
                ("R33", &[1, 0, 0], false),
                ("R35", &[0, 1], consumed),
                ("R81", &[0, 0, 1, 0], false),
                ("R82", &[0, 0, 1, 0], false),
            ],
        );
    }
}

#[test]
fn foreign_exports_require_one_loaded_library_with_the_complete_signature() {
    let plan = Plan::embedded().unwrap();
    // An exact export from the wrong library cannot repair a partial match.
    let mut rows = vec![
        row("foreignSig", &[0, 1, 2, 3, 4]),
        row("loaded", &[0, 0, 2]),
        row("exportSig", &[3, 1, 2, 3, 4]),
        row("debugOrigin", &[3, 1, 4]),
        row("debugOrigin", &[2, 1, 4]),
    ];
    for column in 1..5 {
        let mut mismatch = [2, 1, 2, 3, 4];
        mismatch[column] = 0;
        rows.push(row("exportSig", &mismatch));
    }
    let ids = [0, 1, 2, 3, 4];
    check(&plan, &ids, &rows, &[("R31", &[0, 0, 4], false)]);
    rows.push(row("exportSig", &[2, 1, 2, 3, 4]));
    check(
        &plan,
        &ids,
        &rows,
        &[
            ("R31", &[0, 0, 4], true),
            ("R31", &[1, 0, 4], false),
            ("R31", &[0, 0, 3], false),
        ],
    );
    rows.retain(|r| *r != row("debugOrigin", &[2, 1, 4]));
    check(&plan, &ids, &rows, &[("R31", &[0, 0, 4], false)]);
}

#[test]
fn shared_bytes_require_same_context_generation_and_nonempty_overlap() {
    let plan = Plan::embedded().unwrap();
    for (generation, ctx, lo, hi, owner, connected) in [
        (1, 0, 0, 2, 1, true),
        (1, 0, 1, 2, 1, false), // [0,1) and [1,2) touch
        (1, 0, 0, 0, 1, false),
        (2, 0, 0, 2, 1, false),
        (1, 1, 0, 2, 1, false),
        (1, 0, 0, 2, 2, false),
    ] {
        let rows = [
            row("inDeployment", &[0, 0]),
            row("inDeployment", &[1, 1]),
            row("regionOwner", &[0, 2, owner]),
            row("writeRegion", &[0, 2, 1, 0, 1, 0]),
            row("readRegion", &[1, 2, generation, lo, hi, ctx]),
        ];
        check(&plan, &[0, 1, 2], &rows, &[("R33", &[0, 1, 0], connected)]);
    }
}

#[test]
fn hit_precedes_coverage_and_no_hit_requires_matching_certificate() {
    let plan = Plan::embedded().unwrap();
    for (captured, covered, state) in [
        (true, true, 1),
        (true, false, 1),
        (false, true, 0),
        (false, false, 2),
    ] {
        let mut rows = vec![
            row("coveredInstance", &[0, 1]),
            row("eventRow", &[0, 2, 0, 1, 0]),
            row("eventKey", &[2, 1]),
            row("captured", &[1, 2]),          // another snapshot
            row("fullCapture", &[0, 1, 0, 1]), // another run
        ];
        if captured {
            rows.push(row("captured", &[0, 2]));
        }
        if covered {
            rows.push(row("fullCapture", &[0, 0, 0, 1]));
        }
        check(
            &plan,
            &[0, 1, 2],
            &rows,
            &[
                ("R65", &[0, 0, 0, 1, 0], state == 0),
                ("R65", &[0, 0, 0, 1, 1], state == 1),
                ("R65", &[0, 0, 0, 1, 2], state == 2),
            ],
        );
    }
}

fn trace() -> Vec<Row> {
    // Event 0 sends, 1 consumes, 2 writes object 0 at instance 2.
    vec![
        row("eventRow", &[0, 0, 0, 0, 0]),
        row("eventRow", &[0, 1, 1, 1, 1]),
        row("eventRow", &[0, 2, 0, 2, 2]),
        row("parentInput", &[1, 0, 1, 0]),
        row("parentInput", &[2, 0, 2, 1]),
        row("closedGroup", &[1, 0]),
        row("closedGroup", &[2, 0]),
        row("correlation", &[0, 0, 1, 1]),
        row("correlation", &[0, 1, 2, 2]),
        row("observation", &[2, 2, 0, 1, 1]),
    ]
}

#[test]
fn observed_chain_and_missing_link_are_exclusive_and_require_endpoints() {
    let plan = Plan::embedded().unwrap();
    for (omitted, closed, observed, missing) in [
        (None, true, true, false),
        (Some(row("parentInput", &[1, 0, 1, 0])), false, false, true),
        (Some(row("closedGroup", &[1, 0])), false, false, true),
        (Some(row("correlation", &[0, 1, 2, 2])), true, false, true),
        (Some(row("eventRow", &[0, 1, 1, 1, 1])), false, false, true),
        (Some(row("eventRow", &[0, 0, 0, 0, 0])), false, false, false),
        (Some(row("eventRow", &[0, 2, 0, 2, 2])), true, false, false),
        (
            Some(row("observation", &[2, 2, 0, 1, 1])),
            true,
            false,
            false,
        ),
    ] {
        let mut rows = trace();
        rows.retain(|r| Some(r) != omitted.as_ref());
        check(
            &plan,
            &[0, 1, 2],
            &rows,
            &[
                ("R66", &[1, 0], closed),
                ("R81", &[0, 0, 2, 0], observed),
                ("R82", &[0, 0, 2, 0], missing),
            ],
        );
    }
}

#[test]
fn another_runs_parent_invalidates_the_whole_joint_group() {
    let plan = Plan::embedded().unwrap();
    let mut rows = trace();
    rows.extend([
        row("eventRow", &[1, 3, 0, 0, 0]),
        row("parentInput", &[1, 0, 2, 3]),
    ]);
    check(
        &plan,
        &[0, 1, 2, 3],
        &rows,
        &[
            ("R34", &[1, 1, 0], true),
            ("R34", &[1, 1, 3], false),
            ("R66", &[1, 0], false),
            ("R81", &[0, 0, 2, 0], false),
            ("R82", &[0, 0, 2, 0], true),
        ],
    );
}
