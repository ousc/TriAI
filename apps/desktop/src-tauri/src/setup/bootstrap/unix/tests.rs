use super::*;
use triai_daemon::selection_binding::digest;
use std::{cell::Cell, os::unix::fs::{PermissionsExt, symlink}};

fn fixture() -> (tempfile::TempDir, Host) {
    let tmp = tempfile::tempdir_in("/tmp").unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    for child in ["libs", "grammar", "repo"] {
        fs::create_dir(root.join(child)).unwrap();
        fs::set_permissions(root.join(child), fs::Permissions::from_mode(0o700)).unwrap();
    }
    let host = Host {
        program: root.join("bootstrap"),
        store: root.join("new"),
        workspace: "w".into(),
        release: "a".into(),
        grammar: root.join("grammar"),
        staged: false,
        sha256: "a".repeat(64),
        allow: vec![root.join("repo")],
        api_slot: false,
        libs: Some(root.join("libs")),
        daemon: None,
        position_sources: None,
        call_sources: None,
        archive_sources: None,
        expected: None,
    };
    fs::write(&host.program, []).unwrap();
    fs::set_permissions(&host.program, fs::Permissions::from_mode(0o700)).unwrap();
    (tmp, host)
}

#[test]
fn rejects_ambiguous_or_redirected_inputs_and_writable_libraries() {
    let (tmp, mut host) = fixture();
    assert_eq!(host.validate(), Ok(()));
    for raw in ["relative", "/tmp/../bin", "/tmp/./bin", "//tmp/bin", "/tmp/bin/", "/"] {
        assert_eq!(absolute(Path::new(raw)), Err(DENY));
    }
    let libs = host.libs.clone().unwrap();
    let lib = libs.join("lib.so");
    symlink(&host.program, &lib).unwrap();
    assert_eq!(host.validate(), Err(DENY));
    fs::remove_file(&lib).unwrap();
    fs::write(&lib, []).unwrap();
    fs::set_permissions(&lib, fs::Permissions::from_mode(0o620)).unwrap();
    assert_eq!(host.validate(), Err(DENY));
    host.libs = None;
    assert_eq!(host.validate(), Ok(()));
    let alias = tmp.path().join("alias");
    symlink(&host.grammar, &alias).unwrap();
    host.grammar = alias;
    assert_eq!(host.validate(), Err(DENY));
}

#[test]
fn neither_repository_may_supply_the_program_grammar_or_libraries() {
    let (tmp, mut host) = fixture();
    let dep = tmp.path().join("dep");
    fs::create_dir(&dep).unwrap();
    fs::set_permissions(&dep, fs::Permissions::from_mode(0o755)).unwrap();
    host.allow.push(dep.clone());
    assert_eq!(host.validate(), Ok(()));
    let copy = dep.join("program");
    fs::copy(&host.program, &copy).unwrap();
    let original = std::mem::replace(&mut host.program, copy);
    assert_eq!(host.validate(), Err(DENY));
    host.program = original;
    let original = std::mem::replace(&mut host.grammar, host.allow[0].clone());
    assert_eq!(host.validate(), Err(DENY));
    host.grammar = original;
    host.libs = Some(dep);
    assert_eq!(host.validate(), Err(DENY));
}

#[test]
fn only_host_arguments_and_environment_reach_the_child() {
    let (tmp, host) = fixture();
    let profile = tmp.path().join("profile.json");
    let command = host.command(&profile);
    assert_eq!(command.get_program(), host.program.as_os_str());
    assert_eq!(command.get_current_dir(), Some(Path::new("/")));
    let names: Vec<_> = command.get_envs().map(|(key, _)| key.to_str().unwrap()).collect();
    assert_eq!(names, ["LANG", "LD_LIBRARY_PATH", "PATH"]);
    let args: Vec<_> = command.get_args().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(args, [
        "--profile", profile.to_str().unwrap(), "--store", host.store.to_str().unwrap(),
        "--workspace", "w", "--release", "a", "--grammar", host.grammar.to_str().unwrap(),
        "--sha256", host.sha256.as_str(), "--allow", host.allow[0].to_str().unwrap(), "--expect-stdin"
    ]);
}

