//! S15 directed migration audit. R49 is read only. Candidate coverage,
//! occurrence coverage and closure of a contract domain are distinct proofs.
use super::{Comparison, DigestId, impact};
use std::{collections::{BTreeMap, BTreeSet}, sync::atomic::{AtomicBool, Ordering}};
use triai_core::{
    interpreter::{Evaluator, RequestError},
    package::{EvidenceVerifier, Nat, Package, Source},
    plan::Plan,
};

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct Usage {
    pub declaration: Nat,
    pub occurrence: Nat,
}

pub struct Scope {
    pub candidates: BTreeSet<Nat>,
    /// Independent receipt for the complete set for this use in this pair.
    pub coverage: Option<DigestId>,
}

pub struct Input<'a> {
    /// A joint archive with one dictionary for both snapshots.
    pub archive: &'a Package,
    pub change: Nat,
    pub baseline: Nat,
    pub target: Nat,
    pub uses: BTreeMap<Usage, Scope>,
}

pub trait Host: EvidenceVerifier {
    /// Check the two manifest bindings, joint dictionary, directed archive,
    /// use inventory and all coverage receipts against the frozen comparison.
    /// R49 sources must be human judgements; suggestions cannot authorize one.
    fn authorize(&self, pair: &Comparison<'_>, facts: &impact::Report<'_>, input: &Input<'_>) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Archive,
    Direction,
    Scope,
    Inconsistent,
    Query(RequestError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mapping {
    Pending,
    Conflict,
    Confirmed(Nat),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub mapping: Mapping,
    pub confirmed: BTreeSet<Nat>,
    pub denied: BTreeSet<Nat>,
    pub coverage: Option<DigestId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Open,
    Compatible,
    Incompatible,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Witness {
    Precondition { input: Nat },
    Guarantee { input: Nat, output: Nat },
}

#[derive(Debug)]
pub struct Contract<'a> {
    pub verdict: Verdict,
    /// Present in both preconditions. For each such input retain the new
    /// outputs also known to be permitted by the old guarantee.
    pub checked: BTreeMap<Nat, BTreeSet<Nat>>,
    pub witnesses: BTreeSet<Witness>,
    /// Includes the completeDomain certificate when absence is relied on.
    pub sources: BTreeSet<&'a Source>,
}

pub struct Audit<'a> {
    /// Publication of the independently proven delta does not wait for R49.
    pub facts: &'a impact::Report<'a>,
    pub archive: &'a Package,
    pub change: Nat,
    pub versions: (Nat, Nat),
    pub occurrence_coverage: bool,
    pub uses: BTreeMap<Usage, Review>,
    pub contracts: BTreeMap<(Nat, Nat), Contract<'a>>,
}

fn cancelled(signal: &AtomicBool) -> Result<(), Error> {
    if signal.load(Ordering::Relaxed) {
        return Err(Error::Query(RequestError::Cancelled));
    }
    Ok(())
}

#[derive(Default)]
struct Cases<'a> {
    pre: BTreeSet<Nat>,
    post: BTreeMap<Nat, BTreeSet<Nat>>,
    sources: BTreeSet<&'a Source>,
}

#[derive(Default)]
struct Tables<'a> {
    cases: BTreeMap<Nat, Cases<'a>>,
    closure: BTreeMap<(Nat, Nat), BTreeSet<&'a Source>>,
    kinds: BTreeSet<(Nat, Nat)>,
    proposed: BTreeMap<Nat, BTreeSet<Nat>>,
    advice: BTreeMap<Nat, BTreeSet<Nat>>,
    veto: BTreeSet<(Nat, Nat)>,
    occurrence_coverage: bool,
}

