//! Interprocedural dependencies in one S02 compilation. All local values
//! have procedure-unique identities; mutable storage is addressed through
//! allocation sites and whole field paths, never by a bare field spelling.
use super::{resolve, verify::Checked};
use crate::nodes::Span;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{balanced::Balanced, package::Nat, paths::{Access, Effects, Paths}};

#[derive(Clone, PartialEq, Eq)]
pub struct Operand {
    pub op: Nat,
    pub mode: Access,
    pub address: Nat,
    /// Empty denotes the cell itself. Components are canonical field IDs.
    pub path: Vec<Nat>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Invocation {
    /// Caller values in source order, with original argument ranges.
    pub written: Vec<(Nat, Span)>,
    /// Values materialized at this call for omitted formal positions.
    pub defaults: BTreeMap<usize, Nat>,
    pub result: Option<Nat>,
}

/// Normalized native compiler observations after target-local interning.
/// The CFG includes exception edges and one shared, terminal exit.
#[derive(Clone, PartialEq, Eq)]
pub struct Procedure {
    pub nodes: BTreeSet<Nat>,
    pub entry: Nat,
    pub exit: Nat,
    pub successors: BTreeSet<(Nat, Nat)>,
    pub parameters: Vec<Nat>,
    pub outputs: BTreeSet<Nat>,
    /// Pure expression inputs to result, or value inputs to an explicit store.
    pub operands: BTreeSet<(Nat, Nat)>,
    /// Copy instruction, source value, SSA destination.
    pub copies: Vec<(Nat, Nat, Nat)>,
    /// Allocation result -> (abstract object, proven singleton).
    pub allocations: BTreeMap<Nat, (Nat, bool)>,
    pub accesses: Vec<Operand>,
    pub unconditional: BTreeSet<Nat>,
    pub aliases_complete: bool,
    /// Keyed by the lexical occurrence of the callee, not its declaration.
    pub calls: BTreeMap<Nat, Invocation>,
}

pub type Program = BTreeMap<Nat, Procedure>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Inconsistent,
    Lookup(resolve::Error),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Definition {
    pub write: Nat,
    pub read: Nat,
    pub object: Nat,
    pub path: Vec<Nat>,
}

#[derive(Debug)]
pub struct Route {
    pub implementation: Nat,
    pub condition: Option<(String, String)>,
    pub arguments: Vec<(Nat, Nat)>,
    pub returns: Vec<(Nat, Nat)>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Point {
    Value(Nat),
    Frame(Nat, Nat),
}

#[derive(Default)]
struct Edges {
    ids: BTreeSet<Point>,
    local: BTreeSet<(Point, Point)>,
    enter: BTreeSet<(Point, Point, Point)>,
    leave: BTreeSet<(Point, Point, Point)>,
}

fn value(id: &Nat) -> Point { Point::Value(id.clone()) }

pub struct Analysis {
    pub(super) package: [u8; 32],
    pub controls: BTreeSet<(Nat, Nat)>,
    pub definitions: BTreeSet<Definition>,
    pub routes: BTreeMap<Nat, Vec<Route>>,
    /// Unresolved calls, incomplete dispatch sets or unavailable bodies.
    pub open_sites: BTreeSet<Nat>,
    pub incomplete_aliases: BTreeSet<Nat>,
    pub summaries: BTreeSet<(Nat, Nat, Nat)>,
    solved: Balanced<Point>,
    nodes: BTreeSet<Nat>,
}

impl Analysis {
    pub fn forward(&self, source: &Nat) -> BTreeSet<Nat> {
        if !self.nodes.contains(source) { return BTreeSet::new(); }
        let source = value(source);
        self.nodes.iter().filter(|x| self.solved.contains(&source, &value(x))).cloned().collect()
    }

