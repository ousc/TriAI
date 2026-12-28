//! The ETS checker exports identifiers, explicit annotations and optional
//! semantic events separately. Display text is never a dictionary identity.
use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::{Error, begin, gap, read},
    types::{TypeEvent, checked::{self, Anchors, Events, span}},
};
use std::collections::{BTreeMap, BTreeSet};

fn anchors(archive: &Archive, records: &Events, source: &str) -> Result<Anchors, Error> {
    let mut a = Anchors::default();
    for symbol in &archive.report.symbols {
        let pos = (symbol.span.start, symbol.span.end);
        let known = symbol.resolved_type.as_deref().is_some_and(|s| {
            !matches!(s.trim(), "" | "any" | "unknown") && !s.contains('\0')
        });
        if !known || !a.resolved.insert(pos) { a.unresolved.insert(pos); }
    }
    let mut literals = BTreeSet::new();
    let mut type_nodes = BTreeSet::new();
    let mut annotations = BTreeMap::new();
    for r in records {
        if source.get(r.span.clone()).is_none_or(|s| s.trim().is_empty()) {
            return Err(Error::InvalidSpan);
        }
        let pos = span(r);
        match &r.event {
            TypeEvent::Unresolved => { a.unresolved.insert(pos); }
            TypeEvent::Literal { expression, ty } => {
                literals.insert((pos, expression));
                type_nodes.insert((pos, ty));
            }
            TypeEvent::Annotation { decl, node, ty } => {
                if decl == node || node == ty || decl == ty
                    || annotations.insert(node, (pos, decl)).is_some_and(|prior| prior != (pos, decl)) {
                    return Err(Error::Inconsistent);
                }
                type_nodes.insert((pos, ty));
            }
            _ => {}
        }
    }
    // Quarantine the containing expression as well as the identifier. A
    // missing SDK reference inside a base clause cannot prove inheritance.
    let bad = a.unresolved.clone();
    for r in records {
        if bad.range((r.span.start, 0)..(r.span.end, 0)).next().is_some() {
            a.unresolved.insert(span(r));
        }
    }
    a.resolved.retain(|p| !a.unresolved.contains(p));
    let mut by_id = BTreeMap::new();
    let mut by_pos = BTreeMap::new();
    for r in records {
        let pos = span(r);
        if a.unresolved.contains(&pos) { continue; }
        match &r.event {
            TypeEvent::Declaration { id, sealed } => {
                // A type can occur at many use sites. A primitive annotation
                // or literal need not have a separate identifier token.
                if !a.resolved.contains(&pos) && !type_nodes.contains(&(pos, id)) {
                    a.unresolved.insert(pos);
                } else if a.declarations.insert(id.clone(), *sealed).is_some_and(|old| old != *sealed) {
                    return Err(Error::Inconsistent);
                }
            }
            TypeEvent::Variable(id) => {
                if !a.resolved.contains(&pos) && !literals.contains(&(pos, id)) {
                    a.unresolved.insert(pos);
                    continue;
                }
                if by_id.insert(id, pos).is_some_and(|old| old != pos)
                    || by_pos.insert(pos, id).is_some_and(|old| old != id) {
                    return Err(Error::Inconsistent);
                }
                a.variables.insert(id.clone());
                if a.resolved.contains(&pos) { a.named.insert(id.clone()); }
            }
            _ => {}
        }
    }
    let mut declared_at = BTreeMap::new();
    for r in records {
        if let TypeEvent::Declaration { id, .. } = &r.event
            && !a.unresolved.contains(&span(r)) {
            let end = declared_at.entry((r.span.start, id)).or_insert(r.span.end);
            *end = (*end).min(r.span.end);
        }
    }
    for r in records {
        let pos = span(r);
        if a.unresolved.contains(&pos) { continue; }
        let identifiers = || a.resolved.range((r.span.start, 0)..(r.span.end, 0))
            .filter(|(_, end)| *end <= r.span.end);
        let valid = match &r.event {
            TypeEvent::Extends { parent, expression, reference, .. } => expression != reference
                && identifiers().next().is_some()
                && declared_at.get(&(r.span.start, parent)).is_some_and(|end| *end <= r.span.end),
            TypeEvent::Member { receiver, .. } => identifiers().take(2).count() == 2
                && by_id.get(receiver).is_some_and(|p| p.0 == r.span.start && p.1 < r.span.end),
            TypeEvent::Argument { receiver, .. } => by_id.get(receiver) == Some(&pos),
            TypeEvent::Parameter { name, .. } => a.resolved.contains(&pos)
                && a.declarations.contains_key(name),
            _ => true,
        };
        if !valid { a.unresolved.insert(pos); }
    }
    Ok(a)
}

pub fn project(archive: &Archive, source: &str, sidecar: &[u8]) -> Result<Report, Error> {
    let records = read::<TypeEvent>(Language::ArkTs, archive, source, sidecar)?;
    let a = anchors(archive, &records, source)?;
    if !records.is_empty() && records.iter().all(|r| {
        matches!(r.event, TypeEvent::Annotation { .. } | TypeEvent::Unresolved)
    }) {
        // Existing annotationIds-only exports have no finite type domain.
        // Preserve those explicit annotations without adding inferred types.
        let mut out = crate::types::project(Language::ArkTs, archive, source, sidecar)?;
        out.facts.retain(|(_, range)| !a.unresolved.contains(&(range.start, range.end)));
        gap(&mut out, &(0..source.len()), "annotation-only ETS export");
        return Ok(out);
    }
    let mut out = begin(archive);
    if records.is_empty() { gap(&mut out, &(0..source.len()), "missing ETS type observations"); }
    checked::project(&a, &records, &mut out)?;
    Ok(out)
}
