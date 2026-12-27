//! One complete target CFG per export, with one shared exit for all returns.
//! Role and label identifiers are interned by the compiler bridge. Only the
//! normal continuation may fall through; exception edges are independent.
use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::{Error, begin, emit, gap, read},
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Transfer {
    Next(Nat),
    Arms(Vec<Nat>),
    Jump { label: Nat, destination: Nat },
    Return,
    Stop,
    Async,
    Exit { synthetic: bool },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Statement {
    op: Nat,
    role: Nat,
    transfer: Transfer,
    #[serde(default)]
    handlers: Vec<(Nat, Nat)>,
}

pub(crate) fn project(
    language: Language,
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
    target: Nat,
    file: Nat,
) -> Result<Report, Error> {
    let records = read::<Statement>(language, archive, source, sidecar)?;
    let mut out = begin(archive);
    let mut ids = BTreeSet::new();
    let mut labels = BTreeMap::new();
    let mut exit = None;
    for record in &records {
        let node = &record.event;
        if !ids.insert(node.op.clone()) {
            return Err(Error::Inconsistent);
        }
        if let Transfer::Exit { synthetic } = &node.transfer {
            if exit.replace(node.op.clone()).is_some()
                || !node.handlers.is_empty()
                || *synthetic != record.span.is_empty()
            {
                return Err(Error::Inconsistent);
            }
        }
    }
    let exit = exit.ok_or(Error::Inconsistent)?;
    for record in records {
        let Statement {
            op,
            role,
            transfer,
            handlers,
        } = record.event;
        let span = &record.span;
        let mut row = |name, args| emit(&mut out, span, name, args);
        row(
            "rangeAt",
            vec![
                op.clone(),
                file.clone(),
                Nat::from(span.start as u64),
                Nat::from(span.end as u64),
            ],
        );
        row("tokenRole", vec![op.clone(), role.clone()]);
        for (error, dest) in handlers {
            if !ids.contains(&dest) {
                return Err(Error::Inconsistent);
            }
            row("raises", vec![op.clone(), error.clone()]);
            row("handler", vec![op.clone(), error, dest]);
        }
        match transfer {
            Transfer::Next(dest) => {
                if !ids.contains(&dest) {
                    return Err(Error::Inconsistent);
                }
                row("fallsThrough", vec![role]);
                row("adjacentStmt", vec![op, dest]);
            }
            Transfer::Arms(destinations) => {
                if destinations.is_empty() {
                    return Err(Error::Inconsistent);
                }
                for dest in destinations {
                    if !ids.contains(&dest) {
                        return Err(Error::Inconsistent);
                    }
                    row("branchArm", vec![op.clone(), dest]);
                }
            }
            Transfer::Jump { label, destination } => {
                if !ids.contains(&destination)
                    || labels
                        .insert(label.clone(), destination.clone())
                        .is_some_and(|d| d != destination)
                {
                    return Err(Error::Inconsistent);
                }
                row("jumpTo", vec![op, label.clone()]);
                row("labelDef", vec![label, destination]);
            }
            Transfer::Return => row("branchArm", vec![op, exit.clone()]),
            Transfer::Exit { .. } => row("exitOf", vec![target.clone(), op]),
            Transfer::Async => gap(&mut out, span, "unmodeled asynchronous continuation"),
            Transfer::Stop => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::fixture::*;
    use serde_json::json;
    #[test]
    fn branch_loop_exception_and_termination() {
        for lang in [Language::Cangjie, Language::ArkTs] {
            let a = archive(lang);
            let bytes = data(
                &a,
                &[
                    json!({"op":0,"role":0,"transfer":{"Arms":[1,2]}}),
                    json!({"op":1,"role":1,"transfer":{"Next":3},"handlers":[[9,4]]}),
                    json!({"op":2,"role":2,"transfer":"Return"}),
                    json!({"op":3,"role":3,"transfer":{"Jump":{"label":5,"destination":0}}}),
                    json!({"op":4,"role":2,"transfer":"Return"}),
                    json!({"op":5,"role":4,"transfer":"Async"}),
                    json!({"op":6,"role":5,"transfer":{"Exit":{"synthetic":false}}}),
                ],
            );
            let out = project(lang, &a, SOURCE, &bytes, 0.into(), 0.into()).unwrap();
            assert_eq!(out.diagnostics.len(), 1);
            for (pred, row) in [
                ("branchArm", vec![0, 1]),
                ("branchArm", vec![0, 2]),
                ("adjacentStmt", vec![1, 3]),
                ("jumpTo", vec![3, 5]),
                ("labelDef", vec![5, 0]),
                ("raises", vec![1, 9]),
                ("handler", vec![1, 9, 4]),
                ("exitOf", vec![0, 6]),
                ("branchArm", vec![2, 6]),
                ("branchArm", vec![4, 6]),
            ] {
                assert!(has(&out, pred, &row));
            }
            use triai_core::paths::ControlFacts;
            let select = |pred: &str| {
                out.facts
                    .iter()
                    .filter(|((name, _), _)| name == pred)
                    .map(|((_, v), _)| v.clone())
                    .collect::<Vec<_>>()
            };
            let pairs = |pred: &str| {
                select(pred)
                    .into_iter()
                    .map(|v| (v[0].clone(), v[1].clone()))
                    .collect::<Vec<_>>()
            };
            let falls = select("fallsThrough");
            let graph = ControlFacts {
                ops: pairs("tokenRole").into_iter().map(|(op, _)| op).collect(),
                falling: pairs("tokenRole")
                    .into_iter()
                    .filter(|(_, role)| falls.iter().any(|v| &v[0] == role))
                    .map(|(op, _)| op)
                    .collect(),
                adjacent: pairs("adjacentStmt"),
                branches: pairs("branchArm"),
                jumps: pairs("jumpTo"),
                labels: pairs("labelDef"),
                raises: pairs("raises").into_iter().collect(),
                handlers: select("handler")
                    .into_iter()
                    .map(|v| (v[0].clone(), v[1].clone(), v[2].clone()))
                    .collect(),
            }
            .successors();
            assert!(graph.reaches(&0.into(), &0.into()));
            assert!(graph.successors(&2.into()).eq([&Nat::from(6u64)]));
            assert_eq!(graph.successors(&5.into()).count(), 0);
            let pd = graph.post_dominance(&6.into(), &4.into());
            assert!(pd.conditions.contains(&1.into()));
            assert!(!pd.nodes.contains(&5.into()));
        }
    }
    #[test]
    fn synthetic_exit_requires_a_unique_empty_anchor() {
        let a = archive(Language::Cangjie);
        let bytes = data(
            &a,
            &[json!({"op":3,"role":1,"transfer":{"Exit":{"synthetic":true}}})],
        );
        let run = |b: &[u8]| project(Language::Cangjie, &a, SOURCE, b, 0.into(), 0.into());
        assert_eq!(run(&bytes), Err(Error::Inconsistent));
        let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        v["events"][0]["span"]["start"] = json!(6);
        assert!(has(
            &run(&serde_json::to_vec(&v).unwrap()).unwrap(),
            "rangeAt",
            &[3, 0, 6, 6]
        ));
        let second = v["events"][0].clone();
        v["events"][0]["event"]["op"] = json!(4);
        v["events"].as_array_mut().unwrap().push(second);
        assert_eq!(
            run(&serde_json::to_vec(&v).unwrap()),
            Err(Error::Inconsistent)
        );
    }
}
