//! Resolve only in-memory destinations admitted at installation. A route
//! identifies a package; the service still checks its independent approved
//! digest and connection policy before reading or returning anything.
use super::{Authorization, Error, Fleet, ReadSelector};
use super::super::{driver::SelectionPin, pipeline::Targets};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use triai_core::{package::{EvidenceVerifier, Package}, session::Grant, workspace::Mount};
use triai_store::catalog::{self, Catalog, ReadLease, commit::Native};

const RULES: &str = "triai/1";

pub trait ReadStore: Send + Sync {
    fn connect(&self, scope: String) -> catalog::Result<Grant>;
    fn pin(&self, grant: &Grant, id: &str, rules: &str, expires: Instant) -> catalog::Result<ReadLease>;
    fn read(&self, grant: &Grant, lease: &ReadLease) -> catalog::Result<Package>;
    fn revoke(&self, grant: &Grant) -> catalog::Result<()>;
}

struct Reader<V>(Arc<Native<V>>);

impl<V: EvidenceVerifier + Send + Sync> ReadStore for Reader<V> {
    fn connect(&self, scope: String) -> catalog::Result<Grant> {
        self.0.connect(scope)
    }
    fn pin(&self, grant: &Grant, id: &str, rules: &str, expires: Instant) -> catalog::Result<ReadLease> {
        self.0.pin(grant, id, rules, expires)
    }
    fn read(&self, grant: &Grant, lease: &ReadLease) -> catalog::Result<Package> {
        self.0.read(grant, lease)
    }
    fn revoke(&self, grant: &Grant) -> catalog::Result<()> {
        self.0.revoke(grant)
    }
}

pub(super) type Readers = BTreeMap<(String, Mount), Arc<dyn ReadStore>>;

pub(super) fn readers<V: EvidenceVerifier + Send + Sync + 'static>(targets: &Targets<V>) -> Readers {
    targets.iter().map(|(key, destination)| {
        let reader: Arc<dyn ReadStore> = Arc::new(Reader(destination.store.clone()));
        (key.clone(), reader)
    }).collect()
}

struct Root {
    select: ReadSelector,
    check: Authorization,
    stores: BTreeMap<(String, Mount), Weak<dyn ReadStore>>,
}

#[derive(Clone)]
pub struct Routes(Arc<Vec<Root>>);

impl Fleet {
    pub fn routes(&self) -> Routes {
        Routes(Arc::new(self.members.iter().map(|member| Root {
            select: member.host.read_selector(),
            check: member.host.read_authority(),
            stores: member.readers.iter().map(|(k,v)| (k.clone(), Arc::downgrade(v))).collect(),
        }).collect()))
    }
}

#[derive(Clone)]
pub struct Route {
    pub release: String,
    pub fingerprint: String,
    pub store: Arc<dyn ReadStore>,
    bound: Arc<Bound>,
}

impl Route {
    /// A moved head or changed default must not invalidate an old page.
    pub fn authorize(&self) -> Result<(), Error> {
        if self.release != self.bound.release || self.fingerprint != self.bound.fingerprint {
            return Err(Error::Forbidden);
        }
        (self.bound.check)()
    }

    pub fn same(&self, other: &Route) -> bool {
        self.release == other.release && self.fingerprint == other.fingerprint
            && Arc::ptr_eq(&self.bound.reader, &other.bound.reader)
    }
}

// Expose no publisher grant, path or selectable database. Revoke remains
// possible after the policy has been withdrawn or the fleet stopped.
struct Bound {
    reader: Arc<dyn ReadStore>,
    check: Authorization,
    release: String,
    fingerprint: String,
    generation: u64,
}

impl Bound {
    fn authorized(&self) -> catalog::Result<()> {
        (self.check)().map_err(|_| catalog::Error::Denied)
    }