#[test]
fn api_slot_requires_an_explicit_mode_and_two_distinct_roots() {
    let mut config = json!({
        "program":"/bootstrap","store":"/store","workspace":"w","release":"a",
        "grammar":"/grammar","sha256":"a".repeat(64),"allow":["/app","/api"]
    });
    let profile = Path::new("/profile.json");
    let default = parse_host(&config.to_string()).unwrap();
    assert!(!default.command(profile).get_args().any(|arg| arg == "--api-slot"));
    for bad in [Value::Null, json!("default"), json!("api-slot/2"), json!(true), json!(["api-slot/1"])] {
        config["resolution"] = bad;
        assert!(parse_host(&config.to_string()).is_err());
    }
    config["resolution"] = json!("api-slot/1");
    let slot = parse_host(&config.to_string()).unwrap();
    let command = slot.command(profile);
    let args: Vec<_> = command.get_args().map(|s| s.to_str().unwrap()).collect();
    assert!(args.ends_with(&["--allow", "/app", "--allow", "/api", "--api-slot", "--expect-stdin"]));
    assert_eq!(args.iter().filter(|&&s| s == "--api-slot").count(), 1);
    let duplicate = config.to_string().replacen('{', r#"{"resolution":"api-slot/1","#, 1);
    assert!(parse_host(&duplicate).is_err());
    for roots in [json!([]), json!(["/app"]), json!(["/app","/app"]), json!(["/app","/api","/extra"])] {
        config["allow"] = roots;
        assert!(parse_host(&config.to_string()).is_err());
    }
}

#[test]
fn single_bound_receipt_returns_only_safe_counts() {
    let (_tmp, host) = fixture();
    let valid = r#"{"workspace":"w","release":"a","files":2,"spans":2}"#;
    assert_eq!(host.receipt(format!("{valid}\n").as_bytes()), Ok(json!({"files":2,"spans":2})));
    for raw in [
        valid.to_owned(), format!("{valid}\n{valid}\n"),
        format!("{valid}\n").replace("\"w\"", "\"other\""),
        format!("{valid}\n").replace("\"a\"", "\"other\""),
        format!("{valid}\n").replace('2', "9007199254740992"),
        format!("{valid}\n").replace('2', "-1"),
        format!("{valid}\n").replace('{', "{\"files\":2,"),
        format!("{valid}\n").replace('{', "{\"path\":\"private\","),
        format!("{valid}\n").replace('{', &format!("{{{}", " ".repeat(MAX_RECEIPT))),
    ] {
        assert_eq!(host.receipt(raw.as_bytes()), Err(INVALID));
    }
}

#[test]
fn bounded_pipes_close_input_and_interrupt_blocked_children() {
    let command = |name: &str| {
        let mut cmd = Command::new(name);
        cmd.env_clear().current_dir("/");
        cmd
    };
    let sleep = || {
        let mut cmd = command("/usr/bin/sleep");
        cmd.arg("10");
        cmd
    };
    let limit = Duration::from_secs(3);
    let input = b"{\"repositories\":[]}";
    assert_eq!(exchange(command("/usr/bin/cat"), input, &|| true, limit), Ok(input.to_vec()));
    assert_eq!(exchange(command("/usr/bin/cat"), &vec![1; MAX_INPUT], &|| true, limit), Err(INVALID));
    assert_eq!(exchange(sleep(), &vec![1; MAX_INPUT], &|| true, Duration::from_millis(30)), Err(IO));
    let first = Cell::new(true);
    assert_eq!(exchange(sleep(), input, &|| first.replace(false), limit), Err("STALE"));
}

#[test]
fn service_and_reader_must_be_trusted_before_selection() {
    let (tmp, mut host) = fixture();
    assert!(host.service_command().is_err());
    let daemon = tmp.path().join("triai-daemon");
    let reader = tmp.path().join("triai-reader");
    host.daemon = Some(daemon.clone());
    fs::copy(&host.program, &daemon).unwrap();
    assert_eq!(host.validate(), Err(DENY));
    symlink(&host.program, &reader).unwrap();
    assert_eq!(host.validate(), Err(DENY));
    fs::remove_file(&reader).unwrap();
    fs::copy(&host.program, &reader).unwrap();
    assert_eq!(host.validate(), Ok(()));
    fs::set_permissions(&reader, fs::Permissions::from_mode(0o770)).unwrap();
    assert_eq!(host.validate(), Err(DENY));
    fs::set_permissions(&reader, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_file(&daemon).unwrap();
    symlink(&host.program, &daemon).unwrap();
    assert_eq!(host.validate(), Err(DENY));
    let repo = &host.allow[0];
    fs::copy(&host.program, repo.join("triai-reader")).unwrap();
    fs::copy(&host.program, repo.join("triai-daemon")).unwrap();
    host.daemon = Some(repo.join("triai-daemon"));
    assert_eq!(host.validate(), Err(DENY));
}

#[test]
fn service_rechecks_private_publication_without_checkout_or_builder() {
    let (tmp, mut host) = fixture();
    let daemon = tmp.path().join("triai-daemon");
    fs::copy(&host.program, &daemon).unwrap();
    fs::copy(&host.program, tmp.path().join("triai-reader")).unwrap();
    host.daemon = Some(daemon.clone());
    assert_eq!(host.validate_store(), Err(DENY));
    for dir in [host.store.clone(), host.store.join("objects")] {
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    for name in ["workspace", "policy.json", "catalog.lbug"] {
        let path = host.store.join(name);
        fs::write(&path, b"w").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_eq!(host.validate(), Err(DENY));
    fs::remove_dir(&host.allow[0]).unwrap();
    fs::remove_dir(&host.grammar).unwrap();
    fs::remove_file(&host.program).unwrap();
    assert_eq!(host.validate_store(), Ok(()));
    let command = host.service_command().unwrap();
    assert_eq!(command.get_program(), daemon.as_os_str());
    assert_eq!(command.get_args().len(), 0);
    assert_eq!(command.get_current_dir(), Some(Path::new("/")));
    let vars: std::collections::BTreeMap<_, _> = command.get_envs()
        .map(|(name,value)| (name.to_str().unwrap(), value.unwrap().to_str().unwrap())).collect();
    assert_eq!(vars.len(), 4);
    assert_eq!(vars["TRIAI_OWNER_PID"], std::process::id().to_string());
    assert_eq!(vars["TRIAI_WORKSPACE"], "w");
    assert_eq!(vars["TRIAI_STORE"], host.store.to_str().unwrap());
    assert_eq!(vars["LD_LIBRARY_PATH"], host.libs.as_ref().unwrap().to_str().unwrap());
    fs::write(host.store.join("workspace"), b"x").unwrap();
    assert_eq!(host.validate_store(), Err(DENY));
    fs::write(host.store.join("workspace"), b"w").unwrap();
    fs::write(host.store.join("initial.json"), b"unexpected").unwrap();
    assert_eq!(host.validate_store(), Err(DENY));
}

#[test]
fn readiness_is_bounded_and_transfers_a_live_child_only_for_the_exact_line() {
    let tmp = tempfile::tempdir_in("/tmp").unwrap();
    let frame = tmp.path().join("frame");
    let producer = |bytes: &[u8]| {
        fs::write(&frame, bytes).unwrap();
        let mut command = Command::new("/usr/bin/tail");
        command.env_clear().current_dir("/").arg("-f").arg(&frame);
        command
    };
    let limit = Duration::from_secs(3);
    assert_eq!(launch(producer(b"READY!\n"), &|| true, limit, false).unwrap_err(), INVALID);
    assert_eq!(launch(producer(b"READY"), &|| true, Duration::from_millis(50), false).unwrap_err(), IO);
    let first = Cell::new(true);
    assert_eq!(launch(producer(b""), &|| first.replace(false), limit, false).unwrap_err(), "STALE");
    let child = launch(producer(b"READY\n"), &|| true, limit, false).unwrap();
    let mut guard = Worker(Some(child));
    let plain = guard.0.as_ref().unwrap();
    assert!(plain.stdin.is_none() && plain.stdout.is_none());
    assert!(guard.0.as_mut().unwrap().try_wait().unwrap().is_none());
    drop(guard);
    assert_eq!(launch(producer(b"READY!\n"), &|| true, limit, true).unwrap_err(), INVALID);
    let mut private = Worker(Some(launch(producer(b"READY\n"), &|| true, limit, true).unwrap()));
    let child = private.0.as_mut().unwrap();
    assert!(fcntl_getfl(child.stdin.as_ref().unwrap()).unwrap().contains(OFlags::NONBLOCK));
    let output = child.stdout.as_mut().unwrap();
    assert!(fcntl_getfl(&*output).unwrap().contains(OFlags::NONBLOCK));
    assert_eq!(output.read(&mut [0]).unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn position_grants_are_explicit_closed_bounded_and_canonical() {
    let row = json!({"file":"0", "entity":"9".repeat(128), "honey_id":"a".repeat(64)});
    let mut config = json!({
        "program":"/bin/build","daemon":"/bin/daemon","store":"/private/store",
        "workspace":"w","release":"a","grammar":"/grammar","sha256":"b".repeat(64),
        "allow":["/checkout"]
    });
    assert!(parse_host(&config.to_string()).unwrap().position_sources.is_none());
    config["position_sources"] = json!([row]);
    assert!(parse_host(&config.to_string()).is_ok());
    let duplicate = config.to_string().replace("\"file\":\"0\"", "\"file\":\"0\",\"file\":\"1\"");
    assert!(parse_host(&duplicate).is_err());
    for invalid in [Value::Null,json!([]),json!([row,row]),json!([["0","1","a".repeat(64)]])] {
        let mut input = config.clone();
        input["position_sources"] = invalid;
        assert!(parse_host(&input.to_string()).is_err());
    }
    for (key, bad) in [
        ("file",json!("01")),("entity",json!("9".repeat(129))),("entity",json!("")),
        ("entity",json!("+5")),("file",json!(1)),("entity",json!("２")),
        ("honey_id",json!("F".repeat(64))),("honey_id",json!("f".repeat(63))),("path",json!("/tmp")),
    ] {
        let mut input = config.clone();
        input["position_sources"][0][key] = bad;
        assert!(parse_host(&input.to_string()).is_err());
    }
    for (key, changed) in [("file",json!("1")),("honey_id",json!("b".repeat(64)))] {
        let mut input = config.clone();
        let mut duplicate = row.clone();
        duplicate[key] = changed;
        input["position_sources"] = json!([row,duplicate]);
        assert!(parse_host(&input.to_string()).is_err());
    }
    let list = |count: usize| Value::Array((0..count).map(|i|
        json!({"file":"0","entity":i.to_string(),"honey_id":format!("{i:064x}")})
    ).collect());
    config["position_sources"] = list(64);
    assert!(parse_host(&config.to_string()).is_ok());
    config["position_sources"] = list(65);
    assert!(parse_host(&config.to_string()).is_err());
    config["position_sources"] = json!([row]);
    config["daemon"] = Value::Null;
    assert!(parse_host(&config.to_string()).is_err());
}

#[test]
fn call_sources_require_explicit_slot_and_exact_distinct_triples() {
    let row = json!({"target":"0","site":"258","callee":"9".repeat(128),"honey_id":"e".repeat(64)});
    let mut config = json!({
        "program":"/bootstrap","daemon":"/daemon","store":"/store","allow":["/app","/api"],
        "workspace":"w","release":"a","grammar":"/grammar","sha256":"a".repeat(64),
        "call_sources":[row]
    });
    assert!(parse_host(&config.to_string()).is_err());
    config["resolution"] = json!("api-slot/1");
    assert!(parse_host(&config.to_string()).unwrap().has_sources());
    let duplicate = config.to_string().replace("\"target\":\"0\"", "\"target\":\"0\",\"target\":\"1\"");
    assert!(parse_host(&duplicate).is_err());
    for (key, bad) in [
        ("target",json!("00")),("site",json!(258)),("callee",json!("1".repeat(129))),
        ("target",json!("１")),("site",json!("")),("callee",json!("+259")),
        ("honey_id",json!("A".repeat(64))),("honey_id",json!("a".repeat(63))),
        ("caller",json!("256")),("path",json!("/app")),
    ] {
        let mut input = config.clone();
        input["call_sources"][0][key] = bad;
        assert!(parse_host(&input.to_string()).is_err());
    }
    let mut caller = row.clone();
    caller.as_object_mut().unwrap().remove("target");
    caller["caller"] = json!("256");
    let mut same_handle = row.clone();
    same_handle["site"] = json!("2");
    let mut same_triple = row.clone();
    same_triple["honey_id"] = json!("f".repeat(64));
    for bad in [
        Value::Null,json!([]),json!([["0","1","2","e".repeat(64)]]),json!([caller]),
        json!([row,same_handle]),json!([row,same_triple]),
    ] {
        let mut input = config.clone();
        input["call_sources"] = bad;
        assert!(parse_host(&input.to_string()).is_err());
    }
    for (key, bad) in [
        ("daemon",Value::Null),("position_sources",Value::Null),
        ("position_sources",json!([{"file":"0","entity":"1","honey_id":"b".repeat(64)}])),
    ] {
        let mut input = config.clone();
        input[key] = bad;
        assert!(parse_host(&input.to_string()).is_err());
    }
    let list = |count: usize| Value::Array((0..count).map(|i|
        json!({"target":"257","site":i.to_string(),"callee":"259","honey_id":format!("{i:064x}")})
    ).collect());
    config["call_sources"] = list(64);
    assert!(parse_host(&config.to_string()).is_ok());
    config["call_sources"] = list(65);
    assert!(parse_host(&config.to_string()).is_err());
}

#[test]
fn only_verified_slot_reopen_forwards_calls_to_the_private_pipe() {
    let (tmp, mut host, expected) = detached();
    host.daemon = Some(tmp.path().join("triai-daemon"));
    host.api_slot = true;
    let hash = digest_for(&expected, &host.workspace, &host.release, &host.sha256, b"{}", true).unwrap();
    fs::write(host.store.join("selection.sha256"), hash.as_bytes()).unwrap();
    let rows = json!([{"target":"257","site":"258","callee":"259","honey_id":"a".repeat(64)}]);
    host.call_sources = Some(serde_json::from_value(rows.clone()).unwrap());
    assert_eq!(host.validate(), Err(DENY));
    assert_eq!(host.run(tmp.path(), &expected, || true), Err(DENY));
    assert!(matches!(host.service_command(), Err(DENY)));
    assert!(host.command(Path::new("/profile")).get_envs().all(|(key,_)| key != "TRIAI_POSITION_GRANT"));
    let mut host = host.bind(&expected, true).unwrap();
    let command = host.service_command().unwrap();
    let grant = command.get_envs().find(|(name,_)| *name == "TRIAI_POSITION_GRANT")
        .unwrap().1.unwrap().to_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(grant).unwrap(), json!({
        "workspace":"w","release":"a","calls":rows
    }));
    host.position_sources = Some(vec![Position {
        file: "0".into(), entity: "1".into(), honey_id: "b".repeat(64),
    }]);
    assert!(matches!(host.service_command(), Err(DENY)));
    host.position_sources = None;
    assert!(matches!(host.bind(&expected, false), Err(DENY)));
}

#[test]
fn only_reopen_may_forward_exact_positions_and_never_checkout_paths() {
    let (tmp, mut host) = fixture();
    let daemon = tmp.path().join("triai-daemon");
    fs::copy(&host.program, &daemon).unwrap();
    fs::copy(&host.program, tmp.path().join("triai-reader")).unwrap();
    host.daemon = Some(daemon);
    assert_eq!(host.validate(), Ok(()));
    let approved = json!([{"file":"259","entity":"262","honey_id":"e".repeat(64)}]);
    host.position_sources = Some(serde_json::from_value(approved.clone()).unwrap());
    assert_eq!(host.validate(), Err(DENY));
    assert!(matches!(host.service_command(), Err(DENY)));
    host.expected = Some(json!({"repositories":[{"path":host.allow[0]}]}));
    let command = host.service_command().unwrap();
    let grant = command.get_envs().find(|(name,_)| *name == "TRIAI_POSITION_GRANT")
        .unwrap().1.unwrap().to_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(grant).unwrap(), json!({
        "workspace":"w","release":"a","approved":approved
    }));
    assert!(host.command(Path::new("/profile")).get_envs().all(|(key,_)| key != "TRIAI_POSITION_GRANT"));
}

fn detached() -> (tempfile::TempDir, Host, Value) {
    let (tmp, mut host) = fixture();
    fs::remove_dir(&host.allow[0]).unwrap();
    host.allow.push(tmp.path().join("dependency"));
    let profile = json!({"schema":"triai-selection/1","repositories":[
        {"path":host.allow[0],"name":"repo","device":"1","inode":"42","branch":"main","commit":"a".repeat(40)},
        {"path":host.allow[1],"name":"dependency","device":"1","inode":"43","branch":"main","commit":"b".repeat(40)}
    ]});
    fs::create_dir(&host.store).unwrap();
    fs::set_permissions(&host.store, fs::Permissions::from_mode(0o700)).unwrap();
    let policy = b"{}";
    let hash = digest(&profile, &host.workspace, &host.release, &host.sha256, policy).unwrap();
    for (name, bytes) in [("selection.sha256", hash.as_bytes()), ("policy.json", policy.as_slice())] {
        let path = host.store.join(name);
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    (tmp, host, profile)
}

#[test]
fn detached_binding_cannot_be_reused_across_resolution_modes() {
    let (_tmp, mut host, expected) = detached();
    assert_eq!(host.check_binding(&expected), Ok(()));
    host.api_slot = true;
    assert_eq!(host.check_binding(&expected), Err("STALE"));
    let hash = digest_for(&expected, &host.workspace, &host.release, &host.sha256, b"{}", true).unwrap();
    fs::write(host.store.join("selection.sha256"), hash.as_bytes()).unwrap();
    assert_eq!(host.check_binding(&expected), Ok(()));
    host.api_slot = false;
    assert_eq!(host.check_binding(&expected), Err("STALE"));
}

#[test]
fn detached_binding_matches_ordered_host_paths_and_complete_profile() {
    let (_tmp, mut host, expected) = detached();
    assert!(host.allow.iter().all(|root| !root.exists()));
    assert_eq!(host.check_binding(&expected), Ok(()));
    host.allow.reverse();
    assert_eq!(host.check_binding(&expected), Err("STALE"));
    host.allow.reverse();
    host.allow[0].push("");
    assert_eq!(host.check_binding(&expected), Err("STALE"));
    host.allow[0] = expected["repositories"][0]["path"].as_str().unwrap().into();
    assert_eq!(host.check_binding(&expected), Ok(()));
    let mut changed = expected.clone();
    changed["repositories"][1]["inode"] = json!("123");
    assert_eq!(host.check_binding(&changed), Err("STALE"));
    host.release.push('2');
    assert_eq!(host.check_binding(&expected), Err("STALE"));
    host.release.pop();
    fs::write(host.store.join("policy.json"), b"{}\n").unwrap();
    assert_eq!(host.check_binding(&expected), Err("STALE"));
}

#[test]
fn detached_binding_rejects_links_nonprivate_modes_and_oversized_files() {
    for (name, limit) in [("policy.json", MAX_POLICY), ("selection.sha256", 64)] {
        let (tmp, host, expected) = detached();
        let path = host.store.join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        assert_eq!(host.check_binding(&expected), Err("STALE"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let other = tmp.path().join("other");
        fs::hard_link(&path, &other).unwrap();
        assert_eq!(host.check_binding(&expected), Err("STALE"));
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert_eq!(host.check_binding(&expected), Err("STALE"));
        fs::remove_file(&path).unwrap();
        fs::rename(other, &path).unwrap();
        assert_eq!(host.check_binding(&expected), Ok(()));
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(limit as u64 + 1).unwrap();
        assert_eq!(host.check_binding(&expected), Err("STALE"));
    }
}