    /// Same-stack predecessors. Keep the original control and memory
    /// witnesses so distinct fields and branch origins remain inspectable.
    pub fn reverse(&self, sink: &Nat) -> BTreeSet<Nat> {
        if !self.nodes.contains(sink) { return BTreeSet::new(); }
        let sink = value(sink);
        self.nodes.iter().filter(|x| self.solved.contains(&value(x), &sink)).cloned().collect()
    }
}

#[derive(Default)]
struct Build {
    nodes: BTreeSet<Nat>,
    sites: BTreeSet<Nat>,
    edges: Edges,
    controls: BTreeSet<(Nat, Nat)>,
    definitions: BTreeSet<Definition>,
    routes: BTreeMap<Nat, Vec<Route>>,
    open_sites: BTreeSet<Nat>,
    incomplete_aliases: BTreeSet<Nat>,
}

impl Build {
    fn procedure(
        &mut self, id: &Nat, body: &Procedure, complete: bool,
        check: &mut impl FnMut() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let owns = |n: &Nat| body.nodes.contains(n);
        if !owns(&body.entry) || !owns(&body.exit)
            || !body.nodes.is_disjoint(&self.nodes)
            || !body.parameters.iter().chain(&body.outputs).chain(&body.unconditional).all(owns)
            || body.parameters.iter().collect::<BTreeSet<_>>().len() != body.parameters.len()
            || body.successors.iter().any(|(a,b)| !owns(a) || !owns(b) || a == &body.exit)
            || body.operands.iter().any(|(a,b)| !owns(a) || !owns(b))
            || body.copies.iter().any(|(op,a,b)| !owns(op) || !owns(a) || !owns(b))
            || body.allocations.keys().any(|n| !owns(n))
            || body.accesses.iter().any(|a| !owns(&a.op) || !owns(&a.address))
        {
            return Err(Error::Inconsistent);
        }
        self.nodes.extend(body.nodes.iter().cloned());
        let cfg: Paths<_> = body.successors.iter().cloned().collect();
        let mut live = cfg.reachable(&body.entry);
        live.insert(body.entry.clone());
        let exit = cfg.exit_graph(&body.exit);
        for op in &live {
            check()?;
            for condition in exit.post_dominance(op).conditions.intersection(&live) {
                self.controls.insert((condition.clone(), op.clone()));
                self.edges.local.insert((value(condition), value(op)));
            }
        }
        // Exclude dead CFG statements, while retaining SSA values and
        // parameters that are not themselves instructions in the CFG.
        let dead: BTreeSet<_> = body.successors.iter().flat_map(|(a,b)| [a,b])
            .filter(|op| !live.contains(*op)).cloned().collect();
        for (a, b) in &body.operands {
            if !dead.contains(a) && !dead.contains(b) {
                self.edges.local.insert((value(a), value(b)));
            }
        }
        let mut copies = BTreeMap::<&Nat, Vec<&Nat>>::new();
        for (op, from, to) in &body.copies {
            if live.contains(op) {
                copies.entry(from).or_default().push(to);
                self.edges.local.insert((value(from), value(op)));
                self.edges.local.insert((value(op), value(to)));
            }
        }
        // A write with one known address and another unresolved operand
        // must not become a singleton just by dropping the unresolved one.
        let mut known = BTreeSet::new();
        let mut pending: Vec<_> = body.allocations.keys().collect();
        while let Some(address) = pending.pop() {
            if known.insert(address) {
                pending.extend(copies.get(address).into_iter().flatten().copied());
            }
        }

        // Field IDs are local to the Effects table and never mixed with
        // allocation, value or operation IDs. Preserve the exact path on output.
        let mut fields = BTreeMap::new();
        let mut operands = Vec::new();
        let mut writes = BTreeSet::new();
        for access in &body.accesses {
            if !live.contains(&access.op) { continue; }
            let next = Nat::from(fields.len() as u64);
            let field = fields.entry(access.path.as_slice()).or_insert(next);
            operands.push((access.op.clone(), access.mode, access.address.clone(), field.clone()));
            if access.mode == Access::Write {
                writes.insert((&access.op, access.path.as_slice(), field.clone()));
            }
        }
        let mut objects = BTreeMap::new();
        for (object, singleton) in body.allocations.values() {
            if objects.insert(object, *singleton).is_some_and(|v| v != *singleton) {
                return Err(Error::Inconsistent);
            }
        }
        let strong = complete && body.aliases_complete && body.accesses.iter()
            .all(|a| !live.contains(&a.op) || known.contains(&a.address));
        if !strong { self.incomplete_aliases.insert(id.clone()); }
        let singleton = objects.iter().filter_map(|(&obj, &one)| (strong && one).then_some(obj.clone()))
            .collect();
        let effects = Effects::derive(
            &live, body.copies.iter().cloned(),
            body.allocations.iter().map(|(v,(obj,_))| (v.clone(), obj.clone())),
            operands, singleton, body.unconditional.clone(),
        );
        for (write, path, field) in writes {
            for &object in objects.keys() {
                check()?;
                for read in effects.reached_reads(&cfg, write, object, &field) {
                    self.edges.local.insert((value(write), value(&read)));
                    self.definitions.insert(Definition {
                        write: write.clone(), read, object: object.clone(), path: path.to_vec(),
                    });
                }
            }
        }
        Ok(())
    }

