//! No resolved binding is serialized here. R10 and R15 still check the head
//! reference, and R17 still solves all equalities together.
pub(crate) mod checked;
use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::{Error, begin, emit, gap, read},
};
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::{package::Nat, paths::Paths};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TypeEvent {
    Declaration {
        id: Nat,
        sealed: bool,
    },
    Variable(Nat),
    Literal {
        expression: Nat,
        ty: Nat,
    },
    Same(Nat, Nat),
    Annotation {
        decl: Nat,
        node: Nat,
        ty: Nat,
    },
    Extends {
        owner: Nat,
        expression: Nat,
        reference: Nat,
        parent: Nat,
        substitution: Nat,
    },
    Parameter {
        owner: Nat,
        name: Nat,
        position: Nat,
    },
    Argument {
        receiver: Nat,
        position: Nat,
        ty: Nat,
        depth: usize,
    },
    Member {
        access: Nat,
        receiver: Nat,
        reference: Nat,
    },
    Unresolved,
}

pub(crate) fn project(
    language: Language,
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
) -> Result<Report, Error> {
    let records = read::<TypeEvent>(language, archive, source, sidecar)?;
    let mut out = begin(archive);
    let mut declared = BTreeSet::new();
    let mut sealed = BTreeSet::new();
    let mut edges = Vec::new();
    for record in &records {
        match &record.event {
            TypeEvent::Declaration { id, sealed: closed } => {
                declared.insert(id.clone());
                if *closed {
                    sealed.insert(id.clone());
                }
            }
            TypeEvent::Extends { owner, parent, .. } => edges.push((owner.clone(), parent.clone())),
            _ => {}
        }
    }
    let graph: Paths<Nat> = edges.into_iter().collect();
    for record in records {
        let span = &record.span;
        let mut row = |name, args| emit(&mut out, span, name, args);
        match record.event {
            TypeEvent::Declaration { id, sealed } => {
                row("typeDecl", vec![id.clone()]);
                if sealed {
                    row("sealedType", vec![id]);
                }
            }
            TypeEvent::Variable(x) => row("typeVariable", vec![x]),
            TypeEvent::Same(x, y) => row("sameType", vec![x, y]),
            TypeEvent::Literal { expression, ty } => row("literalType", vec![expression, ty]),
            TypeEvent::Annotation { decl, node, ty } => {
                row("syntaxChild", vec![decl, 2.into(), node.clone()]);
                row("renderedType", vec![node, ty]);
            }
            TypeEvent::Extends {
                owner,
                expression,
                reference,
                parent,
                substitution,
            } => {
                if !declared.contains(&owner)
                    || !declared.contains(&parent)
                    || sealed.contains(&parent)
                    || owner == parent
                    || graph.reaches(&parent, &owner)
                {
                    gap(&mut out, span, "invalid or unresolved inheritance");
                    continue;
                }
                row("baseClause", vec![owner, expression.clone()]);
                row("headToken", vec![expression.clone(), reference]);
                row("typeArgs", vec![expression, substitution]);
            }
            TypeEvent::Parameter {
                owner,
                name,
                position,
            } => row("typeParameter", vec![owner, name, position]),
            TypeEvent::Argument {
                receiver,
                position,
                ty,
                depth,
            } => {
                if depth == 1 {
                    row("instanceArg", vec![receiver, position, ty]);
                } else {
                    gap(&mut out, span, "unsupported substitution depth");
                }
            }
            TypeEvent::Member {
                access,
                receiver,
                reference,
            } => row("memberUse", vec![access, receiver, reference]),
            TypeEvent::Unresolved => gap(&mut out, span, "missing compiler type"),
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
    fn generic_member_substitution_requires_consistent_joint_types() {
        use triai_core::{interpreter::Evaluator, plan::Plan};
        let plan = Plan::embedded().unwrap();
        let domain: Vec<_> = (0..=3).map(Nat::from).collect();
        for lang in [Language::Cangjie, Language::ArkTs] {
            let a = archive(lang);
            let bytes = data(
                &a,
                &[
                    json!({"Declaration":{"id":1,"sealed":false}}),
                    json!({"Declaration":{"id":2,"sealed":false}}),
                    json!({"Variable":3}),
                    json!({"Variable":2}),
                    json!({"Annotation":{"decl":2,"node":0,"ty":1}}),
                    json!({"Literal":{"expression":3,"ty":1}}),
                    json!({"Parameter":{"owner":1,"name":1,"position":0}}),
                    json!({"Argument":{"receiver":3,"position":0,"ty":2,"depth":1}}),
                    json!({"Member":{"access":3,"receiver":3,"reference":1}}),
                ],
            );
            let mut rows = build();
            rows.push(row("bodyScope", [1, 0]));
            rows.extend(
                project(lang, &a, SOURCE, &bytes)
                    .unwrap()
                    .facts
                    .into_iter()
                    .map(|(r, _)| r),
            );
            let evaluate = |rows: &[triai_core::package::Row]| {
                Evaluator::new(&plan, &domain, rows, 2_000_000)
                    .unwrap()
                    .member_types(&0.into(), &3.into())
                    .unwrap()
            };
            assert_eq!(evaluate(&rows), BTreeSet::from([2.into()]));
            rows.push(row("literalType", [2, 2]));
            assert!(evaluate(&rows).is_empty());
        }
    }
    #[test]
    fn both_languages_preserve_constraints_and_reject_bad_edges() {
        for lang in [Language::Cangjie, Language::ArkTs] {
            let a = archive(lang);
            let bytes = data(
                &a,
                &[
                    json!({"Declaration":{"id":1,"sealed":false}}),
                    json!({"Declaration":{"id":2,"sealed":false}}),
                    json!({"Variable":5}),
                    json!({"Same":[5,6]}),
                    json!({"Annotation":{"decl":5,"node":7,"ty":1}}),
                    json!({"Literal":{"expression":5,"ty":2}}),
                    json!({"Extends":{"owner":1,"parent":2,"expression":8,"reference":9,"substitution":10}}),
                    json!({"Extends":{"owner":2,"parent":3,"expression":11,"reference":12,"substitution":13}}),
                    json!({"Parameter":{"owner":2,"name":4,"position":0}}),
                    json!({"Argument":{"receiver":5,"position":0,"ty":2,"depth":1}}),
                    json!({"Argument":{"receiver":5,"position":1,"ty":1,"depth":2}}),
                    json!({"Member":{"access":8,"receiver":5,"reference":9}}),
                ],
            );
            let out = project(lang, &a, SOURCE, &bytes).unwrap();
            assert!(has(&out, "baseClause", &[1, 8]));
            assert!(!has(&out, "baseClause", &[2, 11]));
            assert!(has(&out, "syntaxChild", &[5, 2, 7]));
            assert!(has(&out, "renderedType", &[7, 1]));
            assert!(has(&out, "literalType", &[5, 2]));
            assert!(has(&out, "instanceArg", &[5, 0, 2]));
            assert!(!has(&out, "instanceArg", &[5, 1, 1]));
            assert_eq!(out.diagnostics.len(), 2);
            assert_eq!(project(lang, &a, "new", &bytes), Err(Error::Stale));
        }
    }
    #[test]
    fn cycles_cannot_justify_inheritance() {
        let a = archive(Language::ArkTs);
        let bytes = data(
            &a,
            &[
                json!({"Declaration":{"id":1,"sealed":false}}),
                json!({"Declaration":{"id":2,"sealed":false}}),
                json!({"Extends":{"owner":1,"parent":2,"expression":3,"reference":4,"substitution":5}}),
                json!({"Extends":{"owner":2,"parent":1,"expression":6,"reference":7,"substitution":8}}),
            ],
        );
        let out = project(Language::ArkTs, &a, SOURCE, &bytes).unwrap();
        assert!(!out.facts.iter().any(|((n, _), _)| n == "baseClause"));
        assert_eq!(out.diagnostics.len(), 2);
    }
}
