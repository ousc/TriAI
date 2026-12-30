//! End-to-end, opt-in first installation. The CLI receives the actual desktop
//! profile format and separately granted roots. All Git trees are disposable.
#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    feature = "native",
    feature = "repository-sync",
    feature = "search-text"
))]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};
use triai_core::workspace::{Selection, Snapshot, Target, snapshot::Publication};
use triai_daemon::{selection_binding, service::Policy};
use triai_search::chunks::Span;
use triai_store::{
    archive::Archive,
    catalog::commit::Native,
    honey::{call_source::Error as PositionError, position_source},
};

#[path = "bootstrap/position.rs"]
mod position;
#[path = "bootstrap/slot.rs"]
mod slot;

const POSITION_BUDGET: usize = 2_000_000;
const APP: &[u8] = include_bytes!("../../../fixtures/languages/arkts/before.ets");
const LIB: &[u8] = include_bytes!("../../../fixtures/languages/cangjie/before.cj");

fn git(dir: &Path, args: &[&str]) -> String {
    let result = Command::new("git").current_dir(dir).env_clear()
        .env("PATH", env::var_os("PATH").unwrap())
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
            "-c", "core.autocrlf=false", "-c", "commit.gpgSign=false"])
        .args(args).output().unwrap();
    assert!(result.status.success(), "fixture git {} failed", args[0]);
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn repository(root: &Path, name: &str, file: &str, body: &[u8]) -> (PathBuf, Value) {
    let dir = root.join(name);
    git(root, &["init", "-q", "--template=", "-b", "main", name]);
    fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
    fs::write(dir.join(file), body).unwrap();
    git(&dir, &["add", file]);
    git(&dir, &["commit", "-qm", "selected"]);
    let commit = git(&dir, &["rev-parse", "HEAD"]);
    let meta = dir.metadata().unwrap();
    let record = json!({
        "path":dir, "name":name, "device":meta.dev().to_string(), "inode":meta.ino().to_string(),
        "branch":"main", "commit":commit,
    });
    fs::write(dir.join(file), b"unpublished-private-draft").unwrap();
    (dir, record)
}

fn bootstrap(profile: &Path, store: &Path, grants: &[&Path], expected: Option<&[u8]>) -> Output {
    bootstrap_with(profile, store, grants, expected, &[])
}

fn bootstrap_with(
    profile: &Path, store: &Path, grants: &[&Path], expected: Option<&[u8]>, flags: &[&str],
) -> Output {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_triai-bootstrap"));
    cli.arg("--profile").arg(profile).arg("--store").arg(store)
        .args(["--workspace", "w", "--release", "a", "--grammar"])
        .arg(env::var_os("TRIAI_GRAMMAR_DIR").expect("trusted grammar directory"))
        .arg("--sha256").arg(env::var_os("TRIAI_GRAMMAR_SHA256").expect("approved grammar SHA-256"));
    for root in grants {
        cli.arg("--allow").arg(root);
    }
    cli.args(flags);
    let reply = if let Some(bytes) = expected {
        let mut child = cli.arg("--expect-stdin").stdin(Stdio::piped())
            .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        // Close the private pipe before waiting. A rejected argument list
        // may cause the child to exit without consuming the profile.
        let sent = child.stdin.take().unwrap().write_all(bytes);
        let result = child.wait_with_output().unwrap();
        if let Err(e) = sent {
            assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
            assert!(!result.status.success());
        }
        result
    } else {
        cli.output().unwrap()
    };
    for stream in [&reply.stdout, &reply.stderr] {
        let message = std::str::from_utf8(stream).unwrap();
        for private in [store.parent().unwrap().to_str().unwrap(), "unpublished-private-draft",
            "export function", "lookup(id)", "main.ets", "api.cj"] {
            assert!(!message.contains(private), "private data in bootstrap response");
        }
    }
    reply
}

fn denied(profile: &Path, store: &Path, grants: &[&Path]) {
    let reply = bootstrap(profile, store, grants, None);
    assert!(!reply.status.success());
    assert!(reply.stdout.is_empty());
}

