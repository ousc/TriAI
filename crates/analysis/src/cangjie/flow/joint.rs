//! Join three independently authorized projections of one compilation.
//! Never accept a prebuilt Report as authority for a call identity.
use super::{Archive, Function, Key, Links, Nat, Returned, callee, control, deliver_linked, name};
use crate::{
    compiler::{bridge::Accepted, delivery::{Delivery, Error, Kind, Pinned, Sidecar}},
    contract::Report,
    publish::Capture,
};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

pub struct Joint {
    pub calls: Delivery,
    pub control: Delivery,
    pub flow: Delivery,
    /// Assigned direct calls whose return could not be attributed. These
    /// positions are not proofs of an absent result or a complete scope.
    pub unresolved: Vec<Range<usize>>,
}

impl Joint {
    /// Keep both source and sidecar provenance for publish::prepare.
    pub fn into_captures(self) -> Vec<Capture> {
        let mut captures = self.calls.captures;
        captures.extend(self.control.captures);
        captures.extend(self.flow.captures);
        captures
    }
}

type Dictionary = BTreeMap<Nat, Key>;
type Area = (usize, usize);

struct Index<'a> {
    sites: BTreeMap<&'a Nat, &'a Range<usize>>,
    references: BTreeMap<usize, (&'a Nat, &'a Range<usize>)>,
    actuals: BTreeMap<Area, &'a Nat>,
}

fn index<'a>(function: &Function, report: &'a Report, dict: &Dictionary) -> Result<Index<'a>, Error> {
    let mut method = None;
    let mut sites = BTreeMap::new();
    let mut references = BTreeMap::new();
    let mut actuals = BTreeMap::new();
    for ((predicate, row), span) in &report.facts {
        if predicate != "formalArity" { continue; }
        let [owner, arity] = row.as_slice() else { return Err(Error::Stale) };
        if dict.get(owner) != Some(&function.method) { continue; }
        let count = function.formals.iter().flatten().count();
        if span != &function.binding.declaration || arity != &Nat::from(count as u64)
            || method.replace(owner).is_some()
        { return Err(Error::Stale); }
    }
    let method = method.ok_or(Error::MissingInputs)?;
    let mut parameters = BTreeMap::new();
    for ((predicate, row), span) in &report.facts {
        match (predicate.as_str(), row.as_slice()) {
            ("enclosing", [site, owner]) if owner == method => {
                if sites.insert(site, span).is_some() { return Err(Error::Stale); }
            }
            ("formalAt", [owner, position, parameter]) if owner == method => {
                let key = dict.get(parameter).ok_or(Error::MissingInputs)?;
                if parameters.insert(position, key).is_some() { return Err(Error::Stale); }
            }
            _ => {}
        }
    }
    // Hidden ABI arguments never consume a formal position.
    if !parameters.values().copied().eq(function.formals.iter().flatten()) {
        return Err(Error::Stale);
    }
    let arities: BTreeSet<_> = report.facts.iter().filter_map(|((predicate, row), _)| {
        match (predicate.as_str(), row.as_slice()) {
            ("callArity", [reference, _]) => Some(reference),
            _ => None,
        }
    }).collect();
    for ((predicate, row), span) in &report.facts {
        match (predicate.as_str(), row.as_slice()) {
            ("calleeName", [site, reference]) if sites.contains_key(site) && arities.contains(reference) => {
                if references.insert(span.start, (site, span)).is_some() { return Err(Error::Stale); }
            }
            ("childAt", [outer, _, arg]) if sites.contains_key(outer) => {
                if actuals.insert((span.start, span.end), arg).is_some_and(|prior| prior != arg) {
                    return Err(Error::Stale);
                }
            }
            _ => {}
        }
    }
    Ok(Index { sites, references, actuals })
}

