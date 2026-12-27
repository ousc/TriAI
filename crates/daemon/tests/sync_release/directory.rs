//! Exercise the production producers against an approved rename pair.
//! The fixture never discovers additional paths from a checkout.
use triai_analysis::{
    publish::{Fact, Policy},
    workspace::{
        capture::Capture,
        sync::Failure,
        sync_build::{Producer, Source, Unit},
    },
};
use triai_core::{
    session::Grant,
    workspace::{Snapshot as Workspace, Target, snapshot::Publication},
};
use triai_store::catalog::{directory::Entry, snapshot::Snapshot};

pub const RENAMES: [&str; 2] = ["src/old.ets", "src/new.ets"];

pub fn arkts(name: &str) -> String {
    std::str::from_utf8(super::BEFORE[1]).unwrap().replace("lookup", name)
}

pub struct Approved<P>(pub P);

impl<P: Producer> Producer for Approved<P> {
    fn inventory(&self) -> bool {
        self.0.inventory()
    }

    fn policy(&self) -> Policy {
        self.0.policy()
    }

    fn units(&self, capture: &Capture) -> Result<Vec<Unit>, Failure> {
        let mut units = self.0.units(capture)?;
        let [old, new] = RENAMES.map(|p| capture.source(None, p.as_bytes()).is_some());
        let absent = match (old, new) {
            (true, false) => RENAMES[1],
            (false, true) => RENAMES[0],
            _ => return Err(Failure::Invalid),
        };
        units.retain(|u| u.source.slot.is_some() || u.source.path.as_slice() != absent.as_bytes());
        Ok(units)
    }

    fn facts(&mut self, source: Source<'_>, cancelled: &dyn Fn() -> bool) -> Result<Vec<Fact>, Failure> {
        self.0.facts(source, cancelled)
    }
}

fn entry(name: &str, directory: bool) -> Entry {
    Entry { name: name.to_owned(), directory }
}

fn publication(pin: &Snapshot, grant: &Grant) -> Publication {
    let revision = pin.lease().revision(grant).unwrap();
    Publication {
        release: revision.id.clone(),
        target: Target {
            generation: revision.target.generation,
            fingerprint: revision.target.fingerprint.clone(),
        },
        review_manifest: "empty/1".into(),
        runs: Default::default(),
    }
}

// All Git checkouts and bare repositories are gone before these snapshots
// are acquired. The third release is a force-update back to the first commit.
pub fn offline(
    pins: &[Snapshot; 3],
    grant: &Grant,
    first: &str,
    second: &str,
    dependency: &str,
    revoke: impl FnOnce(),
) {
    let [a, b, restored] = pins.each_ref().map(|pin| publication(pin, grant));
    assert_eq!(a.target.fingerprint, restored.target.fingerprint);
    assert_ne!(a.target.fingerprint, b.target.fingerprint);
    assert!(a.target.generation < b.target.generation);
    assert!(b.target.generation < restored.target.generation);
    let versions = [
        (&pins[0], &a, first, second, "old.ets"),
        (&pins[1], &b, second, first, "new.ets"),
        (&pins[2], &restored, first, second, "old.ets"),
    ];
    let [old, new, tip] = versions.map(|(pin, release, commit, other, expected)| {
        let package = pin.package(grant).unwrap();
        let mut targets = package.sources.iter().filter(|s| s.0.0 == "validTarget");
        let manifest = &targets.next().unwrap().1;
        assert!(targets.next().is_none());
        let (_, bytes) = package.objects.iter().find(|(id, _)| id == manifest).unwrap();
        let fixed = Workspace::restore(bytes, release).unwrap();
        assert_eq!(fixed.root().commit, commit);
        assert_eq!(fixed.dependency("api").unwrap().commit, dependency);
        assert_eq!(package.rows.iter().filter(|(name, _)| name == "fileIn").count(), 4);
        assert!(package.objects.iter().any(|(_, body)| body.as_slice() == arkts("lookupDependency").as_bytes()));
        assert!(pin.directory(grant, release, "ws", "library", dependency).is_err());
        assert!(pin.directory(grant, release, "ws", "repo", other).is_err());
        let directory = pin.directory(grant, release, "ws", "repo", commit).unwrap();
        let root = directory.list("", None, 64).unwrap();
        assert_eq!(root.entries, [
            entry("atlas.cj", false), entry("atlas.ets", false), entry("src", true),
        ]);
        assert!(root.next.is_none());
        assert!(directory.list("private", None, 64).is_err());
        let nested = directory.list("src", None, 64).unwrap();
        assert_eq!(nested.entries, [entry(expected, false)]);
        assert!(nested.next.is_none());
        directory
    });
    assert!(pins[2].directory(grant, &a, "ws", "repo", first).is_err());
    let cursor = old.list("", None, 2).unwrap().next.unwrap();
    assert!(new.list("", Some(&cursor), 2).is_err());
    assert!(tip.list("", Some(&cursor), 2).is_err());
    assert_eq!(old.list("", Some(&cursor), 2).unwrap().entries, [entry("src", true)]);
    revoke();
    assert!(old.list("", Some(&cursor), 2).is_err());
    assert!(new.list("src", None, 64).is_err());
    assert!(tip.list("", None, 64).is_err());
}
