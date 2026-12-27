//! Reference query grammar and finite-domain enumeration for one pinned release.
//! Callbacks must read that same release. An interrupted lookup is never a negative answer.
use crate::package::{Nat, Package};
use serde_json::value::RawValue;
use std::{collections::BTreeSet, convert::Infallible};

#[derive(Debug, Eq, PartialEq)]
pub enum Error<E = Infallible> {
    NoRelease,
    BadQuery,
    Evaluation(E),
}

#[derive(Debug)]
enum Arg {
    Constant(Nat),
    // Absolute index in the witness stack, resolved at parse time.
    Slot(usize),
}

#[derive(Debug)]
enum Expr {
    Atom(String, Vec<Arg>),
    Both(Box<Expr>, Box<Expr>),
    Either(Box<Expr>, Box<Expr>),
    Absent(Box<Expr>),
    Witness(Box<Expr>),
}

#[derive(Debug)]
pub struct Question(Expr);

fn valid_arity(name: &str, arity: &impl Fn(&str) -> Option<usize>) -> Option<usize> {
    match name.as_bytes() {
        [b'R', b'0', b'1'..=b'9']
        | [b'R', b'1'..=b'7', b'0'..=b'9']
        | [b'R', b'8', b'0'..=b'5'] => arity(name),
        _ => None,
    }
}

impl Expr {
    fn parse(
        json: &str,
        depth: usize,
        slots: usize,
        arity: &impl Fn(&str) -> Option<usize>,
    ) -> Option<Self> {
        // RawValue skips nested values, so the recursion budget must be explicit.
        if depth > 128 {
            return None;
        }
        let fields: Vec<&RawValue> = serde_json::from_str(json).ok()?;
        let (tag, tail) = fields.split_first()?;
        let tag: String = serde_json::from_str(tag.get()).ok()?;
        let child = |raw: &RawValue, n| Self::parse(raw.get(), depth + 1, n, arity).map(Box::new);
        Some(match (tag.as_str(), tail) {
            ("atom", [name, args @ ..]) => {
                let name: String = serde_json::from_str(name.get()).ok()?;
                if valid_arity(&name, arity)? != args.len() {
                    return None;
                }
                let mut params = Vec::with_capacity(args.len());
                for raw in args {
                    params.push(if raw.get().starts_with('[') {
                        let (var, index): (String, usize) = serde_json::from_str(raw.get()).ok()?;
                        if var != "var" || index >= slots {
                            return None;
                        }
                        Arg::Slot(slots - 1 - index)
                    } else {
                        Arg::Constant(serde_json::from_str(raw.get()).ok()?)
                    });
                }
                Self::Atom(name, params)
            }
            ("both", [x, y]) => Self::Both(child(x, slots)?, child(y, slots)?),
            ("either", [x, y]) => Self::Either(child(x, slots)?, child(y, slots)?),
            ("absent", [x]) => Self::Absent(child(x, slots)?),
            ("witness", [x]) => Self::Witness(child(x, slots + 1)?),
            _ => return None,
        })
    }

