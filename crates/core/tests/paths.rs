use std::collections::BTreeSet;
use triai_core::paths::{
    Access::{Read, Write},
    ControlFacts, Effects, Observations, Paths,
};

#[test]
fn nonempty_paths_do_not_truncate_at_depth_30() {
    let graph: Paths<_> = (0..1024)
        .map(|i| (i, i + 1))
        .chain([(1024, 1023)])
        .collect();
    assert!(graph.reaches(&0, &1024));
    assert!(!graph.reaches(&0, &0));
    assert!(graph.reaches(&1023, &1023));
    assert!(graph.nearer(&1022, &1023));
    assert!(!graph.nearer(&1023, &1024));
    assert!(graph.reversed().reaches(&1024, &0));
}

#[test]
fn all_r22_edge_kinds_require_a_known_operation() {
    let graph = ControlFacts {
        ops: [1, 2, 3, 4].into(),
        falling: [1].into(),
        adjacent: vec![(1, 2), (2, 6)],
        branches: vec![(2, 3), (7, 8)],
        jumps: vec![(3, 90)],
        labels: vec![(90, 4), (99, 6)],
        raises: [(4, 97)].into(),
        handlers: vec![(4, 97, 5), (4, 98, 6)],
    }
    .successors();
    assert_eq!(graph.reachable(&1), [2, 3, 4, 5].into());
    assert!(!graph.reaches(&7, &8));
}

#[test]
fn exhaustive_three_node_post_dominance_agrees_with_avoid_path() {
    // Independent Boolean matrix reference for every directed graph on three vertices.
    for mask in 0u32..512 {
        let edges: Vec<_> = (0..9)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| (i / 3, i % 3))
            .collect();
        let graph: Paths<_> = edges.iter().copied().collect();
        let via = |stop| {
            let mut m = [[false; 3]; 3];
            for &(x, y) in &edges {
                if x != stop && y != stop {
                    m[x][y] = true
                }
            }
            for k in 0..3 {
                for x in 0..3 {
                    for y in 0..3 {
                        m[x][y] |= m[x][k] && m[k][y]
                    }
                }
            }
            m
        };
        let full = via(3);
        for exit in 0..3 {
            for stop in 0..3 {
                let avoid = via(stop);
                let post = |x: usize| {
                    (x == exit || full[x][exit]) && (x == stop || (x != exit && !avoid[x][exit]))
                };
                let result = graph.post_dominance(&exit, &stop);
                for node in 0..3 {
                    assert_eq!(result.nodes.contains(&node), post(node));
                    let r23 = (node == stop || !post(node))
                        && edges.iter().any(|&(a, b)| a == node && post(b));
                    assert_eq!(result.conditions.contains(&node), r23);
                }
            }
        }
    }
}

#[test]
fn writes_kill_only_for_one_unconditional_singleton_on_the_same_field() {
    let graph: Paths<_> = [(0, 1), (1, 2), (2, 3)].into_iter().collect();
    let reads = |singleton: BTreeSet<i32>, unconditional: BTreeSet<i32>, other, field| {
        let effects = Effects::derive(
            &[0, 1, 2, 3].into(),
            [(1, 10, 11), (2, 11, 12), (2, 12, 11), (9, 20, 12)],
            [(10, 100), (20, 200)],
            [
                (0, Write, 10, 5),
                (1, Read, 12, 5),
                (1, Write, 10, field),
                (1, Write, other, field),
                (3, Read, 12, 5),
            ],
            singleton,
            unconditional,
        );
        assert!(effects.accesses(&3, Read, &100, &5));
        assert!(!effects.accesses(&3, Read, &200, &5));
        assert!(effects.reached_reads(&graph, &0, &100, &8).is_empty());
        effects.reached_reads(&graph, &0, &100, &5)
    };
    assert_eq!(reads([100].into(), [0, 1].into(), 10, 5), [1].into());
    assert_eq!(reads([100].into(), [0, 1].into(), 10, 6), [1, 3].into());
    assert_eq!(reads([100].into(), [0, 1].into(), 20, 5), [1, 3].into());
    assert_eq!(reads([100].into(), [0].into(), 10, 5), [1, 3].into());
    assert_eq!(reads([].into(), [0, 1].into(), 10, 5), [1, 3].into());
}

