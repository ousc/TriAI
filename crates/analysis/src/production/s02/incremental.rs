//! Procedure summaries over a checked release. Occurrence IDs are local to
//! one compilation. Only independently pinned declaration keys cross versions.
use super::{flow::{self, Procedure}, resolve::Method, verify::Checked};
use crate::{production::observation::Id, symbols::Key as Symbol};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
use triai_core::{package::Nat, paths::Paths};

/// A host-certified correspondence for this exact compilation. Interface
/// includes labels, defaults, guards and visible effects. Support identifies
/// the external explanation, not a digest of the entire implementation.
pub struct Declaration {
    pub stable: Id,
    pub interface: Id,
    pub support: BTreeSet<Id>,
}

pub struct Release {
    pub package: Id,
    pub target: Id,
    pub rules: Id,
    pub declarations: BTreeMap<Nat, Declaration>,
    pub scopes: BTreeMap<Nat, Id>,
    /// Additional non-call uses in each procedure, including lookup misses.
    pub references: BTreeMap<Nat, BTreeSet<Nat>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Name(Id, String, String),
    Member(String, String),
    Export(String, String),
    Signature(Id),
    Parent(String),
    Slot(String),
    Summary(Id),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Formal indices whose values can reach a return of this procedure.
    /// Internal SSA nodes and return statement offsets never escape.
    pub returns_from: BTreeSet<usize>,
    pub interface: Id,
    pub open: bool,
    pub support: BTreeSet<Id>,
}

#[derive(Clone, PartialEq, Eq)]
struct Signature {
    method: Option<Method>,
    interface: Id,
}

#[derive(Default)]
struct Catalog {
    members: BTreeMap<Key, BTreeSet<Id>>,
    parents: BTreeMap<String, BTreeSet<String>>,
    signatures: BTreeMap<Id, Signature>,
    readers: BTreeMap<Key, BTreeSet<Id>>,
}

impl Catalog {
    fn read(&mut self, owner: Id, key: Key) {
        self.readers.entry(key).or_default().insert(owner);
    }

