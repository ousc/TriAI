//! Recovery may append a verified missing suffix to an empty or partially
//! restored workspace. It never rewinds or reparents a live publication.
use super::{chain::Plan, replay::{Mismatch, Step}};
use crate::catalog::{self, commit::{Boundary, Native}};
use sha2::{Digest, Sha256};
use triai_core::{
    package::{EvidenceVerifier, Nat, ObjectId, Package, identity_key},
    session::{Binding, Grant, Target},
    workspace::{Snapshot, snapshot::Publication},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Catalogue(#[from] catalog::Error),
    #[error("recovery replay mismatch at {0:?}")]
    Replay(Mismatch),
}

impl Error {
    // Only call after the ordinary grant, target and parent preflight. A
    // package error while reopening an already committed manifest is a
    // different failure from an invalid or stale new submission.
    pub(crate) fn prefix(error: catalog::Error, position: Option<usize>) -> Self {
        let Some(position) = position else { return Self::Catalogue(error) };
        let field = match &error {
            catalog::Error::Storage(source) if source.downcast_ref::<crate::archive::ArchiveError>()
                .is_some_and(super::chain::differs) => "prefix.archive",
            catalog::Error::ReplayMismatch => "prefix.manifest",
            catalog::Error::Package(_) => "prefix.package",
            _ => return Self::Catalogue(error),
        };
        Self::Replay(Mismatch {position, field})
    }

    // New submissions still have to pass producer verification. Keep those
    // errors distinct from damage discovered reading a staged object back.
    pub(crate) fn staged(error: catalog::Error, position: usize, readback: bool) -> Self {
        let field = match &error {
            catalog::Error::Storage(source) if source.downcast_ref::<crate::archive::ArchiveError>()
                .is_some_and(|e| matches!(e, crate::archive::ArchiveError::Integrity)
                    || readback && super::chain::differs(e)) => "staged.archive",
            catalog::Error::ReplayMismatch if readback => "staged.manifest",
            _ => return Self::Catalogue(error),
        };
        Self::Replay(Mismatch {position, field})
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Catalogue(e) => e.code(),
            Self::Replay(m) => m.code(),
        }
    }
}

// Use only the canonical inventory witness. A package can contain other
// arbitrary JSON objects, including records from other workspaces.
enum Observation {
    Legacy,
    Inventory(String, Target),
}

fn archived_target(package: &Package) -> Option<Observation> {
    let producer = identity_key(&["inventory", "1"]);
    if !package.sources.iter().any(|s| s.4 == producer) {
        return Some(Observation::Legacy);
    }
    let mut witnesses = package.sources.iter().filter(|s| s.0.0 == "validTarget");
    let ((_, args), key, lo, hi, issuer) = witnesses.next()?;
    let [target] = args.as_slice() else { return None };
    let ObjectId::Number(id) = key else { return None };
    let (_, raw) = package.objects.iter().find(|(k, _)| k == key)?;
    if witnesses.next().is_some() || issuer != &producer || lo != &Nat::from(0)
        || hi != &Nat::from(raw.len() as u64)
    {
        return None;
    }
    let header: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let publication: Publication = serde_json::from_value(header.get("publication")?.clone()).ok()?;
    let fixed = Snapshot::restore(raw, &publication).ok()?;
    let digest = identity_key(&[format!("{:x}", Sha256::digest(raw))]);
    let input = identity_key(&[&publication.target.fingerprint]);
    if publication.release != package.release
        || !package.dictionary.iter().any(|(n,k,v)| n == id && k == "manifest" && v == &digest)
        || !package.dictionary.iter().any(|(n,k,v)| n == target && k == "target" && v == &input)
    {
        return None;
    }
    Some(Observation::Inventory(fixed.inputs().workspace.clone(), Target {
        generation: publication.target.generation,
        fingerprint: publication.target.fingerprint,
    }))
}

fn targets(plan: &Plan, parent: Option<&Package>, desired: &Target) -> Result<Vec<Target>, Error> {
    let mut workspace = match parent {
        Some(p) => match archived_target(p).ok_or(catalog::Error::ReplayMismatch)? {
            Observation::Legacy => None,
            Observation::Inventory(name, _) => Some(name),
        },
        None => None,
    };
    let mut result = Vec::with_capacity(plan.entries().len());
    for (position, entry) in plan.entries().iter().enumerate() {
        let mismatch = |field| Error::Replay(Mismatch { position, field });
        let Observation::Inventory(name, target) = archived_target(&entry.package)
            .ok_or_else(|| mismatch("target.manifest"))? else {
            // Legacy relation-only logs have no versioned workspace inventory.
            // Never fall back to the live target for a partial inventory chain.
            if workspace.is_some() { return Err(mismatch("target.missing")); }
            continue;
        };
        if result.len() != position || workspace.as_ref().is_some_and(|w| w != &name) {
            return Err(mismatch("target.workspace"));
        }
        if result.last().is_some_and(|prior: &Target| prior != &target
            && prior.generation >= target.generation)
        {
            return Err(mismatch("target.generation"));
        }
        workspace = Some(name);
        result.push(target);
    }
    if result.is_empty() {
        result.resize(plan.entries().len(), desired.clone());
    } else if result.last() != Some(desired) {
        return Err(catalog::Error::StaleTarget.into());
    }
    Ok(result)
}

/// No public constructor from unverified steps. The binding is specific
/// to the connection that authorized the comparison with the live prefix.
pub struct Promotion {
    plan: Plan,
    target: Target,
    historical: Vec<Target>,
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
        let historical = targets(&plan, parent.as_ref(), &target)?;
        Ok(Self { plan, target, historical, binding: grant.binding() })
    }

    pub fn publish<V: EvidenceVerifier + Send + Sync>(
        self, store: &Native<V>, grant: &Grant,
    ) -> Result<String, Error> {
        self.publish_observed(store, grant, |_| Ok(()))
    }

    /// Fault injection at uncommitted boundaries. The callback must not
    /// re-enter the workspace coordinator. Returning an injected failure
    /// leaves the staged bytes for crash inspection and explicit collection.
    #[doc(hidden)]
    pub fn publish_observed<V: EvidenceVerifier + Send + Sync>(
        self, store: &Native<V>, grant: &Grant,
        observe: impl FnMut(Boundary) -> catalog::Result<()>,
    ) -> Result<String, Error> {
        self.binding.check(grant).map_err(catalog::Error::from)?;
        store.restore_suffix(grant, self.target, self.plan, self.historical, observe)
    }
}
