//! Durable build admission and checkpoints. The coordinator serializes one
//! worker per workspace. Cancellation races the Committing checkpoint via CAS.
//! No in-memory partial output is trusted after a restart.
use super::Admin;
use crate::{
    protocol::{
        Error, Scope,
        local::{LocalInput, LocalOutput},
    },
    publication::Publisher,
};
use serde::{Deserialize, Serialize};
use triai_core::{
    session::{Grant, Target},
    workspace::{Snapshot, Target as InputTarget},
};
use triai_store::catalog::{self, Catalog};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub enum Checkpoint {
    Queued,
    Capture,
    Analyze,
    Merge,
    Committing,
    Index,
    Done,
    Cancelled,
    Obsolete,
}

impl Checkpoint {
    fn pending(self) -> bool {
        !matches!(self, Self::Done | Self::Cancelled | Self::Obsolete)
    }
    fn cancellable(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Capture | Self::Analyze | Self::Merge
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub id: String,
    pub revision: String,
    pub target: InputTarget,
    pub parent: Option<String>,
    pub release: String,
    pub checkpoint: Checkpoint,
}

impl Build {
    fn target(&self) -> Target {
        Target {
            generation: self.target.generation,
            fingerprint: self.target.fingerprint.clone(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Queue {
    jobs: Vec<Build>,
}

/// A positive answer must match release, parent, rules and target in the
/// committed catalog. Any ambiguity stops recovery, never reissues a commit.
pub trait BuildStore: Catalog {
    fn published(&self, grant: &Grant, build: &Build) -> Result<bool, Error>;
}

/// Capture a fresh coherent snapshot. The analysis adapter selects initial
/// vs incremental extraction using the pinned parent, and emits complete
/// packages with sources. Indexing is idempotent for the fixed release.
pub trait Pipeline {
    type Facts;
    fn capture(&mut self, job: &Build) -> Result<Snapshot, Error>;
    fn analyze(&mut self, job: &Build, snapshot: Snapshot) -> Result<Self::Facts, Error>;
    fn merge(&mut self, job: &Build, facts: Self::Facts) -> Result<Vec<u8>, Error>;
    fn index(&mut self, job: &Build) -> Result<(), Error>;
}

fn failure(e: catalog::Error) -> Error {
    match e {
        catalog::Error::StaleTarget => Error::StaleParent,
        catalog::Error::Denied => Error::Forbidden,
        catalog::Error::Package(e) => match e.code() {
            "STALE_PARENT" => Error::StaleParent,
            "DUPLICATE_RELEASE" => Error::DuplicateRelease,
            "BAD_SOURCE" => Error::BadSource,
            "INVALID_BASE" => Error::InvalidBase,
            _ => Error::BadPackage,
        },
        _ => Error::Internal,
    }
}

impl Admin {
    /// Revision and target come from the coordinator's latest successful
    /// rescan. Allocate the job ID only for newly admitted work.
    pub fn enqueue_build(
        &self,
        scope: &Scope<'_>,
        request: LocalInput,
        target: InputTarget,
        parent: Option<String>,
        allocate: impl FnOnce() -> Result<String, Error>,
    ) -> Result<LocalOutput, Error> {
        let LocalInput::Build {
            workspace,
            revision,
        } = request
        else {
            return Err(Error::BadQuery);
        };
        self.authorize(scope, &workspace)?;
        let (current, configuration) = self.configuration(scope)?;
        if configuration.is_none() || current != revision {
            return Err(Error::StaleParent);
        }
        if target.fingerprint.is_empty() {
            return Err(Error::BadQuery);
        }
        let record = self.read::<Queue>("builds")?;
        let mut queue = record.value.unwrap_or_default();
        if let Some(last) = queue.jobs.last() {
            if last.target.generation > target.generation
                || (last.target.generation == target.generation && last.target != target)
            {
                return Err(Error::StaleParent);
            }
            if last.target == target
                && last.revision == revision
                && !matches!(
                    last.checkpoint,
                    Checkpoint::Cancelled | Checkpoint::Obsolete
                )
            {
                return Ok(LocalOutput::Build {
                    job_id: last.id.clone(),
                });
            }
        }
        for prior in &mut queue.jobs {
            if prior.checkpoint.cancellable() {
                prior.checkpoint = Checkpoint::Obsolete
            }
        }
        let id = allocate()?;
        if id.is_empty() || queue.jobs.iter().any(|j| j.id == id) {
            return Err(Error::BadQuery);
        }
        queue.jobs.push(Build {
            id: id.clone(),
            revision,
            target,
            parent,
            release: format!("build-{id}"),
            checkpoint: Checkpoint::Queued,
        });
        self.write("builds", &record.revision.to_string(), Some(queue))?;
        Ok(LocalOutput::Build { job_id: id })
    }

    fn checkpoint(&self, job: &Build, phase: Checkpoint) -> Result<Build, Error> {
        let record = self.read::<Queue>("builds")?;
        let mut queue = record.value.ok_or(Error::BadQuery)?;
        let current = queue
            .jobs
            .iter_mut()
            .find(|j| j.id == job.id)
            .ok_or(Error::BadQuery)?;
        if current.checkpoint == Checkpoint::Cancelled {
            return Err(Error::Cancelled);
        }
        if current.checkpoint != job.checkpoint {
            return Err(Error::StaleParent);
        }
        current.checkpoint = phase;
        let next = current.clone();
        self.write("builds", &record.revision.to_string(), Some(queue))?;
        Ok(next)
    }

    pub fn cancel_build(&self, scope: &Scope<'_>, id: &str) -> Result<bool, Error> {
        self.authorize(scope, scope.workspace)?;
        let queue = self.read::<Queue>("builds")?.value.ok_or(Error::BadQuery)?;
        let job = queue
            .jobs
            .iter()
            .find(|j| j.id == id)
            .ok_or(Error::BadQuery)?;
        if !job.checkpoint.cancellable() {
            return Ok(false);
        }
        self.checkpoint(job, Checkpoint::Cancelled)?;
        Ok(true)
    }

    pub fn run_next(
        &self,
        scope: &Scope<'_>,
        grant: &Grant,
        publisher: &Publisher,
        store: &mut impl BuildStore,
        pipeline: &mut impl Pipeline,
    ) -> Result<Option<String>, Error> {
        self.authorize(scope, scope.workspace)?;
        let queue = self.read::<Queue>("builds")?.value.unwrap_or_default();
        let Some(mut job) = queue.jobs.into_iter().find(|j| j.checkpoint.pending()) else {
            return Ok(None);
        };
        let committed = store.published(grant, &job)?;
        if !committed && job.checkpoint == Checkpoint::Index {
            return Err(Error::ReplayMismatch);
        }
        if !committed {
            if self.configuration(scope)?.0 != job.revision {
                self.checkpoint(&job, Checkpoint::Obsolete)?;
                return Err(Error::StaleParent);
            }
            let ticket = match publisher.begin(
                job.parent.clone(),
                job.release.clone(),
                job.target(),
                "triai/1".into(),
            ) {
                Ok(ticket) => ticket,
                Err(e) => {
                    self.checkpoint(&job, Checkpoint::Obsolete)?;
                    return Err(failure(e));
                }
            };
            job = self.checkpoint(&job, Checkpoint::Capture)?;
            let snapshot = pipeline.capture(&job)?;
            if snapshot.inputs().workspace != self.workspace
                || snapshot.fingerprint() != job.target.fingerprint
            {
                self.checkpoint(&job, Checkpoint::Obsolete)?;
                return Err(Error::StaleParent);
            }
            job = self.checkpoint(&job, Checkpoint::Analyze)?;
            let facts = pipeline.analyze(&job, snapshot)?;
            job = self.checkpoint(&job, Checkpoint::Merge)?;
            let input = pipeline.merge(&job, facts)?;
            let prepared = ticket.stage(store, grant, &input).map_err(failure)?;
            job = self.checkpoint(&job, Checkpoint::Committing)?;
            // Serialize the final configuration CAS with workspace edits.
            // Never hold the file-state lock while writing checkpoints.
            let result = {
                let _guard = super::WRITE.lock().map_err(|_| Error::Internal)?;
                if self.configuration(scope)?.0 != job.revision {
                    Err(Error::StaleParent)
                } else {
                    publisher.publish(store, grant, prepared).map_err(failure)
                }
            };
            if matches!(result, Err(Error::StaleParent)) {
                self.checkpoint(&job, Checkpoint::Obsolete)?;
            }
            result?;
        }
        job = self.checkpoint(&job, Checkpoint::Index)?;
        pipeline.index(&job)?;
        self.checkpoint(&job, Checkpoint::Done)?;
        Ok(Some(job.release))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Configuration;
    use super::*;
    use crate::protocol::Permission;
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::PathBuf,
    };
    use triai_core::{
        package::{History, Package},
        session::Sessions,
        workspace::{Inputs, Mount, Revision, Selection},
    };
    use triai_store::catalog::{Candidate, ReadLease};

    #[derive(Default)]
    struct Store(Vec<Candidate<Vec<u8>>>);
    impl Catalog for Store {
        type Staged = Vec<u8>;
        fn stage(
            &self,
            _: &Grant,
            input: &[u8],
            target: Target,
            rules: &str,
        ) -> catalog::Result<Candidate<Self::Staged>> {
            let mut history = History::default();
            for old in &self.0 {
                history.accept(&old.staged)?;
            }
            Ok(Candidate {
                package: history.accept(input)?,
                target,
                rules: rules.into(),
                staged: input.to_vec(),
            })
        }
        fn commit(&mut self, _: &Grant, c: Candidate<Self::Staged>) -> catalog::Result<String> {
            let release = c.package.release.clone();
            self.0.push(c);
            Ok(release)
        }
        fn read(&self, grant: &Grant, lease: &ReadLease) -> catalog::Result<Package> {
            let id = &lease.revision(grant)?.id;
            self.0
                .iter()
                .find(|c| &c.package.release == id)
                .map(|c| c.package.clone())
                .ok_or(catalog::Error::NoRelease)
        }
    }
    impl BuildStore for Store {
        fn published(&self, _: &Grant, job: &Build) -> Result<bool, Error> {
            Ok(self.0.iter().any(|c| {
                c.package.release == job.release
                    && c.package.parent == job.parent
                    && c.target == job.target()
                    && c.rules == "triai/1"
            }))
        }
    }

    struct Producer {
        inputs: Inputs,
        commit: String,
        captures: usize,
        fail_index: bool,
        indexed: Vec<String>,
    }
    impl Producer {
        fn snapshot(&self) -> Snapshot {
            self.inputs
                .clone()
                .resolve(|_| {
                    Some(Revision {
                        commit: self.commit.clone(),
                        tree: "d".repeat(40),
                        parents: vec![],
                        changes: BTreeMap::new(),
                    })
                })
                .unwrap()
        }
        fn target(&self, generation: u64) -> InputTarget {
            InputTarget {
                generation,
                fingerprint: self.snapshot().fingerprint(),
            }
        }
    }
    impl Pipeline for Producer {
        type Facts = ();
        fn capture(&mut self, job: &Build) -> Result<Snapshot, Error> {
            assert_eq!(job.checkpoint, Checkpoint::Capture);
            self.captures += 1;
            Ok(self.snapshot())
        }
        fn analyze(&mut self, job: &Build, _: Snapshot) -> Result<(), Error> {
            assert_eq!(job.checkpoint, Checkpoint::Analyze);
            Ok(())
        }
        fn merge(&mut self, job: &Build, _: ()) -> Result<Vec<u8>, Error> {
            assert_eq!(job.checkpoint, Checkpoint::Merge);
            Ok(serde_json::to_vec(&serde_json::json!({
                "schema":"triai/1","release":job.release,"parent":job.parent,"ids":[0,1,2,3,4],
                "rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]
            }))
            .unwrap())
        }
        fn index(&mut self, job: &Build) -> Result<(), Error> {
            assert_eq!(job.checkpoint, Checkpoint::Index);
            if self.fail_index {
                return Err(Error::IndexNotReady);
            }
            self.indexed.push(job.release.clone());
            Ok(())
        }
    }
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn deduplicate_cancel_and_resume_index_without_republishing() {
        let path = std::env::temp_dir().join(format!("tri-build-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let dir = Temp(path);
        let mut producer = Producer {
            inputs: Inputs {
                workspace: "w".into(),
                root: Mount {
                    repository: "r".into(),
                    selection: Selection::Branch("main".into()),
                },
                dependencies: BTreeMap::new(),
                configuration: vec![1],
                producer: "v".into(),
                coverage: vec![1],
            },
            commit: "a".repeat(40),
            captures: 0,
            fail_index: true,
            indexed: vec![],
        };
        let scope = Scope {
            workspace: "w",
            permissions: &BTreeSet::from([Permission::Manage]),
        };
        let mut sessions = Sessions::default();
        let grant = sessions.connect("manage".into());
        let admin = Admin::open(&dir.0, "w").unwrap();
        admin
            .write(
                "workspace",
                "0",
                Some(Configuration {
                    inputs: producer.inputs.clone(),
                    repositories: BTreeMap::from([("r".into(), dir.0.clone())]),
                }),
            )
            .unwrap();
        let build = || LocalInput::Build {
            workspace: "w".into(),
            revision: "1".into(),
        };
        let target = producer.target(1);
        let publisher = Publisher::recover(
            [],
            Target {
                generation: 1,
                fingerprint: target.fingerprint.clone(),
            },
        )
        .unwrap();
        let mut store = Store::default();
        admin
            .enqueue_build(
                &scope,
                build(),
                target.clone(),
                None,
                || Ok("cancel".into()),
            )
            .unwrap();
        assert!(admin.cancel_build(&scope, "cancel").unwrap());
        assert_eq!(
            admin.run_next(&scope, &grant, &publisher, &mut store, &mut producer),
            Ok(None)
        );
        admin
            .enqueue_build(&scope, build(), target.clone(), None, || Ok("one".into()))
            .unwrap();
        admin
            .enqueue_build(&scope, build(), target, None, || panic!())
            .unwrap();
        assert_eq!(
            admin.run_next(&scope, &grant, &publisher, &mut store, &mut producer),
            Err(Error::IndexNotReady)
        );
        assert_eq!(store.0.len(), 1);
        let committed = &store.0[0];
        sessions.observe(committed.target.clone()).unwrap();
        sessions
            .publish(
                None,
                triai_core::session::Revision {
                    id: committed.package.release.clone(),
                    rules: committed.rules.clone(),
                    target: committed.target.clone(),
                },
            )
            .unwrap();
        let read_lease = ReadLease::pin(
            &sessions,
            &grant,
            "build-one",
            "triai/1",
            std::time::Instant::now() + std::time::Duration::from_secs(60),
        )
        .unwrap();
        assert_eq!(
            store.read(&grant, &read_lease).unwrap().release,
            "build-one"
        );
        let reopened = Admin::open(&dir.0, "w").unwrap();
        producer.fail_index = false;
        assert_eq!(
            reopened.run_next(&scope, &grant, &publisher, &mut store, &mut producer),
            Ok(Some("build-one".into()))
        );
        assert_eq!(producer.captures, 1);
        producer.commit = "b".repeat(40);
        let second = producer.target(2);
        publisher
            .observe(Target {
                generation: 2,
                fingerprint: second.fingerprint.clone(),
            })
            .unwrap();
        reopened
            .enqueue_build(&scope, build(), second, Some("build-one".into()), || {
                Ok("two".into())
            })
            .unwrap();
        assert_eq!(
            reopened.run_next(&scope, &grant, &publisher, &mut store, &mut producer),
            Ok(Some("build-two".into()))
        );
        assert_eq!(producer.indexed, ["build-one", "build-two"]);
        assert_eq!(producer.captures, 2);
        assert_eq!(store.0.len(), 2);
        assert_eq!(store.0[1].package.parent.as_deref(), Some("build-one"));
        assert_eq!(
            publisher.drain_notifications().unwrap(),
            ["build-one", "build-two"]
        );
    }
}
