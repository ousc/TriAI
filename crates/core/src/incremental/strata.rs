//! Build-time stratified evaluation over a single frozen execution context.
//! No previously derived rows are accepted as an initial recursive closure.
//! All outputs are relative to the host's verified input and coverage claims.

use super::join::{self, Fact, Proof, Rule, Term};
use crate::package::Nat;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Guards filter a positive proof. Variables must be bound by that proof;
/// None is a wildcard, including in the column over which an optimum is taken.
#[derive(Clone, Debug)]
pub struct Guard {
    pub relation: String,
    pub pattern: Vec<Option<Term>>,
    pub test: Test,
}

#[derive(Clone, Debug)]
pub enum Test {
    Absent,
    Unique,
    /// Number of distinct matching rows, not number of proofs.
    Count(Term),
    /// Ties pass for every candidate with the best value.
    Minimum { column: usize, value: Term },
    Maximum { column: usize, value: Term },
}

#[derive(Clone, Debug)]
pub struct Clause {
    pub positive: Rule,
    pub guards: Vec<Guard>,
}

/// Closure refers to complete enumeration of *external* inputs to a
/// predicate. A purely derived predicate has a closed, empty input set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Domain {
    Closed,
    Open(String),
}

#[derive(Debug)]
pub enum Error<E> {
    Join(join::Error),
    InvalidGuard,
    WrongInput,
    NegativeCycle,
    Interrupted(E),
    InvalidProof,
}

#[derive(Debug)]
pub struct Solution {
    /// Positive witnesses even in an open domain. Do not use missing rows
    /// as exclusions unless the corresponding domain is closed.
    pub ranks: BTreeMap<Fact, usize>,
    /// The first finite justification. Its positive premises have lower
    /// rank. Rank zero is reserved for externally checked seeds.
    pub witnesses: BTreeMap<Fact, Proof>,
    /// Other valid supports, possibly recursive, never seed a new run.
    pub supports: join::Derived,
    /// Stratum boundaries for replaying guards over the frozen input.
    pub levels: BTreeMap<String, usize>,
    /// Affected relation -> originating incomplete relation -> reason.
    pub unknown: BTreeMap<String, BTreeMap<String, String>>,
}

impl Solution {
    pub fn closed(&self, relation: &str) -> bool {
        self.levels.contains_key(relation) && !self.unknown.contains_key(relation)
    }
}

type Arity = BTreeMap<String, usize>;

fn register(arities: &mut Arity, name: &str, arity: usize) -> bool {
    !name.trim().is_empty() && arities.insert(name.to_owned(), arity).is_none_or(|n| n == arity)
}

fn bound(term: &Term, variables: &BTreeSet<usize>) -> bool {
    match term {
        Term::Const(_) => true,
        Term::Var(index) => variables.contains(index),
    }
}

fn valid(guard: &Guard, variables: &BTreeSet<usize>, arities: &mut Arity) -> bool {
    register(arities, &guard.relation, guard.pattern.len())
        && guard.pattern.iter().flatten().all(|term| bound(term, variables))
        && match &guard.test {
            Test::Absent | Test::Unique => true,
            Test::Count(value) => bound(value, variables),
            Test::Minimum { column, value } | Test::Maximum { column, value } => {
                *column < guard.pattern.len() && bound(value, variables)
            }
        }
}

struct Graph {
    arities: Arity,
    // An edge carries a minimum level difference. All nonmonotone reads
    // require a strict boundary, including uniqueness, counting and extrema.
    edges: BTreeSet<(String, String, usize)>,
}

