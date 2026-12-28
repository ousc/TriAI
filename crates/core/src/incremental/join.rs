//! Semi-naive positive joins within a frozen production context. Inputs are
//! validated facts, not candidate claims. A new rule version needs a new index.
use super::contributions::Contributions;
use crate::package::{Nat, Row};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term {
    Var(usize),
    Const(Nat),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Atom {
    pub relation: String,
    pub terms: Vec<Term>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub head: Atom,
    pub body: Vec<Atom>,
}

/// Context identifies one joint environment (target, revision and execution).
/// It is part of identity even for relations without arguments.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fact {
    pub context: Nat,
    pub row: Row,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Proof {
    pub rule: String,
    /// Same order and multiplicity as the body. Each premise references its
    /// semantic node, so replacing honey never requires copying proof trees.
    pub premises: Vec<Fact>,
}

pub type Derived = BTreeMap<Fact, BTreeSet<Proof>>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidRule,
    DuplicateRule,
    Arity,
    UnboundVariable,
}

type Bindings<'a> = BTreeMap<usize, &'a Nat>;
type Rows = BTreeSet<Arc<Fact>>;
type Position = (usize, usize);
type Slots = BTreeMap<(Position, Nat), Bucket>;
type Downstream = BTreeMap<Fact, BTreeSet<Fact>>;

#[derive(Default)]
struct Bucket {
    rows: Rows,
    columns: BTreeMap<(usize, Nat), Rows>,
}

impl Bucket {
    // Pick the narrowest bound column, then unify all remaining terms.
    fn lookup(&self, atom: &Atom, bound: &Bindings<'_>) -> Option<&Rows> {
        let mut best = &self.rows;
        for (column, term) in atom.terms.iter().enumerate() {
            let Term::Var(key) = term else { continue };
            let Some(value) = bound.get(key) else { continue };
            let rows = self.columns.get(&(column, (*value).clone()))?;
            if rows.len() < best.len() {
                best = rows;
            }
        }
        Some(best)
    }
}

fn bind<'a>(
    atom: &Atom,
    fact: &'a Fact,
    bound: &mut Bindings<'a>,
    trail: &mut Vec<usize>,
) -> bool {
    if atom.relation != fact.row.0 || atom.terms.len() != fact.row.1.len() {
        return false;
    }
    for (term, value) in atom.terms.iter().zip(&fact.row.1) {
        match term {
            Term::Const(n) if n != value => return false,
            Term::Const(_) => {}
            Term::Var(key) => {
                if let Some(old) = bound.get(key) {
                    if *old != value {
                        return false;
                    }
                } else {
                    bound.insert(*key, value);
                    trail.push(*key);
                }
            }
        }
    }
    true
}

pub struct Index {
    rules: Vec<Rule>,
    consumers: BTreeMap<String, Vec<Position>>,
    seen: Rows,
    slots: Slots,
    downstream: Downstream,
}

impl Index {
    /// Empty bodies belong to the external seed set. All generated values
    /// must come from a constant or a variable bound by a positive premise.
    pub fn new(rules: Vec<Rule>) -> Result<Self, Error> {
        let mut ids = BTreeSet::new();
        let mut arity = BTreeMap::new();
        let mut consumers = BTreeMap::<String, Vec<Position>>::new();
        for (r, rule) in rules.iter().enumerate() {
            if rule.id.trim().is_empty() || rule.body.is_empty() {
                return Err(Error::InvalidRule);
            }
            if !ids.insert(&rule.id) {
                return Err(Error::DuplicateRule);
            }
            for atom in rule.body.iter().chain([&rule.head]) {
                if atom.relation.trim().is_empty() {
                    return Err(Error::InvalidRule);
                }
                if arity
                    .insert(&atom.relation, atom.terms.len())
                    .is_some_and(|n| n != atom.terms.len())
                {
                    return Err(Error::Arity);
                }
            }
            let mut vars = BTreeSet::new();
            for (i, atom) in rule.body.iter().enumerate() {
                consumers.entry(atom.relation.clone()).or_default().push((r, i));
                for term in &atom.terms {
                    if let Term::Var(key) = term {
                        vars.insert(*key);
                    }
                }
            }
            if rule.head.terms.iter().any(|t| matches!(t, Term::Var(k) if !vars.contains(k))) {
                return Err(Error::UnboundVariable);
            }
        }
        Ok(Self {
            rules,
            consumers,
            seen: Rows::new(),
            slots: Slots::new(),
            downstream: BTreeMap::new(),
        })
    }

