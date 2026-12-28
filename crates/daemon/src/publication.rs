//! One coordinator per workspace. Snapshot the parent before building; never
//! rebase an already staged package. The catalog transaction is authoritative.
#[cfg(feature = "native")]
pub mod endpoints;
#[cfg(all(feature = "native", feature = "repository-sync"))]
pub mod production;

use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Mutex},
};
use triai_core::{
    package,
    session::{Grant, Target},
};
use triai_store::catalog::{Candidate, Catalog, Error, Result};

struct State {
    head: Option<String>,
    releases: BTreeSet<String>,
    desired: Target,
    notifications: VecDeque<String>,
}
pub struct Publisher {
    state: Mutex<State>,
    identity: Arc<()>,
}
pub struct Ticket {
    identity: Arc<()>,
    parent: Option<String>,
    release: String,
    target: Target,
    rules: String,
}
pub struct Prepared<S> {
    ticket: Ticket,
    candidate: Candidate<S>,
}

impl State {
    fn check(&self, t: &Ticket) -> Result<()> {
        if self.head != t.parent {
            return Err(package::Error::StaleParent.into());
        }
        if self.releases.contains(&t.release) {
            return Err(package::Error::DuplicateRelease.into());
        }
        if self.desired != t.target {
            return Err(Error::StaleTarget);
        }
        Ok(())
    }
}

impl Publisher {
    /// Seed from durable publication order, including historical identifiers
    /// retained as tombstones. The last entry is Head.
    pub fn recover(history: impl IntoIterator<Item = String>, desired: Target) -> Result<Self> {
        let mut releases = BTreeSet::new();
        let mut head = None;
        for id in history {
            if id.is_empty() || !releases.insert(id.clone()) {
                return Err(Error::ReplayMismatch);
            }
            head = Some(id);
        }
        if desired.fingerprint.is_empty() {
            return Err(Error::StaleTarget);
        }
        Ok(Self {
            identity: Arc::new(()),
            state: Mutex::new(State {
                head,
                releases,
                desired,
                notifications: VecDeque::new(),
            }),
        })
    }

    pub fn observe(&self, target: Target) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
        if target == state.desired {
            return Ok(());
        }
        if target.fingerprint.is_empty() || target.generation <= state.desired.generation {
            return Err(Error::StaleTarget);
        }
        state.desired = target;
        Ok(())
    }

    pub fn begin(
        &self,
        parent: Option<String>,
        release: String,
        target: Target,
        rules: String,
    ) -> Result<Ticket> {
        if rules.trim().is_empty() || release.is_empty() {
            return Err(package::Error::BadPackage.into());
        }
        let ticket = Ticket {
            identity: self.identity.clone(),
            parent,
            release,
            target,
            rules,
        };
        self.state
            .lock()
            .map_err(|_| Error::ReplayMismatch)?
            .check(&ticket)?;
        Ok(ticket)
    }

    /// Only the final transaction runs inside this lock. Catalog::commit must
    /// recheck grant, parent, release and target against its durable state.
    pub fn publish<C: Catalog>(
        &self,
        store: &mut C,
        grant: &Grant,
        prepared: Prepared<C::Staged>,
    ) -> Result<String> {
        let Prepared { ticket, candidate } = prepared;
        if !Arc::ptr_eq(&ticket.identity, &self.identity) {
            return Err(Error::Denied);
        }
        let mut state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
        state.check(&ticket)?;
        let release = store.commit(grant, candidate)?;
        if release != ticket.release {
            return Err(Error::ReplayMismatch);
        }
        state.head = Some(release.clone());
        state.releases.insert(release.clone());
        state.notifications.push_back(release.clone());
        Ok(release)
    }

    pub fn drain_notifications(&self) -> Result<Vec<String>> {
        Ok(self
            .state
            .lock()
            .map_err(|_| Error::ReplayMismatch)?
            .notifications
            .drain(..)
            .collect())
    }
}

impl Ticket {
    /// The owned ticket has no lock guard. Object and manifest writes may
    /// take arbitrarily long without keeping readers out of the workspace.
    pub fn stage<C: Catalog>(
        self,
        store: &C,
        grant: &Grant,
        input: &[u8],
    ) -> Result<Prepared<C::Staged>> {
        let candidate = store.stage(grant, input, self.target.clone(), &self.rules)?;
        if candidate.package.parent != self.parent {
            return Err(package::Error::StaleParent.into());
        }
        if candidate.package.release != self.release {
            return Err(package::Error::BadPackage.into());
        }
        if candidate.target != self.target {
            return Err(Error::StaleTarget);
        }
        if candidate.rules != self.rules {
            return Err(Error::RulesChanged);
        }
        Ok(Prepared {
            ticket: self,
            candidate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{package::Package, session::Sessions};
    use triai_store::catalog::ReadLease;

    #[derive(Default)]
    struct Store {
        fail: bool,
        committed: Vec<String>,
    }
    impl Catalog for Store {
        type Staged = ();
        fn stage(
            &self,
            _: &Grant,
            input: &[u8],
            target: Target,
            rules: &str,
        ) -> Result<Candidate<()>> {
            Ok(Candidate {
                package: Package::parse(input)?,
                target,
                rules: rules.into(),
                staged: (),
            })
        }
        fn commit(&mut self, _: &Grant, c: Candidate<()>) -> Result<String> {
            if self.fail {
                return Err(Error::Denied);
            }
            self.committed.push(c.package.release.clone());
            Ok(c.package.release)
        }
        fn read(&self, _: &Grant, _: &ReadLease) -> Result<Package> {
            unreachable!()
        }
    }
    fn target(generation: u64, s: &str) -> Target {
        Target {
            generation,
            fingerprint: s.into(),
        }
    }
    #[test]
    fn recheck_before_commit_and_notify_only_once() {
        let mut store = Store::default();
        let grant = Sessions::default().connect("manage".into());
        let p = Publisher::recover([], target(1, "a")).unwrap();
        let stage = |s: &Store, n, id: &str| {
            let input = serde_json::json!({"schema":"triai/1","release":id,"parent":null,
                "ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]});
            p.begin(None, id.into(), target(n, "a"), "triai/1".into())
                .unwrap()
                .stage(s, &grant, &serde_json::to_vec(&input).unwrap())
                .unwrap()
        };
        let old = stage(&store, 1, "a");
        p.observe(target(2, "b")).unwrap();
        p.observe(target(3, "a")).unwrap();
        assert!(matches!(
            p.publish(&mut store, &grant, old),
            Err(Error::StaleTarget)
        ));
        let failed = stage(&store, 3, "b");
        store.fail = true;
        assert!(matches!(
            p.publish(&mut store, &grant, failed),
            Err(Error::Denied)
        ));
        assert!(p.drain_notifications().unwrap().is_empty());
        store.fail = false;
        let first = stage(&store, 3, "c");
        let second = stage(&store, 3, "d");
        p.publish(&mut store, &grant, first).unwrap();
        assert!(matches!(
            p.publish(&mut store, &grant, second),
            Err(Error::Package(package::Error::StaleParent))
        ));
        assert_eq!(store.committed, ["c"]);
        assert_eq!(p.drain_notifications().unwrap(), ["c"]);
        assert!(matches!(
            p.begin(Some("c".into()), "c".into(), target(3, "a"), "v".into()),
            Err(Error::Package(package::Error::DuplicateRelease))
        ));
    }
}