#[test]
fn joint_group_needs_every_parent_in_the_same_run() {
    let mut log = Observations {
        events: [(7, 10, 0), (7, 20, 1), (7, 30, 2), (8, 11, 0)].into(),
        parents: [
            (20, 1, 4, 10),
            (20, 1, 5, 11),
            (30, 2, 6, 20),
            (30, 2, 7, 10),
        ]
        .into(),
        closed: [(20, 1), (30, 2)].into(),
        correlations: [(7, 10, 20, 4), (7, 20, 30, 6), (7, 10, 30, 7)].into(),
    };
    let observed = |log: &Observations<i32>| log.causal_paths(&7, [&0, &1, &2]).reaches(&10, &30);
    assert!(!observed(&log));
    log.events.remove(&(8, 11, 0));
    assert!(!observed(&log));
    log.events.insert((7, 11, 0));
    assert!(observed(&log));
    log.closed.remove(&(20, 1));
    assert!(!observed(&log));
    log.closed.insert((20, 1));
    log.correlations.remove(&(7, 20, 30, 6));
    assert!(!observed(&log));
}

use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{Nat, Row},
    plan::Plan,
};

fn fact(name: &str, values: &[u64]) -> Row {
    (
        name.to_owned(),
        values.iter().copied().map(Nat::from).collect(),
    )
}

#[test]
fn dependency_edges_are_scoped_and_require_exposure() {
    let plan = Plan::embedded().unwrap();
    let domain = [0, 1, 2, 3].map(Nat::from);
    let mut rows = vec![
        fact("rootModule", &[0, 1]),
        fact("rootModule", &[1, 1]),
        fact("refAt", &[0, 0, 2, 3]),
        fact("treeOf", &[3, 0]),
        fact("packageRepo", &[2, 2]),
        fact("requires", &[1, 0, 2]),
        fact("picked", &[0, 0, 3]),
    ];
    let visible = |w, d| [w, d].map(Nat::from);
    let hidden = Evaluator::new(&plan, &domain, &rows, 100_000).unwrap();
    assert!(hidden.member("R06", &visible(0, 1)).unwrap());
    assert!(!hidden.member("R06", &visible(0, 2)).unwrap());
    rows.push(fact("exposed", &[1, 2]));
    let ev = Evaluator::new(&plan, &domain, &rows, 100_000).unwrap();
    assert!(!ev.member("R06", &visible(0, 3)).unwrap());
    assert!(!ev.member("R06", &visible(1, 2)).unwrap());
    assert!(ev.member("R06", &visible(0, 2)).unwrap());
    let exhausted = Evaluator::new(&plan, &domain, &rows, 1).unwrap();
    assert_eq!(
        exhausted.member("R06", &visible(0, 2)),
        Err(EvalError::Budget)
    );
}

#[test]
fn shared_reverse_exit_distinguishes_branch_and_nonterminating_component() {
    let graph: Paths<_> = [(0, 1), (0, 2), (1, 3), (2, 3), (4, 4)]
        .into_iter()
        .collect();
    let shared = graph.exit_graph(&3);
    assert_eq!(shared.post_dominance(&1).conditions, [0].into());
    assert_eq!(shared.post_dominance(&2).conditions, [0].into());
    assert_eq!(shared.post_dominance(&3).nodes, [0, 1, 2, 3].into());
    assert!(shared.post_dominance(&4).nodes.is_empty());
    assert!(shared.post_dominance(&3).conditions.is_empty());
}

#[test]
fn copy_cycles_merge_aliases_and_read_before_conditional_kill() {
    let graph: Paths<_> = [(0, 1), (1, 2), (2, 3), (3, 4)].into_iter().collect();
    let effects = Effects::derive(
        &[0, 1, 2, 3, 4].into(),
        [(1, 10, 11), (1, 11, 12), (1, 12, 11), (2, 20, 12)],
        [(10, 100), (20, 200), (10, 100)],
        [
            (0, Write, 10, 5),
            (1, Read, 12, 5),
            (1, Write, 12, 5),
            (2, Write, 10, 6),
            (3, Read, 10, 5),
            (3, Write, 10, 5),
            (4, Read, 10, 5),
        ],
        [100, 200].into(),
        [1, 2, 3].into(),
    );
    assert!(effects.accesses(&1, Read, &200, &5));
    assert!(!effects.kills(&1, &100, &5));
    assert!(effects.kills(&3, &100, &5));
    assert_eq!(effects.reached_reads(&graph, &0, &100, &5), [1, 3].into());
}