impl Graph {
    fn build<E>(
        clauses: &[Clause],
        charge: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, Error<E>> {
        let mut graph = Self { arities: Arity::new(), edges: BTreeSet::new() };
        let mut names = BTreeSet::new();
        for clause in clauses {
            charge().map_err(Error::Interrupted)?;
            let rule = &clause.positive;
            let head = &rule.head.relation;
            if !names.insert(&rule.id) || !register(&mut graph.arities, head, rule.head.terms.len()) {
                return Err(Error::WrongInput);
            }
            let mut variables = BTreeSet::new();
            for atom in &rule.body {
                charge().map_err(Error::Interrupted)?;
                if !register(&mut graph.arities, &atom.relation, atom.terms.len()) {
                    return Err(Error::WrongInput);
                }
                for term in &atom.terms {
                    if let Term::Var(index) = term {
                        variables.insert(*index);
                    }
                }
                graph.edges.insert((atom.relation.clone(), head.clone(), 0));
            }
            for guard in &clause.guards {
                charge().map_err(Error::Interrupted)?;
                if !valid(guard, &variables, &mut graph.arities) {
                    return Err(Error::InvalidGuard);
                }
                graph.edges.insert((guard.relation.clone(), head.clone(), 1));
            }
        }
        Ok(graph)
    }

    fn schedule<E>(
        &self,
        external: &BTreeMap<String, Domain>,
        charge: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Solution, Error<E>> {
        let mut levels: BTreeMap<_, _> = self.arities.keys().cloned().map(|k| (k, 0usize)).collect();
        // In a stratifiable graph the highest level is realized on a simple
        // path. A strict increase on pass |V| therefore witnesses a bad cycle.
        for pass in 0..levels.len() {
            let mut changed = false;
            for (from, to, increment) in &self.edges {
                charge().map_err(Error::Interrupted)?;
                let required = levels[from] + increment;
                if levels[to] < required {
                    levels.insert(to.clone(), required);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
            if pass + 1 == levels.len() {
                return Err(Error::NegativeCycle);
            }
        }

        let mut dependents = BTreeMap::<_, Vec<_>>::new();
        for (from, to, _) in &self.edges {
            dependents.entry(from).or_default().push(to);
        }
        let mut unknown = BTreeMap::<String, BTreeMap<String, String>>::new();
        for name in levels.keys() {
            let reason = match external.get(name) {
                Some(Domain::Closed) => continue,
                Some(Domain::Open(reason)) if !reason.trim().is_empty() => reason.as_str(),
                _ => "missing input coverage",
            };
            let mut pending = VecDeque::from([name]);
            while let Some(target) = pending.pop_front() {
                charge().map_err(Error::Interrupted)?;
                if unknown.entry(target.clone()).or_default()
                    .insert(name.clone(), reason.to_owned()).is_some()
                {
                    continue;
                }
                if let Some(next) = dependents.get(target) {
                    pending.extend(next.iter().copied());
                }
            }
        }
        Ok(Solution {
            ranks: BTreeMap::new(),
            witnesses: BTreeMap::new(),
            supports: BTreeMap::new(),
            levels,
            unknown,
        })
    }
}

type Bindings<'a> = BTreeMap<usize, &'a Nat>;

fn resolve<'a>(term: &'a Term, bindings: &Bindings<'a>) -> &'a Nat {
    match term {
        Term::Const(value) => value,
        // Graph::build checked every reference against the positive slots.
        Term::Var(index) => bindings[index],
    }
}

impl Guard {
    fn holds<E>(
        &self,
        bindings: &Bindings<'_>,
        rows: &[Fact],
        charge: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, Error<E>> {
        let mut count = 0u64;
        let mut best: Option<&Nat> = None;
        for fact in rows {
            charge().map_err(Error::Interrupted)?;
            let values = &fact.row.1;
            if !self.pattern.iter().zip(values).all(|(term, value)| {
                term.as_ref().is_none_or(|t| resolve(t, bindings) == value)
            }) {
                continue;
            }
            count += 1;
            match &self.test {
                Test::Absent => return Ok(false),
                Test::Unique if count > 1 => return Ok(false),
                Test::Minimum { column, .. } => {
                    best = Some(best.map_or(&values[*column], |v| v.min(&values[*column])));
                }
                Test::Maximum { column, .. } => {
                    best = Some(best.map_or(&values[*column], |v| v.max(&values[*column])));
                }
                _ => {}
            }
        }
        Ok(match &self.test {
            Test::Absent => count == 0,
            Test::Unique => count == 1,
            Test::Count(value) => resolve(value, bindings) == &Nat::from(count),
            Test::Minimum { value, .. } | Test::Maximum { value, .. } => {
                best == Some(resolve(value, bindings))
            }
        })
    }
}

impl Clause {
    fn accepts<E>(
        &self,
        proof: &Proof,
        lower: &BTreeMap<String, Vec<Fact>>,
        charge: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, Error<E>> {
        if self.guards.is_empty() {
            return Ok(true);
        }
        // The positive join has already unified constants and repeated slots.
        let mut bindings = Bindings::new();
        for (atom, premise) in self.positive.body.iter().zip(&proof.premises) {
            for (term, value) in atom.terms.iter().zip(&premise.row.1) {
                if let Term::Var(slot) = term {
                    bindings.insert(*slot, value);
                }
            }
        }
        for guard in &self.guards {
            // An omitted bucket means unknown; a present empty bucket is
            // an exhaustive negative observation in this context.
            let Some(rows) = lower.get(&guard.relation) else {
                return Ok(false);
            };
            if !guard.holds(&bindings, rows, charge)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Rebuild from checked external witnesses in exactly one context. The host
/// supplies only ground facts with live support, plus a deterministic check of
/// joint conditions. A rejected combination is infeasible; if the host cannot
/// decide a rule it must mark its head's domain open. A stopped run returns no
/// partial Solution. Open predicates still carry a verified lower bound, but
/// their absence, cardinality and optima cannot be consumed as proven facts.
pub fn solve<E>(
    context: &Nat,
    clauses: &[Clause],
    seeds: &BTreeSet<Fact>,
    external: &BTreeMap<String, Domain>,
    mut allow: impl FnMut(&Fact, &Proof) -> bool,
    mut charge: impl FnMut() -> Result<(), E>,
) -> Result<Solution, Error<E>> {
    charge().map_err(Error::Interrupted)?;
    let mut graph = Graph::build(clauses, &mut charge)?;
    for fact in seeds {
        charge().map_err(Error::Interrupted)?;
        if fact.context != *context
            || !register(&mut graph.arities, &fact.row.0, fact.row.1.len())
        {
            return Err(Error::WrongInput);
        }
    }
    let mut solution = graph.schedule(external, &mut charge)?;
    solution.ranks.extend(seeds.iter().cloned().map(|fact| (fact, 0)));
    let mut layers = BTreeMap::<usize, BTreeMap<&str, &Clause>>::new();
    for clause in clauses {
        let level = solution.levels[&clause.positive.head.relation];
        layers.entry(level).or_default().insert(&clause.positive.id, clause);
    }

    let mut rank = 0usize;
    for rules in layers.into_values() {
        let mut index = join::Index::new(
            rules.values().map(|clause| clause.positive.clone()).collect(),
        ).map_err(Error::Join)?;
        let mut lower = BTreeMap::<String, Vec<Fact>>::new();
        let mut inputs = BTreeSet::new();
        for clause in rules.values() {
            for guard in &clause.guards {
                if solution.closed(&guard.relation) {
                    lower.entry(guard.relation.clone()).or_default();
                }
            }
            for atom in &clause.positive.body {
                inputs.insert(&atom.relation);
            }
        }
        let mut delta = BTreeSet::new();
        for fact in solution.ranks.keys() {
            charge().map_err(Error::Interrupted)?;
            if let Some(bucket) = lower.get_mut(&fact.row.0) {
                bucket.push(fact.clone());
            }
            if inputs.contains(&fact.row.0) {
                delta.insert(fact.clone());
            }
        }
        // All zero-weight cycles in the same layer share one frontier.
        // Nonmonotone tests above only consult strictly lower, frozen layers.
        while !delta.is_empty() {
            rank = rank.checked_add(1).ok_or(Error::InvalidProof)?;
            let proposals = index.advance(&delta, |_, _| true, &mut charge)
                .map_err(Error::Interrupted)?;
            delta.clear();
            for (fact, proofs) in proposals {
                for proof in proofs {
                    charge().map_err(Error::Interrupted)?;
                    let clause = rules.get(proof.rule.as_str()).ok_or(Error::InvalidProof)?;
                    if !clause.accepts(&proof, &lower, &mut charge)? || !allow(&fact, &proof) {
                        continue;
                    }
                    if proof.premises.is_empty() || proof.premises.iter().any(|parent| {
                        solution.ranks.get(parent).is_none_or(|r| *r >= rank)
                    }) {
                        return Err(Error::InvalidProof);
                    }
                    if !solution.ranks.contains_key(&fact) {
                        solution.ranks.insert(fact.clone(), rank);
                        solution.witnesses.insert(fact.clone(), proof.clone());
                        delta.insert(fact.clone());
                    }
                    solution.supports.entry(fact.clone()).or_default().insert(proof);
                }
            }
        }
    }
    charge().map_err(Error::Interrupted)?;
    Ok(solution)
}
