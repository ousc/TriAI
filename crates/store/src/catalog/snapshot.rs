//! Pin once under the workspace coordinator's lock, then load outside it.
//! No lookup of Head takes place while reading an existing handle.
use super::{
    Error, ReadLease, Result,
    identity::IdentityFrame,
    sources::Sources,
    staging::{self, Base, Staged},
};
use crate::archive::{Archive, ObjectRef};
use std::{collections::BTreeMap, sync::Arc, time::Instant};
use triai_core::{
    package::{ObjectId, Package},
    session::{Grant, Revision, Sessions},
};

/// Only the workspace catalogue supplies the lookup. The reference must
/// come from its committed release row, never a client-selected content key.
pub struct Pin {
    lease: ReadLease,
    manifest: Arc<ObjectRef>,
}

impl Pin {
    pub fn acquire(
        sessions: &Sessions,
        grant: &Grant,
        release: &str,
        rules: &str,
        expires: Instant,
        lookup: impl FnOnce(&Revision) -> Result<Arc<ObjectRef>>,
    ) -> Result<Self> {
        let lease = ReadLease::pin(sessions, grant, release, rules, expires)?;
        let manifest = lookup(lease.revision(grant)?)?;
        lease.revision(grant)?;
        Ok(Self { lease, manifest })
    }

    pub async fn load(
        self,
        grant: &Grant,
        archive: &Archive,
        prefix: Base<'_>,
    ) -> Result<Snapshot> {
        if self.lease.revision(grant)?.rules != prefix.rules {
            return Err(Error::RulesChanged);
        }
        let data = staging::restore(archive, prefix, &self.manifest).await?;
        let revision = self.lease.revision(grant)?;
        if revision.id != data.package.release || revision.rules != data.rules {
            return Err(Error::ReplayMismatch);
        }
        Ok(Snapshot { pin: self, data })
    }
}

/// Private immutable backing. All fields refer to the exact package whose
/// manifest was fixed at acquisition. Recheck at the service delivery boundary.
pub struct Snapshot {
    pin: Pin,
    data: Staged,
}

impl Snapshot {
    #[cfg(feature = "native")]
    pub(super) fn staged(&self) -> &Staged {
        &self.data
    }

    pub fn lease(&self) -> &ReadLease {
        &self.pin.lease
    }

    pub fn package(&self, grant: &Grant) -> Result<&Package> {
        self.lease().revision(grant)?;
        Ok(&self.data.package)
    }

    pub fn identity(&self, grant: &Grant) -> Result<&IdentityFrame> {
        self.lease().revision(grant)?;
        Ok(&self.data.identity)
    }

    pub fn sources(&self, grant: &Grant) -> Result<&Sources> {
        self.lease().revision(grant)?;
        Ok(&self.data.sources)
    }

    pub fn objects(&self, grant: &Grant) -> Result<&BTreeMap<ObjectId, ObjectRef>> {
        self.lease().revision(grant)?;
        Ok(&self.data.objects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::staging::{
        stage,
        tests::{TrustedFixture, base, fixture},
    };
    use std::time::Duration;
    use triai_core::{package::History, session::Target};

    fn publish(ws: &mut Sessions, generation: u64, id: &str, parent: Option<&str>) {
        let target = Target {
            generation,
            fingerprint: id.into(),
        };
        ws.observe(target.clone()).unwrap();
        ws.publish(
            parent,
            Revision {
                id: id.into(),
                rules: "rules".into(),
                target,
            },
        )
        .unwrap();
    }

    #[tokio::test]
    async fn old_reader_survives_interleaved_publication() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let mut ws = Sessions::default();
        let grant = ws.connect("read".into());
        let expires = Instant::now() + Duration::from_secs(60);
        let raw = serde_json::to_vec(&fixture()).unwrap();
        let a = stage(&archive, base(), &raw).await.unwrap();
        publish(&mut ws, 1, "a", None);
        let old = Pin::acquire(&ws, &grant, "a", "rules", expires, |_| {
            Ok(Arc::new(a.manifest().clone()))
        })
        .unwrap();
        let mut history = History::default();
        let parent = history.accept(&raw).unwrap();
        let prefix = || Base {
            history: &history,
            parent: Some(&parent),
            rules: "rules",
            verifier: &TrustedFixture,
        };
        let mut child = fixture();
        child["release"] = "b".into();
        child["parent"] = "a".into();
        child["objects"][0][0] = "updated".into();
        child["sources"][0][1] = "updated".into();
        child["approvals"][0][1] = "updated".into();
        child["rows"][0][1][0] = 257.into();
        child["sources"][0][0][1][0] = 257.into();
        let b = stage(&archive, prefix(), &serde_json::to_vec(&child).unwrap())
            .await
            .unwrap();
        assert_eq!(history.head(), Some("a"));
        assert!(matches!(
            Pin::acquire(&ws, &grant, "b", "rules", expires, |_| panic!()),
            Err(Error::NoRelease)
        ));
        publish(&mut ws, 2, "b", Some("a"));
        let latest = Pin::acquire(&ws, &grant, "b", "rules", expires, |_| {
            Ok(Arc::new(b.manifest().clone()))
        })
        .unwrap();
        let old = old.load(&grant, &archive, base()).await.unwrap();
        let latest = latest.load(&grant, &archive, prefix()).await.unwrap();
        for (handle, candidate, id) in [(&old, &a, "original"), (&latest, &b, "updated")] {
            let package = handle.package(&grant).unwrap();
            assert_eq!(package, candidate.package());
            assert_eq!(handle.identity(&grant).unwrap().ids(), package.ids);
            let object = ObjectId::Name(id.into());
            assert!(handle.objects(&grant).unwrap().contains_key(&object));
            let src = handle
                .sources(&grant)
                .unwrap()
                .origins(&package.rows[0])
                .next()
                .unwrap();
            assert_eq!(src.object, object);
        }
        let foreign = Sessions::default().connect("read".into());
        assert!(matches!(
            Pin::acquire(&ws, &foreign, "a", "rules", expires, |_| panic!()),
            Err(Error::Denied)
        ));
        assert!(matches!(
            old.package(&ws.connect("read".into())),
            Err(Error::Denied)
        ));
        assert!(matches!(latest.objects(&foreign), Err(Error::Denied)));
        ws.revoke(&grant);
        assert!(matches!(old.sources(&grant), Err(Error::Denied)));
        assert!(matches!(latest.identity(&grant), Err(Error::Denied)));
    }
}