#[test]
fn control_and_field_projections_match_formula_evaluation() {
    let mut rows = vec![
        fact("validTarget", &[0]),
        fact("targetUnit", &[0, 1]),
        fact("memberOf", &[1, 0]),
        fact("buildPath", &[1, 0, 0]),
        fact("fileIn", &[0, 0, 0, 0]),
        fact("byteSize", &[0, 1]),
        fact("exitOf", &[0, 3]),
        fact("allocation", &[0, 1]),
        fact("assignVar", &[0, 0, 1]),
        fact("assignVar", &[1, 1, 0]),
        fact("singletonObject", &[1]),
        fact("unconditional", &[1]),
    ];
    let domain = [0, 1, 2, 3, 4].map(Nat::from);
    for i in 0..=4 {
        rows.push(fact("rangeAt", &[i, 0, 0, 1]));
        rows.push(fact("tokenRole", &[i, 1]));
    }
    let edges = [(0, 1), (0, 2), (1, 3), (2, 3), (4, 4)];
    for (a, b) in edges {
        rows.push(fact("branchArm", &[a, b]));
    }
    let ops = [0, 1, 2, 3, 4].into();
    let flow: Paths<_> = edges.into_iter().collect();
    let reverse = flow.exit_graph(&3);
    let plan = Plan::embedded().unwrap();
    for override_both in [false, true] {
        let mut inputs = rows.clone();
        let mut operands = vec![
            (0, Write, 0, 4),
            (1, Read, 1, 4),
            (1, Write, 1, 4),
            (3, Read, 1, 4),
        ];
        if override_both {
            operands.push((2, Write, 0, 4));
            inputs.push(fact("unconditional", &[2]));
        }
        for &(op, mode, value, field) in &operands {
            inputs.push(fact(
                "operand",
                &[op, u64::from(mode == Write), value, field],
            ));
        }
        let effects = Effects::derive(
            &ops,
            [(0, 0, 1), (1, 1, 0)],
            [(0, 1)],
            operands,
            [1].into(),
            if override_both {
                [1, 2].into()
            } else {
                [1].into()
            },
        );
        let ev = Evaluator::new(&plan, &domain, &inputs, 2_000_000).unwrap();
        let reads = effects.reached_reads(&flow, &0, &1, &4);
        assert_eq!(reads.contains(&3), !override_both);
        for stop in 0..=4 {
            let dom = reverse.post_dominance(&stop);
            for cond in 0..=4 {
                assert_eq!(
                    ev.member("R23", &[0, cond, stop].map(Nat::from)),
                    Ok(dom.conditions.contains(&cond))
                );
            }
            for (index, access) in [(0, Read), (1, Write)] {
                assert_eq!(
                    ev.member("R24", &[0, stop, index, 1, 4].map(Nat::from)),
                    Ok(effects.accesses(&stop, access, &1, &4))
                );
            }
            assert_eq!(
                ev.member("R25", &[0, 0, stop, 1, 4].map(Nat::from)),
                Ok(reads.contains(&stop))
            );
        }
    }
}

#[test]
fn joint_group_endpoint_matrix_agrees_with_r81_and_r82() {
    use triai_core::paths::WriteEvidence::{EndpointsOnly, Linked};
    let plan = Plan::embedded().unwrap();
    let ids = [0, 1, 2, 3].map(Nat::from);
    let base = [
        fact("eventRow", &[0, 0, 0, 0, 0]),
        fact("eventRow", &[0, 1, 0, 1, 1]),
        fact("eventRow", &[0, 2, 0, 2, 2]),
        fact("eventRow", &[0, 3, 0, 3, 0]),
        fact("parentInput", &[1, 0, 0, 0]),
        fact("parentInput", &[1, 0, 1, 3]),
        fact("parentInput", &[2, 0, 1, 1]),
        fact("closedGroup", &[1, 0]),
        fact("closedGroup", &[2, 0]),
        fact("correlation", &[0, 0, 1, 0]),
        fact("correlation", &[0, 1, 2, 1]),
        fact("observation", &[2, 2, 3, 1, 0]),
    ];
    for (replace, row, expected) in [
        (0, base[0].clone(), Some(Linked)),
        (0, fact("eventRow", &[1, 0, 0, 0, 0]), None),
        (1, fact("eventRow", &[0, 1, 0, 1, 0]), Some(EndpointsOnly)),
        (2, fact("eventRow", &[1, 2, 0, 2, 2]), None),
        (3, fact("eventRow", &[1, 3, 0, 3, 0]), Some(EndpointsOnly)),
        (7, fact("closedGroup", &[1, 1]), Some(EndpointsOnly)),
        (10, fact("correlation", &[0, 1, 2, 0]), Some(EndpointsOnly)),
        (11, fact("observation", &[2, 1, 3, 1, 0]), None),
        (11, fact("observation", &[2, 2, 3, 0, 0]), None),
    ] {
        let mut rows = base.clone();
        rows[replace] = row;
        let ev = Evaluator::new(&plan, &ids, &rows, 1_000_000).unwrap();
        let writes = ev.observed_writes(&ids[0]).unwrap();
        assert_eq!(writes.evidence(&ids[0], &ids[2], &ids[3]), expected);
        for (rule, state) in [("R81", Linked), ("R82", EndpointsOnly)] {
            assert_eq!(
                ev.member(rule, &[0, 0, 2, 3].map(Nat::from)),
                Ok(expected == Some(state))
            );
        }
    }
}
