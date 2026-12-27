//! Byte-preserving declaration identities for R50. No matching decision is
//! inferred from a score. The caller interns content across both snapshots.
use crate::contract::Report;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use triai_core::package::Nat;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Content {
    Bytes(Vec<u8>),
    Scope(Vec<Vec<u8>>),
}
pub struct Declaration {
    pub id: Nat,
    pub kind: Nat,
    pub name: Range<usize>,
    pub signature: Option<Range<usize>>,
    pub body: Option<Range<usize>>,
    /// From outermost to innermost, preserving component boundaries.
    pub scope: Option<Vec<Range<usize>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Duplicate,
    Span,
    Overlap,
}

#[derive(serde::Deserialize)]
#[serde(rename_all="snake_case",deny_unknown_fields)]
enum Observation {
    Declaration {
        id:Nat,
        decl_kind:Nat,
        name:Range<usize>,
        signature:Option<Range<usize>>,
        body:Option<Range<usize>>,
        scope:Option<Vec<Range<usize>>>,
    },
    Use {id:Nat},
}

/// The trusted bridge supplies declaration boundaries and use sites, never
/// identity judgements. A missing component has no content key. The caller
/// resolves the target of this exact invocation to its snapshot ID.
pub fn from_export(
    archive:&crate::compiler::Archive,source:&str,sidecar:&[u8],snapshot:&Nat,
    intern:impl FnMut(Content)->Nat,
)->Result<Report,crate::projection::Error>{
    use crate::projection::{self,Error as Invalid};
    let records=projection::read::<Observation>(archive.language,archive,source,sidecar)?;
    let symbols:BTreeSet<_>=archive.report.symbols.iter().map(|s|(s.span.start,s.span.end)).collect();
    let mut declarations=Vec::new();
    let mut uses=Vec::new();
    let mut locations=BTreeSet::new();
    for record in records {
        let span=record.span;
        let name=match &record.event{
            Observation::Declaration{name,..}=>name,
            Observation::Use{..}=>&span,
        };
        if !symbols.contains(&(name.start,name.end))
            || !locations.insert((name.start,name.end)){
            return Err(Invalid::Inconsistent)
        }
        match record.event {
            Observation::Declaration{id,decl_kind,name,signature,body,scope}=>{
                if std::iter::once(&name).chain(signature.iter()).chain(body.iter())
                    .any(|r|r.start<span.start || r.end>span.end){
                    return Err(Invalid::InvalidSpan);
                }
                declarations.push(Declaration{id,kind:decl_kind,name,signature,body,scope});
            }
            Observation::Use{id}=>uses.push((id,span)),
        }
    }
    let mut report=project(source,snapshot,&declarations,&uses,intern).map_err(|error|match error{
        Error::Duplicate=>Invalid::Inconsistent,
        Error::Overlap|Error::Span=>Invalid::InvalidSpan,
    })?;
    report.diagnostics=archive.gaps.clone();
    Ok(report)
}

pub fn project(
    source: &str,
    snapshot: &Nat,
    declarations: &[Declaration],
    uses: &[(Nat, Range<usize>)],
    mut intern: impl FnMut(Content) -> Nat,
) -> Result<Report, Error> {
    let text = |span: &Range<usize>| {
        source
            .get(span.clone())
            .filter(|s| !s.is_empty())
            .map(|s| s.as_bytes().to_vec())
            .ok_or(Error::Span)
    };
    let mut seen = BTreeSet::new();
    let mut report = Report::default();
    for d in declarations {
        if !seen.insert(&d.id) {
            return Err(Error::Duplicate);
        }
        text(&d.name)?;
        if d.signature
            .as_ref()
            .is_some_and(|s| s.start > d.name.start || s.end < d.name.end)
            || d.body
                .as_ref()
                .is_some_and(|b| b.start < d.signature.as_ref().map_or(d.name.end, |s| s.end))
        {
            return Err(Error::Overlap);
        }
        report.facts.push((
            (
                "declKind".into(),
                vec![snapshot.clone(), d.id.clone(), d.kind.clone()],
            ),
            d.name.clone(),
        ));
        let mut part = |i: u64, value: Content, span: &Range<usize>| {
            report.facts.push((
                (
                    "feature".into(),
                    vec![d.id.clone(), i.into(), intern(value)],
                ),
                span.clone(),
            ))
        };
        for (i, span) in [(0, &d.signature), (1, &d.body)] {
            if let Some(span) = span {
                part(i, Content::Bytes(text(span)?), span);
            }
        }
        if let Some(scope) = d.scope.as_ref().filter(|s| !s.is_empty()) {
            let names = scope.iter().map(text).collect::<Result<Vec<_>, _>>()?;
            part(2, Content::Scope(names), &d.name);
        }
    }
    for (id, span) in uses {
        if !seen.insert(id) {
            return Err(Error::Duplicate);
        }
        text(span)?;
        report.facts.push((
            ("occurrenceKey".into(), vec![snapshot.clone(), id.clone()]),
            span.clone(),
        ));
    }
    Ok(report)
}

