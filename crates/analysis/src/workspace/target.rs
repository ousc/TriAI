//! A coordinator belongs to exactly one authorized workspace and one service
//! incarnation. Its tickets cannot be reconstructed from a serialized Target.
use std::sync::Arc;
use triai_core::{
    session::Target,
    workspace::{Error as ScanError, Inputs, Mount, Revision, Snapshot, Tracker},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    WrongWorkspace,
    Scan(ScanError),
    Stale,
}

pub struct Coordinator {
    workspace: String,
    incarnation: Arc<()>,
    tracker: Tracker,
    floor: u64,
}

#[derive(Debug)]
pub struct Build {
    incarnation: Arc<()>,
    target: Target,
    snapshot: Snapshot,
}

impl Build {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn target(&self) -> &Target {
        &self.target
    }
}

impl Coordinator {
    /// The service supplies its last durable generation as the floor. The
    /// private incarnation also isolates work dispatched before a restart.
    pub fn recover(workspace: String, last_generation: u64) -> Self {
        Self {
            workspace,
            incarnation: Arc::new(()),
            tracker: Tracker::default(),
            floor: last_generation,
        }
    }

    pub fn dispatch(
        &mut self,
        inputs: Inputs,
        read: impl FnMut(&Mount) -> Option<Revision>,
    ) -> Result<Build, Error> {
        if inputs.workspace != self.workspace {
            return Err(Error::WrongWorkspace);
        }
        let (target, snapshot) = self.tracker.rescan(inputs, read).map_err(Error::Scan)?;
        let generation = self
            .floor
            .checked_add(target.generation)
            .ok_or(Error::Scan(ScanError::GenerationExhausted))?;
        Ok(Build {
            incarnation: self.incarnation.clone(),
            target: Target {
                generation,
                fingerprint: target.fingerprint,
            },
            snapshot,
        })
    }

    /// Rescan under the workspace's publication lock. Submit the ORIGINAL
    /// target with its original publication ticket; the publisher rechecks
    /// the expected parent and the writer identity before switching Head.
    pub fn deliver<T>(
        &mut self,
        build: Build,
        current: Inputs,
        read: impl FnMut(&Mount) -> Option<Revision>,
        submit: impl FnOnce(Target) -> T,
    ) -> Result<T, Error> {
        if !Arc::ptr_eq(&self.incarnation, &build.incarnation) {
            return Err(Error::Stale);
        }
        let scanned = self.dispatch(current, read)?;
        if scanned.target != build.target {
            return Err(Error::Stale);
        }
        Ok(submit(build.target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::manifest::Manifest;
    use triai_core::workspace::Selection;

    fn inputs() -> Inputs {
        Manifest {
            toolchain: "cj/1".into(),
            options: Default::default(),
            arguments: vec![],
            external: Default::default(),
            producer: "adapter/1".into(),
            requested: ["source".into()].into(),
            covered: ["source".into()].into(),
        }
        .prepare(
            "w".into(),
            Mount {
                repository: "repo".into(),
                selection: Selection::Branch("main".into()),
            },
            Default::default(),
        )
        .unwrap()
        .inputs
    }
    fn rev(id: &str) -> Option<Revision> {
        Some(Revision {
            commit: id.repeat(40),
            tree: "f".repeat(40),
            parents: vec![],
            changes: Default::default(),
        })
    }
    #[test]
    fn changed_then_restored_is_a_new_generation() {
        let mut c = Coordinator::recover("w".into(), 7);
        let first = c.dispatch(inputs(), |_| rev("a")).unwrap();
        let second = c.dispatch(inputs(), |_| rev("b")).unwrap();
        let latest = c.dispatch(inputs(), |_| rev("a")).unwrap();
        assert_eq!(first.target().fingerprint, latest.target().fingerprint);
        assert_eq!(first.snapshot().root().commit, "a".repeat(40));
        assert_eq!(latest.target().generation, 10);
        assert_eq!(
            c.deliver(latest, inputs(), |_| rev("a"), |t| t.generation),
            Ok(10)
        );
        for old in [second, first] {
            assert_eq!(
                c.deliver(old, inputs(), |_| rev("a"), |_| panic!("stale delivery")),
                Err::<(), _>(Error::Stale)
            );
        }
    }
    #[test]
    fn failed_scan_restart_and_overflow_fail_closed() {
        let mut c = Coordinator::recover("w".into(), 0);
        let old = c.dispatch(inputs(), |_| rev("a")).unwrap();
        let mut restarted = Coordinator::recover("w".into(), 0);
        let fresh = restarted.dispatch(inputs(), |_| rev("a")).unwrap();
        assert_eq!(old.target(), fresh.target());
        assert_eq!(
            restarted.deliver(old, inputs(), |_| rev("a"), |_| ()),
            Err(Error::Stale)
        );
        assert!(restarted.dispatch(inputs(), |_| None).is_err());
        assert_eq!(
            restarted.deliver(fresh, inputs(), |_| rev("a"), |_| ()),
            Err(Error::Stale)
        );
        let mut at_limit = Coordinator::recover("w".into(), u64::MAX);
        assert_eq!(
            at_limit.dispatch(inputs(), |_| rev("a")).unwrap_err(),
            Error::Scan(ScanError::GenerationExhausted)
        );
    }
}
