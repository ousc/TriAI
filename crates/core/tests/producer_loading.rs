//! Two loader reports and their independent projected rows. Identifiers are
//! fixture-local, including the shared exported name and declaration.
use serde::Deserialize;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

#[derive(Deserialize)]
struct Capture {
    build: u64,
    instance: u64,
    loaded: Vec<[u64; 2]>,
    artifacts: Vec<Library>,
}

#[derive(Deserialize)]
struct Library {
    library: u64,
    exports: Vec<Export>,
    origins: Vec<[u64; 2]>,
}

#[derive(Deserialize)]
struct Export {
    symbol: u64,
    abi: u64,
    layout: u64,
    result: u64,
}

const CAPTURES: &str = r#"[
  {"build":1,"instance":0,"loaded":[[0,2]],"artifacts":[
    {"library":2,"exports":[{"symbol":1,"abi":2,"layout":0,"result":1}],"origins":[[1,2]]}
  ]},
  {"build":2,"instance":1,"loaded":[[0,1]],"artifacts":[
    {"library":1,"exports":[{"symbol":1,"abi":2,"layout":0,"result":1}],"origins":[[1,0]]}
  ]}
]"#;

const PROJECTION: &str = r#"[
  ["debugOrigin",[1,1,0]], ["debugOrigin",[2,1,2]],
  ["exportSig",[1,1,2,0,1]], ["exportSig",[2,1,2,0,1]],
  ["instanceBuild",[0,1]], ["instanceBuild",[1,2]],
  ["loaded",[0,0,2]], ["loaded",[1,0,1]]
]"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archived_rows() -> Vec<Row> {
    let mut rows = Vec::new();
    for capture in serde_json::from_str::<Vec<Capture>>(CAPTURES).unwrap() {
        rows.push(row("instanceBuild", &[capture.instance, capture.build]));
        for [decl, lib] in capture.loaded {
            rows.push(row("loaded", &[capture.instance, decl, lib]));
        }
        for lib in capture.artifacts {
            for sig in lib.exports {
                rows.push(row(
                    "exportSig",
                    &[lib.library, sig.symbol, sig.abi, sig.layout, sig.result],
                ));
            }
            for [symbol, implementation] in lib.origins {
                rows.push(row("debugOrigin", &[lib.library, symbol, implementation]));
            }
        }
    }
    rows.sort();
    rows
}

#[test]
fn loaded_library_selects_the_debug_origin_and_instance_build() {
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=2).map(Nat::from).collect();
    let reference = archived_rows();
    let facts: Vec<Row> = serde_json::from_str(PROJECTION).unwrap();
    assert_eq!(facts, reference);
    for (fault, resolved, aligned) in [
        ("none", true, true),
        ("debugOrigin", false, true),
        ("loaded", false, true),
        ("exportSig", false, true),
        ("instanceBuild", true, false),
    ] {
        let mut rows = facts.clone();
        match fault {
            "debugOrigin" => rows[1].1[2] = 0.into(),
            "loaded" => rows[6].1[2] = 1.into(),
            "exportSig" => rows[3].1[3] = 2.into(),
            "instanceBuild" => rows[4].1[1] = 2.into(),
            _ => {}
        }
        let differences: Vec<_> = rows
            .iter()
            .filter(|r| !reference.contains(r))
            .map(|r| r.0.as_str())
            .collect();
        assert_eq!(
            differences,
            if fault == "none" { vec![] } else { vec![fault] }
        );
        // These declarations and claim inputs come from outside the loader.
        rows.extend([
            row("foreignSig", &[0, 1, 2, 0, 1]),
            row("eventRow", &[0, 1, 0, 0, 2]),
            row("observation", &[1, 0, 2, 1, 0]),
            row("snapshotBuild", &[0, 1]),
            row("expectsEffect", &[0, 2, 1]),
            row("asOf", &[0, 0, 0]),
            row("envelope", &[0, 0, 1, 0, 1]),
            row("statement", &[0, 0, 1]),
            row("scopeOf", &[0, 1]),
            row("enabledIn", &[0, 1]),
        ]);
        let eval = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
        assert_eq!(eval.member("R31", &row("", &[0, 0, 2]).1), Ok(resolved));
        assert_eq!(eval.member("R31", &row("", &[1, 0, 0]).1), Ok(true));
        assert_eq!(eval.member("R31", &row("", &[1, 0, 2]).1), Ok(false));
        assert_eq!(eval.member("R59", &row("", &[0, 0, 1]).1), Ok(aligned));
    }
}
