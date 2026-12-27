//! Native resolution (R31). Keep the language declaration, loader log,
//! export table and debug mapping as independently sourced facts.
use super::{Error, Nat, Report, Row};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    symbol: Nat,
    abi: Nat,
    layout: Nat,
    result: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    library: Nat,
    exports: Vec<Export>,
    origins: Vec<(Nat, Nat)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Loader {
    instance: Nat,
    loaded: Vec<(Nat, Nat)>, // declaration -> actual artifact
    artifacts: Vec<Artifact>,
}

/// Library IDs designate immutable artifacts, never file names. A debug
/// origin does not imply loading. The language adapter alone emits foreignSig.
pub fn project(report: &Report) -> Result<Vec<Row>, Error> {
    let loader: Loader = report.declaration()?;
    let mut rows = BTreeSet::new();
    for (decl, library) in loader.loaded {
        rows.insert((
            "loaded".into(),
            vec![loader.instance.clone(), decl, library],
        ));
    }
    for artifact in loader.artifacts {
        for export in artifact.exports {
            rows.insert((
                "exportSig".into(),
                vec![
                    artifact.library.clone(),
                    export.symbol,
                    export.abi,
                    export.layout,
                    export.result,
                ],
            ));
        }
        for (symbol, implementation) in artifact.origins {
            rows.insert((
                "debugOrigin".into(),
                vec![artifact.library.clone(), symbol, implementation],
            ));
        }
    }
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{self, Analyzer, Input, Language, Owner, owner};
    use crate::runtime::fixture::{check, declaration};
    use serde_json::json;
    use triai_core::workspace::{Inputs, Mount, Revision, Selection};

    struct Foreign;

    impl Analyzer for Foreign {
        fn analyze(&self, input: &Input<'_>) -> contract::Report {
            contract::Report {
                facts: vec![(
                    (
                        "foreignSig".into(),
                        vec![0.into(), 1.into(), 0.into(), 1.into(), 0.into()],
                    ),
                    0..input.bytes.len(),
                )],
                ..Default::default()
            }
        }
    }

    #[test]
    fn only_the_loaded_artifact_can_supply_a_matching_implementation() {
        let workspace = Inputs {
            workspace: "ffi".into(),
            root: Mount {
                repository: "app".into(),
                selection: Selection::Branch("main".into()),
            },
            dependencies: Default::default(),
            configuration: b"debug".to_vec(),
            producer: "workspace/1".into(),
            coverage: b"src".to_vec(),
        }
        .resolve(|_| {
            Some(Revision {
                commit: "a".repeat(40),
                tree: "b".repeat(40),
                parents: vec![],
                changes: Default::default(),
            })
        })
        .unwrap();
        let language = Input {
            workspace: &workspace,
            slot: None,
            target: "debug",
            language: Language::Cangjie,
            path: b"src/ffi.cj",
            bytes: b"foreign { func readCount(): Int32 }",
            producer: "fixture",
            version: "1",
        }
        .run(&Foreign)
        .unwrap();
        for case in [
            "match", "abi", "layout", "result", "symbol", "unloaded", "stripped", "second",
        ] {
            let export = json!({"symbol":1,"abi":0,"layout":1,"result":0});
            let mut data = json!({"instance":1,"loaded":[[0,0]],"artifacts":[
                {"library":0,"exports":[export],"origins":[[1,1]]},
                {"library":1,"exports":[export],"origins":[[1,2]]}
            ]});
            match case {
                "match" => {}
                "unloaded" => data["loaded"] = json!([]),
                "stripped" => data["artifacts"][0]["origins"] = json!([]),
                "second" => data["loaded"] = json!([[0, 1]]),
                field => data["artifacts"][0]["exports"][0][field] = json!(2),
            }
            let mut rows = project(&declaration(data)).unwrap();
            assert!(
                rows.iter()
                    .all(|(name, _)| owner(name) == Some(Owner::Runtime))
            );
            rows.extend(language.report().facts.iter().map(|(row, _)| row.clone()));
            check(&rows, "R31", &[1, 0, 1], case == "match");
            check(&rows, "R31", &[1, 0, 2], case == "second");
            check(&rows, "R31", &[0, 0, 1], false);
        }
    }
}
