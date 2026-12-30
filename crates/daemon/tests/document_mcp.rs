//! A real stdio MCP peer backed by the native service and a detached Git publication.
//! Build the CLI separately and pass its absolute path in TRIAI_TEST_CLI.
#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    feature = "native",
    feature = "repository-sync"
))]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufRead, BufReader, ErrorKind, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use triai_analysis::{
    git::repository::Registry,
    workspace::{
        capture::File,
        sync::{Mode, Plan},
        sync_build::{Builder, FileSizeVerifier, FileSizes},
    },
};
use triai_core::{
    package::History,
    workspace::{Inputs, Mount, Selection},
};
use triai_daemon::{
    instance::Instance,
    service::{Policy, Service},
};

fn private(root: &Path, name: &str, bytes: &[u8]) {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(root.join(name))
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

#[test]
#[ignore = "requires TRIAI_TEST_CLI pointing to the real triai executable"]
fn git_document_relations_over_stdio() {
    let cli = PathBuf::from(env::var_os("TRIAI_TEST_CLI").expect("absolute triai binary"));
    assert!(cli.is_absolute() && cli.is_file());
    let bytes = env::var_os("TRIAI_INVENTORY_FIXTURE").map(|p| fs::read(p).unwrap())
        .unwrap_or_else(|| b"# marked\n\n`marked` denotes a named value.\n\nUse `marked` here.\nUse `marked` again.\nAnother use of `marked`.\n\nSee `unknown`.\n".to_vec());
    let mut material = std::collections::BTreeMap::new();
    let mut files = Vec::new();
    let review = env::var_os("TRIAI_AGENT_RESPONSE");
    let repo = tempfile::tempdir_in("/tmp").unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(repo.path())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "-q", "--template=", "-b", "main"]);
    let mut add = |name: &str, bytes: Vec<u8>| {
        material.insert(
            format!("{:x}", Sha256::digest(&bytes)),
            bytes.split(|b| *b == b'\n').count() as u64,
        );
        fs::write(repo.path().join(name), bytes).unwrap();
        files.push(File {
            slot: None,
            path: name.as_bytes().to_vec(),
        });
    };
    if review.is_some() {
        // Match the original immutable tree from the offline discovery fixture.
        fs::write(repo.path().join("one"), b"content").unwrap();
        fs::write(repo.path().join("two"), [0, 255]).unwrap();
        for e in fs::read_dir(env::var_os("TRIAI_INVENTORY_ROOT").unwrap()).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|v| v == "md") {
                add(
                    p.file_name().unwrap().to_str().unwrap(),
                    fs::read(&p).unwrap(),
                )
            }
        }
    } else {
        add("Rules.md", bytes)
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    git(&["add", "."]);
    git(&["commit", "-qm", "rules"]);
    fs::write(repo.path().join("Rules.md"), "unpublished draft").unwrap();
    let mut registry = Registry::default();
    registry.grant("app", repo.path()).unwrap();
    let inputs = Inputs {
        workspace: "w".into(),
        root: Mount {
            repository: "app".into(),
            selection: Selection::Branch("main".into()),
        },
        dependencies: Default::default(),
        configuration: b"debug".to_vec(),
        coverage: b"src".to_vec(),
        producer: "git".into(),
    };
    let plan = Plan {
        id: "tracking".into(),
        generation: 1,
        snapshot: inputs.resolve(|m| registry.resolve(m).ok()).unwrap(),
        previous: None,
        mode: Mode::Initial,
    };
    let mut builder = Builder::new(FileSizes::new(files));
    if let Some(path) = &review {
        let (provider, answers): (String, std::collections::BTreeMap<String, Option<usize>>) =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        builder = builder.with_clause_agent(
            triai_analysis::production::source_inventory::clauses::Reviewed::new(
                Sha256::digest(provider.as_bytes()).into(),
                answers,
            ),
        );
    }
    let package = builder
        .build(&plan, &registry, &History::default(), "rules", &|| false)
        .unwrap();
    let expected =
        triai_analysis::production::source_inventory::approved_findings(&package).unwrap();
    let limit = if expected.len() >= 200 { 100 } else { 2 };
    let initial = serde_json::to_vec(&package).unwrap();
    drop(registry);
    repo.close().unwrap();

    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let root = dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    private(root, "initial.json", &initial);
    let digest = format!("{:x}", Sha256::digest(&initial));
    private(
        root,
        "policy.json",
        &serde_json::to_vec(&json!({"workspace":"w","replay":false,"approved":{"rules":digest}}))
            .unwrap(),
    );
    let instance = Instance::acquire(root).unwrap();
    let service = Service::open(
        &instance,
        Policy::read(root, "w").unwrap(),
        FileSizeVerifier,
        env!("CARGO_BIN_EXE_triai-reader").into(),
    )
    .unwrap();
    instance.set_nonblocking(true).unwrap();
    std::thread::scope(|threads| {
        let mut child = Command::new(cli)
            .arg("mcp")
            .current_dir(root)
            .env("TRIAI_STORE", root)
            .env_remove("TRIAI_WORKSPACE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        threads.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                match instance.accept() {
                    Ok(peer) => break service.serve_peer(peer).unwrap(),
                    Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("no MCP connection: {e}"),
                }
            }
        });
        {
            let mut stdin = child.stdin.take().unwrap();
            let mut stdout = BufReader::new(child.stdout.take().unwrap());
            let mut exchange = |id: Option<u64>, method: &str, params: Value| {
                let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
                if let Some(id) = id {
                    message["id"] = json!(id);
                }
                writeln!(stdin, "{message}").unwrap();
                stdin.flush().unwrap();
                let Some(id) = id else { return Value::Null };
                let mut line = String::new();
                assert!(stdout.read_line(&mut line).unwrap() > 0);
                let reply: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(reply["id"], id);
                assert!(reply.get("error").is_none(), "{reply}");
                reply["result"].clone()
            };
            let hello = exchange(
                Some(1),
                "initialize",
                json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"triai-inventory-test","version":"1"}}),
            );
            assert_eq!(hello["protocolVersion"], "2025-06-18");
            exchange(None, "notifications/initialized", json!({}));
            let mut request = json!({"op":"document_relations","limit":limit});
            let mut last = None;
            let mut resolved = 0;
            let mut cross = 0;
            let mut position = 0;
            for page in 0..2 {
                let result = exchange(
                    Some(2 + page),
                    "tools/call",
                    json!({"name":"triai_query","arguments":{"workspace":"w","release":"rules","request":request}}),
                );
                assert_eq!(result["isError"], false, "{result}");
                let content = &result["structuredContent"];
                assert_eq!(content["workspace"], "w");
                assert_eq!(content["release"], "rules");
                let answer = &content["result"];
                assert_eq!(answer["op"], "document_relations");
                let rows = answer["rows"].as_array().unwrap();
                assert!(!rows.is_empty() && rows.len() <= limit);
                for row in rows {
                    let mut pinned = json!(&expected[position]);
                    position += 1;
                    pinned["site"] = json!(position.to_string());
                    assert_eq!(row, &pinned);
                    let site = row["site"].as_str().unwrap();
                    let key = (site.len(), site.to_owned());
                    assert!(last.as_ref().is_none_or(|old| old < &key));
                    last = Some(key);
                    let lines = material[row["from"].as_str().unwrap()];
                    assert!((1..=lines).contains(&row["line"].as_u64().unwrap()));
                    assert_eq!(row["trace"].as_str().unwrap().len(), 64);
                    if !row["to"].is_null() {
                        resolved += 1;
                        if resolved == 1 {
                            println!("first target {row}");
                        }
                        if row["from"] != row["to"]
                            && matches!(row["kind"].as_str(), Some("condition" | "exception"))
                        {
                            cross += 1;
                            println!("reviewed {row}");
                        }
                        let lines = material[row["to"].as_str().unwrap()];
                        assert!((1..=lines).contains(&row["target_line"].as_u64().unwrap()));
                    }
                }
                println!(
                    "page {}: {} rows, {} targets so far",
                    page + 1,
                    rows.len(),
                    resolved
                );
                if page == 0 {
                    assert_eq!(rows.len(), limit);
                    request["cursor"] = json!(answer["next_cursor"].as_str().unwrap());
                }
            }
            if review.is_some() {
                assert!(cross > 0);
            }
            assert!(resolved > 0, "no target returned");
        }
        assert!(child.wait().unwrap().success());
    });
}
