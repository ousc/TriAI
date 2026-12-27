//! Finite-domain path operators. Inputs are projections of validated facts,
//! already scoped to one target and release. Every edge endpoint is in ids.
//! Like Lean's Via, reachability is nonempty unless explicitly made reflexive.

use std::collections::{BTreeMap, BTreeSet};

pub mod calls;
pub mod evolution;
pub mod scope;

use crate::{
    interpreter::{EvalError, Evaluator},
    package::Nat,
};

impl Evaluator<'_> {
    // Fact tables are sorted and deduplicated at evaluator construction.
    // Charge every selected row, including rows rejected by later filters.
    fn facts_for(&self, table: &str, first: &Nat) -> Result<&[Vec<Nat>], EvalError> {
        let rows = self.scan_rows(table);
        let lo = rows.partition_point(|r| &r[0] < first);
        let hi = rows.partition_point(|r| &r[0] <= first);
        for _ in lo..hi {
            self.tick()?;
        }
        Ok(&rows[lo..hi])
    }

    fn has_fact(&self, table: &str, keys: &[&Nat]) -> Result<bool, EvalError> {
        self.tick()?;
        Ok(self
            .scan_rows(table)
            .binary_search_by(|row| row.iter().cmp(keys.iter().copied()))
            .is_ok())
    }
}

type Index<I> = BTreeMap<I, BTreeSet<I>>;
type ContextGraphs<I> = BTreeMap<(String, Vec<I>), Index<I>>;

#[derive(Debug)]
pub struct Paths<I> {
    edges: Index<I>,
}

impl<I: Ord + Clone> FromIterator<(I, I)> for Paths<I> {
    fn from_iter<T: IntoIterator<Item = (I, I)>>(iter: T) -> Self {
        let mut edges = Index::new();
        for (from, to) in iter {
            edges.entry(from).or_default().insert(to);
        }
        Self { edges }
    }
}

impl<I: Ord + Clone> Paths<I> {
    pub fn successors(&self, from: &I) -> impl Iterator<Item = &I> {
        self.edges.get(from).into_iter().flatten()
    }

    pub fn reversed(&self) -> Self {
        self.edges
            .iter()
            .flat_map(|(x, ys)| ys.iter().map(move |y| (y.clone(), x.clone())))
            .collect()
    }

    // Seed with successors so a return to the initial write via a loop
    // is subject to the same kill check as any other intervening write.
    fn traverse(&self, start: &I, expand: impl Fn(&I) -> bool) -> BTreeSet<I> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start.clone()];
        while let Some(node) = stack.pop() {
            for next in self.successors(&node) {
                if seen.insert(next.clone()) && expand(next) {
                    stack.push(next.clone());
                }
            }
        }
        seen
    }

    pub fn reachable(&self, from: &I) -> BTreeSet<I> {
        self.traverse(from, |_| true)
    }

    pub fn reaches(&self, from: &I, to: &I) -> bool {
        self.reachable(from).contains(to)
    }

    /// Strict precedence in the scope graph. Mutually reachable scopes tie.
    pub fn nearer(&self, near: &I, far: &I) -> bool {
        self.reaches(near, far) && !self.reaches(far, near)
    }

    /// R23. Reverse search once per stop, ignoring paths without a finite exit.
    /// The caller supplies the unique exit for this control-flow graph.
    pub fn post_dominance(&self, exit: &I, stop: &I) -> PostDominance<I> {
        self.exit_graph(exit).post_dominance(stop)
    }

    /// Share the reverse graph and exit reachability across all R23 stops.
    pub fn exit_graph(&self, exit: &I) -> ExitGraph<'_, I> {
        let reverse = self.reversed();
        let mut reaches_exit = reverse.reachable(exit);
        reaches_exit.insert(exit.clone());
        ExitGraph {
            graph: self,
            reverse,
            exit: exit.clone(),
            reaches_exit,
        }
    }
}

pub struct ExitGraph<'a, I> {
    graph: &'a Paths<I>,
    reverse: Paths<I>,
    exit: I,
    reaches_exit: BTreeSet<I>,
}

