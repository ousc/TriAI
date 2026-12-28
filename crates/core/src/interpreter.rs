//! Small-domain reference evaluator. A budget failure is never a negative result.
use crate::{
    package::{Nat, Row, validate_base},
    paths::Adjacency,
    plan::{Expr, Plan, Term},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
#[path = "../../../tools/rules/coverage/probes.rs"]
mod coverage;

#[derive(Debug, PartialEq, Eq)]
pub enum EvalError {
    InvalidBase,
    InvalidRule,
    Budget,
}

/// A request may stop independently of the evaluator's work limit.
#[derive(Debug, PartialEq, Eq)]
pub enum RequestError {
    Cancelled,
    Evaluation(EvalError),
}

struct Cancellation<'a> {
    requested: &'a AtomicBool,
    observed: Cell<bool>,
}

/// Own the evaluator for one request. The inner evaluator is private so that
/// cancellation cannot be mistaken for a legacy budget error by the caller.
pub struct CancellableEvaluator<'a>(Evaluator<'a>);

impl CancellableEvaluator<'_> {
    fn finish<T>(&self, result: Result<T, EvalError>) -> Result<T, RequestError> {
        if self.0.cancelled() {
            Err(RequestError::Cancelled)
        } else {
            result.map_err(RequestError::Evaluation)
        }
    }

    pub fn member(&self, name: &str, args: &[Nat]) -> Result<bool, RequestError> {
        self.finish(self.0.member(name, args))
    }

    pub fn snapshot_horn(&self, snapshot: &Nat) -> Result<crate::horn::Horn<&Nat>, RequestError> {
        self.finish(self.0.snapshot_horn(snapshot))
    }

    /// Use one budget for grounding, saturation and the exported witness.
    pub fn certificate<'s>(
        &'s self,
        snapshot: &Nat,
        claim: &'s Nat,
    ) -> Result<Option<Vec<crate::horn::Step<&'s Nat>>>, RequestError> {
        let horn = self.snapshot_horn(snapshot)?;
        self.finish(horn.try_certificate(&claim, || self.0.tick()))
    }
}

pub struct Evaluator<'a> {
    plan: &'a Plan,
    pub(crate) ids: &'a [Nat],
    tables: BTreeMap<String, Vec<Vec<Nat>>>,
    #[cfg(test)]
    probes: RefCell<BTreeSet<String>>,
    #[cfg(test)]
    scan_count: Cell<usize>,
    #[cfg(test)]
    exhaustive: bool,
    memo: RefCell<BTreeMap<Row, bool>>,
    remaining: Cell<usize>,
    cancellation: Option<Cancellation<'a>>,
    adjacency: Adjacency<Nat>,
    lost_bindings: RefCell<BTreeMap<Nat, BTreeSet<Nat>>>,
    // Each evaluator owns one immutable base, so the target is sufficient
    // as the cache key. A different release always starts with empty solutions.
    pub(crate) types: RefCell<BTreeMap<Nat, crate::typed::TypeSolution<Nat>>>,
    pub(crate) flows: crate::special::FlowCache<'a>,
}

fn term(t: &Term, frame: &[Nat]) -> Nat {
    match t {
        Term::Var { slot } => frame[*slot].clone(),
        Term::Nat { value } => value.clone(),
        Term::Add { args } => Nat(term(&args[0], frame).0 + term(&args[1], frame).0),
        Term::Mul { args } => Nat(term(&args[0], frame).0 * term(&args[1], frame).0),
    }
}

