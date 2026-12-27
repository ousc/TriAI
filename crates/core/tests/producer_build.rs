//! Independent lockfile and compiler captures, using fixture-local IDs.
//! Both revisions are present in the same workspace. Only the request slot
//! distinguishes the two selections.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Mount {
    module: u64,
    slot: u64,
    revision: u64,
}
#[derive(Deserialize)]
struct Lock {
    workspace: u64,
    package: u64,
    repo: u64,
    mounts: Vec<Mount>,
}
#[derive(Deserialize)]
struct Target {
    target: u64,
    unit: u64,
    valid: bool,
    flags: Vec<[u64; 2]>,
    // Compiler's observed file list, independent of the declared conditions.
    compiled: Vec<u64>,
}

const LOCK: &str = r#"{"workspace":0,"package":3,"repo":4,"mounts":[
  {"module":1,"slot":5,"revision":6},{"module":2,"slot":6,"revision":7}
]}"#;
const TARGETS: [&str; 2] = [
    r#"{"target":1,"unit":3,"valid":true,"flags":[[1,1],[2,1]],"compiled":[4,5]}"#,
    r#"{"target":2,"unit":3,"valid":true,"flags":[[1,1]],"compiled":[4]}"#,
];
// Unit 3: (file, path, conjunctive requirements).
const SOURCES: &str = r#"[[4,6,[]],[5,7,[[1,1],[2,1]]]]"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archive(lock: &Lock, targets: &[Target]) -> Vec<Row> {
    let mut expected = vec![row("packageRepo", &[lock.package, lock.repo])];
    for m in &lock.mounts {
        expected.push(row("rootModule", &[lock.workspace, m.module]));
        expected.push(row("requires", &[m.module, m.slot, lock.package]));
        expected.push(row("picked", &[lock.workspace, m.slot, m.revision]));
    }
    for t in targets {
        expected.push(row("targetUnit", &[t.target, t.unit]));
        if t.valid {
            expected.push(row("validTarget", &[t.target]));
        }
        for &[key, value] in &t.flags {
            expected.push(row("optionAt", &[t.target, key, value]));
        }
    }
    type FilePath = (u64, u64, Vec<[u64; 2]>);
    for (file, path, conditions) in serde_json::from_str::<Vec<FilePath>>(SOURCES).unwrap() {
        expected.push(row("memberOf", &[3, file]));
        expected.push(row("buildPath", &[3, file, path]));
        for [key, value] in conditions {
            expected.push(row("requiresFlag", &[path, key, value]));
        }
    }
    expected.sort();
    expected
}

#[test]
fn locked_slots_and_target_file_lists_agree_with_captures() {
    let lock: Lock = serde_json::from_str(LOCK).unwrap();
    let targets = TARGETS.map(|s| serde_json::from_str::<Target>(s).unwrap());
    let expected = archive(&lock, &targets);
    let mut facts = vec![
        row("rootModule", &[0, 1]),
        row("rootModule", &[0, 2]),
        row("packageRepo", &[3, 4]),
        row("requires", &[1, 5, 3]),
        row("requires", &[2, 6, 3]),
        row("picked", &[0, 5, 6]),
        row("picked", &[0, 6, 7]),
        row("validTarget", &[1]),
        row("validTarget", &[2]),
        row("targetUnit", &[1, 3]),
        row("targetUnit", &[2, 3]),
        row("memberOf", &[3, 4]),
        row("memberOf", &[3, 5]),
        row("buildPath", &[3, 4, 6]),
        row("buildPath", &[3, 5, 7]),
        row("requiresFlag", &[7, 1, 1]),
        row("requiresFlag", &[7, 2, 1]),
        row("optionAt", &[1, 1, 1]),
        row("optionAt", &[1, 2, 1]),
        row("optionAt", &[2, 1, 1]),
    ];
    facts.sort();
    assert_eq!(facts, expected);
    facts.extend([
        row("refAt", &[0, 1, 4, 6]),
        row("refAt", &[0, 2, 4, 7]),
        row("treeOf", &[6, 1]),
        row("treeOf", &[7, 2]),
    ]);
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=7).map(Nat::from).collect();
    let solve = |rows: &[Row]| Evaluator::new(&plan, &ids, rows, 2_000_000).unwrap();
    let selected = |eval: &Evaluator<'_>, module, rev| {
        eval.member(
            "R02",
            &row("R02", &[lock.workspace, module, lock.package, rev]).1,
        )
        .unwrap()
    };
    let compiled = |eval: &Evaluator<'_>, target| {
        (0..=7)
            .filter(|&f| eval.member("R05", &row("R05", &[target, f]).1).unwrap())
            .collect::<Vec<_>>()
    };
    let eval = solve(&facts);
    for m in &lock.mounts {
        assert!(
            eval.member("R06", &row("R06", &[lock.workspace, m.module]).1)
                .unwrap()
        );
        for other in &lock.mounts {
            assert_eq!(
                selected(&eval, m.module, other.revision),
                m.revision == other.revision
            );
        }
    }
    for target in &targets {
        assert_eq!(compiled(&eval, target.target), target.compiled);
    }

    let mut swapped = facts.clone();
    for (name, args) in &mut swapped {
        if name == "picked" {
            args[1] = if args[1] == Nat::from(5) {
                Nat::from(6)
            } else {
                Nat::from(5)
            };
        }
    }
    let wrong = solve(&swapped);
    for m in &lock.mounts {
        assert!(!selected(&wrong, m.module, m.revision));
    }
    let invented = row("optionAt", &[2, 2, 1]);
    assert!(!expected.contains(&invented));
    facts.push(invented);
    let wrong = solve(&facts);
    assert_eq!(compiled(&wrong, 2), vec![4, 5]);
    assert_ne!(compiled(&wrong, 2), targets[1].compiled);
}