impl<I: Ord + Clone> ExitGraph<'_, I> {
    pub fn post_dominance(&self, stop: &I) -> PostDominance<I> {
        let exit = &self.exit;
        let reverse = &self.reverse;
        let mut nodes = self.reaches_exit.clone();
        if exit != stop {
            let bypass = reverse.traverse(exit, |n| n != stop);
            nodes.retain(|n| n == stop || (n != exit && !bypass.contains(n)));
        }
        let conditions = self
            .graph
            .edges
            .iter()
            .filter(|&(cond, next)| {
                (cond == stop || !nodes.contains(cond)) && !next.is_disjoint(&nodes)
            })
            .map(|(cond, _)| cond.clone())
            .collect();
        PostDominance { nodes, conditions }
    }
}

#[derive(Debug)]
pub struct PostDominance<I> {
    /// All x for which postDom(t,x,stop) holds, including stop if it can exit.
    pub nodes: BTreeSet<I>,
    /// All cond for which R23(t,cond,stop) holds.
    pub conditions: BTreeSet<I>,
}

/// Control-flow facts projected to a single target. ops and falling are
/// projections of R20 and R20 joined with fallsThrough respectively.
pub struct ControlFacts<I> {
    pub ops: BTreeSet<I>,
    pub falling: BTreeSet<I>,
    pub adjacent: Vec<(I, I)>,
    pub branches: Vec<(I, I)>,
    pub jumps: Vec<(I, I)>,
    pub labels: Vec<(I, I)>,
    pub raises: BTreeSet<(I, I)>,
    pub handlers: Vec<(I, I, I)>,
}

