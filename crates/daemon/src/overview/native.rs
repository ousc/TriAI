//! Connection-local projection of the native catalog. Both the grant and
//! the approved digests come from the host. The request supplies neither.
use super::{Coverage, Error, LocalInput, LocalOutput, Permission, Scope, Summary, auth_error};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
use triai_core::{
    package::{EvidenceVerifier, Nat, Package, identity_key},
    session::{Grant, Target},
    workspace::{Snapshot, snapshot::Publication},
};
use triai_store::catalog::{self, Catalog, ReadLease, commit::Native};

/// Host observations about the requested release. The desired target belongs
/// to the workspace, not necessarily to this release or the active head.
pub struct Observation {
    pub workspace: String,
    pub release: String,
    pub rules: String,
    pub target: Target,
    pub coverage: Coverage,
    pub index_ready: bool,
    pub desired: Option<Target>,
}

pub struct Viewer<'a, V> {
    pub catalog: &'a Native<V>,
    pub workspace: &'a str,
    pub scope: Scope<'a>,
    pub grant: &'a Grant,
    pub rules: &'a str,
    pub approved: &'a BTreeMap<String, String>,
    /// Must recheck the live policy against the original connection policy.
    pub authorize: &'a dyn Fn() -> Result<(), Error>,
}

fn failure(error: catalog::Error) -> Error {
    match error {
        catalog::Error::ReplayMismatch => Error::ReplayMismatch,
        catalog::Error::Storage(_) => Error::Internal,
        catalog::Error::Package(_) => Error::BadPackage,
        other => auth_error(other),
    }
}

fn digest(value: &impl serde::Serialize) -> Result<String, Error> {
    let mut state = Sha256::new();
    serde_json::to_writer(&mut state, value).map_err(|_| Error::BadPackage)?;
    Ok(format!("{:x}", state.finalize()))
}

// Git-backed packages can name several dependency slots for one repository.
// Their versioned inventory, when present, is authoritative for mount identity.
fn repositories(package: &Package, workspace: &str) -> Result<u64, Error> {
    #[derive(Deserialize)]
    struct Record {
        publication: Publication,
    }
    let producer = identity_key(&["inventory", "1"]);
    let mut mounts = BTreeSet::new();
    for ((name, _), object, start, end, origin) in &package.sources {
        if name != "validTarget" || origin != &producer {
            continue;
        }
        let (_, raw) = package.objects.iter().find(|(id, _)| id == object)
            .ok_or(Error::BadSource)?;
        let record: Record = serde_json::from_slice(raw).map_err(|_| Error::BadSource)?;
        if start != &Nat::from(0) || end != &Nat::from(raw.len() as u64)
            || record.publication.release != package.release
        {
            return Err(Error::BadSource);
        }
        let snapshot = Snapshot::restore(raw, &record.publication).map_err(|_| Error::BadSource)?;
        let inputs = snapshot.inputs();
        if inputs.workspace != workspace {
            return Err(Error::Forbidden);
        }
        mounts.insert(inputs.root.repository.clone());
        mounts.extend(inputs.dependencies.values().map(|m| m.repository.clone()));
    }
    if !mounts.is_empty() {
        return Ok(mounts.len() as u64);
    }
    let ids: BTreeSet<_> = package.rows.iter().filter_map(|(name, row)| {
        match (name.as_str(), row.as_slice()) {
            ("refAt", [_, _, repo, _]) | ("packageRepo", [_, repo]) => Some(repo),
            _ => None,
        }
    }).collect();
    Ok(ids.len() as u64)
}