    fn evaluate<E>(
        &self,
        ids: &[Nat],
        stack: &mut Vec<Nat>,
        member: &mut impl FnMut(&str, &[Nat]) -> Result<bool, E>,
    ) -> Result<bool, E> {
        Ok(match self {
            Self::Atom(name, args) => {
                let row: Vec<_> = args
                    .iter()
                    .map(|arg| match arg {
                        Arg::Constant(n) => n.clone(),
                        Arg::Slot(i) => stack[*i].clone(),
                    })
                    .collect();
                member(name, &row)?
            }
            Self::Both(x, y) => {
                x.evaluate(ids, stack, member)? && y.evaluate(ids, stack, member)?
            }
            Self::Either(x, y) => {
                x.evaluate(ids, stack, member)? || y.evaluate(ids, stack, member)?
            }
            Self::Absent(x) => !x.evaluate(ids, stack, member)?,
            Self::Witness(x) => {
                for id in ids {
                    stack.push(id.clone());
                    let answer = x.evaluate(ids, stack, member);
                    stack.pop();
                    if answer? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }
}

impl Question {
    /// Conservative dependency set, including short-circuited branches.
    pub fn atoms(&self) -> BTreeSet<&str> {
        let mut result = BTreeSet::new();
        let mut pending = vec![&self.0];
        while let Some(expr) = pending.pop() {
            match expr {
                Expr::Atom(name, _) => {
                    result.insert(name.as_str());
                }
                Expr::Both(x, y) | Expr::Either(x, y) => pending.extend([x.as_ref(), y.as_ref()]),
                Expr::Absent(x) | Expr::Witness(x) => pending.push(x),
            }
        }
        result
    }
}

#[derive(Debug)]
pub struct Snapshot<'a> {
    package: &'a Package,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Page {
    pub rows: Vec<Vec<Nat>>,
    /// Last delivered row if another match exists. The service binds this to the
    /// release, query, and authorization scope before issuing a cursor.
    pub next: Option<Vec<Nat>>,
}

impl<'a> Snapshot<'a> {
    /// A package is already validated, including its strictly increasing ids.
    pub fn new(requested_release: &str, package: Option<&'a Package>) -> Result<Self, Error> {
        let package = package
            .filter(|p| p.release == requested_release)
            .ok_or(Error::NoRelease)?;
        Ok(Self { package })
    }

    pub fn release(&self) -> &str {
        &self.package.release
    }

    pub fn parse(
        &self,
        json: &str,
        arity: impl Fn(&str) -> Option<usize>,
    ) -> Result<Question, Error> {
        Expr::parse(json, 0, 0, &arity)
            .map(Question)
            .ok_or(Error::BadQuery)
    }

    pub fn ask<E>(
        &self,
        json: &str,
        arity: impl Fn(&str) -> Option<usize>,
        mut member: impl FnMut(&str, &[Nat]) -> Result<bool, E>,
    ) -> Result<bool, Error<E>> {
        let question = self.parse(json, arity).map_err(|_| Error::BadQuery)?;
        question
            .0
            .evaluate(&self.package.ids, &mut Vec::new(), &mut member)
            .map_err(Error::Evaluation)
    }

    pub fn select<E>(
        &self,
        name: &str,
        args_json: &str,
        arity: impl Fn(&str) -> Option<usize>,
        member: impl FnMut(&str, &[Nat]) -> Result<bool, E>,
    ) -> Result<Vec<Vec<Nat>>, Error<E>> {
        self.select_page(name, args_json, arity, member, None, usize::MAX)
            .map(|p| p.rows)
    }

    pub fn select_page<E>(
        &self,
        name: &str,
        args_json: &str,
        arity: impl Fn(&str) -> Option<usize>,
        mut member: impl FnMut(&str, &[Nat]) -> Result<bool, E>,
        after: Option<&[Nat]>,
        limit: usize,
    ) -> Result<Page, Error<E>> {
        let args: Vec<Option<Nat>> =
            serde_json::from_str(args_json).map_err(|_| Error::BadQuery)?;
        if valid_arity(name, &arity) != Some(args.len()) || limit == 0 {
            return Err(Error::BadQuery);
        }
        let ids = &self.package.ids;
        let mut page = Page {
            rows: vec![],
            next: None,
        };
        let mut row = Vec::with_capacity(args.len());
        let mut slots = Vec::new();
        if after.is_some_and(|a| a.len() != args.len()) {
            return Err(Error::BadQuery);
        }
        for (pos, arg) in args.into_iter().enumerate() {
            let cursor = after.map(|a| &a[pos]);
            if let Some(n) = arg {
                if cursor.is_some_and(|v| v != &n) {
                    return Err(Error::BadQuery);
                }
                row.push(n);
            } else {
                let index = match cursor {
                    Some(value) => ids.binary_search(value).map_err(|_| Error::BadQuery)?,
                    None if ids.is_empty() => return Ok(page),
                    None => 0,
                };
                slots.push((pos, index));
                row.push(ids[index].clone());
            }
        }
        // Advance the rightmost free argument first. No Cartesian product is materialized.
        let mut advance = after.is_some();
        loop {
            if advance {
                let mut carry = true;
                for (pos, index) in slots.iter_mut().rev() {
                    *index = (*index + 1) % ids.len();
                    row[*pos].clone_from(&ids[*index]);
                    if *index != 0 {
                        carry = false;
                        break;
                    }
                }
                if carry {
                    break;
                }
            }
            advance = true;
            if member(name, &row).map_err(Error::Evaluation)? {
                if page.rows.len() == limit {
                    page.next = page.rows.last().cloned();
                    break;
                }
                page.rows.push(row.clone());
            }
        }
        Ok(page)
    }
}

use crate::{
    interpreter::{EvalError, Evaluator},
    plan::Plan,
};

impl Error<EvalError> {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoRelease => "NO_RELEASE",
            Self::BadQuery => "BAD_QUERY",
            Self::Evaluation(EvalError::InvalidBase) => "INVALID_BASE",
            Self::Evaluation(EvalError::InvalidRule) => "INVALID_RULE",
            Self::Evaluation(EvalError::Budget) => "BUDGET_EXHAUSTED",
        }
    }
}

/// One request and its evaluation budget. The evaluator cannot be supplied
/// separately from the release whose domain is used by the query grammar.
pub struct BoundQuery<'a> {
    snapshot: Snapshot<'a>,
    plan: &'a Plan,
    evaluator: Evaluator<'a>,
}