impl<I: Ord + Clone> ControlFacts<I> {
    /// R22: fall-through, explicit arms, label resolution and exception edges.
    pub fn successors(self) -> Paths<I> {
        let labels: Paths<_> = self.labels.into_iter().collect();
        let mut edges = self.branches;
        edges.extend(
            self.adjacent
                .into_iter()
                .filter(|(op, _)| self.falling.contains(op)),
        );
        for (op, label) in self.jumps {
            edges.extend(
                labels
                    .successors(&label)
                    .map(|dst| (op.clone(), dst.clone())),
            );
        }
        for (op, error, dst) in self.handlers {
            if self.raises.contains(&(op.clone(), error)) {
                edges.push((op, dst));
            }
        }
        edges
            .into_iter()
            .filter(|(op, _)| self.ops.contains(op))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Access {
    Read,
    Write,
}

/// R24 projected to the two access modes used by R25.
pub struct Effects<I> {
    objects: BTreeMap<(I, Access, I), BTreeSet<I>>,
    singleton: BTreeSet<I>,
    unconditional: BTreeSet<I>,
}

impl<I: Ord + Clone> Effects<I> {
    /// Copies are (op,source,receiver), operands are (op,mode,value,field).
    pub fn derive(
        ops: &BTreeSet<I>,
        copies: impl IntoIterator<Item = (I, I, I)>,
        allocations: impl IntoIterator<Item = (I, I)>,
        operands: impl IntoIterator<Item = (I, Access, I, I)>,
        singleton: BTreeSet<I>,
        unconditional: BTreeSet<I>,
    ) -> Self {
        let flow: Paths<_> = copies
            .into_iter()
            .filter(|(op, _, _)| ops.contains(op))
            .map(|(_, x, y)| (x, y))
            .collect();
        // Converging copy chains and cycles expand each (value, object) once.
        let mut aliases = Index::new();
        let mut pending: Vec<_> = allocations.into_iter().collect();
        while let Some((value, obj)) = pending.pop() {
            if aliases
                .entry(value.clone())
                .or_default()
                .insert(obj.clone())
            {
                pending.extend(
                    flow.successors(&value)
                        .map(|next| (next.clone(), obj.clone())),
                );
            }
        }
        let mut objects = BTreeMap::<_, BTreeSet<I>>::new();
        for (op, mode, value, field) in operands {
            if ops.contains(&op) {
                if let Some(possible) = aliases.get(&value) {
                    objects
                        .entry((op, mode, field))
                        .or_default()
                        .extend(possible.iter().cloned());
                }
            }
        }
        Self {
            objects,
            singleton,
            unconditional,
        }
    }

    pub fn accesses(&self, op: &I, mode: Access, obj: &I, field: &I) -> bool {
        self.objects
            .get(&(op.clone(), mode, field.clone()))
            .is_some_and(|s| s.contains(obj))
    }

    pub fn kills(&self, op: &I, obj: &I, field: &I) -> bool {
        self.singleton.contains(obj)
            && self.unconditional.contains(op)
            && self
                .objects
                .get(&(op.clone(), Access::Write, field.clone()))
                .is_some_and(|s| s.len() == 1 && s.contains(obj))
    }

    /// R25. Read the target before applying its own kill to outgoing edges.
    pub fn reached_reads(&self, control: &Paths<I>, source: &I, obj: &I, field: &I) -> BTreeSet<I> {
        if !self.accesses(source, Access::Write, obj, field) {
            return BTreeSet::new();
        }
        let mut live = control.traverse(source, |op| !self.kills(op, obj, field));
        live.retain(|op| self.accesses(op, Access::Read, obj, field));
        live
    }
}

/// R66 and causalEdge projections. Keep all runs until R34's same-run
/// predicate has been checked for each parent, then select the requested run.
pub struct Observations<I> {
    /// (run, event, stage), with attempts and instances already projected out.
    pub events: BTreeSet<(I, I, I)>,
    /// (child, group, role, parent)
    pub parents: BTreeSet<(I, I, I, I)>,
    pub closed: BTreeSet<(I, I)>,
    /// (run, parent, child, role)
    pub correlations: BTreeSet<(I, I, I, I)>,
}

impl<I: Ord + Clone> Observations<I> {
    /// Stage constants correspond to send, consume and effect in that order.
    pub fn causal_paths(&self, run: &I, stages: [&I; 3]) -> Paths<I> {
        let mut runs = Index::new();
        let mut current = Index::new();
        for (r, event, stage) in &self.events {
            runs.entry(event).or_default().insert(r);
            if r == run {
                current.entry(event).or_default().insert(stage);
            }
        }
        let mut invalid = BTreeSet::new();
        for (child, group, _, parent) in &self.parents {
            if runs
                .get(child)
                .zip(runs.get(parent))
                .is_none_or(|(a, b)| a.is_disjoint(b))
            {
                invalid.insert((child, group));
            }
        }
        let mut edges = Vec::new();
        for (child, group, role, parent) in &self.parents {
            if invalid.contains(&(child, group))
                || !self.closed.contains(&(child.clone(), group.clone()))
                || !self.correlations.contains(&(
                    run.clone(),
                    parent.clone(),
                    child.clone(),
                    role.clone(),
                ))
            {
                continue;
            }
            if let Some((a, b)) = current.get(parent).zip(current.get(child)) {
                if stages
                    .windows(2)
                    .any(|pair| a.contains(pair[0]) && b.contains(pair[1]))
                {
                    edges.push((parent.clone(), child.clone()));
                }
            }
        }
        edges.into_iter().collect()
    }
}

/// R81 and R82 are mutually exclusive. A missing endpoint has neither state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteEvidence {
    Linked,
    EndpointsOnly,
}

pub struct ObservedWrites {
    sends: BTreeSet<Nat>,
    objects: Index<Nat>,
    paths: Paths<Nat>,
}

impl ObservedWrites {
    pub fn evidence(&self, send: &Nat, write: &Nat, object: &Nat) -> Option<WriteEvidence> {
        if !self.sends.contains(send) || !self.objects.get(write)?.contains(object) {
            return None;
        }
        Some(if self.paths.reaches(send, write) {
            WriteEvidence::Linked
        } else {
            WriteEvidence::EndpointsOnly
        })
    }
}

impl Evaluator<'_> {
    pub fn observed_writes(&self, run: &Nat) -> Result<ObservedWrites, EvalError> {
        let mut log = Observations {
            events: BTreeSet::new(),
            parents: BTreeSet::new(),
            closed: BTreeSet::new(),
            correlations: BTreeSet::new(),
        };
        let mut sends = BTreeSet::new();
        let mut objects = Index::new();
        let [send, consume, effect] = [0, 1, 2].map(Nat::from);
        for r in self.scan_rows("eventRow") {
            self.tick()?;
            log.events
                .insert((r[0].clone(), r[1].clone(), r[4].clone()));
            if &r[0] != run {
                continue;
            }
            if r[4] == send {
                sends.insert(r[1].clone());
            }
            if r[4] == effect {
                for obs in self.facts_for("observation", &r[1])? {
                    if obs[3] == Nat::from(1)
                        && self.call("R40", &[r[1].clone(), obs[2].clone(), Nat::from(1)])?
                    {
                        objects
                            .entry(r[1].clone())
                            .or_default()
                            .insert(obs[2].clone());
                    }
                }
            }
        }
        for r in self.scan_rows("parentInput") {
            self.tick()?;
            log.parents
                .insert((r[0].clone(), r[1].clone(), r[2].clone(), r[3].clone()));
        }
        for r in self.scan_rows("closedGroup") {
            self.tick()?;
            log.closed.insert((r[0].clone(), r[1].clone()));
        }
        for r in self.facts_for("correlation", run)? {
            log.correlations
                .insert((run.clone(), r[1].clone(), r[2].clone(), r[3].clone()));
        }
        let paths = log.causal_paths(run, [&send, &consume, &effect]);
        Ok(ObservedWrites {
            sends,
            objects,
            paths,
        })
    }
}

