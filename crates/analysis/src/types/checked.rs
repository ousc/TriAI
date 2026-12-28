//! Post-authentication constraints. Language adapters separately establish
//! which source spans and SDK identities are usable.
use super::TypeEvent;
use crate::{contract::Report, projection::{Error, Record, emit, gap}};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{package::Nat, paths::Paths, typed::TypeSolution};

pub(crate) type Span = (usize, usize);
pub(crate) type Events = [Record<TypeEvent>];

#[derive(Default)]
pub(crate) struct Anchors {
    pub(crate) resolved: BTreeSet<Span>,
    pub(crate) unresolved: BTreeSet<Span>,
    pub(crate) declarations: BTreeMap<Nat, bool>,
    pub(crate) variables: BTreeSet<Nat>,
    /// Compiler-reported type variables with exact declaration provenance.
    pub(crate) named: BTreeSet<Nat>,
}

pub(crate) fn span(r: &Record<TypeEvent>) -> Span { (r.span.start, r.span.end) }

struct Constraints {
    types: TypeSolution<Nat>,
    anchored: BTreeSet<Nat>,
}

impl Constraints {
    fn owner(&self, receiver: &Nat) -> Option<&Nat> {
        // One visible type in the entire file does not resolve a free variable.
        let [owner] = self.types.candidates(receiver) else { return None };
        self.anchored.contains(receiver).then_some(owner)
    }
}

fn constraints(a: &Anchors, records: &Events, out: &mut Report) -> Constraints {
    let mut equal = Vec::new();
    let mut fixed = Vec::new();
    for r in records {
        let at = &r.span;
        if a.unresolved.contains(&span(r)) {
            gap(out, at, "unresolved compiler occurrence");
            continue;
        }
        match &r.event {
            TypeEvent::Declaration { id, sealed } if a.declarations.contains_key(id) => {
                emit(out, at, "typeDecl", vec![id.clone()]);
                if *sealed { emit(out, at, "sealedType", vec![id.clone()]); }
            }
            TypeEvent::Variable(id) if a.variables.contains(id) => {
                emit(out, at, "typeVariable", vec![id.clone()]);
            }
            TypeEvent::Literal { expression, ty }
                if a.variables.contains(expression) && a.declarations.contains_key(ty) => {
                fixed.push((expression.clone(), ty.clone()));
                emit(out, at, "literalType", vec![expression.clone(), ty.clone()]);
            }
            TypeEvent::Same(x, y) if a.variables.contains(x) && a.variables.contains(y) => {
                equal.push((x.clone(), y.clone()));
                emit(out, at, "sameType", vec![x.clone(), y.clone()]);
            }
            TypeEvent::Annotation { decl, node, ty }
                if a.named.contains(decl) && a.declarations.contains_key(ty) && node != decl => {
                // Keep every conflicting annotation. R13 still controls
                // visibility and R17 solves the complete joint constraints.
                fixed.push((decl.clone(), ty.clone()));
                emit(out, at, "syntaxChild", vec![decl.clone(), 2.into(), node.clone()]);
                emit(out, at, "renderedType", vec![node.clone(), ty.clone()]);
            }
            TypeEvent::Extends { .. } | TypeEvent::Parameter { .. }
            | TypeEvent::Argument { .. } | TypeEvent::Member { .. } => {}
            _ => gap(out, at, "missing compiler declaration or resolved type"),
        }
    }
    // Only a filter on receiver/argument consistency. Its local solution
    // never creates a binding, a scope certificate or an extra base row.
    let types = TypeSolution::solve(&Nat::default(), &a.variables.iter().cloned().collect::<Vec<_>>(),
        &a.declarations.keys().cloned().collect::<Vec<_>>(), &equal, &fixed);
    let aliases: Paths<Nat> = equal.into_iter().flat_map(|(x,y)| {
        [(x.clone(), y.clone()), (y, x)]
    }).collect();
    let mut anchored: BTreeSet<_> = fixed.into_iter().map(|(x, _)| x).collect();
    let mut pending: Vec<_> = anchored.iter().cloned().collect();
    while let Some(x) = pending.pop() {
        for y in aliases.successors(&x) {
            if anchored.insert(y.clone()) { pending.push(y.clone()); }
        }
    }
    Constraints { types, anchored }
}