    fn calls(&mut self, checked: &Checked<'_, '_>, owner: &Nat, body: &Procedure)
        -> Result<(), Error>
    {
        let index = checked.index;
        let program = checked.program;
        let mut results = BTreeSet::new();
        for (site, call) in &body.calls {
            let Some(confirmed) = checked.bindings().get(site) else {
                self.open_sites.insert(site.clone());
                continue;
            };
            let syntax = index.site(owner, site).ok_or(Error::Inconsistent)?;
            if !self.sites.insert(site.clone())
                || !syntax.arguments.iter().eq(call.written.iter().map(|(_, span)| span))
                || !call.written.iter().map(|(arg, _)| arg).chain(call.defaults.values())
                    .chain(&call.result).all(|v| body.nodes.contains(v))
                || call.result.as_ref().is_some_and(|r| !results.insert(r))
            {
                return Err(Error::Inconsistent);
            }
            let resolution = index.lookup(site).map_err(Error::Lookup)?;
            if resolution.additional_targets_possible || resolution.binding.is_none() {
                self.open_sites.insert(site.clone());
            }
            let slot = resolution.binding.filter(|id| id == confirmed).ok_or(Error::Inconsistent)?;
            let expansion = index.constraints.uses.get(site)
                .and_then(|u| u.expansions.get(&slot)).ok_or(Error::Inconsistent)?;
            let mut actuals = Vec::new();
            for (i, pos) in expansion.positions.iter().enumerate() {
                actuals.push(match pos {
                    Some(p) => &call.written.get(*p).ok_or(Error::Inconsistent)?.0,
                    None => call.defaults.get(&i).ok_or(Error::Inconsistent)?,
                });
            }
            if call.defaults.len() != expansion.positions.iter().filter(|p| p.is_none()).count() {
                return Err(Error::Inconsistent);
            }
            let targets = resolution.direct.into_iter().map(|id| (id, None)).chain(
                resolution.dispatch.into_iter().map(|(ty, guard, id)| (id, Some((ty, guard))))
            );
            for (implementation, condition) in targets {
                let Some(callee) = program.get(&implementation) else {
                    self.open_sites.insert(site.clone());
                    continue;
                };
                if actuals.len() != callee.parameters.len() { return Err(Error::Inconsistent); }
                let frame = Point::Frame(site.clone(), implementation.clone());
                self.edges.ids.insert(frame.clone());
                let mut route = Route { implementation, condition, arguments: vec![], returns: vec![] };
                for (&actual, formal) in actuals.iter().zip(&callee.parameters) {
                    self.edges.enter.insert((frame.clone(), value(actual), value(formal)));
                    route.arguments.push((actual.clone(), formal.clone()));
                }
                if let Some(result) = &call.result {
                    if callee.outputs.is_empty() { self.open_sites.insert(site.clone()); }
                    for output in &callee.outputs {
                        self.edges.leave.insert((frame.clone(), value(output), value(result)));
                        route.returns.push((output.clone(), result.clone()));
                    }
                }
                self.routes.entry(site.clone()).or_default().push(route);
            }
        }
        Ok(())
    }
}

/// Local edges exclude enter/leave. The incremental solver joins only
/// matched arguments and returns from each freshly checked call route.
pub(super) fn local(
    checked: &Checked<'_, '_>, id: &Nat, check: &mut impl FnMut() -> Result<(), Error>,
) -> Result<BTreeSet<(Nat, Nat)>, Error> {
    let body = checked.program.get(id).ok_or(Error::Inconsistent)?;
    let mut build = Build::default();
    build.procedure(id, body, checked.index.complete_input, check)?;
    build.edges.local.into_iter().map(|pair| match pair {
        (Point::Value(a), Point::Value(b)) => Ok((a,b)),
        _ => Err(Error::Inconsistent),
    }).collect()
}

pub(super) fn routes(
    checked: &Checked<'_, '_>, id: &Nat,
) -> Result<(BTreeMap<Nat, Vec<Route>>, BTreeSet<Nat>), Error> {
    let mut build = Build::default();
    let body = checked.program.get(id).ok_or(Error::Inconsistent)?;
    build.calls(checked, id, body)?;
    Ok((build.routes, build.open_sites))
}

/// Verify the native CFG, alias proofs and argument/return values against
/// this exact package before computing the recursive fixed point.
pub fn solve(
    checked: &Checked<'_, '_>,
    verify: impl FnOnce(&super::Package, &Program) -> bool,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<Analysis, Error> {
    let index = checked.index;
    let program = checked.program;
    check()?;
    if !verify(index.package, program) { return Err(Error::Unauthorized); }
    let mut build = Build::default();
    for (id, body) in program {
        check()?;
        let method = index.constraints.methods.get(id).ok_or(Error::Inconsistent)?;
        if !method.concrete || method.parameters.len() != body.parameters.len() {
            return Err(Error::Inconsistent);
        }
        build.procedure(id, body, index.complete_input, &mut check)?;
        build.calls(checked, id, body)?;
    }
    let Edges {mut ids, local, enter, leave} = build.edges;
    ids.extend(build.nodes.iter().map(value));
    let solved = Balanced::try_solve(ids, local, enter, leave, &mut check)?;
    let mut summaries = BTreeSet::new();
    for (id, body) in program {
        for param in &body.parameters {
            check()?;
            for output in &body.outputs {
                if solved.contains(&value(param), &value(output)) {
                    summaries.insert((id.clone(), param.clone(), output.clone()));
                }
            }
        }
    }
    check()?;
    Ok(Analysis {
        package: index.package.fingerprint,
        controls: build.controls, definitions: build.definitions, routes: build.routes,
        open_sites: build.open_sites, incomplete_aliases: build.incomplete_aliases,
        summaries, solved, nodes: build.nodes,
    })
}
