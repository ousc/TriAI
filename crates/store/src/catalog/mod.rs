//! Storage boundary for a single workspace. A service owns one Sessions per
//! workspace and serializes pinning with publication and authorization changes.

pub mod collect;
#[cfg(feature = "native")]
pub mod commit;
pub mod directory;
#[cfg(feature = "native")]
pub mod export;
pub mod identity;
pub mod schema;
pub mod snapshot;
pub mod sources;
pub mod staging;
use std::time::Instant;
use triai_core::{
    package::{self, Package},
    session::{Grant, Lease, Revision, SessionError, Sessions, Target},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Package(#[from] package::Error),
    #[error("no such published revision")]
    NoRelease,
    #[error("permission denied")]
    Denied,
    #[error("read context expired")]
    Expired,
    #[error("rule version has changed")]
    RulesChanged,
    #[error("build inputs have changed")]
    StaleTarget,
    #[error("archive replay differs from trusted history")]
    ReplayMismatch,
    #[error("catalogue failure")]
    Storage(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Package(err) => err.code(),
            Self::NoRelease => "NO_RELEASE",
            Self::Denied => "ACCESS_DENIED",
            Self::Expired => "CONTEXT_EXPIRED",
            Self::RulesChanged => "STALE_CONTEXT",
            Self::StaleTarget => "STALE_TARGET",
            Self::ReplayMismatch => "REPLAY_MISMATCH",
            Self::Storage(_) => "STORAGE_ERROR",
        }
    }
}

#[cfg(feature = "native")]
impl From<lbug::Error> for Error {
    fn from(err: lbug::Error) -> Self {
        Self::Storage(Box::new(err))
    }
}

impl From<crate::archive::ArchiveError> for Error {
    fn from(err: crate::archive::ArchiveError) -> Self {
        Self::Storage(Box::new(err))
    }
}

impl From<SessionError> for Error {
    fn from(err: SessionError) -> Self {
        match err {
            SessionError::NoRelease => Self::NoRelease,
            SessionError::ContextExpired => Self::Expired,
            SessionError::StaleParent => Self::Package(package::Error::StaleParent),
            SessionError::DuplicateRelease => Self::Package(package::Error::DuplicateRelease),
            SessionError::StaleTarget => Self::StaleTarget,
            SessionError::StaleContext => Self::RulesChanged,
            _ => Self::Denied,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A prepared write is consumed by commit. It confers no read authority.
///
/// ```compile_fail
/// use triai_store::catalog::{Candidate, ReadLease};
/// fn serve(_: &ReadLease) {}
/// fn leak(c: Candidate<()>) { serve(&c); }
/// ```
pub struct Candidate<S> {
    pub package: Package,
    pub target: Target,
    pub rules: String,
    pub staged: S,
}

/// The implementation must recheck the grant, expected parent, target and
/// duplicate release inside its write transaction. Nothing is visible on error.
pub trait Catalog {
    type Staged;

    fn stage(
        &self,
        grant: &Grant,
        input: &[u8],
        target: Target,
        rules: &str,
    ) -> Result<Candidate<Self::Staged>>;
    fn commit(&mut self, grant: &Grant, candidate: Candidate<Self::Staged>) -> Result<String>;
    fn init(&mut self, grant: &Grant, input: &[u8], target: Target, rules: &str) -> Result<String> {
        let candidate = self.stage(grant, input, target, rules)?;
        if candidate.package.parent.is_some() {
            return Err(package::Error::StaleParent.into());
        }
        self.commit(grant, candidate)
    }
    fn read(&self, grant: &Grant, lease: &ReadLease) -> Result<Package>;
}

/// A server-owned grant is specific to both the workspace and the connection.
pub struct ReadLease(Lease);

impl ReadLease {
    pub fn pin(
        workspace: &Sessions,
        grant: &Grant,
        release: &str,
        rules: &str,
        expires: Instant,
    ) -> Result<Self> {
        let read = Self(workspace.open(grant, Some(release), expires)?);
        if read.revision(grant)?.rules != rules {
            return Err(Error::RulesChanged);
        }
        Ok(read)
    }

    pub fn revision(&self, grant: &Grant) -> Result<&Revision> {
        Ok(self.0.read(grant, Instant::now())?)
    }

    /// Borrow the existing context for shared execution. No new grant,
    /// expiry or ownership is created. Each operation still checks its grant.
    pub fn session_lease(&self) -> &Lease {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn pin_exact_release_and_recheck_authority() {
        let mut ws = Sessions::default();
        let grant = ws.connect("read".into());
        let expires = Instant::now() + Duration::from_secs(60);
        for (generation, id, parent) in [(1, "a", None), (2, "b", Some("a"))] {
            let target = Target {
                generation,
                fingerprint: id.into(),
            };
            ws.observe(target.clone()).unwrap();
            ws.publish(
                parent,
                Revision {
                    id: id.into(),
                    rules: "v".into(),
                    target,
                },
            )
            .unwrap();
        }
        let pin = |id, rule| ReadLease::pin(&ws, &grant, id, rule, expires);
        let old = pin("a", "v").unwrap();
        assert_eq!(old.revision(&grant).unwrap().id, "a");
        assert_eq!(pin("b", "v").unwrap().revision(&grant).unwrap().id, "b");
        assert_eq!(pin("gone", "v").err().unwrap().code(), "NO_RELEASE");
        assert!(matches!(pin("a", "other"), Err(Error::RulesChanged)));
        let foreign = Sessions::default().connect("read".into());
        assert!(matches!(
            ReadLease::pin(&ws, &foreign, "a", "v", expires),
            Err(Error::Denied)
        ));
        assert!(matches!(
            old.revision(&ws.connect("read".into())),
            Err(Error::Denied)
        ));
        assert!(matches!(
            ReadLease::pin(&ws, &grant, "a", "v", Instant::now()),
            Err(Error::Expired)
        ));
        ws.revoke(&grant);
        assert!(matches!(old.revision(&grant), Err(Error::Denied)));
    }
}
