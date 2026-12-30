//! Use the real staged installer and native store. Only the ACP response
//! (selection of the sole discovered candidate) is simulated.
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
    env, fs,
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use triai_analysis::production::source_inventory::{
    self,
    clauses::{Decision, Receipt},
};
use triai_core::package::ObjectId;
use triai_daemon::{
    clause_mailbox::{Grant, dispatch},
    service::Policy,
};
use triai_store::{archive::Archive, catalog::commit::Native};

const RULE: &str = "If `token` is absent, the operation must fail.";
const DEF: &str = "`token` means a lexical unit.";
fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {} failed", args[0]);
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
#[ignore = "requires TRIAI_GRAMMAR_DIR and an independent SHA-256 of staged resources.json"]
fn markdown_only_review_survives_native_bootstrap() {
    let stage = fs::canonicalize(env::var_os("TRIAI_GRAMMAR_DIR").unwrap()).unwrap();
    let pin = env::var("TRIAI_GRAMMAR_SHA256")
        .ok()
        .or_else(|| option_env!("TRIAI_VALIDATION_RESOURCES_SHA256").map(str::to_owned))
        .expect("trusted resources.json SHA-256");
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let repo = root.join("manual");
    git(
        &root,
        &["init", "--template=", "-q", "-b", "main", "manual"],
    );
    fs::write(repo.join("rules.md"), RULE).unwrap();
    fs::write(repo.join("terms.md"), DEF).unwrap();
    git(&repo, &["add", "rules.md", "terms.md"]);
    git(&repo, &["commit", "-qm", "snapshot"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("terms.md"), "unpublished draft").unwrap();
    let metadata = repo.metadata().unwrap();
    let dir = root.join("selection");
    let store = root.join("store");
    let profile = dir.join("profile.json");
    let model = "test-simulated-review";
    let mailbox = |op: &str, answers| {
        dispatch(&dir, op, Some("codex"), model, 1, 6, answers, vec![], None).unwrap()
    };
    mailbox("configure", Default::default());
    let grant = Grant::open(&dir).unwrap();
    let bytes=serde_json::to_vec(&json!({"schema":"triai-selection/1","repositories":[{
    "path":repo,"name":"manual","device":metadata.dev().to_string(),"inode":metadata.ino().to_string(),
    "branch":"main","commit":head
 }]})).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&profile)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_triai-bootstrap"))
        .arg("--profile")
        .arg(&profile)
        .arg("--store")
        .arg(&store)
        .args([
            "--workspace",
            "w",
            "--release",
            "a",
            "--staged",
            "--grammar",
        ])
        .arg(&stage)
        .arg("--sha256")
        .arg(pin)
        .arg("--allow")
        .arg(&repo)
        .arg("--expect-stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut tasks = Vec::new();
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("bootstrap did not terminate");
        }
        let batch = mailbox("pending", Default::default());
        for task in batch.as_array().unwrap() {
            let input = task["input"].as_str().unwrap().to_owned();
            // Never manufacture a location or a relationship in the test peer.
            let choice = (task["choices"].as_array().unwrap().len() == 1).then_some(0);
            let token = dispatch(
                &dir,
                "begin",
                Some("codex"),
                model,
                1,
                6,
                Default::default(),
                vec![input.clone()],
                None,
            )
            .unwrap();
            dispatch(
                &dir,
                "save",
                Some("codex"),
                model,
                1,
                6,
                [(input, choice)].into(),
                vec![],
                token.as_str(),
            )
            .unwrap();
            tasks.push(task.clone());
        }
        thread::sleep(Duration::from_millis(50));
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "bootstrap: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        receipt,
        json!({"workspace":"w","release":"a","files":2,"spans":0})
    );
    assert_eq!(tasks.len(), 1);
    let task = &tasks[0];
    assert_eq!(task["focus"]["path"], "rules.md");
    assert_eq!(task["focus"]["name"], RULE);
    assert_eq!(task["choices"][0]["path"], "terms.md");
    assert_eq!(task["definitions"][0][0]["name"], DEF);
    assert_eq!(mailbox("pending", Default::default()), json!([]));
    // No live repository, profile or answer cache is available for readback.
    fs::rename(&repo, root.join("offline")).unwrap();
    fs::rename(&dir, root.join("offline-selection")).unwrap();
    let policy = Policy::read(&store, "w").unwrap();
    let db = lbug::Database::new(
        store.join("catalog.lbug"),
        lbug::SystemConfig::default()
            .max_num_threads(2)
            .buffer_pool_size(128 << 20)
            .max_db_size(1 << 34)
            .throw_on_wal_replay_failure(true),
    )
    .unwrap();
    let catalog = Native::open(db, Archive::open(store.join("objects")).unwrap(), policy).unwrap();
    let reader = catalog.connect("clause-replay".into()).unwrap();
    let snapshot = catalog
        .snapshot(
            &reader,
            "a",
            "triai/1",
            Instant::now() + Duration::from_secs(60),
        )
        .unwrap();
    let package = snapshot.package(&reader).unwrap();
    let policy: Value =
        serde_json::from_slice(&fs::read(store.join("policy.json")).unwrap()).unwrap();
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(package).unwrap()));
    assert_eq!(policy["approved"], json!({"a":digest}));
    assert_eq!(policy["text_search"], json!([]));
    let sites = source_inventory::read(package).unwrap();
    assert!(
        sites
            .iter()
            .any(|s| s.kind == "definition" && s.name == DEF)
    );
    let report = source_inventory::coverage::audit(package).unwrap();
    assert_eq!(report.total.sites, sites.len());
    assert_eq!(report.unmatched_findings, 0);
    assert_eq!(report.by_kind["condition"].candidate, 1);
    let rows = source_inventory::approved_findings(package).unwrap();
    let row = rows.iter().find(|r| r.kind == "condition").unwrap();
    assert_eq!(row.status, "candidate");
    assert_eq!(row.from, format!("{:x}", Sha256::digest(RULE)));
    assert_eq!(row.to, Some(format!("{:x}", Sha256::digest(DEF))));
    assert_eq!((row.line, row.target_line), (1, Some(1)));
    let (_, raw) = package
        .objects
        .iter()
        .find(|(id, _)| matches!(id,ObjectId::Name(n) if n.starts_with("source-inventory/")))
        .unwrap();
    let frozen: Value = serde_json::from_slice(raw).unwrap();
    let answer: Receipt = serde_json::from_value(frozen[3][1][0].clone()).unwrap();
    assert_eq!(answer.model, grant.model);
    assert_eq!(answer.decision, Decision::Select(0));
    assert_eq!(
        task["input"],
        answer
            .input
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    println!(
        "markdown-only bootstrap: files=2 spans=0 tasks={} condition={} line={} target_line={:?}",
        tasks.len(),
        row.status,
        row.line,
        row.target_line
    );
}
