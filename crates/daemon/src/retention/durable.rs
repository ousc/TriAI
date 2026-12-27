//! Native catalogues recover by replaying every ancestor. Do not retire a
//! second, synthetic Sessions or equate a successful audit with permission
//! to remove a ReleaseRecord. Only a future checkpoint can cut this chain.
use super::{Error, Hold, Owner, Reason, Report, Retention, Scan};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Instant,
};
use triai_core::{package::EvidenceVerifier, session::Grant};
use triai_store::{
    archive::{ObjectKey, ObjectRef},
    catalog::{self, commit::Native},
};

fn failure(err: catalog::Error) -> Error {
    match err {
        catalog::Error::Denied => Error::Forbidden,
        catalog::Error::StaleTarget => Error::StaleParent,
        catalog::Error::NoRelease => Error::NoRelease,
        catalog::Error::Storage(_) => Error::BadSource,
        _ => Error::ReplayMismatch,
    }
}

/// A view of the committed roots of one authenticated catalogue. Keep old
/// views alive for the duration of any outstanding maintenance requests.
/// Opening a new view always reconstructs the roots from durable records.
pub struct Durable<'a, V> {
    catalog: &'a Native<V>,
    grant: &'a Grant,
    head: String,
    // Preserve order, roles, sizes and multiplicities. The de-duplicated
    // report alone cannot detect a changed manifest or swapped dependencies.
    inventory: Vec<(String, Vec<ObjectRef>)>,
    retention: Retention,
}

impl<'a, V: EvidenceVerifier + Send + Sync> Durable<'a, V> {
    pub fn open(catalog: &'a Native<V>, grant: &'a Grant) -> Result<Self, Error> {
        Self::load(catalog, grant, true)
    }

    fn load(catalog: &'a Native<V>, grant: &'a Grant, for_workers: bool) -> Result<Self, Error> {
        let inventory = catalog.retention_inventory(grant).map_err(failure)?;
        let head = inventory.last().ok_or(Error::NoRelease)?.0.clone();
        let now = Instant::now();
        let mut retention = Retention::default();
        let mut sizes = HashMap::new();
        for (id, objects) in &inventory {
            check_objects(objects, &mut sizes)?;
            if for_workers {
                retention.register(id.clone(), now, objects, catalog.collector())?;
            } else {
                // Native owns a live pin for every committed partition.
                // A read-only report cannot issue holds and must not bump
                // the collector's generation or invalidate a pending scan.
                retention.insert(id.clone(), now, objects, None)?;
            }
        }
        let view = Self { catalog, grant, head, inventory, retention };
        view.current()?;
        Ok(view)
    }

    fn current(&self) -> Result<(), Error> {
        let head = self.catalog.current(self.grant).map_err(failure)?;
        if head.as_ref() != Some(&self.head) { return Err(Error::StaleParent); }
        Ok(())
    }

    pub fn protect(&mut self, id: &str, owner: Owner) -> Result<Hold, Error> {
        self.current()?;
        self.retention.protect(id, owner)
    }

    pub fn extend(&mut self, id: &str, until: Instant) -> Result<(), Error> {
        self.current()?;
        self.retention.extend(id, until)
    }

    pub fn scan(&self) -> Result<Scan, Error> {
        self.current()?;
        Ok(self.retention.scan())
    }

    /// A delayed maintenance pass rechecks the actual archive, not only the
    /// cached head name. Missing manifests, changed parents and mismatched
    /// physical partitions all abort the pass without dropping any roots.
    pub fn recheck(&mut self, scan: Scan) -> Result<Report, Error> {
        if !Arc::ptr_eq(&scan.epoch, &self.retention.epoch) {
            return Err(Error::StaleParent);
        }
        self.retention.epoch = Arc::new(());
        self.current()?;
        let inventory = self.catalog.retention_inventory(self.grant).map_err(failure)?;
        if inventory.last().map(|(id, _)| id) != Some(&self.head) {
            return Err(Error::StaleParent);
        }
        if inventory != self.inventory || !scan.ids.iter().eq(self.retention.releases.keys()) {
            return Err(Error::ReplayMismatch);
        }
        self.report()
    }

    fn report(&self) -> Result<Report, Error> {
        let now = Instant::now();
        let mut releases = BTreeMap::new();
        let mut references = HashMap::new();
        for (id, entry) in &self.retention.releases {
            let reason = entry.protection(now).unwrap_or(if id == &self.head {
                Reason::HeadOrLease
            } else {
                Reason::ReplayBase
            });
            releases.insert(id.clone(), reason);
            for key in &entry.objects {
                *references.entry(key.clone()).or_default() += 1;
            }
        }
        self.current()?;
        Ok(Report { releases, references })
    }
}

fn check_objects(objects: &[ObjectRef], sizes: &mut HashMap<ObjectKey, u64>) -> Result<(), Error> {
    // One manifest, four mandatory dependencies, then zero or more
    // original objects. Distinct roles can legitimately share a key.
    if objects.len() < 5 { return Err(Error::ReplayMismatch); }
    for object in objects {
        if sizes.insert(object.key.clone(), object.size).is_some_and(|size| size != object.size) {
            return Err(Error::ReplayMismatch);
        }
    }
    Ok(())
}

/// Single-pass diagnostic for a caller that needs no delayed decision.
pub fn audit<V: EvidenceVerifier + Send + Sync>(
    catalog: &Native<V>, grant: &Grant,
) -> Result<Report, Error> {
    Durable::load(catalog, grant, false)?.report()
}

/// Host-side result. The object count only includes successful unlinks. A
/// zero count can also mean that a staging worker still protects all bytes.
pub struct Collection {
    pub retained: Report,
    pub removed_objects: usize,
}

/// Explicit maintenance of a private, single-coordinator archive. This never
/// retires a ReleaseRecord, trims a replay prefix or expires a live worker.
///
/// The host must acquire an exclusive maintenance guard for this archive and
/// grant, covering external writers, backup/restore and policy changes. Fail
/// acquisition if exclusive ownership or registration of all pins is unknown.
/// The guard is held through sweep. The catalogue grant alone grants no GC
/// permission: authorize must also check maintenance rights and the complete
/// retained history under that guard, both before scanning and before sweep.
///
/// Exclusive access to Native excludes concurrent grant revocation and
/// publication through this coordinator. Existing reader, backup and staging
/// pins remain live. A storage error during sweep may follow partial removal
/// of unreferenced bytes; retry only by starting a new pass.
pub fn collect_orphans<V: EvidenceVerifier + Send + Sync, G>(
    catalog: &mut Native<V>,
    grant: &Grant,
    acquire: impl FnOnce(&Grant) -> Result<G, Error>,
    authorize: impl Fn(&G, &Grant, &Report) -> Result<(), Error>,
) -> Result<Collection, Error> {
    catalog.current(grant).map_err(failure)?.ok_or(Error::NoRelease)?;
    let guard = acquire(grant)?;
    // Register independent roots before the collector snapshots its epoch.
    // Keep them until after sweep even if an earlier worker exits meanwhile.
    let mut view = Durable::open(catalog, grant)?;
    authorize(&guard, grant, &view.report()?)?;
    let releases = view.scan()?;
    let collector = catalog.collector();
    let objects = collector.scan().map_err(failure)?;
    let retained = view.recheck(releases)?;
    authorize(&guard, grant, &retained)?;
    view.current()?;
    // Collector rechecks its own epoch under the pin-registration lock and
    // refuses the entire scan if any new pin appeared, even transiently.
    let removed_objects = collector.sweep(objects).map_err(failure)?.len();
    Ok(Collection { retained, removed_objects })
}
