//! Compiler-reported value flow. The bridge supplies positive proofs of
//! singleton allocations, unconditional stores and pure operations. Unknown
//! properties do not license kills or a pure-expression edge.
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
enum Event {
    Allocate {
        origin: Nat,
        object: Nat,
        singleton: bool,
    },
    Copy {
        op: Nat,
        source: Nat,
        receiver: Nat,
    },
    Read {
        op: Nat,
        value: Nat,
        field: Nat,
    },
    Write {
        op: Nat,
        value: Nat,
        field: Nat,
        unconditional: bool,
    },
    Expression {
        op: Nat,
        role: Nat,
        pure: bool,
        inputs: Vec<Nat>,
    },
    Input {
        method: Nat,
        value: Nat,
    },
    Output {
        method: Nat,
        value: Nat,
    },
    Return {
        site: Nat,
        slot: Nat,
    },
    Unknown,
}

pub(crate) fn project(
    language: Language,
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
) -> Result<Report, Error> {
    let records = read::<Event>(language, archive, source, sidecar)?;
    let mut out = begin(archive);
    let mut singletons = BTreeMap::new();
    let mut stores = BTreeMap::new();
    let mut purity = BTreeMap::new();
    let mut sites = BTreeSet::new();
    let mut slots = BTreeSet::new();
    let reliable =
        archive.gaps.is_empty() && !records.iter().any(|r| matches!(r.event, Event::Unknown));
    for record in records {
        let span = &record.span;
        let mut row = |name, args| emit(&mut out, span, name, args);
        match record.event {
            Event::Allocate {
                origin,
                object,
                singleton,
            } => {
                if singletons
                    .insert(object.clone(), singleton)
                    .is_some_and(|v| v != singleton)
                {
                    return Err(Error::Inconsistent);
                }
                row("allocation", vec![origin, object.clone()]);
                if reliable && singleton {
                    row("singletonObject", vec![object]);
                }
            }
            Event::Copy {
                op,
                source,
                receiver,
            } => row("assignVar", vec![op, source, receiver]),
            Event::Read { op, value, field } => row("operand", vec![op, 0.into(), value, field]),
            Event::Write {
                op,
                value,
                field,
                unconditional,
            } => {
                if stores
                    .insert(op.clone(), unconditional)
                    .is_some_and(|v| v != unconditional)
                {
                    return Err(Error::Inconsistent);
                }
                row("operand", vec![op.clone(), 1.into(), value, field]);
                if reliable && unconditional {
                    row("unconditional", vec![op]);
                }
            }
            Event::Expression {
                op,
                role,
                pure,
                inputs,
            } => {
                if purity.insert(role.clone(), pure).is_some_and(|v| v != pure) {
                    return Err(Error::Inconsistent);
                }
                row("tokenRole", vec![op.clone(), role.clone()]);
                if reliable && pure {
                    row("pureRole", vec![role]);
                    for input in inputs {
                        row("operandAt", vec![op.clone(), input]);
                    }
                }
            }
            Event::Input { method, value } => row("inputOf", vec![method, value]),
            Event::Output { method, value } => row("outputOf", vec![method, value]),
            Event::Return { site, slot } => {
                if !sites.insert(site.clone()) || !slots.insert(slot.clone()) {
                    return Err(Error::Inconsistent);
                }
                row("returnSlot", vec![site, slot]);
            }
            Event::Unknown => gap(&mut out, span, "unresolved flow effect"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::fixture::*;
    use serde_json::json;
    use triai_core::{
        balanced::Balanced,
        paths::{Access, Effects, Paths},
    };

    #[test]
    fn field_kills_need_a_proven_unique_unconditional_write() {
        for lang in [Language::ArkTs, Language::Cangjie] {
            let a = archive(lang);
            for (singleton, unconditional, alias, field, unknown, kill) in [
                (true, true, false, 1, false, true),
                (false, true, false, 1, false, false),
                (true, false, false, 1, false, false),
                (true, true, true, 1, false, false),
                (true, true, false, 2, false, false),
                (true, true, false, 1, true, false),
            ] {
                let mut events = vec![
                    json!({"Allocate":{"origin":1,"object":2,"singleton":singleton}}),
                    json!({"Copy":{"op":0,"source":1,"receiver":3}}),
                    json!({"Write":{"op":1,"value":1,"field":1,"unconditional":true}}),
                    json!({"Write":{"op":2,"value":3,"field":field,"unconditional":unconditional}}),
                    json!({"Read":{"op":3,"value":1,"field":1}}),
                ];
                if alias {
                    events.push(json!({"Allocate":{"origin":3,"object":4,"singleton":true}}));
                }
                if unknown {
                    events.push(json!("Unknown"));
                }
                let out = project(lang, &a, SOURCE, &data(&a, &events)).unwrap();
                let rows = |name: &str| {
                    out.facts
                        .iter()
                        .filter(|((n, _), _)| n == name)
                        .map(|((_, v), _)| v.clone())
                        .collect::<Vec<_>>()
                };
                let unary = |n: &str| rows(n).into_iter().map(|v| v[0].clone()).collect();
                let facts = Effects::derive(
                    &(0..=3).map(Nat::from).collect(),
                    rows("assignVar")
                        .into_iter()
                        .map(|v| (v[0].clone(), v[1].clone(), v[2].clone())),
                    rows("allocation")
                        .into_iter()
                        .map(|v| (v[0].clone(), v[1].clone())),
                    rows("operand").into_iter().map(|v| {
                        (
                            v[0].clone(),
                            if v[1] == Nat::from(1) {
                                Access::Write
                            } else {
                                Access::Read
                            },
                            v[2].clone(),
                            v[3].clone(),
                        )
                    }),
                    unary("singletonObject"),
                    unary("unconditional"),
                );
                let cfg: Paths<Nat> = [(1.into(), 2.into()), (2.into(), 3.into())]
                    .into_iter()
                    .collect();
                assert_eq!(facts.kills(&2.into(), &2.into(), &1.into()), kill);
                assert_eq!(
                    facts
                        .reached_reads(&cfg, &1.into(), &2.into(), &1.into())
                        .contains(&3.into()),
                    !kill
                );
            }
        }
    }
    #[test]
    fn return_slots_are_distinct_and_call_matched() {
        for lang in [Language::ArkTs, Language::Cangjie] {
            let a = archive(lang);
            let mut events = vec![
                json!({"Input":{"method":0,"value":3}}),
                json!({"Output":{"method":0,"value":4}}),
                json!({"Expression":{"op":4,"role":2,"pure":true,"inputs":[3]}}),
                json!({"Return":{"site":1,"slot":5}}),
                json!({"Return":{"site":2,"slot":6}}),
            ];
            let out = project(lang, &a, SOURCE, &data(&a, &events)).unwrap();
            assert!(has(&out, "inputOf", &[0, 3]) && has(&out, "outputOf", &[0, 4]));
            let mut leave = vec![];
            let mut local = vec![];
            for ((n, v), _) in out.facts {
                match n.as_str() {
                    "returnSlot" => leave.push((v[0].clone(), 4.into(), v[1].clone())),
                    "operandAt" => local.push((v[1].clone(), v[0].clone())),
                    _ => {}
                }
            }
            let b = Balanced::solve(
                (0..=8).map(Nat::from),
                local,
                [
                    (1.into(), 7.into(), 3.into()),
                    (2.into(), 8.into(), 3.into()),
                ],
                leave,
            );
            assert!(b.contains(&7.into(), &5.into()) && b.contains(&8.into(), &6.into()));
            assert!(!b.contains(&7.into(), &6.into()) && !b.contains(&8.into(), &5.into()));
            events.push(json!({"Return":{"site":9,"slot":5}}));
            assert_eq!(
                project(lang, &a, SOURCE, &data(&a, &events)),
                Err(Error::Inconsistent)
            );
        }
    }
}