impl<'a> Tables<'a> {
    fn read(input: &Input<'a>, signal: &AtomicBool) -> Result<Self, Error> {
        let mut tables = Self::default();
        // A negative-only use vote does not trigger R84, but it blocks
        // chooseMove's unique-declaration fallback. Respect both clocks.
        let clock = input.archive.rows.iter().find_map(|(name, args)| match args.as_slice() {
            [snap, valid, known] if name == "asOf" && snap == &input.target => Some((valid, known)),
            _ => None,
        });
        let mut visible = BTreeSet::new();
        if let Some((valid, known)) = clock {
            for (name, args) in &input.archive.rows {
                cancelled(signal)?;
                if let [ev, lo, hi, arrived, withdrawn] = args.as_slice() {
                    if name == "envelope" && lo <= valid && valid < hi
                        && arrived <= known && known < withdrawn {
                        visible.insert(ev.clone());
                    }
                }
            }
        }
        for source in &input.archive.sources {
            cancelled(signal)?;
            let (name, args) = &source.0;
            match (name.as_str(), args.as_slice()) {
                ("preCase", [d, x]) => {
                    let cases = tables.cases.entry(d.clone()).or_default();
                    cases.pre.insert(x.clone());
                    cases.sources.insert(source);
                }
                ("postCase", [d, x, y]) => {
                    let cases = tables.cases.entry(d.clone()).or_default();
                    cases.post.entry(x.clone()).or_default().insert(y.clone());
                    cases.sources.insert(source);
                }
                ("completeDomain", [a, b]) => {
                    tables.closure.entry((a.clone(), b.clone())).or_default().insert(source);
                }
                ("declKind", [snapshot, d, _]) => {
                    tables.kinds.insert((snapshot.clone(), d.clone()));
                }
                ("judgement", [_, old, left, new, right, _])
                    if *old == input.baseline && *new == input.target => {
                    tables.proposed.entry(left.clone()).or_default().insert(right.clone());
                }
                ("migrationAdvice", [ev, change, site, dest, sign]) if change == &input.change => {
                    tables.advice.entry(site.clone()).or_default().insert(dest.clone());
                    if *sign == Nat::from(0) && visible.contains(ev) {
                        tables.veto.insert((site.clone(), dest.clone()));
                    }
                }
                ("completeOccurrenceMap", [change]) if change == &input.change => {
                    tables.occurrence_coverage = true;
                }
                _ => {}
            }
        }
        Ok(tables)
    }

    fn contract(
        &self, key: &(Nat, Nat), signal: &AtomicBool,
    ) -> Result<Contract<'a>, Error> {
        let empty = Cases::default();
        let old = self.cases.get(&key.0).unwrap_or(&empty);
        let new = self.cases.get(&key.1).unwrap_or(&empty);
        let closure = self.closure.get(key);
        let mut result = Contract {
            verdict: Verdict::Open,
            checked: BTreeMap::new(),
            witnesses: BTreeSet::new(),
            sources: old.sources.union(&new.sources).copied().collect(),
        };
        // R41: only old-admissible inputs constrain the replacement.
        // Unknown membership in an open table cannot refute an implication.
        for x in &old.pre {
            cancelled(signal)?;
            if !new.pre.contains(x) {
                if closure.is_some() {
                    result.witnesses.insert(Witness::Precondition { input: x.clone() });
                }
                continue;
            }
            let checked = result.checked.entry(x.clone()).or_default();
            for y in new.post.get(x).into_iter().flatten() {
                cancelled(signal)?;
                if old.post.get(x).is_some_and(|outputs| outputs.contains(y)) {
                    checked.insert(y.clone());
                } else if closure.is_some() {
                    result.witnesses.insert(Witness::Guarantee { input: x.clone(), output: y.clone() });
                }
            }
        }
        if let Some(proof) = closure {
            result.sources.extend(proof.iter().copied());
            result.verdict = if result.witnesses.is_empty() {
                Verdict::Compatible
            } else {
                Verdict::Incompatible
            };
        }
        Ok(result)
    }
}

pub fn verify<'a>(
    pair: &Comparison<'_>, facts: &'a impact::Report<'a>, input: &Input<'a>,
    host: &impl Host, budget: usize, signal: &AtomicBool,
) -> Result<Audit<'a>, Error> {
    subset(pair, facts, input, host, budget, signal, |_| true)
}

