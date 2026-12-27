//! Incremental publication over the same transaction as a full import.
//! Only a successful commit releases the plan to cache/notification consumers.
use crate::catalog::{Candidate, Catalog, Error, ReadLease, Result};
use triai_core::{
    incremental::CommitPlan,
    package::{EvidenceVerifier, History},
    session::{Grant, Target},
};

/// History is the writer's trusted replay of the parent's prefix. The
/// catalog independently checks current lineage and grants when committing.
pub struct Update<'a> {
    pub parent: &'a ReadLease,
    pub history: &'a History,
    pub verifier: &'a dyn EvidenceVerifier,
    pub rules: &'a str,
    pub target: Target,
    pub force_full: bool,
}

pub struct Pending<S> {
    candidate: Candidate<S>,
    plan: CommitPlan,
}

impl Update<'_> {
    pub fn stage<C: Catalog>(
        self,
        store: &C,
        grant: &Grant,
        input: &[u8],
    ) -> Result<Pending<C::Staged>> {
        let parent = store.read(grant, self.parent)?;
        let revision = self.parent.revision(grant)?;
        if revision.id != parent.release {
            return Err(Error::ReplayMismatch);
        }
        let plan = CommitPlan::prepare(
            self.history,
            &parent,
            input,
            (&revision.rules, self.rules),
            self.force_full,
            self.verifier,
        )?;
        let candidate = store.stage(grant, input, self.target, self.rules)?;
        if &candidate.package != plan.candidate() || candidate.rules != self.rules {
            return Err(Error::ReplayMismatch);
        }
        Ok(Pending { candidate, plan })
    }
}

impl<S> Pending<S> {
    /// No public preview of dirty tables, honey refreshes or source removals.
    /// An error consumes the staged write without returning a notification.
    pub fn commit(self, store: &mut impl Catalog<Staged = S>, grant: &Grant) -> Result<CommitPlan> {
        let release = store.commit(grant, self.candidate)?;
        if release != self.plan.candidate().release {
            return Err(Error::ReplayMismatch);
        }
        Ok(self.plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};
    use triai_core::{
        package::{Approval, Package, Source},
        session::{Revision, Sessions},
    };

    struct Trusted;
    impl EvidenceVerifier for Trusted {
        fn source(&self, _: &Package, s: &Source, excerpt: &[u8]) -> bool {
            s.4 == "fixture/1" && excerpt == b"x"
        }
        fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
            false
        }
    }

    fn wire(id: &str, parent: Option<&str>, present: bool) -> Vec<u8> {
        let mut value = json!({"schema":"triai/1","release":id,"parent":parent,
            "ids":[0,1,2,3,4,256],"dictionary":[[256,"decl","[\"fixture\"]"]],
            "objects":[["file","eA=="]],"rows":[],"sources":[],"approvals":[]});
        if present {
            value["rows"] = json!([["typeDecl", [256]]]);
            value["sources"] = json!([[["typeDecl", [256]], "file", 0, 1, "fixture/1"]]);
        }
        serde_json::to_vec(&value).unwrap()
    }

    struct FaultCatalog {
        sessions: Sessions,
        head: Package,
        fail: bool,
    }
    impl Catalog for FaultCatalog {
        type Staged = ();
        fn stage(
            &self,
            grant: &Grant,
            input: &[u8],
            target: Target,
            rules: &str,
        ) -> Result<Candidate<()>> {
            self.sessions.authorize(grant)?;
            let mut replay = History::default();
            replay.accept_verified(&wire("a", None, true), &Trusted)?;
            let package = replay.accept_verified(input, &Trusted)?;
            Ok(Candidate {
                package,
                target,
                rules: rules.into(),
                staged: (),
            })
        }
        fn commit(&mut self, grant: &Grant, c: Candidate<()>) -> Result<String> {
            self.sessions.authorize(grant)?;
            if self.fail {
                return Err(Error::Storage(Box::new(std::io::Error::other("write"))));
            }
            self.sessions.publish(
                c.package.parent.as_deref(),
                Revision {
                    id: c.package.release.clone(),
                    target: c.target,
                    rules: c.rules,
                },
            )?;
            self.head = c.package;
            Ok(self.head.release.clone())
        }
        fn read(&self, grant: &Grant, lease: &ReadLease) -> Result<Package> {
            if lease.revision(grant)?.id != self.head.release {
                return Err(Error::NoRelease);
            }
            Ok(self.head.clone())
        }
    }

    #[test]
    fn incremental_publish_releases_one_delta_only_after_success() {
        let mut history = History::default();
        let head = history
            .accept_verified(&wire("a", None, true), &Trusted)
            .unwrap();
        let mut store = FaultCatalog {
            sessions: Sessions::default(),
            head,
            fail: true,
        };
        let target = Target {
            generation: 1,
            fingerprint: "a".into(),
        };
        store.sessions.observe(target.clone()).unwrap();
        store
            .sessions
            .publish(
                None,
                Revision {
                    id: "a".into(),
                    target: target.clone(),
                    rules: "r".into(),
                },
            )
            .unwrap();
        let grant = store.sessions.connect("test".into());
        let lease = ReadLease::pin(
            &store.sessions,
            &grant,
            "a",
            "r",
            Instant::now() + Duration::from_secs(60),
        )
        .unwrap();
        let prepare = |store: &FaultCatalog| {
            Update {
                parent: &lease,
                history: &history,
                verifier: &Trusted,
                rules: "r",
                target: target.clone(),
                force_full: false,
            }
            .stage(store, &grant, &wire("b", Some("a"), false))
            .unwrap()
        };
        let (first, second) = (prepare(&store), prepare(&store));
        let mut visible = Vec::new();
        let mut publish = |pending: Pending<()>, store: &mut FaultCatalog| {
            pending.commit(store, &grant).map(|plan| visible.push(plan))
        };
        let failed = prepare(&store);
        assert_eq!(
            publish(failed, &mut store).unwrap_err().code(),
            "STORAGE_ERROR"
        );
        assert_eq!(store.head.release, "a");
        assert_eq!(store.read(&grant, &lease).unwrap().rows.len(), 1);
        store.fail = false;
        publish(first, &mut store).unwrap();
        assert_eq!(
            publish(second, &mut store).unwrap_err().code(),
            "STALE_PARENT"
        );
        assert_eq!(store.head.release, "b");
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].contributions().withdrawn.len(), 1);
        assert_eq!(visible[0].patch().remove.len(), 1);
        assert_eq!(
            visible[0].changes().dirty(),
            &["typeDecl".to_owned()].into()
        );
    }
}