    fn validate(&self, grant: &Grant, lease: &ReadLease) -> catalog::Result<()> {
        let revision = lease.revision(grant)?;
        if revision.id != self.release || revision.rules != RULES
            || revision.target.fingerprint != self.fingerprint
            || revision.target.generation > self.generation
        {
            return Err(catalog::Error::ReplayMismatch);
        }
        self.authorized()
    }
}

impl ReadStore for Bound {
    fn connect(&self, scope: String) -> catalog::Result<Grant> {
        self.authorized()?;
        let grant = self.reader.connect(scope)?;
        if let Err(e) = self.authorized() {
            self.reader.revoke(&grant)?;
            return Err(e);
        }
        Ok(grant)
    }
    fn pin(&self, grant: &Grant, id: &str, rules: &str, expires: Instant) -> catalog::Result<ReadLease> {
        self.authorized()?;
        if id != self.release || rules != RULES { return Err(catalog::Error::NoRelease); }
        let lease = self.reader.pin(grant, id, rules, expires)?;
        self.validate(grant, &lease)?;
        Ok(lease)
    }
    fn read(&self, grant: &Grant, lease: &ReadLease) -> catalog::Result<Package> {
        self.validate(grant, lease)?;
        let package = self.reader.read(grant, lease)?;
        if package.release != self.release || package.schema != RULES {
            return Err(catalog::Error::ReplayMismatch);
        }
        self.validate(grant, lease)?;
        Ok(package)
    }
    fn revoke(&self, grant: &Grant) -> catalog::Result<()> {
        self.reader.revoke(grant)
    }
}

impl Root {
    fn resolve(&self, selected: SelectionPin) -> Result<Route, Error> {
        let mut found = None;
        for ((tracking, mount), store) in &self.stores {
            if tracking != &selected.tracking || selected.mount.as_ref().is_some_and(|m| m != mount) {
                continue;
            }
            let bound = Arc::new(Bound {
                reader: store.upgrade().ok_or(Error::Forbidden)?,
                check: self.check.clone(),
                release: selected.release.clone(),
                fingerprint: selected.fingerprint.clone(),
                generation: selected.generation,
            });
            // History can span several approved mounts after a rebind.
            // Inspect pin metadata only, outside the scheduler lock. An
            // inaccessible or inconsistent candidate cannot establish uniqueness.
            if selected.mount.is_none() {
                let probe = bound.connect("route-check".into()).map_err(|_| Error::Forbidden)?;
                let result = bound.pin(&probe, &bound.release, RULES,
                    Instant::now() + Duration::from_secs(10));
                bound.revoke(&probe).map_err(|_| Error::Forbidden)?;
                match result {
                    Ok(_) => (),
                    Err(catalog::Error::NoRelease) => continue,
                    Err(catalog::Error::ReplayMismatch | catalog::Error::RulesChanged) =>
                        return Err(Error::ReplayMismatch),
                    Err(_) => return Err(Error::Forbidden),
                }
            }
            if found.is_some() { return Err(Error::ReplayMismatch); }
            found = Some(Route {
                release: bound.release.clone(),
                fingerprint: bound.fingerprint.clone(),
                store: bound.clone(),
                bound,
            });
        }
        found.ok_or(Error::NoRelease)
    }
}

impl Routes {
    /// Explicit, unrecognized IDs may belong to the service's original
    /// catalog. A known but unavailable branch must never fall back to it.
    pub fn resolve(&self, release: Option<&str>) -> Result<Option<Route>, Error> {
        if release.is_none() && self.0.len() != 1 { return Err(Error::NoRelease); }
        let mut found = None;
        for member in self.0.iter() {
            if let Some(selected) = (member.select)(release)? {
                if found.is_some() { return Err(Error::ReplayMismatch); }
                let route = member.resolve(selected)?;
                route.authorize()?;
                found = Some(route);
            }
        }
        if release.is_none() && found.is_none() { return Err(Error::NoRelease); }
        Ok(found)
    }
}