    /// Feed only newly accepted semantic facts into the next round. Always
    /// retain new proofs, including proofs for already established heads.
    /// The joint guard is evaluated with the complete ordered tuple and
    /// must be stable throughout this index's lifetime.
    pub fn advance<E>(
        &mut self,
        delta: &BTreeSet<Fact>,
        mut allow: impl FnMut(&Fact, &Proof) -> bool,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Derived, E> {
        let mut fresh = Rows::new();
        let mut added = Slots::new();
        for fact in delta {
            charge()?;
            if self.seen.contains(fact) {
                continue;
            }
            let Some(positions) = self.consumers.get(&fact.row.0) else { continue };
            let fact = Arc::new(fact.clone());
            for &(r, i) in positions {
                charge()?;
                let atom = &self.rules[r].body[i];
                if !bind(atom, &fact, &mut Bindings::new(), &mut Vec::new()) {
                    continue;
                }
                let slot = added.entry(((r, i), fact.context.clone())).or_default();
                slot.rows.insert(fact.clone());
                for (column, term) in atom.terms.iter().enumerate() {
                    if matches!(term, Term::Var(_)) {
                        charge()?;
                        slot.columns.entry((column, fact.row.1[column].clone()))
                            .or_default().insert(fact.clone());
                    }
                }
            }
            fresh.insert(fact);
        }

        let mut derived = Derived::new();
        let mut edges = BTreeSet::new();
        for ((position, _), slot) in &added {
            let join = Join {
                rule: &self.rules[position.0],
                pivot: *position,
                old: &self.slots,
                new: &added,
            };
            for anchor in &slot.rows {
                charge()?;
                join.expand(anchor, &mut charge, |head, proof| {
                    if allow(&head, &proof) {
                        for premise in &proof.premises {
                            edges.insert((premise.clone(), head.clone()));
                        }
                        derived.entry(head).or_default().insert(proof);
                    }
                })?;
            }
        }
        // No fallible work after this point. An interrupted round leaves the
        // previous index intact, including its explanation dependencies.
        charge()?;
        self.seen.extend(fresh);
        for (key, bucket) in added {
            let old = self.slots.entry(key).or_default();
            old.rows.extend(bucket.rows);
            for (key, values) in bucket.columns {
                old.columns.entry(key).or_default().extend(values);
            }
        }
        for (premise, head) in edges {
            self.downstream.entry(premise).or_default().insert(head);
        }
        Ok(derived)
    }

    /// Reattach source bytes from the successor for these semantic nodes,
    /// even when no membership changed. Retractions require retraction of
    /// affected proofs by the scheduler before reusing any positive index.
    pub fn refresh_honey<E>(
        &self,
        context: &Nat,
        changes: &Contributions,
        charge: impl FnMut() -> Result<(), E>,
    ) -> Result<BTreeSet<Fact>, E> {
        affected(&self.downstream, context, changes, charge)
    }
}

/// Across strata, use only proofs accepted after checking joint guards.
/// This follows positive premises. Nonmonotone guard reads (including empty
/// ranges) have separate subscriptions, not positive proof nodes.
pub fn refresh_derived_honey<E>(
    supports: &Derived,
    context: &Nat,
    changes: &Contributions,
    mut charge: impl FnMut() -> Result<(), E>,
) -> Result<BTreeSet<Fact>, E> {
    let mut downstream = Downstream::new();
    for (head, proofs) in supports {
        charge()?;
        if &head.context == context {
            for proof in proofs {
                for premise in &proof.premises {
                    charge()?;
                    downstream.entry(premise.clone()).or_default().insert(head.clone());
                }
            }
        }
    }
    affected(&downstream, context, changes, charge)
}

fn affected<E>(
    downstream: &Downstream,
    context: &Nat,
    changes: &Contributions,
    mut charge: impl FnMut() -> Result<(), E>,
) -> Result<BTreeSet<Fact>, E> {
    let mut pending = BTreeSet::new();
    for source in changes.added.iter().chain(&changes.withdrawn) {
        charge()?;
        pending.insert(Fact { context: context.clone(), row: source.0.clone() });
    }
    let mut dirty = BTreeSet::new();
    while let Some(node) = pending.pop_first() {
        charge()?;
        if dirty.insert(node.clone()) {
            for next in downstream.get(&node).into_iter().flatten() {
                charge()?;
                pending.insert(next.clone());
            }
        }
    }
    Ok(dirty)
}

struct Join<'a> {
    rule: &'a Rule,
    pivot: Position,
    old: &'a Slots,
    new: &'a Slots,
}

