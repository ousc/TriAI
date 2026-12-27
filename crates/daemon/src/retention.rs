//! Session retention and durable object retention are distinct. Dropping a
//! release's archive pin only makes *unshared* bytes eligible for a separate
//! collector scan. Never delete an object based on this in-memory report.
use crate::protocol::Error;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Instant,
};
use triai_core::session::Sessions;
use triai_store::{
    archive::{ObjectKey, ObjectRef},
    catalog::collect::{Collector, Owner, Pin},
};

#[cfg(feature = "native")]
mod durable;
#[cfg(feature = "native")]
pub use durable::{Collection, Durable, audit, collect_orphans};

struct Entry {
    until: Instant,
    builds: Arc<()>,
    backups: Arc<()>,
    objects: Vec<ObjectKey>,
    pin: Option<Pin>,
}

impl Entry {
    fn protection(&self, now: Instant) -> Option<Reason> {
        let builds = Arc::strong_count(&self.builds) - 1;
        let backups = Arc::strong_count(&self.backups) - 1;
        if now < self.until {
            Some(Reason::History)
        } else if builds > 0 || backups > 0 {
            Some(Reason::InUse { builds, backups })
        } else {
            None
        }
    }
}

/// Keep this guard in the actual worker, not the cancellation callback.
/// There is no explicit release on timeout: the final clone must drop.
#[derive(Clone)]
pub struct Hold {
    _token: Arc<()>,
    // A disconnected worker can outlive its coordinator. Keep the real
    // collector root, not just the counter used by the retention report.
    _pin: Option<Pin>,
}

#[derive(Default)]
pub struct Retention {
    epoch: Arc<()>,
    releases: BTreeMap<String, Entry>,
}
pub struct Scan {
    epoch: Arc<()>,
    ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reason {
    History,
    /// Recovery of a later release still needs this committed partition.
    ReplayBase,
    InUse { builds: usize, backups: usize },
    HeadOrLease,
    Retired,
}

pub struct Report {
    pub releases: BTreeMap<String, Reason>,
    /// Per-release multiplicities, not permission to delete an archive key.
    pub references: HashMap<ObjectKey, usize>,
}

impl Retention {
    pub fn register(
        &mut self,
        id: String,
        until: Instant,
        objects: &[ObjectRef],
        collector: &Collector,
    ) -> Result<(), Error> {
        let pin = collector
            .pin(Owner::Release, objects)
            .map_err(|_| Error::Internal)?;
        self.insert(id, until, objects, Some(pin))
    }

    fn insert(
        &mut self,
        id: String,
        until: Instant,
        objects: &[ObjectRef],
        pin: Option<Pin>,
    ) -> Result<(), Error> {
        if id.is_empty() {
            return Err(Error::BadQuery);
        }
        if self.releases.contains_key(&id) {
            return Err(Error::DuplicateRelease);
        }
        let mut keys: Vec<_> = objects.iter().map(|obj| obj.key.clone()).collect();
        keys.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        keys.dedup();
        self.releases.insert(
            id,
            Entry {
                until,
                builds: Arc::new(()),
                backups: Arc::new(()),
                objects: keys,
                pin,
            },
        );
        self.epoch = Arc::new(());
        Ok(())
    }

    pub fn protect(&mut self, id: &str, owner: Owner) -> Result<Hold, Error> {
        let entry = self.releases.get(id).ok_or(Error::NoRelease)?;
        let token = match owner {
            Owner::Backup => entry.backups.clone(),
            Owner::Staging => entry.builds.clone(),
            // Readers must have an authorized grant and real pinned lease.
            Owner::Reader | Owner::Release => return Err(Error::BadQuery),
        };
        self.epoch = Arc::new(());
        Ok(Hold { _token: token, _pin: entry.pin.clone() })
    }

    pub fn extend(&mut self, id: &str, until: Instant) -> Result<(), Error> {
        let entry = self.releases.get_mut(id).ok_or(Error::NoRelease)?;
        entry.until = entry.until.max(until);
        self.epoch = Arc::new(());
        Ok(())
    }