fn stdin_error(profile: &Path, store: &Path, grants: &[&Path], bytes: &[u8], code: &str) {
    let reply = bootstrap(profile, store, grants, Some(bytes));
    assert_eq!(reply.status.code(), Some(1));
    assert!(reply.stdout.is_empty());
    assert_eq!(std::str::from_utf8(&reply.stderr).unwrap().trim(), format!("triAI bootstrap: {code}"));
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    inode: u64,
    changed: (i64, i64),
    digest: [u8; 32],
}

// A rejected retry must not replace a file with an identical-looking copy.
fn frozen(store: &Path) -> [Stamp; 3] {
    ["workspace", "policy.json", "selection.sha256"].map(|name| {
        let path = store.join(name);
        let meta = path.symlink_metadata().unwrap();
        assert!(meta.is_file());
        assert_eq!(meta.nlink(), 1);
        assert_eq!(meta.uid(), store.metadata().unwrap().uid());
        assert_eq!(meta.mode() & 0o7777, 0o600);
        let bytes = fs::read(path).unwrap();
        assert!(!bytes.is_empty());
        let text = std::str::from_utf8(&bytes).unwrap();
        for private in [store.parent().unwrap().to_str().unwrap(), "app-src", "api-src",
            "unpublished-private-draft", "export function", "lookup(id)"] {
            assert!(!text.contains(private), "private selection data in {name}");
        }
        Stamp {
            inode: meta.ino(),
            changed: (meta.ctime(), meta.ctime_nsec()),
            digest: Sha256::digest(bytes).into(),
        }
    })
}

