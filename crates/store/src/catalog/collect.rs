//! One coordinator per private archive. A worker holds its pin until it
//! actually exits. A cancellation request does not release that pin.
use super::{Error, Result};
use crate::archive::{Archive, ObjectKey, ObjectRef};
use std::{
    collections::HashSet,
    fs,
    sync::{Arc, Mutex, Weak},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Release,
    Backup,
    Staging,
    Reader,
}

struct Root {
    owner: Owner,
    // Construction can have objects on disk that are not yet in a manifest.
    keys: Option<HashSet<ObjectKey>>,
}

#[derive(Clone)]
pub struct Pin(Arc<Root>);

impl Pin {
    pub fn owner(&self) -> Owner {
        self.0.owner
    }
}

#[derive(Default)]
struct State {
    epoch: Arc<()>,
    roots: Vec<Weak<Root>>,
    // Another builder may finish with an uncertain commit before cleanup.
    // Only a non-overlapping recovery writer can reclaim its own creates.
    #[cfg(feature = "native")]
    sole_builder: Weak<Root>,
}

pub struct Collector {
    archive: Archive,
    state: Mutex<State>,
}

pub struct Scan {
    epoch: Arc<()>,
    candidates: Vec<ObjectKey>,
}

fn storage(e: std::io::Error) -> Error {
    Error::Storage(Box::new(e))
}

impl Collector {
    #[cfg(any(test, feature = "native"))]
    pub(super) fn new(archive: Archive) -> Self {
        Self {
            archive,
            state: Mutex::default(),
        }
    }

    fn register(&self, owner: Owner, keys: Option<HashSet<ObjectKey>>) -> Result<Pin> {
        let pin = Arc::new(Root { owner, keys });
        let mut state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
        state.epoch = Arc::new(());
        state.roots.retain(|r| r.strong_count() > 0);
        #[cfg(feature = "native")]
        if pin.keys.is_none() {
            state.sole_builder = if state.roots.iter().filter_map(Weak::upgrade)
                .any(|root| root.keys.is_none()) {
                Weak::new()
            } else {
                Arc::downgrade(&pin)
            };
        }
        state.roots.push(Arc::downgrade(&pin));
        Ok(Pin(pin))
    }

    pub fn pin<'a>(
        &self,
        owner: Owner,
        objects: impl IntoIterator<Item = &'a ObjectRef>,
    ) -> Result<Pin> {
        self.register(
            owner,
            Some(objects.into_iter().map(|r| r.key.clone()).collect()),
        )
    }

    pub fn building(&self) -> Result<Pin> {
        self.register(Owner::Staging, None)
    }

    /// Transfer the construction barrier directly to an epoch-checked scan.
    /// An overlapping builder may already be using a newly created object
    /// without a manifest; defer to normal collection in that case.
    #[cfg(feature = "native")]
    pub(super) fn discard_recovery(&self, building: Pin, mut created: Vec<ObjectKey>) -> Result<()> {
        let scan = {
            let state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
            if !state.sole_builder.ptr_eq(&Arc::downgrade(&building.0)) {
                return Ok(());
            }
            drop(building);
            for root in state.roots.iter().filter_map(Weak::upgrade) {
                let Some(keys) = &root.keys else { return Ok(()) };
                created.retain(|key| !keys.contains(key));
                if created.is_empty() { return Ok(()) }
            }
            Scan { epoch: state.epoch.clone(), candidates: created }
        };
        self.sweep(scan).map(|_| ())
    }

    pub fn scan(&self) -> Result<Scan> {
        let (epoch, roots) = {
            let state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
            (
                state.epoch.clone(),
                state
                    .roots
                    .iter()
                    .filter_map(Weak::upgrade)
                    .collect::<Vec<_>>(),
            )
        };
        let mut candidates = Vec::new();
        let mut live = HashSet::new();
        for root in &roots {
            let Some(keys) = &root.keys else {
                return Ok(Scan { epoch, candidates });
            };
            live.extend(keys.iter().cloned());
        }
        for entry in fs::read_dir(self.archive.directory()?).map_err(storage)? {
            let entry = entry.map_err(storage)?;
            if !entry.file_type().map_err(storage)?.is_file() {
                continue;
            }
            if let Some(key) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<ObjectKey>().ok())
            {
                if !live.contains(&key) {
                    candidates.push(key);
                }
            }
        }
        Ok(Scan { epoch, candidates })
    }

    /// Any intervening registration invalidates this scan, including a pin
    /// that has already been dropped. Never unlink while admitting new pins.
    pub fn sweep(&self, scan: Scan) -> Result<Vec<ObjectKey>> {
        let state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
        if !Arc::ptr_eq(&state.epoch, &scan.epoch) {
            return Err(Error::StaleTarget);
        }
        let dir = self.archive.directory()?;
        let mut deleted = Vec::new();
        for key in scan.candidates {
            let path = dir.join(key.as_str());
            match fs::symlink_metadata(&path) {
                Ok(m) if m.is_file() => {
                    fs::remove_file(path).map_err(storage)?;
                    deleted.push(key);
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(storage(e)),
                _ => {}
            }
        }
        drop(state);
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pins_outlive_cancellation_and_invalidate_scans() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let gc = Collector::new(archive.clone());
        let shared = archive.put(b"shared").await.unwrap();
        let extra = archive.put(b"backup").await.unwrap();
        let first = gc.pin(Owner::Release, [&shared]).unwrap();
        let second = gc.pin(Owner::Release, [&shared]).unwrap();
        let copy = gc.pin(Owner::Backup, [&extra]).unwrap();
        drop(first);
        assert!(gc.sweep(gc.scan().unwrap()).unwrap().is_empty());
        drop(second);
        let scan = gc.scan().unwrap();
        let reader = gc.pin(Owner::Reader, [&shared]).unwrap();
        assert!(matches!(gc.sweep(scan), Err(Error::StaleTarget)));
        let job = gc.building().unwrap();
        let worker = job.clone();
        drop((job, reader));
        assert!(gc.sweep(gc.scan().unwrap()).unwrap().is_empty());
        archive.verify(&shared, b"shared").await.unwrap();
        drop(worker);
        assert_eq!(gc.sweep(gc.scan().unwrap()).unwrap(), vec![shared.key]);
        archive.verify(&extra, b"backup").await.unwrap();
        drop(copy);
        assert_eq!(gc.sweep(gc.scan().unwrap()).unwrap(), vec![extra.key]);
    }
}
