//! Lookup over one authenticated compilation. Results are conditional
//! observations, never execution events or completeness certificates.
use super::{Package, Source};
use crate::nodes::Call;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{package::Nat, paths::Paths};

/// Types are canonical frontend identities, not source spellings.
#[derive(Clone, PartialEq, Eq)]
pub enum Parameter {
    Exact(String),
    Variable(String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Method {
    pub owner: Option<String>,
    /// None denotes direct dispatch. An absent method record means unknown.
    pub slot: Option<String>,
    pub concrete: bool,
    /// Fixed formals after frontend expansion. Unsupported variadic methods
    /// must remain absent, so they prevent a false uniqueness claim.
    pub parameters: Vec<Parameter>,
    pub defaults: BTreeSet<usize>,
}

pub struct Expansion {
    /// Formal order, pointing into the actual source argument list. A missing
    /// position must be a compiler-supplied default.
    pub positions: Vec<Option<usize>>,
    pub substitutions: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct Use {
    /// Compiler callArity after named/default expansion. An empty written
    /// argument list is not evidence for Some(0).
    pub call_arity: Option<usize>,
    /// An explicitly observed non-call (including a function used as a value).
    /// An unsupported call shape must not fall back to ordinary name binding.
    pub reference_only: bool,
    /// Compiler exclusions (visibility, declaration order, inaccessible members).
    pub hidden: BTreeSet<Nat>,
    /// Explicit import/alias routes. Never search all package exports by name.
    pub imports: BTreeSet<Nat>,
    pub arguments: Vec<Option<String>>,
    pub expansions: BTreeMap<Nat, Expansion>,
    /// Static receiver, including implicit self. If omitted the collector
    /// can still supply an unambiguous type at the exact receiver span.
    pub receiver: Option<String>,
    /// Feasible runtime types and the guard for each, at this site only.
    pub feasible: BTreeMap<String, String>,
    pub hierarchy_closed: bool,
    pub scope_closed: bool,
    pub selected: Option<Nat>,
}

/// Host-verified frontend supplement. All IDs are occurrences in Package;
/// no sidecar is allowed to introduce a synthetic declaration or call site.
#[derive(Default)]
pub struct Constraints {
    pub methods: BTreeMap<Nat, Method>,
    pub uses: BTreeMap<Nat, Use>,
    /// Direct subtype -> supertype edges.
    pub bases: BTreeSet<(String, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Inconsistent,
    UnknownReference,
}

#[derive(Debug, Default)]
pub struct Resolution {
    pub searched: Vec<Nat>,
    /// Name lookup before overload filtering, including shadowing barriers.
    pub nearest: BTreeSet<Nat>,
    pub applicable: BTreeMap<Nat, BTreeMap<String, String>>,
    pub undecided: BTreeSet<Nat>,
    pub binding: Option<Nat>,
    /// (receiver type, guard, implementation). Direct calls have no receiver
    /// condition and are recorded separately.
    pub dispatch: BTreeSet<(String, String, Nat)>,
    pub direct: Option<Nat>,
    pub additional_targets_possible: bool,
}

struct Name<'a> {
    scope: Nat,
    spelling: (Nat, Nat),
    declaration: bool,
    source: &'a Source,
    symbols: &'a [crate::compiler::Symbol],
    range: (usize, usize),
}

type Names = BTreeMap<(Nat, Nat, Nat), BTreeSet<Nat>>;

pub struct Index<'a> {
    pub(super) package: &'a Package,
    names: BTreeMap<Nat, Name<'a>>,
    declarations: Names,
    parent: BTreeMap<Nat, Nat>,
    exports: BTreeSet<Nat>,
    pub(super) constraints: &'a Constraints,
    ancestry: Paths<String>,
    pub(super) complete_input: bool,
}

impl<'a> Index<'a> {
    pub fn new(
        package: &'a Package,
        constraints: &'a Constraints,
        verify: impl FnOnce(&Package, &Constraints) -> bool,
    ) -> Result<Self, Error> {
        if !verify(package, constraints) {
            return Err(Error::Unauthorized);
        }
        let ancestry: Paths<_> = constraints.bases.iter().cloned().collect();
        if constraints.bases.iter().any(|(child, base)| {
            child.trim().is_empty() || base.trim().is_empty() || ancestry.reaches(base, child)
        }) {
            return Err(Error::Inconsistent);
        }
        let mut index = Self {
            package,
            names: BTreeMap::new(), declarations: BTreeMap::new(),
            parent: BTreeMap::new(), exports: BTreeSet::new(),
            constraints, ancestry,
            complete_input: package.gaps.is_empty() && !package.inputs.is_empty()
                && package.inputs.iter().all(|(file, call)| {
                    package.compiler.get(file).is_some_and(|accepted| {
                        let a = accepted.archive();
                        &a.invocation == call && a.report.success && a.gaps.is_empty()
                            && accepted.uncovered().is_empty()
                    }) && package.syntax.get(file).is_some_and(|s| s.lexical.diagnostics.is_empty())
                }),
        };
        for (file, source) in &package.syntax {
            let accepted = package.compiler.get(file).ok_or(Error::Inconsistent)?;
            index.add(source, &accepted.archive().report.symbols)?;
        }
        let declared = |id: &Nat| index.names.get(id).is_some_and(|n| n.declaration);
        for (id, method) in &constraints.methods {
            if !declared(id) || method.slot.is_some() && method.owner.is_none()
                || method.slot.iter().chain(&method.owner).any(|s| s.trim().is_empty())
                || method.defaults.iter().any(|p| *p >= method.parameters.len())
                || method.parameters.iter().any(|p| match p {
                    Parameter::Exact(t) | Parameter::Variable(t) => t.trim().is_empty(),
                })
            {
                return Err(Error::Inconsistent);
            }
        }
        for (id, usage) in &constraints.uses {
            if index.names.get(id).is_none_or(|n| n.declaration)
                || !usage.imports.is_subset(&index.exports)
                || !usage.hidden.iter().chain(&usage.imports).chain(&usage.selected)
                    .chain(usage.expansions.keys()).all(declared)
                || usage.arguments.iter().flatten().chain(&usage.receiver)
                    .chain(usage.feasible.keys()).any(|t| t.trim().is_empty())
            {
                return Err(Error::Inconsistent);
            }
        }
        Ok(index)
    }

    fn add(&mut self, source: &'a Source, symbols: &'a [crate::compiler::Symbol]) -> Result<(), Error> {
        let mut spelling = BTreeMap::new();
        for ((relation, args), _) in &source.lexical.facts {
            match (relation.as_str(), args.as_slice()) {
                ("spelling", [id, name, space]) => {
                    spelling.insert(id, (name.clone(), space.clone()));
                }
                ("scopeLink", [scope, kind, parent]) if *kind == Nat::from(0) => {
                    if self.parent.insert(scope.clone(), parent.clone()).is_some() {
                        return Err(Error::Inconsistent);
                    }
                }
                ("exported", [id]) => { self.exports.insert(id.clone()); }
                _ => {}
            }
        }
        for ((relation, args), span) in &source.lexical.facts {
            if relation != "lexical" { continue; }
            let [id, scope, role] = args.as_slice() else { return Err(Error::Inconsistent) };
            let spelling = spelling.remove(id).ok_or(Error::Inconsistent)?;
            let declaration = *role == Nat::from(0);
            if declaration {
                let key = (scope.clone(), spelling.0.clone(), spelling.1.clone());
                self.declarations.entry(key).or_default().insert(id.clone());
            }
            if self.names.insert(id.clone(), Name {
                scope: scope.clone(), spelling, declaration, source, symbols, range: (span.start, span.end),
            }).is_some() {
                return Err(Error::Inconsistent);
            }
        }
        Ok(())
    }

    fn subtype(&self, actual: &String, expected: &String) -> bool {
        actual == expected || self.ancestry.reaches(actual, expected)
    }

    fn nearest(&self, name: &Name<'_>, usage: &Use, out: &mut Resolution) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        let mut here = Some(&name.scope);
        while let Some(scope) = here {
            if !seen.insert(scope) { return Err(Error::Inconsistent); }
            out.searched.push(scope.clone());
            let key = (scope.clone(), name.spelling.0.clone(), name.spelling.1.clone());
            if let Some(group) = self.declarations.get(&key) {
                out.nearest.extend(group.difference(&usage.hidden).cloned());
            }
            // A local overload group shadows ancestors even if no signature
            // later accepts the written arguments.
            if !out.nearest.is_empty() { break; }
            here = self.parent.get(scope);
        }
        if out.nearest.is_empty() {
            out.nearest.extend(usage.imports.difference(&usage.hidden)
                .filter(|id| self.names[*id].spelling.1 == name.spelling.1).cloned());
        }
        Ok(())
    }

    fn members(&self, name: &Name<'_>, receiver: &String, usage: &Use) -> BTreeSet<Nat> {
        let visible: Vec<_> = self.constraints.methods.iter().filter_map(|(id, method)| {
            let owner = method.owner.as_ref()?;
            (self.names[id].spelling == name.spelling && !usage.hidden.contains(id)
                && self.subtype(receiver, owner)).then_some((id, owner, method.slot.as_ref()))
        }).collect();
        let mut result = BTreeSet::new();
        for &(id, owner, slot) in &visible {
            if slot.is_some() && visible.iter().any(|&(other, parent, key)| {
                id != other && slot == key && self.ancestry.reaches(parent, owner)
            }) {
                continue;
            }
            result.insert(id.clone());
        }
        result
    }

    pub(super) fn definition(&self, id: &Nat) -> Option<([u8; 32], std::ops::Range<usize>)> {
        let name = self.names.get(id).filter(|n| n.declaration)?;
        let (file, _) = self.package.syntax.iter().find(|(_, s)| s.file == name.source.file)?;
        let source = self.package.compiler.get(file)?.archive().invocation.source_digest;
        let declaration = name.source.nodes.declarations.iter()
            .find(|d| (d.name.start, d.name.end) == name.range)?;
        Some((source, declaration.full.clone()))
    }

    pub(super) fn references(&self) -> impl Iterator<Item = &Nat> {
        self.names.iter().filter(|(_, n)| !n.declaration).map(|(id, _)| id)
    }

    pub(super) fn symbols(&self) -> impl Iterator<Item = (&Nat, &Nat, &(Nat, Nat), bool, bool)> {
        self.names.iter().map(|(id, n)| (id, &n.scope, &n.spelling, n.declaration, self.exports.contains(id)))
    }

    pub(super) fn receiver_types(&self, reference: &Nat) -> BTreeSet<String> {
        let Some(name) = self.names.get(reference) else { return BTreeSet::new() };
        let nodes = &name.source.nodes;
        let span = nodes.calls.iter().find(|c| (c.reference.start, c.reference.end) == name.range)
            .and_then(|c| c.receiver.as_ref()).or_else(|| {
                nodes.members.iter().find(|m| (m.property.start, m.property.end) == name.range)
                    .map(|m| &m.receiver)
            });
        let Some(span) = span else { return BTreeSet::new() };
        name.source.receivers.get(&(span.start, span.end)).into_iter().flatten()
            .filter_map(|i| name.symbols.get(*i)?.resolved_type.clone()).collect()
    }

    pub(super) fn location(&self, id: &Nat) -> Option<(&crate::workspace::capture::File, crate::nodes::Span)> {
        let name = self.names.get(id)?;
        let (file, _) = self.package.syntax.iter().find(|(_, s)| s.file == name.source.file)?;
        Some((file, name.range.0..name.range.1))
    }

    /// Bind compiler argument observations to a particular written call.
    /// An enclosing lambda or another invocation of the same spelling cannot
    /// be substituted for this definition and reference pair.
    pub(super) fn site(&self, caller: &Nat, reference: &Nat) -> Option<&Call> {
        let owner = self.names.get(caller)?;
        let name = self.names.get(reference)?;
        if !owner.declaration || name.declaration || owner.source.file != name.source.file {
            return None;
        }
        let nodes = &name.source.nodes;
        let declaration = nodes.declarations.iter()
            .find(|d| (d.name.start, d.name.end) == owner.range)?;
        nodes.calls.iter().find(|call| {
            (call.reference.start, call.reference.end) == name.range
                && call.enclosing.as_ref() == Some(&declaration.full)
        })
    }

    pub fn lookup(&self, reference: &Nat) -> Result<Resolution, Error> {
        let name = self.names.get(reference).filter(|n| !n.declaration)
            .ok_or(Error::UnknownReference)?;
        let unknown = Use::default();
        let usage = self.constraints.uses.get(reference).unwrap_or(&unknown);
        let mut out = Resolution::default();
        let nodes = &name.source.nodes;
        let call = nodes.calls.iter().find(|c| (c.reference.start, c.reference.end) == name.range);
        let receiver = call.and_then(|c| c.receiver.as_ref()).or_else(|| {
            nodes.members.iter().find(|m| (m.property.start, m.property.end) == name.range)
                .map(|m| &m.receiver)
        });
        out.additional_targets_possible = call.is_some();
        let mut receiver_type = usage.receiver.as_ref();
        if let Some(span) = receiver {
            let evidence = name.source.receivers.get(&(span.start, span.end));
            let mut observed = BTreeSet::new();
            for &index in evidence.into_iter().flatten() {
                let symbol = name.symbols.get(index).ok_or(Error::Inconsistent)?;
                if &symbol.span != span { return Err(Error::Inconsistent); }
                observed.insert(symbol.resolved_type.as_ref().ok_or(Error::Inconsistent)?);
            }
            if let Some(ty) = receiver_type {
                if !observed.is_empty() && !observed.contains(ty) { return Err(Error::Inconsistent); }
            } else if observed.len() == 1 {
                receiver_type = observed.pop_first();
            } else {
                return Ok(out);
            }
        }
        if let Some(ty) = receiver_type {
            out.nearest = self.members(name, ty, usage);
        } else {
            self.nearest(name, usage, &mut out)?;
        }
        for id in &out.nearest {
            let matched = match call {
                None if usage.reference_only && usage.call_arity.is_none()
                    && usage.arguments.is_empty() && usage.expansions.is_empty() =>
                    Match::Yes(BTreeMap::new()),
                None => Match::Unknown,
                Some(site) => self.applicable(site, id, usage),
            };
            match matched {
                Match::Yes(substitution) => { out.applicable.insert(id.clone(), substitution); }
                Match::Unknown => { out.undecided.insert(id.clone()); }
                Match::No => {}
            }
        }
        if self.complete_input && usage.scope_closed && out.undecided.is_empty()
            && out.applicable.len() == 1 && usage.selected.as_ref() == out.applicable.keys().next()
        {
            out.binding = usage.selected.clone();
            if let (Some(_), Some(method)) = (call, usage.selected.as_ref()
                .and_then(|id| self.constraints.methods.get(id)))
            {
                self.dispatch(method, receiver_type, usage, &mut out);
            }
        }
        Ok(out)
    }

    fn applicable(&self, call: &Call, id: &Nat, usage: &Use) -> Match {
        let Some(arity) = usage.call_arity else { return Match::Unknown };
        if usage.reference_only { return Match::Unknown; }
        let Some(method) = self.constraints.methods.get(id) else { return Match::Unknown };
        if arity != method.parameters.len() { return Match::No; }
        let written = call.arguments.len();
        if written > method.parameters.len()
            || written < method.parameters.len() - method.defaults.len()
        {
            return Match::No;
        }
        if usage.arguments.len() != call.arguments.len() { return Match::Unknown; }
        let Some(expansion) = usage.expansions.get(id) else { return Match::Unknown };
        if method.parameters.len() != expansion.positions.len() { return Match::Unknown; }
        let mut seen = BTreeSet::new();
        let mut types = expansion.substitutions.clone();
        if types.iter().any(|(v, ty)| v.trim().is_empty() || ty.trim().is_empty()) {
            return Match::Unknown;
        }
        for (i, (formal, position)) in method.parameters.iter().zip(&expansion.positions).enumerate() {
            let Some(pos) = position else {
                if !method.defaults.contains(&i) { return Match::No; }
                if let Parameter::Variable(var) = formal && !types.contains_key(var) {
                    return Match::Unknown;
                }
                continue;
            };
            let Some(Some(actual)) = usage.arguments.get(*pos) else { return Match::Unknown };
            if !seen.insert(*pos) { return Match::Unknown; }
            match formal {
                Parameter::Exact(expected) if !self.subtype(actual, expected) => return Match::No,
                Parameter::Variable(var) => {
                    // Without an explicit inferred bound, conflicting inputs
                    // could require a common supertype not in this observation.
                    if !expansion.substitutions.contains_key(var)
                        && types.get(var).is_some_and(|ty| ty != actual)
                    {
                        return Match::Unknown;
                    }
                    let ty = types.entry(var.clone()).or_insert_with(|| actual.clone());
                    if !self.subtype(actual, ty) { return Match::No; }
                }
                _ => {}
            }
        }
        if seen.len() != usage.arguments.len() { return Match::Unknown; }
        Match::Yes(types)
    }

    fn dispatch(&self, method: &Method, base: Option<&String>, usage: &Use, out: &mut Resolution) {
        let Some(slot) = &method.slot else {
            if method.concrete {
                out.direct = out.binding.clone();
                out.additional_targets_possible = false;
            }
            return;
        };
        let Some(base) = base else { return };
        out.additional_targets_possible = !usage.hierarchy_closed || usage.feasible.is_empty();
        for (receiver, guard) in &usage.feasible {
            if !self.subtype(receiver, base) || guard.trim().is_empty() {
                out.additional_targets_possible = true;
                continue;
            }
            let candidates: Vec<_> = self.constraints.methods.iter().filter_map(|(id, m)| {
                let owner = m.owner.as_ref()?;
                (m.slot.as_ref() == Some(slot) && self.subtype(receiver, owner))
                    .then_some((id, owner, m.concrete))
            }).collect();
            let mut found = 0;
            for (id, owner, concrete) in &candidates {
                if candidates.iter().any(|(_, other, _)| self.ancestry.reaches(other, owner)) {
                    continue;
                }
                if *concrete {
                    out.dispatch.insert((receiver.clone(), guard.clone(), (*id).clone()));
                    found += 1;
                } else {
                    out.additional_targets_possible = true;
                }
            }
            if found != 1 { out.additional_targets_possible = true; }
        }
    }
}

enum Match {
    Yes(BTreeMap<String, String>),
    No,
    Unknown,
}