impl<'a> BoundQuery<'a> {
    pub fn new(
        release: &str,
        package: Option<&'a Package>,
        plan: &'a Plan,
        budget: usize,
    ) -> Result<Self, Error<EvalError>> {
        let snapshot = Snapshot::new(release, package).map_err(|_| Error::NoRelease)?;
        let package = snapshot.package;
        let evaluator =
            Evaluator::new(plan, &package.ids, &package.rows, budget).map_err(Error::Evaluation)?;
        Ok(Self {
            snapshot,
            plan,
            evaluator,
        })
    }

    pub fn release(&self) -> &str {
        self.snapshot.release()
    }

    /// Includes reads of every syntactically possible branch, even if execution
    /// can skip it. Only complete evaluations may be reused by the caller.
    pub fn ask_with_reads(
        &self,
        json: &str,
    ) -> Result<(bool, BTreeSet<&'a str>), Error<EvalError>> {
        let question = self
            .snapshot
            .parse(json, |n| self.plan.arity(n))
            .map_err(|_| Error::BadQuery)?;
        let mut reads = BTreeSet::new();
        for atom in question.atoms() {
            let rule = self
                .plan
                .rule(atom)
                .ok_or(Error::Evaluation(EvalError::InvalidRule))?;
            reads.extend(rule.reads.iter().map(String::as_str));
        }
        let result = question
            .0
            .evaluate(
                &self.snapshot.package.ids,
                &mut Vec::new(),
                &mut |name, row| self.evaluator.member(name, row),
            )
            .map_err(Error::Evaluation)?;
        Ok((result, reads))
    }

    pub fn ask(&self, json: &str) -> Result<bool, Error<EvalError>> {
        self.ask_with_reads(json).map(|(result, _)| result)
    }

    pub fn select_page(
        &self,
        name: &str,
        args: &str,
        after: Option<&[Nat]>,
        limit: usize,
    ) -> Result<Page, Error<EvalError>> {
        self.snapshot.select_page(
            name,
            args,
            |n| self.plan.arity(n),
            |n, row| self.evaluator.member(n, row),
            after,
            limit,
        )
    }

    pub fn select(&self, name: &str, args: &str) -> Result<Vec<Vec<Nat>>, Error<EvalError>> {
        self.select_page(name, args, None, usize::MAX)
            .map(|p| p.rows)
    }
}
