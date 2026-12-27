//! Opt-in test of the trusted initial build. Git supplies the revisions, the
//! locked parser supplies syntax, and replay receives no source repository.
use std::{
    env, fs,
    path::PathBuf,
    process::Command,
    sync::Arc,
};
use triai_analysis::{
    git::repository::Registry,
    grammar::Tool,
    workspace::{
        capture::File,
        initial::{Selected, build},
        sync::Failure,
        sync_language::SyntaxVerifier,
    },
};
use triai_core::{
    package::{History, ObjectId, identity_key},
    workspace::{Selection, Snapshot},
};

const PATHS: [&str; 2] = ["src/atlas.cj", "src/atlas.ets"];
const APP: [&[u8]; 2] = [
    include_bytes!("../../../fixtures/languages/cangjie/before.cj"),
    include_bytes!("../../../fixtures/languages/arkts/before.ets"),
];
const LIB: [&[u8]; 2] = [
    include_bytes!("../../../fixtures/languages/cangjie/after.cj"),
    include_bytes!("../../../fixtures/languages/arkts/after.ets"),
];

struct Repo(PathBuf);

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Repo {
    fn git(&self, args: &[&str]) -> String {
        let result = Command::new("git")
            .current_dir(&self.0)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.0.join("no-config"))
            .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                   "-c", "core.autocrlf=false", "-c", "commit.gpgSign=false"])
            .args(args)
            .output().unwrap();
        assert!(result.status.success(), "fixture git {} failed", args[0]);
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }

    fn create(id: &str, contents: [&[u8]; 2]) -> (Self, Selected) {
        let dir = env::temp_dir().join(format!("triai-initial-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let repo = Repo(dir);
        repo.git(&["init", "-q", "--template=", "-b", "main"]);
        fs::create_dir(repo.0.join("src")).unwrap();
        for (path, bytes) in PATHS.into_iter().zip(contents) {
            fs::write(repo.0.join(path), bytes).unwrap();
        }
        fs::write(repo.0.join("notes.md"), b"tracked documentation").unwrap();
        repo.git(&["add", "src", "notes.md"]);
        repo.git(&["commit", "-qm", "selected"]);
        let commit = repo.git(&["rev-parse", "HEAD"]);
        fs::write(repo.0.join(PATHS[0]), b"staged").unwrap();
        repo.git(&["add", PATHS[0]]);
        fs::write(repo.0.join(PATHS[0]), b"unstaged").unwrap();
        fs::write(repo.0.join("src/local.ets"), b"untracked").unwrap();
        (repo, Selected { repository: id.into(), branch: "main".into(), commit })
    }

    fn state(&self) -> [Vec<u8>; 5] {
        [PATHS[0], "src/local.ets", ".git/index", ".git/HEAD", ".git/refs/heads/main"]
            .map(|p| fs::read(self.0.join(p)).unwrap())
    }
}

#[test]
#[ignore = "requires Git and the trusted precompiled Cangjie and ArkTS grammar bundle"]
fn selected_commits_only_and_detached_replay() {
    let directory = PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").expect("trusted grammar directory"));
    let pin = env::var("TRIAI_GRAMMAR_SHA256").expect("approved manifest digest");
    let tool = Arc::new(Tool::bundle(&directory, &pin).unwrap());
    let (app, root) = Repo::create("app", APP);
    let (lib, api) = Repo::create("lib", LIB);
    let original = [app.state(), lib.state()];
    let mut registry = Registry::default();
    let attempt = |reg: &Registry| build(reg, "workspace", "first", &root, Some(&api), tool.clone(), &|| false);
    assert!(matches!(attempt(&registry), Err(Failure::Unauthorized)));
    registry.grant("app", &app.0).unwrap();
    assert!(matches!(attempt(&registry), Err(Failure::Unauthorized)));
    registry.grant("alias", &app.0).unwrap();
    let alias = Selected { repository: "alias".into(), ..root.clone() };
    assert!(matches!(build(&registry, "workspace", "first", &root, Some(&alias),
        tool.clone(), &|| false), Err(Failure::Invalid)));
    registry.revoke("alias");
    registry.grant("lib", &lib.0).unwrap();
    assert!(matches!(build(&registry, "workspace", "first", &root, Some(&api),
        tool.clone(), &|| true), Err(Failure::Cancelled)));

    // Same tree, different commit. Neither a matching tree nor an old Git
    // object still being present may authorize a stale branch selection.
    for (repo, selected) in [(&app, &root), (&lib, &api)] {
        let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
        let moved = repo.git(&["commit-tree", &tree, "-p", &selected.commit, "-m", "advance"]);
        repo.git(&["update-ref", "refs/heads/main", &moved, &selected.commit]);
        assert!(matches!(attempt(&registry), Err(Failure::Cancelled)));
        repo.git(&["update-ref", "refs/heads/main", &selected.commit, &moved]);
    }
    let result = attempt(&registry).unwrap();
    assert_eq!(original, [app.state(), lib.state()]);
    assert_eq!(result.publication.release, "first");
    assert_eq!(result.publication.target.generation, 1);
    assert_eq!(result.publication.review_manifest, "empty/1");
    assert!(result.publication.runs.is_empty());
    let mut approved = Vec::new();
    for slot in [None, Some("api")] {
        for path in PATHS {
            approved.push(File { slot: slot.map(str::to_owned), path: path.as_bytes().to_vec() });
        }
    }
    assert_eq!(result.files, approved);
    let encoded = serde_json::to_vec(&result.package).unwrap();
    let publication = result.publication;
    drop(result.package);
    drop(registry);
    let paths = [app.0.clone(), lib.0.clone()];
    drop((app, lib));
    assert!(paths.iter().all(|path| !path.try_exists().unwrap()));

    let verifier = SyntaxVerifier::new(tool.clone(), approved.clone(), || true);
    let package = History::default().accept_verified(&encoded, &verifier).unwrap();
    assert_eq!(package.release, "first");
    assert!(package.parent.is_none());
    let mut targets = package.sources.iter().filter(|s| s.0.0 == "validTarget");
    let manifest = &targets.next().unwrap().1;
    assert!(targets.next().is_none());
    let (_, raw) = package.objects.iter().find(|(id, _)| id == manifest).unwrap();
    let fixed = Snapshot::restore(raw, &publication).unwrap();
    assert_eq!(fixed.inputs().workspace, "workspace");
    assert_eq!(fixed.inputs().root.repository, "app");
    assert_eq!(fixed.inputs().root.selection, Selection::Commit(root.commit));
    assert_eq!(fixed.inputs().dependencies.len(), 1);
    assert_eq!(fixed.inputs().dependencies["api"].repository, "lib");
    assert_eq!(fixed.inputs().dependencies["api"].selection, Selection::Commit(api.commit));
    assert!(fixed.root().changes.is_empty());
    assert!(fixed.dependency("api").unwrap().changes.is_empty());
    assert_eq!(package.objects.len(), 5);
    let count = |name: &str| package.rows.iter().filter(|row| row.0 == name).count();
    for name in ["fileIn", "targetUnit", "buildPath", "memberOf", "byteSize", "calleeName"] {
        assert_eq!(count(name), 4, "{name}");
    }
    for (file, body) in approved.iter().zip(APP.into_iter().chain(LIB)) {
        let (blob, _) = package.objects.iter().find(|(_, bytes)| bytes.as_slice() == body).unwrap();
        let ObjectId::Number(id) = blob else { panic!("expected numbered source blob") };
        let tag = serde_json::to_string(&(&file.slot, &file.path)).unwrap();
        let path_key = identity_key(&[tag]);
        let (path, _, _) = package.dictionary.iter()
            .find(|(_, kind, key)| kind == "path" && key == &path_key).unwrap();
        assert!(package.rows.iter().any(|(name, args)| name == "fileIn"
            && args.get(2) == Some(path) && args.get(3) == Some(id)));
        let (_, _, lo, hi, _) = package.sources.iter().find(|(row, obj, ..)|
            row.0 == "calleeName" && obj == blob).unwrap();
        let span = usize::try_from(&lo.0).unwrap()..usize::try_from(&hi.0).unwrap();
        let expected: &[u8] = if file.slot.is_some() { b"lookupAt" } else { b"lookup" };
        assert_eq!(&body[span], expected);
    }
    // Identical relative paths in the root cannot authorize dependency evidence.
    approved.retain(|file| file.slot.is_none());
    let restricted = SyntaxVerifier::new(tool, approved, || true);
    assert!(History::default().accept_verified(&encoded, &restricted).is_err());
}
