//! One completed atom per slot. A slot never receives a partial page, a
//! caller-provided membership bit, or a deserialized honey as its answer.
use super::{CommitPlan, Decision, Footprint};
use crate::{
    honey::{self, Error, Honey},
    package::{Nat, Package},
    session::{Binding, Grant, Lease, QueryKey, SessionError},
};
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Instant,
};

#[derive(Default)]
pub struct ReuseStats {
    /// Attempts, including those that ran out of budget.
    pub recomputed: AtomicU64,
    pub refreshed: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Cold,
    Authorization,
    Context,
    Query,
    Lineage,
    Forced,
    UnknownRules,
    RulesChanged,
    Domain,
    Dirty,
    ProjectionMismatch,
    /// The only hit. Only membership and complete quote witnesses survive.
    UnchangedInputs,
}

pub struct Request<'a> {
    pub grant: &'a Grant,
    pub context: QueryKey,
    pub rule: &'a str,
    pub args: &'a [Nat],
    pub budget: usize,
}

struct Entry {
    binding: Binding,
    context: QueryKey,
    honey: Honey,
    rules: Option<String>,
    reason: Reason,
}

impl Entry {
    fn reason(&self, plan: &CommitPlan, request: &Request<'_>) -> Reason {
        let old = self.honey.projection();
        if self.binding.check(request.grant).is_err() {
            return Reason::Authorization;
        }
        if self.context != request.context || request.context.canonical.trim().is_empty() {
            return Reason::Context;
        }
        if old.rule != request.rule || old.args != request.args {
            return Reason::Query;
        }
        if plan.next.parent.as_ref() != Some(&old.release) {
            return Reason::Lineage;
        }
        if plan.force_full {
            return Reason::Forced;
        }
        if plan.old_rules.trim().is_empty() || plan.new_rules.trim().is_empty()
            || self.rules.as_ref().is_some_and(|s| s.trim().is_empty())
        {
            return Reason::UnknownRules;
        }
        if plan.old_rules != plan.new_rules
            || self.rules.as_ref().is_some_and(|s| s != &plan.old_rules)
        {
            return Reason::RulesChanged;
        }
        if plan.changes.domain_changed || old.ids != plan.next.ids {
            return Reason::Domain;
        }
        if Footprint::from_atoms([request.rule])
            .is_ok_and(|reads| plan.decision(&reads) == Decision::ReuseAnswerRefreshHoney)
        {
            Reason::UnchangedInputs
        } else {
            Reason::Dirty
        }
    }

    fn build(
        previous: Option<(&Self, &CommitPlan)>,
        package: &Package,
        request: Request<'_>,
        rules: Option<String>,
        stats: &ReuseStats,
    ) -> Result<Self, Error> {
        let binding = request.grant.binding();
        binding.check(request.grant).map_err(|_| Error::AccessDenied)?;
        let mut reason = Reason::Cold;
        let mut refreshed = None;
        if let Some((old, plan)) = previous {
            reason = old.reason(plan, &request);
            if rules.as_ref().is_some_and(|s| s.trim().is_empty()) {
                reason = Reason::UnknownRules;
            }
            if reason == Reason::UnchangedInputs {
                // project checks actual rows, domain, embedded rules and tables
                // again, then rebuilds sources, objects and approvals from scratch.
                match honey::project(
                    package, request.rule, request.args, request.budget, Some(old.honey.projection()),
                ) {
                    Ok(honey) => refreshed = Some(honey),
                    Err(Error::ReplayMismatch) => reason = Reason::ProjectionMismatch,
                    Err(error) => return Err(error),
                }
            }
        }
        let honey = match refreshed {
            Some(honey) => honey,
            None => {
                stats.recomputed.fetch_add(1, Ordering::Relaxed);
                honey::explain(package, request.rule, request.args, request.budget)?
            }
        };
        binding.check(request.grant).map_err(|_| Error::AccessDenied)?;
        Ok(Self { binding, context: request.context, honey, rules, reason })
    }

