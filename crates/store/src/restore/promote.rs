//! Recovery may append a verified missing suffix to an empty or partially
//! restored workspace. It never rewinds or reparents a live publication.
use super::{chain::Plan, replay::{Mismatch, Step}};
use crate::catalog::{self, commit::{Boundary, Native}};
use triai_core::{
    package::EvidenceVerifier,
    session::{Binding, Grant, Target},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Catalogue(#[from] catalog::Error),
    #[error("recovery replay mismatch at {0:?}")]
    Replay(Mismatch),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Catalogue(e) => e.code(),
            Self::Replay(m) => m.code(),
        }
    }
}

/// No public constructor from unverified steps. The binding is specific
/// to the connection that authorized the comparison with the live prefix.
pub struct Promotion {
    plan: Plan,
    target: Target,
    binding: Binding,
}

impl Promotion {
    pub fn prepare<V: EvidenceVerifier + Send + Sync>(
        store: &Native<V>,
        grant: &Grant,
        target: Target,
        rules: &str,
        plan: Plan,
        steps: impl IntoIterator<Item = Step>,
    ) -> Result<Self, Error> {
        let first = plan.entries().first().ok_or(catalog::Error::ReplayMismatch)?;
        let (history, parent) = store.recovery_prefix(grant, &target, &first.package)?;
        if rules.is_empty() || plan.entries().iter().any(|p| p.record.rules != rules) {
            return Err(catalog::Error::RulesChanged.into());
        }
        plan.replay(history, parent.as_ref(), steps).map_err(Error::Replay)?;
        Ok(Self { plan, target, binding: grant.binding() })
    }

    pub fn publish<V: EvidenceVerifier + Send + Sync>(
        self, store: &Native<V>, grant: &Grant,
    ) -> Result<String, Error> {
        self.publish_observed(store, grant, |_| Ok(()))
    }

    /// Fault injection at uncommitted boundaries. The callback must not
    /// re-enter the workspace coordinator.
    #[doc(hidden)]
    pub fn publish_observed<V: EvidenceVerifier + Send + Sync>(
        self, store: &Native<V>, grant: &Grant,
        observe: impl FnMut(Boundary) -> catalog::Result<()>,
    ) -> Result<String, Error> {
        self.binding.check(grant).map_err(catalog::Error::from)?;
        Ok(store.restore_suffix(grant, self.target, self.plan, observe)?)
    }
}