// Only a direct unescaped compiler name, or a unique exact debug linkage.
// Do not demangle by substring or guess a target by arity.
fn debug_names(ir: &str) -> BTreeMap<&str, Option<&str>> {
    let mut names: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for line in ir.lines() {
        let Some((id, body)) = line.split_once(" = ") else { continue };
        if !id.starts_with('!') { continue; }
        let Some(body) = body.strip_prefix("distinct ").unwrap_or(body).strip_prefix("!DISubprogram(")
            .and_then(|s| s.strip_suffix(')')) else { continue };
        if body.contains('\\') { continue; }
        let mut linkage = None;
        let mut source = None;
        for field in body.split(", ") {
            let Some((kind, quoted)) = field.split_once(": ") else { continue };
            let Some(text) = quoted.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { continue };
            match kind {
                "linkageName" => linkage = Some(text),
                "name" => source = Some(text),
                _ => {}
            }
        }
        if let (Some(symbol), Some(text)) = (linkage, source) {
            names.entry(symbol).and_modify(|old| {
                if *old != Some(text) { *old = None; }
            }).or_insert(Some(text));
        }
    }
    names
}

fn derive(graph: &control::Graph<'_>, ir: &str, source: &str, index: &Index<'_>, dict: &Dictionary)
    -> Result<(Links, Vec<Range<usize>>), Error>
{
    let mut links = Links::default();
    let mut unresolved = Vec::new();
    let mut matched = BTreeSet::new();
    let names = debug_names(ir);
    for (i, op) in graph.ops.iter().enumerate() {
        let Some((ssa, instruction)) = op.instruction.split_once(" = ") else { continue };
        let Some(linkage) = callee(instruction) else { continue };
        let Some(&(site, reference)) = index.references.get(&op.span.start) else {
            unresolved.push(op.span.clone());
            continue;
        };
        let spelling = source.get(reference.clone()).ok_or(Error::Stale)?;
        if reference.end < op.span.end || name(ssa).is_none()
            || names.get(linkage).copied().unwrap_or(Some(linkage)) != Some(spelling)
        {
            unresolved.push(op.span.clone());
            continue;
        }
        let span = *index.sites.get(site).ok_or(Error::Stale)?;
        let slot = match index.actuals.get(&(span.start, span.end)) {
            Some(actual) => dict.get(*actual).ok_or(Error::MissingInputs)?.clone(),
            None => graph.key("operation", &i.to_string()),
        };
        let result = Returned {
            site: dict.get(site).ok_or(Error::MissingInputs)?.clone(),
            slot, linkage: linkage.to_owned(), span: span.clone(),
        };
        if !matched.insert(site) || links.returns.insert(ssa.to_owned(), result).is_some() {
            return Err(Error::Stale);
        }
    }
    // The subsequent whole-body IR pass alone may add strong-update proofs.
    Ok((links, unresolved))
}

pub fn deliver(
    pinned: &Pinned<'_>, accepted: &Accepted, source: &str, ir: &[u8],
    function: &Function, calls: Sidecar<'_>,
    mut authorize: impl FnMut(&Archive, &Function, &[u8], Option<&Links>, &Sidecar<'_>) -> bool,
) -> Result<Joint, Error> {
    if calls.kind != Kind::Calls { return Err(Error::MissingInputs); }
    let dict = calls.dictionary;
    let calls = pinned.project(accepted, calls, |archive, side|
        authorize(archive, function, ir, None, side))?;
    let records = index(function, calls.checked.report(), dict)?;
    let control = control::deliver_llvm(pinned, accepted, source, ir, &function.binding,
        |archive, _, bytes, side| authorize(archive, function, bytes, None, side))?;
    let graph = control::graph(accepted.archive(), source, ir, &function.binding)
        .map_err(Error::Projection)?;
    let (links, unresolved) = derive(&graph, std::str::from_utf8(ir).map_err(|_| Error::Stale)?,
        source, &records, dict)?;
    let flow = deliver_linked(pinned, accepted, source, ir, function, &links,
        |archive, function, bytes, bound, side| authorize(archive, function, bytes, Some(bound), side))?;
    Ok(Joint { calls, control, flow, unresolved })
}