impl<'a> Evaluator<'a> {
    pub fn new(
        plan: &'a Plan,
        ids: &'a [Nat],
        rows: &[Row],
        budget: usize,
    ) -> Result<Self, EvalError> {
        validate_base(ids, rows).map_err(|_| EvalError::InvalidBase)?;
        let mut tables = BTreeMap::<String, Vec<Vec<Nat>>>::new();
        for (name, values) in rows {
            tables.entry(name.clone()).or_default().push(values.clone());
        }
        for table in tables.values_mut() {
            table.sort();
            table.dedup();
        }
        Ok(Self {
            plan,
            ids,
            tables,
            #[cfg(test)]
            probes: RefCell::default(),
            #[cfg(test)]
            scan_count: Cell::new(0),
            #[cfg(test)]
            exhaustive: false,
            memo: RefCell::default(),
            remaining: Cell::new(budget),
            cancellation: None,
            adjacency: Adjacency::new(),
            lost_bindings: RefCell::default(),
            types: RefCell::default(),
            flows: crate::special::FlowCache::default(),
        })
    }
    pub fn with_cancellation(mut self, requested: &'a AtomicBool) -> CancellableEvaluator<'a> {
        self.cancellation = Some(Cancellation {
            requested,
            observed: Cell::new(false),
        });
        CancellableEvaluator(self)
    }

    fn cancelled(&self) -> bool {
        self.cancellation.as_ref().is_some_and(|flag| {
            if flag.requested.load(Ordering::Acquire) {
                flag.observed.set(true);
            }
            flag.observed.get()
        })
    }

    pub(crate) fn check_running(&self) -> Result<(), EvalError> {
        if self.cancelled() {
            // Unwind the existing fallible evaluator. Only CancellableEvaluator
            // can install this flag, and finish translates the latched stop.
            return Err(EvalError::Budget);
        }
        Ok(())
    }

    pub(crate) fn tick(&self) -> Result<(), EvalError> {
        self.check_running()?;
        self.remaining.set(
            self.remaining
                .get()
                .checked_sub(1)
                .ok_or(EvalError::Budget)?,
        );
        Ok(())
    }
    pub(crate) fn scan_rows(&self, name: &str) -> &[Vec<Nat>] {
        #[cfg(test)]
        {
            self.probes.borrow_mut().insert(name.to_owned());
            self.scan_count.set(self.scan_count.get() + 1);
        }
        self.tables.get(name).map(Vec::as_slice).unwrap_or_default()
    }
    pub fn member(&self, name: &str, args: &[Nat]) -> Result<bool, EvalError> {
        if self.plan.arity(name) != Some(args.len()) {
            return Err(EvalError::InvalidRule);
        }
        // Both select and ask (including honey summaries) use this entry.
        // A failed projection must never become an empty cached answer.
        if let ("R53", [change, site], true) = (name, args, self.plan.embedded_rules) {
            self.tick()?;
            if let Some(lost) = self.lost_bindings.borrow().get(change) {
                return Ok(lost.contains(site));
            }
            let lost = self.binding_losses(change)?;
            let answer = lost.contains(site);
            self.lost_bindings.borrow_mut().insert(change.clone(), lost);
            return Ok(answer);
        }
        self.call(name, args)
    }
    pub(crate) fn call(&self, name: &str, args: &[Nat]) -> Result<bool, EvalError> {
        self.tick()?;
        let key = (name.to_owned(), args.to_vec());
        if let Some(value) = self.memo.borrow().get(&key) {
            return Ok(*value);
        }
        let rule = self.plan.rule(name).ok_or(EvalError::InvalidRule)?;
        if args.len() != rule.params.len() {
            return Err(EvalError::InvalidRule);
        }
        let result = self.eval(&rule.body, &mut args.to_vec())?;
        self.check_running()?;
        self.memo.borrow_mut().insert(key, result);
        Ok(result)
    }
    fn eval(&self, e: &Expr, f: &mut Vec<Nat>) -> Result<bool, EvalError> {
        self.tick()?;
        Ok(match e {
            Expr::Eq { args } => term(&args[0], f) == term(&args[1], f),
            Expr::Lt { args } => term(&args[0], f) < term(&args[1], f),
            Expr::Le { args } => term(&args[0], f) <= term(&args[1], f),
            Expr::Scan { name, args } => {
                let row: Vec<_> = args.iter().map(|v| term(v, f)).collect();
                self.scan_rows(name).binary_search(&row).is_ok()
            }
            Expr::Call { name, args } => {
                self.call(name, &args.iter().map(|v| term(v, f)).collect::<Vec<_>>())?
            }
            Expr::And { args } => {
                for x in args {
                    if !self.eval(x, f)? {
                        return Ok(false);
                    }
                }
                true
            }
            Expr::Or { args } => {
                for x in args {
                    if self.eval(x, f)? {
                        return Ok(true);
                    }
                }
                false
            }
            Expr::Not { body } => !self.eval(body, f)?,
            Expr::Exists { names, body } => self.exists(names.len(), body, f)?,
            Expr::Special { name, inputs } if name.ends_with("Path") => self.path(&inputs[0], f)?,
            Expr::Special { name, .. } => self.specialized(name, f)?,
        })
    }

    // Prune only mandatory positive scans, before enumerating the remaining slots.
    // The full body still checks repeated variables and any scoped negations.
    fn exists(&self, n: usize, body: &Expr, f: &mut Vec<Nat>) -> Result<bool, EvalError> {
        if n == 0 {
            return self.eval(body, f);
        }
        // Consecutive existential binders append slots in the same order as
        // a single binder. Expose a required inner scan before walking the
        // outer domain. Never lift scans across disjunctions or negation.
        #[cfg(test)]
        let flatten = !self.exhaustive;
        #[cfg(not(test))]
        let flatten = true;
        if let Expr::Exists { names, body: inner } = body {
            if flatten {
                self.tick()?;
                return self.exists(n + names.len(), inner, f);
            }
        }
        let conjuncts = match body {
            Expr::And { args } => args.as_slice(),
            _ => std::slice::from_ref(body),
        };
        #[cfg(test)]
        let conjuncts = if self.exhaustive { &[] } else { conjuncts };
        let mut candidates: Option<BTreeSet<&Nat>> = None;
        for conjunct in conjuncts {
            if let Expr::Scan { name, args } = conjunct {
                self.tick()?;
                let rows = self.scan_rows(name);
                if rows.is_empty() {
                    return Ok(false);
                }
                if let Some(pos) = args
                    .iter()
                    .position(|a| matches!(a,Term::Var{slot} if *slot==f.len()))
                {
                    let mut matches = BTreeSet::new();
                    for row in rows {
                        self.tick()?;
                        if args.iter().zip(row).all(|(a, x)| match a {
                            Term::Var { slot } if *slot < f.len() => &f[*slot] == x,
                            Term::Nat { value } => value == x,
                            _ => true,
                        }) {
                            matches.insert(&row[pos]);
                        }
                    }
                    if matches.is_empty() {
                        return Ok(false);
                    }
                    if candidates
                        .as_ref()
                        .is_none_or(|old| matches.len() < old.len())
                    {
                        candidates = Some(matches);
                    }
                }
            }
        }
        for x in self.ids {
            self.tick()?;
            if candidates.as_ref().is_some_and(|set| !set.contains(x)) {
                continue;
            }
            f.push(x.clone());
            let result = self.exists(n - 1, body, f);
            f.pop();
            if result? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn path(&self, edge: &str, args: &[Nat]) -> Result<bool, EvalError> {
        let [prefix @ .., _, _] = args else {
            return Err(EvalError::InvalidRule);
        };
        let mut frame = args.to_vec();
        self.adjacency.reaches(
            edge,
            args,
            self.ids,
            |from, to| {
                frame[prefix.len()].clone_from(from);
                frame[prefix.len() + 1].clone_from(to);
                self.call(edge, &frame)
            },
            || self.tick(),
        )
    }
}

#[cfg(test)]
mod quantifiers {
    use super::*;

    fn scan(left: usize, right: usize) -> Expr {
        Expr::Scan {
            name: "accepts".into(),
            args: vec![Term::Var { slot: left }, Term::Var { slot: right }],
        }
    }
    fn exists(body: Expr) -> Expr {
        Expr::Exists {
            names: vec!["x".into()],
            body: Box::new(body),
        }
    }
    fn not(body: Expr) -> Expr {
        Expr::Not {
            body: Box::new(body),
        }
    }

    #[test]
    fn every_binary_table_agrees_with_exhaustive_enumeration() {
        let plan = Plan::embedded().unwrap();
        let ids = [0, 1].map(Nat::from);
        let expressions = [
            exists(scan(0, 0)),
            exists(not(scan(0, 0))),
            exists(Expr::Or {
                args: vec![scan(0, 0), not(exists(scan(0, 1)))],
            }),
            exists(Expr::And {
                args: vec![
                    scan(0, 0),
                    exists(Expr::And {
                        args: vec![scan(0, 1), not(scan(1, 0))],
                    }),
                ],
            }),
            exists(exists(Expr::And {
                args: vec![scan(0, 1), scan(1, 0), not(scan(1, 1))],
            })),
        ];
        for mask in 0u64..16 {
            let rows: Vec<Row> = (0u64..4)
                .filter(|i| mask & (1 << i) != 0)
                .map(|i| ("accepts".into(), vec![(i / 2).into(), (i % 2).into()]))
                .collect();
            let fast = Evaluator::new(&plan, &ids, &rows, 100_000).unwrap();
            let mut full = Evaluator::new(&plan, &ids, &rows, 100_000).unwrap();
            full.exhaustive = true;
            for expr in &expressions {
                let mut frame = Vec::new();
                let expected = full.eval(expr, &mut frame).unwrap();
                assert!(frame.is_empty());
                assert_eq!(
                    fast.eval(expr, &mut frame),
                    Ok(expected),
                    "{mask}: {expr:?}"
                );
                assert!(frame.is_empty());
            }
        }
    }

    #[test]
    fn empty_required_table_is_probed_once_but_not_assumed_under_negation() {
        let plan = Plan::embedded().unwrap();
        let ids = [0, 1, 2, 3].map(Nat::from);
        for exhaustive in [false, true] {
            let mut ev = Evaluator::new(&plan, &ids, &[], 1_000).unwrap();
            ev.exhaustive = exhaustive;
            assert_eq!(ev.eval(&exists(exists(scan(0, 1))), &mut vec![]), Ok(false));
            assert_eq!(ev.scan_count.get(), if exhaustive { 16 } else { 1 });
            assert_eq!(ev.eval(&exists(not(scan(0, 0))), &mut vec![]), Ok(true));
        }
    }

    #[test]
    fn interrupted_scan_or_negation_cannot_be_cached_as_absence() {
        let plan = Plan::embedded().unwrap();
        let ids = [0, 1, 2].map(Nat::from);
        let rows = vec![
            ("preCase".into(), vec![0.into(), 1.into()]),
            ("preCase".into(), vec![1.into(), 1.into()]),
            ("postCase".into(), vec![1.into(), 1.into(), 2.into()]),
        ];
        // R72 needs a negative precondition probe followed by a positive
        // candidate scan and a negated old postcondition.
        let args = [0, 1, 1].map(Nat::from);
        let full = Evaluator::new(&plan, &ids, &rows, 1_000).unwrap();
        assert_eq!(full.member("R72", &args), Ok(true));
        let cost = 1_000 - full.remaining.get();
        for budget in 0..cost {
            let ev = Evaluator::new(&plan, &ids, &rows, budget).unwrap();
            assert_eq!(ev.member("R72", &args), Err(EvalError::Budget));
            assert!(
                !ev.memo
                    .borrow()
                    .contains_key(&("R72".into(), args.to_vec()))
            );
            ev.remaining.set(cost);
            assert_eq!(ev.member("R72", &args), Ok(true));
        }
    }
}