fn binding(store: &Path, profile: &Value, policy: &[u8]) {
    let pin = fs::read_to_string(store.join("selection.sha256")).unwrap();
    assert_eq!(pin.len(), 64);
    assert!(pin.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert_eq!(fs::read(store.join("workspace")).unwrap(), b"w");
    assert!(policy.len() <= selection_binding::MAX_POLICY);
    let grammar = env::var("TRIAI_GRAMMAR_SHA256").unwrap();
    let matches = |p: &Value, ws: &str, release: &str, sha: &str, bytes: &[u8]| {
        selection_binding::digest(p, ws, release, sha, bytes).is_ok_and(|actual| actual == pin)
    };
    assert!(matches(profile, "w", "a", &grammar, policy));
    assert!(!matches(profile, "other", "a", &grammar, policy));
    assert!(!matches(profile, "w", "other", &grammar, policy));
    let mut different = grammar.clone();
    different.replace_range(..1, if grammar.starts_with('0') { "1" } else { "0" });
    assert!(!matches(profile, "w", "a", &different, policy));
    // Whitespace leaves parsed policy values unchanged, but the exact policy
    // bytes authenticated at installation have changed.
    assert!(!matches(profile, "w", "a", &grammar, &[policy, b" "].concat()));
    let mut reversed = profile.clone();
    reversed["repositories"].as_array_mut().unwrap().reverse();
    assert!(!matches(&reversed, "w", "a", &grammar, policy));
    for side in 0..2usize {
        for field in ["path", "name", "device", "inode", "branch", "commit"] {
            let mut changed = profile.clone();
            let field_value = &mut changed["repositories"][side][field];
            let old = field_value.as_str().unwrap();
            let new = match field {
                "device" | "inode" => (old.parse::<u64>().unwrap() ^ 1).to_string(),
                "commit" => format!("{}{}", if old.starts_with('a') { "b" } else { "a" }, &old[1..]),
                _ => format!("{old}-other"),
            };
            *field_value = Value::String(new);
            assert!(!matches(&changed, "w", "a", &grammar, policy), "unbound {side}.{field}");
        }
    }
}

fn check_expected(profile: &Path, store: &Path, grants: &[&Path], recorded: &Value) {
    let mut expected = serde_json::to_vec_pretty(recorded).unwrap();
    stdin_error(profile, store, &[], &expected, "NO_GRANT");
    // Both names resolve to the same authorized dependency commit. The
    // caller's earlier choice must still match the complete current record.
    git(grants[1], &["branch", "other", "main"]);
    let mut stale = recorded.clone();
    stale["repositories"][1]["branch"] = json!("other");
    stdin_error(profile, store, grants, &serde_json::to_vec(&stale).unwrap(), "STALE");
    let mut unknown = recorded.clone();
    unknown["extra"] = json!(true);
    let duplicate = format!(r#"{{"schema":"triai-selection/1","schema":"triai-selection/1","repositories":{}}}"#,
        recorded["repositories"]);
    let mut oversized = expected.clone();
    oversized.resize(selection_binding::MAX_PROFILE + 1, b' ');
    for invalid in [
        Vec::new(), vec![0xff], expected[..expected.len()-1].to_vec(),
        [expected.as_slice(), b"{}"].concat(), serde_json::to_vec(&unknown).unwrap(),
        duplicate.into_bytes(), oversized,
    ] {
        stdin_error(profile, store, grants, &invalid, "BAD_PROFILE");
        assert!(!store.try_exists().unwrap());
    }
    // Different formatting and exactly 16 MiB are accepted. One byte over
    // that limit was rejected above despite being valid JSON.
    expected.resize(selection_binding::MAX_PROFILE, b' ');
    let reply = bootstrap(profile, store, grants, Some(&expected));
    assert!(reply.status.success(), "stdin build refused: {}", String::from_utf8_lossy(&reply.stderr));
    assert_eq!(std::str::from_utf8(&reply.stdout).unwrap().lines().count(), 1);
    assert_eq!(serde_json::from_slice::<Value>(&reply.stdout).unwrap(),
        json!({"workspace":"w","release":"a","files":2,"spans":6}));
    let identity = store.metadata().unwrap().ino();
    let policy = fs::read(store.join("policy.json")).unwrap();
    let before = frozen(store);
    stdin_error(profile, store, grants, &expected, "STORE_EXISTS");
    assert_eq!(before, frozen(store));
    assert_eq!(store.metadata().unwrap().ino(), identity);
    assert_eq!(fs::read(store.join("policy.json")).unwrap(), policy);
}

#[test]
#[ignore = "requires Git, native storage and a trusted precompiled dual grammar bundle"]
fn authorized_profile_to_offline_native_release() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let (app, app_record) = repository(&root, "app-src", "main.ets", APP);
    let (lib, lib_record) = repository(&root, "api-src", "api.cj", LIB);
    let store = root.join("store");
    let selection = root.join("selection");
    fs::create_dir(&selection).unwrap();
    fs::set_permissions(&selection, fs::Permissions::from_mode(0o700)).unwrap();
    let profile = selection.join("profile.json");
    let recorded = json!({"schema":"triai-selection/1","repositories":[app_record, lib_record]});
    let bytes = serde_json::to_vec(&recorded).unwrap();
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(&profile).unwrap().write_all(&bytes).unwrap();
    let grants: [&Path; 2] = [&app, &lib];

    // An intact profile alone is not authority. Order also carries meaning.
    let reversed = [lib.as_path(), app.as_path()];
    let duplicate = [app.as_path(), app.as_path()];
    for invalid in [&grants[..0], &grants[..1], &reversed[..], &duplicate[..]] {
        denied(&profile, &store, invalid);
        assert!(!store.try_exists().unwrap());
    }
    for repo in grants {
        let nested = repo.join("store");
        denied(&profile, &nested, &grants);
        assert!(!nested.try_exists().unwrap());
    }
    let mut altered = recorded.clone();
    altered["repositories"][0]["inode"] = json!("0");
    fs::write(&profile, serde_json::to_vec(&altered).unwrap()).unwrap();
    denied(&profile, &store, &grants);
    assert!(!store.try_exists().unwrap());
    fs::write(&profile, &bytes).unwrap();

    // A new commit may leave the tree unchanged. Still reject a stale choice
    // on either side, even though the original object remains readable.
    for (dir, entry) in grants.iter().zip(recorded["repositories"].as_array().unwrap()) {
        let commit = entry["commit"].as_str().unwrap();
        let tree = git(dir, &["rev-parse", "HEAD^{tree}"]);
        let next = git(dir, &["commit-tree", &tree, "-p", commit, "-m", "advance"]);
        git(dir, &["update-ref", "refs/heads/main", &next, commit]);
        denied(&profile, &store, &grants);
        assert!(!store.try_exists().unwrap());
        git(dir, &["update-ref", "refs/heads/main", commit, &next]);
    }

    let desktop_store = root.join("desktop-store");
    check_expected(&profile, &desktop_store, &grants, &recorded);
    let reply = bootstrap(&profile, &store, &grants, None);
    assert!(reply.status.success(), "bootstrap refused: {}", String::from_utf8_lossy(&reply.stderr));
    assert_eq!(std::str::from_utf8(&reply.stdout).unwrap().lines().count(), 1);
    let receipt: Value = serde_json::from_slice(&reply.stdout).unwrap();
    assert_eq!(receipt, json!({"workspace":"w","release":"a","files":2,"spans":6}));
    assert_eq!(store.metadata().unwrap().mode() & 0o777, 0o700);
    let policy = store.join("policy.json");
    assert_eq!(policy.metadata().unwrap().mode() & 0o777, 0o600);
    assert!(!store.join("initial.json").try_exists().unwrap());
    let identity = store.metadata().unwrap().ino();
    let installed = fs::read(&policy).unwrap();
    let before = frozen(&store);
    denied(&profile, &store, &grants);
    assert_eq!(before, frozen(&store));
    assert_eq!(store.metadata().unwrap().ino(), identity);
    assert_eq!(fs::read(&policy).unwrap(), installed);
    assert_eq!(fs::read(&profile).unwrap(), bytes);
    for path in [app.join("main.ets"), lib.join("api.cj")] {
        assert_eq!(fs::read(path).unwrap(), b"unpublished-private-draft");
    }
    for dir in [app, lib, selection] {
        fs::remove_dir_all(dir).unwrap();
    }
    replay(&store, &recorded, &installed);
    replay(&desktop_store, &recorded, &fs::read(desktop_store.join("policy.json")).unwrap());
    position::check(&desktop_store);
}

