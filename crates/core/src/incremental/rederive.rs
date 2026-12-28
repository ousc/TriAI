//! Withdraw one sufficient source as a unit. A program and context are
//! immutable here: changing the rules, coverage frontier, host checks or
//! execution context requires a fresh build, not a source-only transition.

use super::{
    contributions::Contributions,
    join::{Fact, Proof},
    strata::{self, Clause, Domain, Solution},
};
use crate::package::{Nat, Source};
use std::collections::{BTreeMap, BTreeSet};

/// The host verifies the archived report and supplies the transitive set of
/// required material and premise identities. Independent alternatives are
/// separate Source entries, never additional elements of the same set.
pub type Material = [u8; 32];
pub type Inventory = BTreeMap<Source, BTreeSet<Material>>;

#[derive(Debug)]
pub enum Error<E> {
    InvalidGroup,
    StaleSource,
    Interrupted(E),
    Solve(strata::Error<E>),
}

#[derive(Debug)]
pub struct State<'a> {
    context: Nat,
    clauses: &'a [Clause],
    domains: &'a BTreeMap<String, Domain>,
    groups: Inventory,
    solution: Solution,
}

#[derive(Debug)]
pub struct Transition<'a> {
    pub next: State<'a>,
    /// Includes sources lost through indirect material withdrawal.
    pub sources: Contributions,
    pub inserted: BTreeSet<Fact>,
    pub removed: BTreeSet<Fact>,
    /// Refresh explanations here even if every member survived.
    pub revisited: BTreeSet<String>,
}

fn check_group<E>(source: &Source, materials: &BTreeSet<Material>) -> Result<(), Error<E>> {
    let (row, _, _, _, _) = source;
    if materials.is_empty() || row.0.trim().is_empty()
        || source.2 > source.3 || source.4.trim().is_empty()
    {
        return Err(Error::InvalidGroup);
    }
    Ok(())
}

// Include all suppliers to each affected head as well as their consumers.
// This conservative cut may replay more than a single SCC but has no incoming
// derived facts. A previous proof can never leak across it as an external seed.
fn connected<E>(
    clauses: &[Clause],
    changed: &Contributions,
    charge: &mut impl FnMut() -> Result<(), E>,
) -> Result<BTreeSet<String>, Error<E>> {
    let mut adjacent = BTreeMap::<&str, BTreeSet<&str>>::new();
    for clause in clauses {
        let head = clause.positive.head.relation.as_str();
        let positive = clause.positive.body.iter().map(|atom| atom.relation.as_str());
        let guards = clause.guards.iter().map(|guard| guard.relation.as_str());
        for input in positive.chain(guards) {
            charge().map_err(Error::Interrupted)?;
            adjacent.entry(head).or_default().insert(input);
            adjacent.entry(input).or_default().insert(head);
        }
    }
    let mut pending: Vec<_> = changed.withdrawn.iter().chain(&changed.added)
        .map(|(row, ..)| row.0.as_str()).collect();
    let mut seen = BTreeSet::new();
    while let Some(relation) = pending.pop() {
        charge().map_err(Error::Interrupted)?;
        if seen.insert(relation.to_owned()) {
            pending.extend(adjacent.get(relation).into_iter().flatten().copied());
        }
    }
    Ok(seen)
}

fn seed(context: &Nat, source: &Source) -> Fact {
    Fact { context: context.clone(), row: source.0.clone() }
}