    pub fn scan(&self) -> Scan {
        Scan {
            epoch: self.epoch.clone(),
            ids: self.releases.keys().cloned().collect(),
        }
    }

    /// Call under the same workspace lock used for pin, publish and retirement.
    /// Sessions::retire checks live leases and unfinished core tasks at this
    /// exact point, including readers that entered after scan().
    pub fn reap(
        &mut self,
        scan: Scan,
        sessions: &mut Sessions,
        now: Instant,
    ) -> Result<Report, Error> {
        if !Arc::ptr_eq(&scan.epoch, &self.epoch) {
            return Err(Error::StaleParent);
        }
        self.epoch = Arc::new(());
        let mut releases = BTreeMap::new();
        let mut references = HashMap::new();
        for id in scan.ids {
            let e = &self.releases[&id];
            let reason = if let Some(reason) = e.protection(now) {
                reason
            } else if sessions.retire(&id) {
                Reason::Retired
            } else {
                Reason::HeadOrLease
            };
            if reason == Reason::Retired {
                self.releases.remove(&id);
            } else {
                for key in &e.objects {
                    *references.entry(key.clone()).or_default() += 1;
                }
            }
            releases.insert(id, reason);
        }
        Ok(Report {
            releases,
            references,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use triai_core::session::{QueryKey, Revision, Target};
    #[test]
    fn recheck_builds_late_readers_and_disconnected_workers() {
        let now = Instant::now();
        let mut sessions = Sessions::default();
        let mut gc = Retention::default();
        let key = ObjectRef {
            key: "0".repeat(64).parse().unwrap(),
            size: 1,
        };
        for (id, n, parent) in [("a", 1, None), ("b", 2, Some("a"))] {
            let target = Target {
                generation: n,
                fingerprint: id.into(),
            };
            sessions.observe(target.clone()).unwrap();
            sessions
                .publish(
                    parent,
                    Revision {
                        id: id.into(),
                        target,
                        rules: "v".into(),
                    },
                )
                .unwrap();
            gc.insert(id.into(), now, std::slice::from_ref(&key), None)
                .unwrap();
        }
        let scan = gc.scan();
        let build = gc.protect("a", Owner::Staging).unwrap();
        assert!(matches!(
            gc.reap(scan, &mut sessions, now),
            Err(Error::StaleParent)
        ));
        let backup = gc.protect("a", Owner::Backup).unwrap();
        let report = gc.reap(gc.scan(), &mut sessions, now).unwrap();
        assert_eq!(
            report.releases["a"],
            Reason::InUse {
                builds: 1,
                backups: 1
            }
        );
        assert_eq!(report.references[&key.key], 2);
        drop((backup, build));
        let scan = gc.scan();
        let grant = sessions.connect("scope".into());
        let lease = sessions
            .open(&grant, Some("a"), now + Duration::from_secs(5))
            .unwrap();
        assert_eq!(
            gc.reap(scan, &mut sessions, now).unwrap().releases["a"],
            Reason::HeadOrLease
        );
        let (task, waiter) = lease
            .start(
                &grant,
                QueryKey {
                    canonical: "q".into(),
                    index_generation: 0,
                },
                now,
            )
            .unwrap();
        drop((grant, lease, waiter));
        assert!(task.should_stop(now));
        assert_eq!(
            gc.reap(gc.scan(), &mut sessions, now).unwrap().releases["a"],
            Reason::HeadOrLease
        );
        drop(task);
        let result = gc.reap(gc.scan(), &mut sessions, now).unwrap();
        assert_eq!(result.releases["a"], Reason::Retired);
        assert_eq!(result.references[&key.key], 1);
        let g = sessions.connect("read".into());
        assert!(
            sessions
                .open(&g, Some("b"), now + Duration::from_secs(30))
                .is_ok()
        );
    }
}