/// Fixed weights (1,1,1) and threshold 2 from the protocol. Call only on
/// validated project outputs, where each feature has at most one value.
pub fn candidates(before: &Report, after: &Report) -> BTreeSet<(Nat, Nat)> {
    fn keys(r: &Report) -> BTreeSet<(Nat, Nat, Nat, Nat, Nat, Nat)> {
        let mut parts = BTreeMap::<&Nat, Vec<(&Nat, &Nat)>>::new();
        for ((name, args), _) in &r.facts {
            if let ("feature", [id, kind, value]) = (name.as_str(), args.as_slice()) {
                parts.entry(id).or_default().push((kind, value));
            }
        }
        let mut out = BTreeSet::new();
        for ((name, args), _) in &r.facts {
            if let ("declKind", [_, id, kind]) = (name.as_str(), args.as_slice()) {
                let Some(values) = parts.get(id) else {
                    continue;
                };
                for &(i, x) in values {
                    for &(j, y) in values {
                        if i < j {
                            out.insert((
                                kind.clone(),
                                i.clone(),
                                x.clone(),
                                j.clone(),
                                y.clone(),
                                id.clone(),
                            ));
                        }
                    }
                }
            }
        }
        out
    }
    let mut index = BTreeMap::<_, Vec<_>>::new();
    for (k, i, x, j, y, id) in keys(after) {
        index.entry((k, i, x, j, y)).or_default().push(id);
    }
    let mut out = BTreeSet::new();
    for (k, i, x, j, y, id) in keys(before) {
        if let Some(ids) = index.get(&(k, i, x, j, y)) {
            out.extend(ids.iter().map(|r| (id.clone(), r.clone())));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ties_exact_bytes_and_missing_features() {
        let decl = |id: u64, start: usize, body: bool| Declaration {
            id: id.into(),
            kind: 1.into(),
            name: start..start + 1,
            signature: Some(start..start + 1),
            body: body.then_some(start + 1..start + 4),
            scope: Some(std::iter::once(0..1).collect()),
        };
        let mut map = BTreeMap::new();
        let mut intern = |v| {
            let id = Nat::from(map.len() as u64);
            map.entry(v).or_insert(id).clone()
        };
        let old = project(
            "Pa{x}",
            &0.into(),
            &[decl(1, 1, true)],
            &[(7.into(), 3..4)],
            &mut intern,
        )
        .unwrap();
        let next = project(
            "Pb{x}c{x}d{X}e",
            &1.into(),
            &[
                decl(2, 1, true),
                decl(3, 5, true),
                decl(4, 9, true),
                decl(5, 13, false),
            ],
            &[],
            &mut intern,
        )
        .unwrap();
        assert_eq!(
            candidates(&old, &next),
            [(1.into(), 2.into()), (1.into(), 3.into())].into()
        );
        assert!(old.facts.iter().any(|((n, _), _)| n == "occurrenceKey"));
        assert!(
            old.facts
                .iter()
                .chain(&next.facts)
                .all(|((n, _), _)| matches!(n.as_str(), "declKind" | "feature" | "occurrenceKey"))
        );
        assert_eq!(
            project("中", &0.into(), &[decl(1, 1, false)], &[], intern),
            Err(Error::Span)
        );
    }
}
