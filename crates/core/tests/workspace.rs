//! Only this fixture uses the Git CLI. No external repositories or remotes.
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use triai_core::workspace::{Change, Error, Inputs, Mount, Revision, Selection, Tracker};

struct Repo(PathBuf);

impl Drop for Repo {
    fn drop(&mut self) {
        // Only remove a directory for which create_dir succeeded in new().
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Repo {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("triai-git-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let repo = Self(dir);
        repo.git(&["init", "-q", "--template="]);
        repo.git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        // In particular, never inherit GIT_DIR, git worktrees or hook settings.
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
                cmd.env_remove(k);
            }
        }
        let result = cmd
            .current_dir(&self.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.0.join("empty-config"))
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, content: &str) -> String {
        fs::write(self.0.join("source"), content).unwrap();
        self.git(&["add", "source"]);
        self.git(&["commit", "-qm", "fixture"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn resolve(&self, mount: &Mount) -> Revision {
        let spec = match &mount.selection {
            Selection::Branch(name) => format!("refs/heads/{name}"),
            Selection::Commit(id) => id.clone(),
        };
        let objects = self.git(&["show", "-s", "--format=%H %T %P", &spec, "--"]);
        let mut ids = objects.split_whitespace();
        Revision {
            commit: ids.next().unwrap().into(),
            tree: ids.next().unwrap().into(),
            parents: ids.map(String::from).collect(),
            changes: BTreeMap::new(),
        }
    }
}

fn main_branch(repo: &str) -> Mount {
    Mount {
        repository: repo.into(),
        selection: Selection::Branch("main".into()),
    }
}

fn manifest() -> Inputs {
    Inputs {
        workspace: "w".into(),
        root: main_branch("app"),
        dependencies: BTreeMap::new(),
        producer: "fixture-1".into(),
        configuration: b"target=debug".to_vec(),
        coverage: b"source".to_vec(),
    }
}

#[test]
fn rescan_without_notifications_pins_two_versions_and_rejects_old_builds() {
    let app = Repo::new();
    let root = app.commit("root");
    let library = Repo::new();
    let old = library.commit("first");
    let mut inputs = manifest();
    inputs.dependencies.insert(
        "stable".into(),
        Mount {
            repository: "library".into(),
            selection: Selection::Commit(old.clone()),
        },
    );
    inputs
        .dependencies
        .insert("dev".into(), main_branch("library"));
    let read = |m: &Mount| {
        Some(if m.repository == "app" {
            app.resolve(m)
        } else {
            library.resolve(m)
        })
    };
    let mut tracker = Tracker::default();
    let (a, before) = tracker.rescan(inputs.clone(), read).unwrap();
    assert_eq!(tracker.rescan(inputs.clone(), read).unwrap().0, a);
    let new = library.commit("second");
    let (b, after) = tracker.rescan(inputs.clone(), read).unwrap();
    assert_eq!(before.root().commit, root);
    assert_eq!(before.root(), after.root());
    assert_eq!(before.dependency("dev").unwrap().commit, old);
    assert_eq!(after.dependency("stable").unwrap().commit, old);
    assert_eq!(after.dependency("dev").unwrap().commit, new);
    assert_eq!(after.dependency("dev").unwrap().parents, [old.clone()]);
    assert_ne!(a.fingerprint, b.fingerprint);
    assert!(!tracker.accepts(&a));
    assert!(tracker.accepts(&b));

    // A -> B -> A reuses the manifest hash but cannot revive the old task.
    library.git(&["update-ref", "refs/heads/main", &old]);
    let (c, _) = tracker.rescan(inputs.clone(), read).unwrap();
    assert_eq!(a.fingerprint, c.fingerprint);
    assert!(!tracker.accepts(&a));
    assert!(tracker.accepts(&c));
    assert!(matches!(
        tracker.rescan(inputs.clone(), |_| None),
        Err(Error::Unresolved(_))
    ));
    assert!(!tracker.accepts(&c));
    let (d, _) = tracker.rescan(inputs, read).unwrap();
    assert_ne!(d.generation, c.generation);
}

#[test]
fn local_content_deletion_and_build_metadata_are_separate_inputs() {
    let app = Repo::new();
    app.commit("root");
    let root = app.resolve(&main_branch("app"));
    let fingerprint = |inputs: Inputs| {
        inputs
            .resolve(|_| {
                let mut revision = root.clone();
                let change = match fs::read(app.0.join("source")) {
                    Ok(bytes) if bytes == b"root" => None,
                    Ok(bytes) => Some(Change::File {
                        executable: false,
                        bytes,
                    }),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Change::Delete),
                    Err(e) => panic!("{e}"),
                };
                if let Some(change) = change {
                    revision.changes.insert(b"source".to_vec(), change);
                }
                Some(revision)
            })
            .unwrap()
            .fingerprint()
    };
    let clean = fingerprint(manifest());
    for adjust in [
        |i: &mut Inputs| i.producer.push('2'),
        |i: &mut Inputs| i.coverage.push(1),
        |i: &mut Inputs| i.configuration.push(0),
    ] {
        let mut edited = manifest();
        adjust(&mut edited);
        assert_ne!(clean, fingerprint(edited));
    }
    fs::write(app.0.join("source"), [0xff, 0, 0xfe]).unwrap();
    let dirty = fingerprint(manifest());
    fs::write(app.0.join("source"), []).unwrap();
    let empty = fingerprint(manifest());
    fs::remove_file(app.0.join("source")).unwrap();
    let deleted = fingerprint(manifest());
    assert_ne!(clean, dirty);
    assert_ne!(dirty, empty);
    assert_ne!(empty, deleted);
    assert_ne!(clean, deleted);
}

#[test]
fn resolution_is_shared_per_selector_and_pinned_ids_cannot_drift() {
    let app = Repo::new();
    app.commit("root");
    let mut inputs = manifest();
    inputs
        .dependencies
        .insert("one".into(), inputs.root.clone());
    let mut reads = 0;
    let snapshot = inputs
        .clone()
        .resolve(|m| {
            reads += 1;
            Some(app.resolve(m))
        })
        .unwrap();
    assert_eq!(reads, 1);
    let mount = inputs.dependencies.remove("one").unwrap();
    inputs.dependencies.insert("two".into(), mount);
    assert_ne!(
        snapshot.fingerprint(),
        inputs
            .clone()
            .resolve(|_| Some(snapshot.root().clone()))
            .unwrap()
            .fingerprint()
    );
    inputs.root.selection = Selection::Commit("a".repeat(40));
    assert!(matches!(
        inputs.resolve(|_| Some(snapshot.root().clone())),
        Err(Error::InvalidRevision(_))
    ));
}

#[test]
fn reject_paths_and_invalid_inputs_before_adapter_access() {
    for bad in [
        "",
        " ",
        ".",
        "..",
        "../repo",
        "./source",
        "/tmp/repo",
        "owner/repo",
        r"C:\repo",
        r"\\share\repo",
        "file:///repo",
        "a\0b",
    ] {
        let mut input = manifest();
        input.dependencies.insert("lib".into(), main_branch(bad));
        assert_eq!(
            input.resolve(|_| panic!("invalid manifest reached adapter")),
            Err(Error::InvalidManifest)
        );
    }
    for adjust in [
        |i: &mut Inputs| i.workspace.clear(),
        |i: &mut Inputs| i.producer = " ".into(),
        |i: &mut Inputs| i.configuration.clear(),
        |i: &mut Inputs| i.coverage.clear(),
        |i: &mut Inputs| {
            i.dependencies.insert(" ".into(), main_branch("lib"));
        },
    ] {
        let mut input = manifest();
        adjust(&mut input);
        assert_eq!(input.validate(), Err(Error::InvalidManifest));
    }
}

#[test]
fn reject_revision_expressions_and_unresolved_slots() {
    for name in [
        "",
        "HEAD",
        "@",
        "--help",
        "refs/heads/main",
        "main^",
        "a..b",
        "a@{1}",
        "a:b",
        ".a",
        "a//b",
        "a/.b",
        "a.lock/b",
        "a b",
        "a/",
        "a.",
        "a\0b",
        r"a\b",
    ] {
        let bad = Mount {
            repository: "lib".into(),
            selection: Selection::Branch(name.into()),
        };
        assert_eq!(bad.validate(), Err(Error::InvalidManifest), "{name:?}");
    }
    for id in [
        "HEAD".into(),
        "a".repeat(39),
        "X".repeat(40),
        "0".repeat(65),
    ] {
        assert_eq!(
            Mount {
                repository: "lib".into(),
                selection: Selection::Commit(id)
            }
            .validate(),
            Err(Error::InvalidManifest)
        );
    }
    let mut input = manifest();
    input.root.selection = Selection::Branch("feature/新接口".into());
    let dep = main_branch("lib-1");
    input.dependencies.insert("lib".into(), dep.clone());
    let expected = input.root.clone();
    let result = input.resolve(|mount| {
        (mount == &expected).then(|| Revision {
            commit: "1".repeat(64),
            tree: "a".repeat(64),
            parents: vec![],
            changes: BTreeMap::new(),
        })
    });
    assert_eq!(result, Err(Error::Unresolved(dep)));
}

#[test]
fn archive_reconstructs_old_bindings_without_access_to_live_repositories() {
    use triai_core::workspace::{Snapshot, snapshot::Publication};
    let mut inputs = manifest();
    inputs.dependencies.insert("dev".into(), main_branch("lib"));
    let mut tracker = Tracker::default();
    let revision = |commit: &str| Revision {
        commit: commit.repeat(40),
        tree: "f".repeat(40),
        parents: vec!["e".repeat(40), "d".repeat(40)],
        changes: BTreeMap::from([
            (
                vec![0xff, b'b'],
                Change::File {
                    executable: true,
                    bytes: vec![0, 0xfe],
                },
            ),
            (b"name".to_vec(), Change::Symlink(vec![0xfd])),
            (b"removed".to_vec(), Change::Delete),
        ]),
    };
    let (target, old) = tracker
        .rescan(inputs.clone(), |_| Some(revision("a")))
        .unwrap();
    let publication = Publication {
        release: "P1".into(),
        target,
        runs: ["run-1".into(), "run-2".into()].into(),
        review_manifest: "approval-1".into(),
    };
    let data = old.archive(&publication).unwrap();
    let (_, new) = tracker
        .rescan(inputs, |m| {
            Some(revision(if m.repository == "lib" { "b" } else { "a" }))
        })
        .unwrap();
    assert_eq!(old.root(), new.root());
    assert_ne!(old.dependency("dev"), new.dependency("dev"));
    assert!(!tracker.accepts(&publication.target));
    let replay = Snapshot::restore(&data, &publication).unwrap();
    assert_eq!(old, replay);
    assert_eq!(data, replay.archive(&publication).unwrap());
    assert!(new.archive(&publication).is_err());
    for change in [
        |p: &mut Publication| p.release.push('2'),
        |p: &mut Publication| p.target.generation += 1,
        |p: &mut Publication| p.runs.clear(),
        |p: &mut Publication| p.review_manifest.push('2'),
    ] {
        let mut other = publication.clone();
        change(&mut other);
        assert!(Snapshot::restore(&data, &other).is_err());
    }
    let value: serde_json::Value = serde_json::from_slice(&data).unwrap();
    for invalid in [
        |s: &mut serde_json::Value| {
            s["revisions"].as_array_mut().unwrap().pop();
        },
        |s: &mut serde_json::Value| {
            let entries = s["revisions"].as_array_mut().unwrap();
            entries.push(entries[0].clone());
        },
        |s: &mut serde_json::Value| s["revisions"][0][1]["tree"] = "b".repeat(40).into(),
        |s: &mut serde_json::Value| s["inputs"]["configuration"][0] = 42.into(),
    ] {
        let mut tampered = value.clone();
        invalid(&mut tampered);
        assert!(Snapshot::restore(&serde_json::to_vec(&tampered).unwrap(), &publication).is_err());
    }
}