/// Always authenticate the entire inventory, including omitted competitors.
/// Filtering limits evaluation, never the inputs to a predicate.
pub(super) fn subset<'a>(
    pair: &Comparison<'_>, facts: &'a impact::Report<'a>, input: &Input<'a>,
    host: &impl Host, budget: usize, signal: &AtomicBool, selected: impl Fn(&Usage) -> bool,
) -> Result<Audit<'a>, Error> {
    cancelled(signal)?;
    if !host.authorize(pair, facts, input) { return Err(Error::Unauthorized); }
    let p = input.archive;
    p.verify_evidence(host).map_err(|_| Error::Archive)?;
    let plan = Plan::embedded().map_err(|_| Error::Archive)?;
    let eval = Evaluator::new(&plan, &p.ids, &p.rows, budget)
        .map_err(|e| Error::Query(RequestError::Evaluation(e)))?.with_cancellation(signal);
    let ask = |rule: &str, args: &[Nat]| eval.member(rule, args).map_err(Error::Query);
    let (change, old, new) = (&input.change, &input.baseline, &input.target);
    if old == new || !ask("R48", &[change.clone(), old.clone(), new.clone()])? {
        return Err(Error::Direction);
    }
    let tables = Tables::read(input, signal)?;
    let mut audit = Audit {
        facts, archive: p, change: change.clone(), versions: (old.clone(), new.clone()),
        occurrence_coverage: tables.occurrence_coverage,
        uses: BTreeMap::new(), contracts: BTreeMap::new(),
    };
    for (usage, scope) in &input.uses {
        cancelled(signal)?;
        if !selected(usage) { continue; }
        let (decl, site) = (&usage.declaration, &usage.occurrence);
        if !tables.kinds.contains(&(old.clone(), decl.clone()))
            || !ask("R11", &[old.clone(), decl.clone(), site.clone()])?
            || scope.candidates.iter().any(|dest| !tables.kinds.contains(&(new.clone(), dest.clone()))) {
            return Err(Error::Scope);
        }
        let mut confirmed = BTreeSet::new();
        let mut denied = BTreeSet::new();
        // Inspect every formal ruling, even if absent from a supplied shortlist.
        for dest in tables.proposed.get(decl).into_iter().flatten() {
            let vote = |sign: u64| ask("R49",
                &[change.clone(), decl.clone(), dest.clone(), sign.into()]);
            if vote(1)? { confirmed.insert(dest.clone()); }
            if vote(0)? { denied.insert(dest.clone()); }
        }
        let args = [change.clone(), site.clone()];
        let mut selected = None;
        for dest in tables.advice.get(site).into_iter().flatten() {
            if ask("R83", &[change.clone(), site.clone(), dest.clone()])? {
                selected = Some(dest.clone());
            }
        }
        let mapping = if confirmed.is_empty() {
            Mapping::Pending
        } else if !confirmed.is_disjoint(&denied) || ask("R84", &args)? {
            Mapping::Conflict
        } else if scope.coverage.is_none() || !confirmed.is_subset(&scope.candidates)
            || (confirmed.len() > 1 && ask("R85", &args)?) {
            Mapping::Pending
        } else if let Some(dest) = selected {
            if confirmed.contains(&dest) { Mapping::Confirmed(dest) } else { Mapping::Pending }
        } else if confirmed.len() == 1 {
            let dest = confirmed.first().ok_or(Error::Scope)?;
            if tables.veto.contains(&(site.clone(), dest.clone())) {
                Mapping::Pending
            } else {
                Mapping::Confirmed(dest.clone())
            }
        } else {
            Mapping::Pending
        };
        if let Mapping::Confirmed(dest) = &mapping {
            let key = (decl.clone(), dest.clone());
            if !audit.contracts.contains_key(&key) {
                let contract = tables.contract(&key, signal)?;
                if contract.verdict != Verdict::Open
                    && ask("R41", &[decl.clone(), dest.clone()])?
                        != (contract.verdict == Verdict::Compatible) {
                    return Err(Error::Inconsistent);
                }
                audit.contracts.insert(key, contract);
            }
        }
        audit.uses.insert(usage.clone(), Review {
            mapping, confirmed, denied, coverage: scope.coverage,
        });
    }
    cancelled(signal)?;
    Ok(audit)
}