struct Frame<'a> {
    position: usize,
    keep: usize,
    rows: Box<dyn Iterator<Item = &'a Arc<Fact>> + 'a>,
}

impl Join<'_> {
    fn frame(&self, position: usize, context: &Nat, bound: &Bindings<'_>, keep: usize) -> Frame<'_> {
        let (r, pivot) = self.pivot;
        let key = ((r, position), context.clone());
        let atom = &self.rule.body[position];
        let old = self.old.get(&key).and_then(|slot| slot.lookup(atom, bound));
        // Exactly one pivot per tuple: the leftmost fresh occurrence.
        // Positions before it use old rows only; later ones may use either.
        let new = if position > pivot {
            self.new.get(&key).and_then(|slot| slot.lookup(atom, bound))
        } else {
            None
        };
        Frame {
            position,
            keep,
            rows: Box::new(old.into_iter().chain(new).flatten()),
        }
    }

    fn expand<E>(
        &self,
        anchor: &Fact,
        charge: &mut impl FnMut() -> Result<(), E>,
        mut emit: impl FnMut(Fact, Proof),
    ) -> Result<(), E> {
        let body = &self.rule.body;
        let pivot = self.pivot.1;
        let mut bound = Bindings::new();
        let mut trail = Vec::new();
        if !bind(&body[pivot], anchor, &mut bound, &mut trail) {
            return Ok(());
        }
        // Use an explicit stack: rule length is not a Rust recursion limit.
        // Each frame undoes only the bindings made since its lookup.
        let mut selected = vec![anchor; body.len()];
        let mut stack = Vec::new();
        let mut next = 0;
        loop {
            if next == pivot {
                next += 1;
            }
            if next < body.len() {
                charge()?;
                stack.push(self.frame(next, &anchor.context, &bound, trail.len()));
            } else {
                charge()?;
                let mut args = Vec::new();
                for term in &self.rule.head.terms {
                    charge()?;
                    args.push(match term {
                        Term::Const(n) => n.clone(),
                        Term::Var(key) => bound[key].clone(),
                    });
                }
                let mut premises = Vec::new();
                for &fact in &selected {
                    charge()?;
                    premises.push(fact.clone());
                }
                emit(
                    Fact {
                        context: anchor.context.clone(),
                        row: (self.rule.head.relation.clone(), args),
                    },
                    Proof { rule: self.rule.id.clone(), premises },
                );
            }

            loop {
                let Some(frame) = stack.last_mut() else { return Ok(()) };
                charge()?;
                for key in trail.drain(frame.keep..) {
                    bound.remove(&key);
                }
                let Some(fact) = frame.rows.next() else {
                    stack.pop();
                    continue;
                };
                if bind(&body[frame.position], fact, &mut bound, &mut trail) {
                    selected[frame.position] = fact;
                    next = frame.position + 1;
                    break;
                }
            }
        }
    }
}
