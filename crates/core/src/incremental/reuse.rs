//! One completed atom scoped to an authenticated session. Callers validate a
//! live read lease before selecting the release and again before delivery.
use super::{CommitPlan, Decision, Footprint};
use crate::{
    honey::{self, Error, Honey},
    package::{Nat, Package},
    session::{Grant, QueryKey},
};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub struct ReuseStats {
    pub recomputed: AtomicU64,
    pub refreshed: AtomicU64,
}

/// No deserialization or constructor from a caller-supplied membership bit.
/// Incomplete, cancelled and out-of-budget computations cannot create a slot.
pub struct Complete<'a> {
    grant: &'a Grant,
    context: QueryKey,
    honey: Honey,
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
        let honey = honey::explain(package, rule, args, budget)?;
        Ok(Self {
            grant,
            context,
            honey,
        })
    }
    pub fn evidence(&self) -> &Honey {
        &self.honey
    }
    pub fn refresh(
        &self,
        plan: &CommitPlan,
        request: Request<'a>,
        stats: &ReuseStats,
    ) -> Result<Self, Error> {
        let old = self.honey.projection();
        let next = plan.candidate();
        let hit = std::ptr::eq(self.grant, request.grant)
            && self.context == request.context
            && next.parent.as_ref() == Some(&old.release)
            && old.rule == request.rule
            && old.args == request.args
            && Footprint::from_atoms([request.rule])
                .is_ok_and(|r| plan.decision(&r) == Decision::ReuseAnswerRefreshHoney);
        if hit {
            let honey =
                honey::project(next, request.rule, request.args, request.budget, Some(old))?;
            stats.refreshed.fetch_add(1, Ordering::Relaxed);
            Ok(Self {
                grant: request.grant,
                context: request.context,
                honey,
            })
        } else {
            stats.recomputed.fetch_add(1, Ordering::Relaxed);
            Self::compute(
                request.grant,
                request.context,
                next,
                request.rule,
                request.args,
                request.budget,
            )
        }
    }
}
pub struct Request<'a> {
    pub grant: &'a Grant,
    pub context: QueryKey,
    pub rule: &'a str,
    pub args: &'a [Nat],
    pub budget: usize,
}