// Read the native catalogue after both repositories and the desktop selection
// have been removed. Derive offsets from source fixtures, not the installer.
fn replay(store: &Path, recorded: &Value, installed: &[u8]) {
    let before = frozen(store);
    binding(store, recorded, installed);
    let policy = Policy::read(store, "w").unwrap();
    let db = lbug::Database::new(store.join("catalog.lbug"), lbug::SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
        .throw_on_wal_replay_failure(true)).unwrap();
    let catalog = Native::open(db, Archive::open(store.join("objects")).unwrap(), policy).unwrap();
    let grant = catalog.connect("bootstrap-replay".into()).unwrap();
    assert_eq!(catalog.current(&grant).unwrap().as_deref(), Some("a"));
    let snapshot = catalog.snapshot(&grant, "a", "triai/1", Instant::now() + Duration::from_secs(60)).unwrap();
    let package = snapshot.package(&grant).unwrap();
    let policy: Value = serde_json::from_slice(installed).unwrap();
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(package).unwrap()));
    assert_eq!(policy["approved"], json!({"a":digest}));
    assert_eq!(policy["replay"], false);
    assert_eq!(policy["text_search"].as_array().unwrap().len(), 1);
    let selection = &policy["text_search"][0];
    let spans: Vec<Span> = serde_json::from_slice(&serde_json::to_vec(&selection["spans"]).unwrap()).unwrap();
    assert_eq!(spans.len(), 6);
    let mut expected = BTreeSet::new();
    for body in [APP, LIB] {
        let (object, _) = package.objects.iter().find(|(_, bytes)| bytes.as_slice() == body).unwrap();
        let text = std::str::from_utf8(body).unwrap();
        for symbol in ["lookup", "resolve"] {
            for (offset, _) in text.match_indices(symbol) {
                expected.insert((object.clone(), offset, offset + symbol.len()));
            }
        }
    }
    assert_eq!(expected.len(), 6);
    let mut positions = BTreeSet::new();
    let mut files = BTreeSet::new();
    for span in spans {
        assert_eq!(span.kind, triai_search::chunks::Kind::Symbol);
        assert!(expected.remove(&(span.object.clone(), span.lo, span.hi)));
        let mut ranges = package.rows.iter().filter(|(table, args)| {
            table == "rangeAt" && args.first() == Some(&span.entity)
        });
        let [entity, file, lo, hi] = ranges.next().unwrap().1.as_slice() else {
            panic!("invalid rangeAt")
        };
        assert!(ranges.next().is_none());
        assert_eq!(usize::try_from(&lo.0).unwrap(), span.lo);
        assert_eq!(usize::try_from(&hi.0).unwrap(), span.hi);
        let args = [file.clone(), entity.clone()];
        // Resolve the original on a fresh pin, never from a path or a
        // caller-supplied byte interval. The repeated lookup spelling has
        // different declaration and reference offsets in each language.
        let fresh = catalog.snapshot(&grant, "a", "triai/1", Instant::now() + Duration::from_secs(60)).unwrap();
        let excerpt = position_source::read(&fresh, &grant, &args, POSITION_BUDGET).unwrap();
        let (_, original) = package.objects.iter().find(|(id, _)| id == &span.object).unwrap();
        assert_eq!((excerpt.start, excerpt.end), (span.lo, span.hi));
        assert_eq!(excerpt.bytes, &original[span.lo..span.hi]);
        files.insert(file.clone());
        assert!(positions.insert(args));
    }
    assert!(expected.is_empty());
    assert_eq!(files.len(), 2);
    assert_eq!(positions.len(), 6);
    for args in &positions {
        let other = files.iter().find(|id| *id != &args[0]).unwrap();
        let crossed = [other.clone(), args[1].clone()];
        assert_eq!(position_source::read(&snapshot, &grant, &crossed, POSITION_BUDGET),
            Err(PositionError::Mismatch));
    }
    let args = positions.first().unwrap();
    assert_eq!(position_source::read(&snapshot, &grant, args, 0), Err(PositionError::Budget));
    let rev = snapshot.lease().revision(&grant).unwrap();
    assert_eq!(selection["release"], "a");
    assert_eq!(selection["build"], rev.target.fingerprint);
    let publication = Publication {
        release: "a".into(),
        target: Target {generation: 1, fingerprint: rev.target.fingerprint.clone()},
        review_manifest: "empty/1".into(),
        runs: Default::default(),
    };
    let (_, manifest, ..) = package.sources.iter().find(|s| s.0.0 == "validTarget").unwrap();
    let (_, bytes) = package.objects.iter().find(|(obj, _)| obj == manifest).unwrap();
    let fixed = Snapshot::restore(bytes, &publication).unwrap();
    let commit = |index: usize| recorded["repositories"][index]["commit"].as_str().unwrap();
    assert_eq!(fixed.inputs().root.repository, "root");
    assert_eq!(fixed.inputs().root.selection, Selection::Commit(commit(0).into()));
    assert_eq!(fixed.inputs().dependencies["api"].repository, "dependency");
    assert_eq!(fixed.inputs().dependencies["api"].selection, Selection::Commit(commit(1).into()));
    let tree = snapshot.directory(&grant, &publication, "w", "root", commit(0)).unwrap();
    let page = tree.list("", None, 64).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "main.ets");
    assert!(!page.entries[0].directory && page.next.is_none());
    assert!(snapshot.directory(&grant, &publication, "w", "dependency", commit(1)).is_err());
    catalog.revoke(&grant).unwrap();
    assert!(tree.list("", None, 64).is_err());
    assert_eq!(position_source::read(&snapshot, &grant, args, POSITION_BUDGET),
        Err(PositionError::Forbidden));
    assert_eq!(before, frozen(store));
}