impl<V: EvidenceVerifier + Send + Sync> Viewer<'_, V> {
    fn check(&self, workspace: &str) -> Result<(), Error> {
        if workspace.trim().is_empty() || workspace != self.workspace
            || workspace != self.scope.workspace || !self.scope.permissions.contains(&Permission::Read)
        {
            return Err(Error::Forbidden);
        }
        (self.authorize)()
    }

    fn head(&self, expires: Instant) -> Result<ReadLease, Error> {
        let id = self.catalog.current(self.grant).map_err(failure)?.ok_or(Error::NoRelease)?;
        self.pin(&id, expires)
    }

    fn pin(&self, id: &str, expires: Instant) -> Result<ReadLease, Error> {
        if !self.approved.contains_key(id) {
            return Err(Error::NoRelease);
        }
        self.catalog.pin(self.grant, id, self.rules, expires).map_err(failure)
    }

    fn checked(&self, lease: &ReadLease) -> Result<Package, Error> {
        let rev = lease.revision(self.grant).map_err(failure)?;
        let expected = self.approved.get(&rev.id).ok_or(Error::NoRelease)?;
        if rev.rules != self.rules {
            return Err(Error::BadCursor);
        }
        let p = self.catalog.read(self.grant, lease).map_err(failure)?;
        if p.release != rev.id || p.schema != self.rules || digest(&p)? != *expected {
            return Err(Error::Forbidden);
        }
        lease.revision(self.grant).map_err(failure)?;
        Ok(p)
    }

    pub fn overview(
        &self,
        request: LocalInput,
        expires: Instant,
        observation: Option<&Observation>,
    ) -> Result<LocalOutput, Error> {
        self.overview_with_index(request, expires, observation, |_| false)
    }

    pub(crate) fn overview_with_index(
        &self,
        request: LocalInput,
        expires: Instant,
        observation: Option<&Observation>,
        ready: impl FnOnce(&str) -> bool,
    ) -> Result<LocalOutput, Error> {
        let LocalInput::Overview { workspace, release } = request else {
            return Err(Error::BadQuery);
        };
        self.check(&workspace)?;
        let head = self.head(expires)?;
        let active = head.revision(self.grant).map_err(failure)?;
        let historical = if active.id == release {
            None
        } else {
            let selected = self.pin(&release, expires)?;
            // Even its ID and generation require an approved active package.
            self.checked(&head)?;
            Some(selected)
        };
        let lease = historical.as_ref().unwrap_or(&head);
        let revision = lease.revision(self.grant).map_err(failure)?;
        let package = self.checked(lease)?;
        let mut summary = Summary {
            release,
            rules: revision.rules.clone(),
            target: revision.target.clone(),
            repositories: repositories(&package, &workspace)?,
            coverage: Coverage::Unknown,
            failures: 0,
            candidates: 0,
            index_ready: ready(&package.release),
        };
        let mut candidates = BTreeSet::new();
        for (name, row) in &package.rows {
            match (name.as_str(), row.as_slice()) {
                ("failedTask", [_, _]) => summary.failures += 1,
                ("candidateAt", [_, _, _, item]) | ("candidateItem", [_, item, _]) => {
                    candidates.insert(item);
                }
                _ => {}
            }
        }
        summary.candidates = candidates.len() as u64;
        let desired = observation.and_then(|o| o.desired.as_ref());
        if let Some(o) = observation {
            if o.workspace != workspace {
                return Err(Error::Forbidden);
            }
            if o.release != summary.release || o.target != summary.target || o.rules != summary.rules
                || desired.is_some_and(|t| t != &active.target && t.generation <= active.target.generation)
            {
                return Err(Error::StaleParent);
            }
            summary.coverage = o.coverage;
            summary.index_ready = o.index_ready;
        }
        let result = summary.output(&active.id, &active.target, desired);
        self.check(&workspace)?;
        head.revision(self.grant).map_err(failure)?;
        lease.revision(self.grant).map_err(failure)?;
        Ok(result)
    }

    pub fn pin_history(&self, limit: usize, expires: Instant) -> Result<History, Error> {
        self.check(self.workspace)?;
        if !(1..=100).contains(&limit) {
            return Err(Error::BadQuery);
        }
        let head = self.head(expires)?;
        let id = head.revision(self.grant).map_err(failure)?.id.clone();
        Ok(History {
            head, expires, limit, workspace: self.workspace.into(), approvals: digest(self.approved)?,
            next: Some(id), cursor: None,
        })
    }
}

/// Follow only authenticated parent links from the original head. No new
/// grant, policy or publication can move this cursor to another snapshot.
pub struct History {
    head: ReadLease,
    expires: Instant,
    limit: usize,
    workspace: String,
    approvals: String,
    next: Option<String>,
    cursor: Option<String>,
}

impl History {
    pub fn page<V: EvidenceVerifier + Send + Sync>(
        &mut self,
        viewer: &Viewer<'_, V>,
        input: LocalInput,
    ) -> Result<LocalOutput, Error> {
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        let LocalInput::History { workspace, cursor } = input else {
            return Err(Error::BadQuery);
        };
        viewer.check(&workspace)?;
        let active = self.head.revision(viewer.grant).map_err(failure)?;
        if self.approvals != digest(viewer.approved)? {
            return Err(Error::Forbidden);
        }
        if self.workspace != workspace || viewer.rules != active.rules
            || self.next.is_none() || self.cursor != cursor
        {
            return Err(Error::BadCursor);
        }
        let mut next = self.next.clone();
        let mut releases = Vec::with_capacity(self.limit);
        while releases.len() < self.limit {
            let Some(id) = next.take() else { break };
            let pin = viewer.pin(&id, self.expires)?;
            let package = viewer.checked(&pin)?;
            releases.push(package.release);
            // Stop at a policy boundary without exposing a hidden parent's ID.
            next = package.parent.filter(|id| viewer.approved.contains_key(id));
        }
        let next_cursor = if next.is_some() {
            let n = SERIAL.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| Error::Busy)?;
            Some(format!("nh{n}"))
        } else {
            None
        };
        viewer.check(&workspace)?;
        self.head.revision(viewer.grant).map_err(failure)?;
        self.next = next;
        self.cursor = next_cursor.clone();
        Ok(LocalOutput::History { releases, next_cursor })
    }
}