fn inheritance(a: &Anchors, records: &Events, out: &mut Report) -> Result<(), Error> {
    let mut edges = BTreeMap::new();
    for r in records {
        if a.unresolved.contains(&span(r)) { continue; }
        if let TypeEvent::Extends { owner, expression, reference, parent, substitution } = &r.event {
            let edge = (owner, reference, parent, substitution);
            if edges.insert(expression, edge).is_some_and(|old| old != edge) {
                return Err(Error::Inconsistent);
            }
        }
    }
    let graph: Paths<Nat> = edges.values().filter_map(|&(child, _, parent, _)| {
        (a.declarations.contains_key(child) && a.declarations.get(parent) == Some(&false))
            .then(|| (child.clone(), parent.clone()))
    }).collect();
    for r in records {
        if a.unresolved.contains(&span(r)) { continue; }
        let TypeEvent::Extends { owner, expression, reference, parent, substitution } = &r.event
            else { continue };
        if !a.declarations.contains_key(owner) || a.declarations.get(parent) != Some(&false)
            || owner == parent || graph.reaches(parent, owner) {
            gap(out, &r.span, "unresolved, sealed or cyclic base");
            continue;
        }
        emit(out, &r.span, "baseClause", vec![owner.clone(), expression.clone()]);
        emit(out, &r.span, "headToken", vec![expression.clone(), reference.clone()]);
        emit(out, &r.span, "typeArgs", vec![expression.clone(), substitution.clone()]);
    }
    Ok(())
}

fn generics(
    a: &Anchors, records: &Events, types: &Constraints, out: &mut Report,
) -> Result<(), Error> {
    let mut parameters = BTreeMap::new();
    let mut positions = BTreeMap::new();
    let mut arguments = BTreeMap::new();
    let mut blocked = BTreeSet::new();
    let mut incomplete = BTreeSet::new();
    let mut accesses = BTreeMap::new();
    for r in records {
        let unresolved = a.unresolved.contains(&span(r));
        match &r.event {
            TypeEvent::Parameter { owner, name, position } => {
                if unresolved || !a.declarations.contains_key(owner) || !a.declarations.contains_key(name) {
                    gap(out, &r.span, "missing generic owner or parameter identity");
                    // Without the parameter relation R16 could treat the
                    // placeholder as an ordinary concrete member type.
                    incomplete.insert(owner);
                    continue;
                }
                if parameters.insert((owner, name), position).is_some_and(|old| old != position)
                    || positions.insert((owner, position), name).is_some_and(|old| old != name) {
                    return Err(Error::Inconsistent);
                }
                emit(out, &r.span, "typeParameter", vec![owner.clone(), name.clone(), position.clone()]);
            }
            TypeEvent::Argument { receiver, position, ty, depth } => {
                if unresolved || *depth != 1 || !a.declarations.contains_key(ty) {
                    blocked.insert(receiver);
                    gap(out, &r.span, "unresolved or nested generic argument");
                    continue;
                }
                if arguments.insert((receiver, position), ty).is_some_and(|old| old != ty) {
                    return Err(Error::Inconsistent);
                }
            }
            TypeEvent::Member { access, receiver, reference } if !unresolved => {
                let pair = (receiver, reference);
                if accesses.insert(access, pair).is_some_and(|old| old != pair) {
                    return Err(Error::Inconsistent);
                }
            }
            _ => {}
        }
    }
    for &(receiver, position) in arguments.keys() {
        let Some(owner) = types.owner(receiver) else { blocked.insert(receiver); continue };
        if incomplete.contains(owner) || !positions.contains_key(&(owner, position)) {
            blocked.insert(receiver);
        }
    }
    for r in records {
        if a.unresolved.contains(&span(r)) { continue; }
        match &r.event {
            TypeEvent::Argument { receiver, position, ty, .. } if !blocked.contains(receiver) => {
                emit(out, &r.span, "instanceArg", vec![receiver.clone(), position.clone(), ty.clone()]);
            }
            TypeEvent::Member { access, receiver, reference }
                if !blocked.contains(receiver)
                    && types.owner(receiver).is_some_and(|owner| !incomplete.contains(owner)) => {
                emit(out, &r.span, "memberUse", vec![access.clone(), receiver.clone(), reference.clone()]);
            }
            TypeEvent::Argument { .. } | TypeEvent::Member { .. } => {
                gap(out, &r.span, "ambiguous receiver or unsupported generic substitution");
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn project(a: &Anchors, records: &Events, out: &mut Report) -> Result<(), Error> {
    let types = constraints(a, records, out);
    inheritance(a, records, out)?;
    generics(a, records, &types, out)
}
