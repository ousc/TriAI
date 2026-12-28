//! Positive finite equations, specialized from Composition.lean. We retain
//! the least required child rank for each ordered trace and residual state.
use super::{Error, Gap, Port, Program, Step, Trace};
use std::collections::{BTreeMap, BTreeSet};

pub type Invariant = BTreeMap<Port, BTreeSet<Trace>>;
pub type Ranks = BTreeMap<Port, BTreeMap<Trace, u64>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strength { Upper, Exact }

/// Only the checker constructs a certificate. Neither strength is runtime
/// evidence. Even an exact prefix does not imply eventual delivery.
pub struct Certificate<'a> {
    program: &'a Program,
    candidate: &'a Invariant,
    ranks: Option<&'a Ranks>,
}

impl Certificate<'_> {
    pub fn program(&self) -> &Program { self.program }
    pub fn candidate(&self) -> &Invariant { self.candidate }
    pub fn ranks(&self) -> Option<&Ranks> { self.ranks }
    pub fn strength(&self) -> Strength {
        if self.ranks.is_some() { Strength::Exact } else { Strength::Upper }
    }
}

// None is a finite body with no recursive obligation, strictly weaker than
// even Some(0). Sequential composition takes max, alternative executions min.
type Layer = BTreeMap<Trace, Option<u64>>;

fn offer(rows: &mut Layer, trace: Trace, rank: Option<u64>) {
    rows.entry(trace).and_modify(|best| *best = (*best).min(rank)).or_insert(rank);
}

struct Checker<'a> {
    candidate: &'a Invariant,
    ranks: Option<&'a Ranks>,
    remaining: usize,
}

impl Checker<'_> {
    fn charge(&mut self, events: usize) -> Result<(), Error> {
        self.remaining = self.remaining.checked_sub(events.saturating_add(1)).ok_or(Error::Budget)?;
        Ok(())
    }

    fn advance(&mut self, rows: Layer, step: &Step) -> Result<Layer, Error> {
        let mut out = Layer::new();
        for (mut path, rank) in rows {
            self.charge(path.events.len())?;
            match step {
                Step::Test { state, passes } if *state == path.end && *passes =>
                    offer(&mut out, path, rank),
                Step::Update { from, to } if *from == path.end => {
                    path.end = *to;
                    offer(&mut out, path, rank);
                }
                Step::Emit { state, event } if *state == path.end => {
                    path.events.push(event.clone());
                    offer(&mut out, path, rank);
                }
                Step::Invoke { caller, site, callee, exit, returns } if *caller == path.end => {
                    let port = (*callee, *exit);
                    let candidate = self.candidate;
                    for child in candidate.get(&port).ok_or(Error::WrongDomain)? {
                        self.charge(path.events.len().saturating_add(child.events.len()))?;
                        // This call site's leave relation is the only possible
                        // continuation. Missing semantics cannot drop paths.
                        let end = match returns.get(&child.end) {
                            None => return Err(Error::Open(BTreeSet::from([Gap::MissingReturn(*site)]))),
                            Some(None) => continue,
                            Some(Some(state)) => *state,
                        };
                        let mut events = path.events.clone();
                        events.extend_from_slice(&child.events);
                        let need = self.ranks.map(|r| r[&port][child]);
                        offer(&mut out, Trace { events, end }, rank.max(need));
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

impl Program {
    /// Authority must independently bind the complete front-end expansion,
    /// including entry/exits, stack discipline, return maps and primitive
    /// semantics. No arm may be omitted on the candidate's instructions.
    pub fn certify<'a>(
        &'a self, candidate: &'a Invariant, ranks: Option<&'a Ranks>, budget: usize,
        authorize: impl FnOnce(&Program) -> bool,
    ) -> Result<Certificate<'a>, Error> {
        if !self.gaps.is_empty() { return Err(Error::Open(self.gaps.clone())); }
        if !authorize(self) { return Err(Error::Unapproved); }
        if !candidate.keys().eq(self.domain.ports.iter()) { return Err(Error::WrongDomain); }
        if let Some(r) = ranks && (!r.keys().eq(candidate.keys())
            || candidate.iter().any(|(port, rows)| !rows.iter().eq(r[port].keys())))
        { return Err(Error::Rank); }
        let mut checker = Checker { candidate, ranks, remaining: budget };
        for (port, bodies) in &self.bodies {
            checker.charge(0)?;
            let mut expanded = Layer::new();
            for body in bodies {
                checker.charge(0)?;
                let mut paths = Layer::from([(Trace { events: Vec::new(), end: port.0.initial }, None)]);
                for step in body {
                    if paths.is_empty() { break; }
                    paths = checker.advance(paths, step)?;
                }
                for (trace, need) in paths {
                    if !candidate[port].contains(&trace) {
                        return Err(Error::Coverage(Box::new(*port)));
                    }
                    offer(&mut expanded, trace, need);
                }
            }
            if let Some(all) = ranks {
                for (trace, &rank) in &all[port] {
                    checker.charge(trace.events.len())?;
                    let required = expanded.get(trace).ok_or(Error::Rank)?;
                    if required.is_some_and(|child| child >= rank) { return Err(Error::Rank); }
                }
            }
        }
        Ok(Certificate { program: self, candidate, ranks })
    }
}