    fn build(checked: &Checked<'_, '_>, release: &Release) -> Result<Self, flow::Error> {
        let index = checked.index;
        let constraints = index.constraints;
        let mut out = Self::default();
        let mut text = BTreeMap::new();
        for (key, id) in &index.package.dictionary {
            match key {
                Symbol::Name(s) => { text.insert(id, s.as_str()); }
                Symbol::Namespace(ns) => { text.insert(id, *ns); }
                _ => {}
            }
        }
        let mut names = BTreeMap::new();
        if release.scopes.values().collect::<BTreeSet<_>>().len() != release.scopes.len() {
            return Err(flow::Error::Inconsistent);
        }
        for (id, scope, (spelling, namespace), declared, exported) in index.symbols() {
            let name = text.get(spelling).ok_or(flow::Error::Inconsistent)?.to_string();
            let space = text.get(namespace).ok_or(flow::Error::Inconsistent)?.to_string();
            if !declared {
                names.insert(id, (name, space));
                continue;
            }
            let d = release.declarations.get(id).ok_or(flow::Error::Inconsistent)?;
            let method = constraints.methods.get(id);
            if out.signatures.insert(d.stable, Signature {
                method: method.cloned(), interface: d.interface,
            }).is_some() { return Err(flow::Error::Inconsistent); }
            let scope = *release.scopes.get(scope).ok_or(flow::Error::Inconsistent)?;
            out.members.entry(Key::Name(scope, name.clone(), space.clone())).or_default().insert(d.stable);
            if method.is_some_and(|m| m.owner.is_some()) {
                out.members.entry(Key::Member(name.clone(), space.clone())).or_default().insert(d.stable);
            }
            if exported { out.members.entry(Key::Export(name, space)).or_default().insert(d.stable); }
            if let Some(slot) = method.and_then(|m| m.slot.as_ref()) {
                out.members.entry(Key::Slot(slot.clone())).or_default().insert(d.stable);
            }
        }
        if out.signatures.len() != release.declarations.len()
            || release.references.keys().any(|id| !checked.program.contains_key(id))
        {
            return Err(flow::Error::Inconsistent);
        }
        let bases: Paths<_> = constraints.bases.iter().cloned().collect();
        for (ty, base) in &constraints.bases {
            out.parents.entry(ty.clone()).or_default().insert(base.clone());
        }
        for (id, body) in checked.program {
            let owner = release.declarations.get(id).ok_or(flow::Error::Inconsistent)?.stable;
            out.read(owner, Key::Signature(owner));
            for reference in body.calls.keys().chain(release.references.get(id).into_iter().flatten()) {
                let (name, space) = names.get(reference).ok_or(flow::Error::Inconsistent)?;
                let resolution = index.lookup(reference).map_err(flow::Error::Lookup)?;
                // Subscribe to each searched scope, including the empty ones.
                for scope in &resolution.searched {
                    let scope = *release.scopes.get(scope).ok_or(flow::Error::Inconsistent)?;
                    out.read(owner, Key::Name(scope, name.clone(), space.clone()));
                }
                if resolution.searched.is_empty() {
                    out.read(owner, Key::Member(name.clone(), space.clone()));
                }
                if resolution.nearest.is_empty()
                    || constraints.uses.get(reference).is_some_and(|u| !u.imports.is_empty())
                {
                    out.read(owner, Key::Export(name.clone(), space.clone()));
                }
                let mut types = index.receiver_types(reference);
                if let Some(usage) = constraints.uses.get(reference) {
                    types.extend(usage.receiver.iter().cloned());
                    types.extend(usage.feasible.keys().cloned());
                    types.extend(usage.arguments.iter().flatten().cloned());
                    for imported in &usage.imports {
                        let declaration = release.declarations.get(imported)
                            .ok_or(flow::Error::Inconsistent)?;
                        out.read(owner, Key::Signature(declaration.stable));
                    }
                }
                for candidate in resolution.nearest.iter().chain(resolution.dispatch.iter().map(|d| &d.2)) {
                    let stable = release.declarations.get(candidate).ok_or(flow::Error::Inconsistent)?.stable;
                    out.read(owner, Key::Signature(stable));
                    if let Some(method) = constraints.methods.get(candidate) {
                        types.extend(method.owner.iter().cloned());
                        if let Some(slot) = &method.slot { out.read(owner, Key::Slot(slot.clone())); }
                    }
                }
                for ty in types {
                    for parent in bases.reachable(&ty) { out.read(owner, Key::Parent(parent)); }
                    out.read(owner, Key::Parent(ty));
                }
            }
        }
        Ok(out)
    }

    fn changes(&self, next: &Self) -> BTreeSet<Key> {
        let mut keys = BTreeSet::new();
        for k in self.members.keys().chain(next.members.keys()) {
            if self.members.get(k) != next.members.get(k) { keys.insert(k.clone()); }
        }
        for name in self.parents.keys().chain(next.parents.keys()) {
            if self.parents.get(name) != next.parents.get(name) { keys.insert(Key::Parent(name.clone())); }
        }
        for id in self.signatures.keys().chain(next.signatures.keys()) {
            if self.signatures.get(id) != next.signatures.get(id) { keys.insert(Key::Signature(*id)); }
        }
        keys
    }
}