/// Per-evaluator adjacency cache. The caller supplies a complete context key
/// (edge predicate and every non-endpoint argument) and a domain already
/// validated for that release. Only finished expansions enter the cache.
#[derive(Debug)]
pub(crate) struct Adjacency<I> {
    contexts: std::cell::RefCell<ContextGraphs<I>>,
}

impl<I: Ord + Clone> Adjacency<I> {
    pub(crate) fn new() -> Self {
        Self {
            contexts: std::cell::RefCell::new(BTreeMap::new()),
        }
    }

    pub(crate) fn reaches<E>(
        &self,
        predicate: &str,
        args: &[I],
        ids: &[I],
        mut edge: impl FnMut(&I, &I) -> Result<bool, E>,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        let (prefix, endpoints) = args.split_at(args.len() - 2);
        let (source, goal) = (&endpoints[0], &endpoints[1]);
        let key = (predicate.to_owned(), prefix.to_vec());
        let mut visited = BTreeSet::from([source.clone()]);
        let mut queue = std::collections::VecDeque::from([source.clone()]);
        while let Some(current) = queue.pop_front() {
            charge()?;
            // Bound endpoints can be outside ids. Only intermediate vertices
            // must come from the active domain.
            if edge(&current, goal)? {
                return Ok(true);
            }
            let cached = self
                .contexts
                .borrow()
                .get(&key)
                .is_some_and(|g| g.contains_key(&current));
            if !cached {
                let mut next = BTreeSet::new();
                for candidate in ids {
                    if candidate != goal && edge(&current, candidate)? {
                        next.insert(candidate.clone());
                    }
                }
                // Do not borrow across edge() calls, which can recurse into
                // other closure predicates in the same evaluator.
                self.contexts
                    .borrow_mut()
                    .entry(key.clone())
                    .or_default()
                    .insert(current.clone(), next);
            }
            let contexts = self.contexts.borrow();
            for next in &contexts[&key][&current] {
                charge()?;
                if visited.insert(next.clone()) {
                    queue.push_back(next.clone());
                }
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod adjacency_tests {
    use super::*;

    #[test]
    fn lazy_closure_matches_every_three_vertex_graph_and_separates_contexts() {
        let index = Adjacency::new();
        for context in 0..512 {
            let edges: Paths<_> = (0..9)
                .filter(|i| context & (1 << i) != 0)
                .map(|i| (i / 3, i % 3))
                .collect();
            for from in 0..3 {
                for to in 0..3 {
                    let result = index
                        .reaches(
                            "link",
                            &[context, from, to],
                            &[0, 1, 2],
                            |x, y| Ok::<_, ()>(edges.successors(x).any(|t| t == y)),
                            || Ok(()),
                        )
                        .unwrap();
                    assert_eq!(result, edges.reaches(&from, &to));
                }
            }
        }
    }

    #[test]
    fn interruption_never_caches_partial_adjacency() {
        let cache = Adjacency::new();
        let result = cache.reaches(
            "link",
            &[0, 3],
            &[0, 1, 2],
            |_, y| if *y == 2 { Err("cancelled") } else { Ok(false) },
            || Ok(()),
        );
        assert_eq!(result, Err("cancelled"));
        assert!(cache.contexts.borrow().is_empty());
        let lookup = |x: &i32, y: &i32| Ok::<_, ()>(matches!((*x, *y), (0, 2) | (2, 3)));
        assert_eq!(
            cache.reaches("link", &[0, 3], &[0, 1, 2], lookup, || Ok(())),
            Ok(true)
        );
        assert_eq!(
            cache.reaches(
                "other",
                &[0, 3],
                &[0, 1, 2],
                |_, _| Ok::<_, ()>(false),
                || Ok(())
            ),
            Ok(false)
        );
    }
}