impl<'a> State<'a> {
    /// Only externally verified reports enter groups. Derivations are kept
    /// separately in Solution, including those for externally supported rows.
    pub fn build<E>(
        context: Nat,
        clauses: &'a [Clause],
        domains: &'a BTreeMap<String, Domain>,
        groups: Inventory,
        allow: impl FnMut(&Fact, &Proof) -> bool,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, Error<E>> {
        let mut seeds = BTreeSet::new();
        for (source, materials) in &groups {
            charge().map_err(Error::Interrupted)?;
            check_group(source, materials)?;
            seeds.insert(seed(&context, source));
        }
        let solution = strata::solve(&context, clauses, &seeds, domains, allow, charge)
            .map_err(Error::Solve)?;
        Ok(Self { context, clauses, domains, groups, solution })
    }

    pub fn groups(&self) -> &Inventory {
        &self.groups
    }

    pub fn solution(&self) -> &Solution {
        &self.solution
    }

    /// Use CommitPlan::contributions() for a checked parent/child transition.
    /// Resolve each new source against the successor's verified archive. A
    /// revoked premise invalidates the whole report, even across multiple
    /// rows. The caller must reconcile the effective delta before publishing.
    pub fn apply<E>(
        &self,
        changes: &Contributions,
        revoked: &BTreeSet<Material>,
        mut resolve: impl FnMut(&Source) -> Option<BTreeSet<Material>>,
        allow: impl FnMut(&Fact, &Proof) -> bool,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Transition<'a>, Error<E>> {
        let mut groups = Inventory::new();
        let mut removed: BTreeSet<_> = changes.withdrawn.iter().collect();
        for (source, materials) in &self.groups {
            charge().map_err(Error::Interrupted)?;
            if !removed.remove(source) && materials.is_disjoint(revoked) {
                groups.insert(source.clone(), materials.clone());
            }
        }
        if !removed.is_empty() {
            return Err(Error::StaleSource);
        }
        for source in changes.added.iter().collect::<BTreeSet<_>>() {
            charge().map_err(Error::Interrupted)?;
            let materials = resolve(source).ok_or(Error::InvalidGroup)?;
            check_group(source, &materials)?;
            if !materials.is_disjoint(revoked)
                || self.groups.get(source).is_some_and(|old| old != &materials)
            {
                return Err(Error::InvalidGroup);
            }
            groups.insert(source.clone(), materials);
        }
        let sources = Contributions {
            withdrawn: self.groups.keys().filter(|s| !groups.contains_key(*s)).cloned().collect(),
            added: groups.keys().filter(|s| !self.groups.contains_key(*s)).cloned().collect(),
        };
        let revisited = connected(self.clauses, &sources, &mut charge)?;
        let clauses: Vec<_> = self.clauses.iter()
            .filter(|c| revisited.contains(&c.positive.head.relation))
            .cloned().collect();
        let mut seeds = BTreeSet::new();
        for source in groups.keys() {
            charge().map_err(Error::Interrupted)?;
            if revisited.contains(&(source.0).0) {
                seeds.insert(seed(&self.context, source));
            }
        }
        let mut result = strata::solve(
            &self.context, &clauses, &seeds, self.domains, allow, &mut charge,
        ).map_err(Error::Solve)?;
        for (relation, level) in &self.solution.levels {
            charge().map_err(Error::Interrupted)?;
            if !revisited.contains(relation) {
                result.levels.insert(relation.clone(), *level);
                if let Some(reason) = self.solution.unknown.get(relation) {
                    result.unknown.insert(relation.clone(), reason.clone());
                }
            }
        }
        let mut deleted = BTreeSet::new();
        for (fact, rank) in &self.solution.ranks {
            charge().map_err(Error::Interrupted)?;
            if revisited.contains(&fact.row.0) {
                if !result.ranks.contains_key(fact) {
                    deleted.insert(fact.clone());
                }
                continue;
            }
            result.ranks.insert(fact.clone(), *rank);
            if let Some(witness) = self.solution.witnesses.get(fact) {
                result.witnesses.insert(fact.clone(), witness.clone());
            }
            if let Some(proofs) = self.solution.supports.get(fact) {
                result.supports.insert(fact.clone(), proofs.clone());
            }
        }
        let mut inserted = BTreeSet::new();
        for fact in result.ranks.keys() {
            charge().map_err(Error::Interrupted)?;
            if !self.solution.ranks.contains_key(fact) {
                inserted.insert(fact.clone());
            }
        }
        let next = State {
            context: self.context.clone(),
            clauses: self.clauses,
            domains: self.domains,
            groups,
            solution: result,
        };
        Ok(Transition { next, sources, inserted, removed: deleted, revisited })
    }
}