    fn record_hit(&self, stats: &ReuseStats) {
        if self.reason == Reason::UnchangedInputs {
            stats.refreshed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Low-level calculation for an owner already holding its own read pin.
/// Use Cache::resolve for session lease and cancellation enforcement.
pub struct Complete<'a> {
    _grant: &'a Grant,
    entry: Entry,
}

impl<'a> Complete<'a> {
    pub fn compute(
        grant: &'a Grant,
        context: QueryKey,
        package: &Package,
        rule: &str,
        args: &[Nat],
        budget: usize,
    ) -> Result<Self, Error> {
        let entry = Entry::build(
            None, package, Request { grant, context, rule, args, budget },
            None, &ReuseStats::default(),
        )?;
        Ok(Self { _grant: grant, entry })
    }

    pub fn evidence(&self) -> &Honey {
        &self.entry.honey
    }

    pub fn reason(&self) -> Reason {
        self.entry.reason
    }

    pub fn refresh(
        &self,
        plan: &CommitPlan,
        request: Request<'a>,
        stats: &ReuseStats,
    ) -> Result<Self, Error> {
        let grant = request.grant;
        let entry = Entry::build(
            Some((&self.entry, plan)), plan.candidate(), request, Some(plan.new_rules.clone()), stats,
        )?;
        entry.record_hit(stats);
        Ok(Self { _grant: grant, entry })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Session(SessionError),
    Honey(Error),
}

/// A single bounded slot, retaining only a weak authorization binding. The
/// owner supplies the complete, approved package read under this lease and
/// the optional committed transition. No lease or whole release is cached.
/// A canonical context binds query mode, scope, target selection, limits
/// and index generation; release identity is checked separately below.
#[derive(Default)]
pub struct Cache {
    entry: Option<Entry>,
    pub stats: ReuseStats,
}

impl Cache {
    pub fn clear(&mut self) {
        self.entry = None;
    }

    /// Keep the delivery check under the caller's session lock. This method
    /// checks at admission and immediately before replacing the slot. Failed
    /// evaluations, stale leases and cancellations leave the old slot intact.
    pub fn resolve(
        &mut self,
        lease: &Lease,
        package: &Package,
        transition: Option<&CommitPlan>,
        request: Request<'_>,
        cancelled: &AtomicBool,
    ) -> Result<(&Honey, Reason), Failure> {
        let grant = request.grant;
        let check = || {
            let revision = lease.read(grant, Instant::now()).map_err(Failure::Session)?;
            if cancelled.load(Ordering::Acquire) {
                return Err(Failure::Session(SessionError::Cancelled));
            }
            if revision.id != package.release {
                return Err(Failure::Session(SessionError::WrongComputation));
            }
            Ok(revision)
        };
        let revision = check()?;
        if let Some(plan) = transition {
            if plan.candidate() != package
                || (!plan.new_rules.trim().is_empty()
                    && !revision.rules.trim().is_empty()
                    && plan.new_rules != revision.rules)
            {
                return Err(Failure::Session(SessionError::WrongComputation));
            }
        }
        let entry = Entry::build(
            self.entry.as_ref().zip(transition),
            package,
            request,
            Some(revision.rules.clone()),
            &self.stats,
        ).map_err(|error| match error {
            Error::AccessDenied => Failure::Session(SessionError::AccessDenied),
            other => Failure::Honey(other),
        })?;
        // Installed readers identify the embedded plan by schema. Other
        // catalogs pin the full digest. project also checks the compiled
        // digest on every transition, even when the schema stays unchanged.
        let projection = entry.honey.projection();
        if !revision.rules.trim().is_empty()
            && revision.rules != projection.schema
            && revision.rules != projection.rules_sha256
        {
            return Err(Failure::Honey(Error::WrongRules));
        }
        check()?;
        entry.record_hit(&self.stats);
        let saved = self.entry.insert(entry);
        Ok((&saved.honey, saved.reason))
    }
}