struct Local {
    body: Procedure,
    complete: bool,
    edges: BTreeSet<(Nat, Nat)>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Frame {
    target: Id,
    actuals: Vec<Nat>,
    result: Option<Nat>,
    condition: Option<(String, String)>,
}

struct Function {
    local: Arc<Local>,
    base: Summary,
    calls: BTreeSet<Frame>,
}

impl Function {
    fn evaluate(&self, current: &BTreeMap<Id, Arc<Summary>>) -> Result<Summary, flow::Error> {
        let mut answer = self.base.clone();
        let mut edges = self.local.edges.clone();
        for frame in &self.calls {
            let callee = current.get(&frame.target).ok_or(flow::Error::Inconsistent)?;
            answer.open |= callee.open;
            answer.support.extend(&callee.support);
            if let Some(result) = &frame.result {
                for &position in &callee.returns_from {
                    let input = frame.actuals.get(position).ok_or(flow::Error::Inconsistent)?;
                    edges.insert((input.clone(), result.clone()));
                }
            }
        }
        let graph: Paths<_> = edges.into_iter().collect();
        let outputs = &self.local.body.outputs;
        for (position, input) in self.local.body.parameters.iter().enumerate() {
            if outputs.contains(input) || !graph.reachable(input).is_disjoint(outputs) {
                answer.returns_from.insert(position);
            }
        }
        Ok(answer)
    }
}

/// Iterative Kosaraju, returned in callee-first order. A split component
/// must lose the removed recursive edge before any old summary is consulted.
fn components(functions: &BTreeMap<Id, Function>) -> Vec<Vec<Id>> {
    let mut seen = BTreeSet::new();
    let mut finished = Vec::new();
    let mut reverse = BTreeMap::<Id, BTreeSet<Id>>::new();
    for (id, function) in functions {
        for call in &function.calls { reverse.entry(call.target).or_default().insert(*id); }
        let mut stack = vec![(*id, false)];
        while let Some((node, done)) = stack.pop() {
            if done {
                finished.push(node);
            } else if seen.insert(node) {
                stack.push((node, true));
                stack.extend(functions[&node].calls.iter().map(|c| (c.target, false)));
            }
        }
    }
    let mut groups = Vec::new();
    seen.clear();
    for root in finished.into_iter().rev() {
        let mut stack = vec![root];
        let mut group = Vec::new();
        while let Some(node) = stack.pop() {
            if seen.insert(node) {
                group.push(node);
                stack.extend(reverse.get(&node).into_iter().flatten().copied());
            }
        }
        if !group.is_empty() { groups.push(group); }
    }
    groups.reverse();
    groups
}

pub struct State {
    target: Id,
    rules: Id,
    catalog: Catalog,
    functions: BTreeMap<Id, Function>,
    summaries: BTreeMap<Id, Arc<Summary>>,
}

impl State {
    pub fn summaries(&self) -> &BTreeMap<Id, Arc<Summary>> { &self.summaries }
    pub fn subscriptions(&self) -> &BTreeMap<Key, BTreeSet<Id>> { &self.catalog.readers }
}

pub struct Update {
    pub state: State,
    pub local_rebuilt: BTreeSet<Id>,
    pub invalidated: BTreeSet<Key>,
    pub evaluated: BTreeSet<Id>,
    pub changed: BTreeSet<Id>,
    pub explanation_only: BTreeSet<Id>,
    pub removed: BTreeSet<Id>,
}

/// Run with no previous state for a full rebuild. Every call rechecks the
/// release-specific ID mapping and the program before sharing local work.
pub fn update(
    previous: Option<&State>, checked: &Checked<'_, '_>, release: &Release,
    authorize: impl FnOnce(&Checked<'_, '_>, &Release) -> bool,
    mut check: impl FnMut() -> Result<(), flow::Error>,
) -> Result<Update, flow::Error> {
    check()?;
    if checked.index.package.fingerprint != release.package || !authorize(checked, release)
        || previous.is_some_and(|old| old.target != release.target)
    {
        return Err(flow::Error::Unauthorized);
    }
    let mut catalog = Catalog::build(checked, release)?;
    let mut invalidated = previous.map_or_else(BTreeSet::new, |s| s.catalog.changes(&catalog));
    let reusable = previous.filter(|old| old.rules == release.rules);
    let mut dirty = BTreeSet::new();
    let mut local_rebuilt = BTreeSet::new();
    let mut functions = BTreeMap::new();
    let mut domain = BTreeSet::new();
    for (id, body) in checked.program {
        check()?;
        let method = checked.index.constraints.methods.get(id).ok_or(flow::Error::Inconsistent)?;
        if !method.concrete || method.parameters.len() != body.parameters.len()
            || body.nodes.iter().any(|node| !domain.insert(node))
        {
            return Err(flow::Error::Inconsistent);
        }
        let d = release.declarations.get(id).ok_or(flow::Error::Inconsistent)?;
        let old = reusable.and_then(|s| s.functions.get(&d.stable));
        let mut local_body = body.clone();
        local_body.calls.clear();
        let complete = checked.index.complete_input;
        let local = if let Some(f) = old
            && f.local.complete == complete && f.local.body == local_body
        {
            Arc::clone(&f.local)
        } else {
            local_rebuilt.insert(d.stable);
            Arc::new(Local {body: local_body, complete, edges: flow::local(checked, id, &mut check)?})
        };
        let (routes, missing) = flow::routes(checked, id)?;
        let mut calls = BTreeSet::new();
        for route in routes.into_values().flatten() {
            let target = release.declarations.get(&route.implementation)
                .ok_or(flow::Error::Inconsistent)?.stable;
            catalog.read(d.stable, Key::Summary(target));
            calls.insert(Frame {
                target, actuals: route.arguments.into_iter().map(|(v, _)| v).collect(),
                result: route.returns.first().map(|(_, value)| value.clone()),
                condition: route.condition,
            });
        }
        let base = Summary {
            returns_from: BTreeSet::new(), interface: d.interface,
            open: !complete || !missing.is_empty() || !body.aliases_complete,
            support: d.support.clone(),
        };
        if local_rebuilt.contains(&d.stable) || old.is_none_or(|f| f.calls != calls || f.base != base) {
            dirty.insert(d.stable);
        }
        functions.insert(d.stable, Function {local, base, calls});
    }
    let mut summaries = BTreeMap::new();
    let mut removed = BTreeSet::new();
    if let Some(old) = previous {
        for id in old.functions.keys().filter(|id| !functions.contains_key(*id)) {
            removed.insert(*id);
            invalidated.insert(Key::Summary(*id));
        }
        for key in &invalidated {
            for readers in [&old.catalog.readers, &catalog.readers] {
                dirty.extend(readers.get(key).into_iter().flatten().copied());
            }
        }
        summaries.extend(old.summaries.iter().filter(|(id, _)| functions.contains_key(*id))
            .map(|(id, summary)| (*id, Arc::clone(summary))));
    }
    let mut evaluated = BTreeSet::new();
    let mut changed = BTreeSet::new();
    let mut explanation_only = BTreeSet::new();
    for group in components(&functions) {
        check()?;
        if !group.iter().any(|id| dirty.contains(id)) { continue; }
        for id in &group {
            summaries.insert(*id, Arc::new(functions[id].base.clone()));
            evaluated.insert(*id);
        }
        loop {
            let mut advanced = false;
            for id in &group {
                check()?;
                let next = functions[id].evaluate(&summaries)?;
                if summaries[id].as_ref() != &next {
                    summaries.insert(*id, Arc::new(next));
                    advanced = true;
                }
            }
            if !advanced { break; }
        }
        for id in group {
            let current = &summaries[&id];
            if let Some(old) = previous.and_then(|s| s.summaries.get(&id)) {
                if old == current {
                    summaries.insert(id, Arc::clone(old));
                    continue;
                }
                if old.returns_from == current.returns_from && old.open == current.open
                    && old.interface == current.interface
                {
                    explanation_only.insert(id);
                }
            }
            changed.insert(id);
            invalidated.insert(Key::Summary(id));
            dirty.extend(catalog.readers.get(&Key::Summary(id)).into_iter().flatten().copied());
        }
    }
    check()?;
    let state = State {target: release.target, rules: release.rules, catalog, functions, summaries};
    Ok(Update {state, local_rebuilt, invalidated, evaluated, changed, explanation_only, removed})
}
