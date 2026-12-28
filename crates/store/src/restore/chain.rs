//! Read-only recovery planning. Input records come from the independently
//! trusted committed log, never a directory scan of uncommitted candidates.
use crate::archive::{Archive, ArchiveError, ObjectRef};
use bytes::Bytes;
use std::collections::BTreeMap;
use triai_core::package::{self, History, ObjectId, Package};

#[derive(Debug, Clone)]
pub struct Commit {
    pub release: String,
    pub rules: String,
    pub package: ObjectRef,
    pub objects: BTreeMap<ObjectId, ObjectRef>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cause {
    Rules,
    WrongRelease,
    PackageObject,
    Package(package::Error),
    Manifest,
    Object(ObjectId),
    Storage,
    WrongHead,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    /// Zero is the baseline. One past the last entry denotes a truncated log.
    pub position: usize,
    pub cause: Cause,
}

impl Failure {
    pub fn code(&self) -> &'static str {
        match self.cause {
            Cause::Storage => "STORAGE_ERROR",
            _ => "REPLAY_MISMATCH",
        }
    }
}

// Only a confirmed missing object or invalid content contradicts a pinned
// reference. Permission, device and worker failures cannot prove a mismatch.
pub(super) fn differs(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::Integrity
        | ArchiveError::Storage(object_store::Error::NotFound { .. }))
}

/// Hold both the exact published bytes and every decoded original in memory.
/// A later replay needs no path lookup, model invocation or live catalogue.
#[derive(Debug)]
pub struct Pinned {
    pub record: Commit,
    pub raw: Bytes,
    pub package: Package,
}

#[derive(Debug)]
pub struct Plan {
    entries: Vec<Pinned>,
}

impl Plan {
    pub fn entries(&self) -> &[Pinned] {
        &self.entries
    }

    /// Consume an isolated replay history ending immediately before the trusted
    /// baseline. For a genesis baseline pass History::default(). A mid-chain
    /// baseline requires the earlier identity allocations and object bindings.
    pub async fn build(
        archive: &Archive,
        mut prefix: History,
        baseline: &Commit,
        log: &[Commit],
        rules: &str,
        expected_head: &str,
    ) -> Result<Self, Failure> {
        let mut entries = Vec::new();
        for (position, record) in std::iter::once(baseline).chain(log).enumerate() {
            let fail = |cause| Failure { position, cause };
            if rules.is_empty() || record.rules != rules {
                return Err(fail(Cause::Rules));
            }
            let raw = archive
                .read(&record.package)
                .await
                .map_err(|e| fail(if differs(&e) { Cause::PackageObject } else { Cause::Storage }))?;
            let package = prefix.accept(&raw).map_err(|e| fail(Cause::Package(e)))?;
            if package.release != record.release {
                return Err(fail(Cause::WrongRelease));
            }
            let originals: BTreeMap<_, _> = package
                .objects
                .iter()
                .map(|(id, bytes)| (id, bytes))
                .collect();
            if !originals.keys().copied().eq(record.objects.keys()) {
                return Err(fail(Cause::Manifest));
            }
            for (id, bytes) in originals {
                archive
                    .verify(&record.objects[id], bytes)
                    .await
                    .map_err(|e| fail(if differs(&e) { Cause::Object(id.clone()) } else { Cause::Storage }))?;
            }
            entries.push(Pinned {
                record: record.clone(),
                raw,
                package,
            });
        }
        if prefix.head() != Some(expected_head) {
            return Err(Failure {
                position: entries.len(),
                cause: Cause::WrongHead,
            });
        }
        Ok(Self { entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn commit(archive: &Archive, id: &str, parent: Option<&str>) -> Commit {
        let raw = serde_json::to_vec(&serde_json::json!({
            "schema": "triai/1", "release": id, "parent": parent,
            "ids": [0,1,2,3,4], "dictionary": [], "rows": [],
            "objects": [["source","YQ=="]], "sources": [], "approvals": []
        }))
        .unwrap();
        Commit {
            release: id.into(),
            rules: "v".into(),
            package: archive.put(&raw).await.unwrap(),
            objects: BTreeMap::from([(
                ObjectId::Name("source".into()),
                archive.put(b"a").await.unwrap(),
            )]),
        }
    }

    #[tokio::test]
    async fn isolate_before_replaying_anything() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let a = commit(&archive, "a", None).await;
        let b = commit(&archive, "b", Some("a")).await;
        let c = commit(&archive, "c", Some("b")).await;
        let cycle = commit(&archive, "a", Some("b")).await;
        let mut wrong = b.clone();
        wrong.rules = "wrong".into();
        let mut missing = b.clone();
        missing.objects.clear();
        for (log, position, cause) in [
            (
                vec![c.clone()],
                1,
                Cause::Package(package::Error::StaleParent),
            ),
            (
                vec![b.clone(), cycle],
                2,
                Cause::Package(package::Error::DuplicateRelease),
            ),
            (vec![b.clone()], 2, Cause::WrongHead),
            (vec![wrong, c.clone()], 1, Cause::Rules),
            (vec![missing, c.clone()], 1, Cause::Manifest),
        ] {
            let err = Plan::build(&archive, History::default(), &a, &log, "v", "c")
                .await
                .unwrap_err();
            assert_eq!(err, Failure { position, cause });
        }
        let log = [b, c];
        let plan = Plan::build(&archive, History::default(), &a, &log, "v", "c")
            .await
            .unwrap();
        assert!(
            plan.entries()
                .iter()
                .map(|p| p.package.release.as_str())
                .eq(["a", "b", "c"])
        );
        let mut prior = History::default();
        prior.accept(&plan.entries()[0].raw).unwrap();
        let suffix = Plan::build(&archive, prior, &log[0], &log[1..], "v", "c")
            .await
            .unwrap();
        assert_eq!(suffix.entries().len(), 2);
        let (id, object) = a.objects.first_key_value().unwrap();
        std::fs::remove_file(dir.path().join(object.key.as_str())).unwrap();
        assert_eq!(plan.entries()[0].package.objects[0].1, b"a");
        let err = Plan::build(&archive, History::default(), &a, &log, "v", "c")
            .await
            .unwrap_err();
        assert_eq!(
            err,
            Failure {
                position: 0,
                cause: Cause::Object(id.clone())
            }
        );
    }
}
