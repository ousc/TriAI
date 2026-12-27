//! The same pinned trees support two different launch profiles. Only the
//! trusted CLI flag can opt into the closed import and its scope certificate.
use super::*;
use super::position::Daemon;
use triai_core::{plan::Plan, query::BoundQuery};
use triai_daemon::{coverage::{Caller, Registry}, instance::Instance, protocol::Error, service::Service};

const MAIN: &[u8] = b"import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n";
const API: &[u8] = b"export function lookup(): number { return 42; }\n";

fn replay_store(store: &Path, recorded: &Value, api_slot: bool) -> (String, [Value; 3]) {
    let before = frozen(store);
    let installed = fs::read(store.join("policy.json")).unwrap();
    let pin = fs::read_to_string(store.join("selection.sha256")).unwrap();
    let grammar = env::var("TRIAI_GRAMMAR_SHA256").unwrap();
    let digest = |mode| selection_binding::digest_for(recorded, "w", "a", &grammar, &installed, mode).unwrap();
    assert_eq!(pin, digest(api_slot));
    assert_ne!(pin, digest(!api_slot));
    assert_eq!(digest(false), selection_binding::digest(recorded, "w", "a", &grammar, &installed).unwrap());
    let policy: Value = serde_json::from_slice(&installed).unwrap();
    assert_eq!(policy["replay"], false);
    assert_eq!(policy["text_search"].as_array().unwrap().len(), 1);
    let search = &policy["text_search"][0];
    assert_eq!(search["release"], "a");
    let spans: Vec<Span> = serde_json::from_slice(&serde_json::to_vec(&search["spans"]).unwrap()).unwrap();
    assert_eq!(spans.len(), 3);

    let db = lbug::Database::new(store.join("catalog.lbug"), lbug::SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
        .throw_on_wal_replay_failure(true)).unwrap();
    let catalog = Native::open(db, Archive::open(store.join("objects")).unwrap(), Policy::read(store, "w").unwrap()).unwrap();
    let grant = catalog.connect("slot-replay".into()).unwrap();
    let snapshot = catalog.snapshot(&grant, "a", "triai/1", Instant::now() + Duration::from_secs(60)).unwrap();
    let p = snapshot.package(&grant).unwrap();
    let approved = format!("{:x}", Sha256::digest(serde_json::to_vec(p).unwrap()));
    assert_eq!(policy["approved"], json!({"a":approved}));
    let fingerprint = snapshot.lease().revision(&grant).unwrap().target.fingerprint.clone();
    assert_eq!(search["build"], fingerprint);
    let publication = Publication {
        release: "a".into(), target: Target { generation: 1, fingerprint: fingerprint.clone() },
        review_manifest: "empty/1".into(), runs: Default::default(),
    };
    let ((_, target), manifest, ..) = p.sources.iter().find(|s| s.0.0 == "validTarget").unwrap();
    let (_, bytes) = p.objects.iter().find(|(id, _)| id == manifest).unwrap();
    let fixed = Snapshot::restore(bytes, &publication).unwrap();
    let mode = if api_slot { "api-slot/1" } else { "default" };
    let directory = PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").unwrap());
    let executable = format!("{:x}", Sha256::digest(fs::read(directory.join("probe")).unwrap()));
    assert_eq!(fixed.inputs().configuration, serde_json::to_vec(&[mode, &executable]).unwrap());
    for (index, mount) in [&fixed.inputs().root, &fixed.inputs().dependencies["api"]].iter().enumerate() {
        let commit = recorded["repositories"][index]["commit"].as_str().unwrap();
        assert_eq!(mount.selection, Selection::Commit(commit.into()));
    }

    // The import token is not a search hit. Resolve the actual use by its
    // final occurrence, and exclude the call expression from the index.
    let anchor = |body: &[u8], token: &str, indexed: bool| {
        let start = std::str::from_utf8(body).unwrap().rfind(token).unwrap();
        let end = start + token.len();
        let (object, _) = p.objects.iter().find(|(_, data)| data.as_slice() == body).unwrap();
        let mut ranges = p.sources.iter().filter(|((name, _), id, lo, hi, _)| {
            name == "rangeAt" && id == object && usize::try_from(&lo.0).ok() == Some(start)
                && usize::try_from(&hi.0).ok() == Some(end)
        });
        let entity = ranges.next().unwrap().0.1[0].clone();
        assert!(ranges.next().is_none());
        let hits: Vec<_> = spans.iter().filter(|s| s.entity == entity).collect();
        if indexed {
            assert_eq!(hits.len(), 1);
            let hit = hits[0];
            assert_eq!(hit.kind, triai_search::chunks::Kind::Symbol);
            assert_eq!((&hit.object, hit.lo, hit.hi), (object, start, end));
        } else {
            assert!(hits.is_empty());
        }
        entity
    };
    let owner = anchor(MAIN, "resolve", true);
    let reference = anchor(MAIN, "lookup", true);
    let declaration = anchor(API, "lookup", true);
    let site = anchor(MAIN, "lookup()", false);
    let seals: Vec<_> = p.rows.iter().filter(|(name, _)| name == "completeScope").collect();
    let plan = Plan::embedded().unwrap();
    let query = BoundQuery::new("a", Some(p), &plan, POSITION_BUDGET).unwrap();
    let t = &target[0];
    // Each handle has valid wire encoding. The caller is neither a build
    // target nor a recursive implementation of this call.
    let subjects = [(t, &declaration), (&owner, &declaration), (t, &owner)].map(|(first, last)| {
        let raw = serde_json::to_vec(&("w", "a", "R18", [first, &site, last])).unwrap();
        json!({
            "target":first.to_string(), "site":site.to_string(), "callee":last.to_string(),
            "honey_id":format!("{:x}", Sha256::digest(raw)),
        })
    });
    if api_slot {
        assert_eq!(seals.len(), 1);
        assert_eq!(seals[0].1, vec![t.clone(), reference.clone()]);
        assert!(query.ask(&format!(r#"["atom","R14",{t},{owner},{site}]"#)).unwrap());
    } else {
        assert!(seals.is_empty());
    }
    for (relation, from) in [("R10", reference), ("R18", site)] {
        let rows = query.select(relation, &format!("[{t},{from},null]")).unwrap();
        if api_slot {
            assert_eq!(rows, vec![vec![t.clone(), from, declaration.clone()]]);
        } else {
            assert!(rows.is_empty());
        }
    }
    catalog.revoke(&grant).unwrap();
    assert_eq!(before, frozen(store));
    (fingerprint, subjects)
}

fn request(mut entry: Value) -> Value {
    entry["workspace"] = json!("w");
    entry["release"] = json!("a");
    entry
}

fn private_calls(store: &Path, [call, wrong_target, recursive]: [Value; 3]) {
    let offset = std::str::from_utf8(MAIN).unwrap().rfind("lookup").unwrap();
    let mut registry = Registry::<()>::catalog().unwrap();
    let caller = Caller::Desktop("honey");
    {
        // Use the installed store and the same two explicit approvals as the
        // child process. Release the database lock before opening that pipe.
        let instance = Instance::acquire(store).unwrap();
        let policy = Policy::read(store, "w").unwrap();
        let service = Service::open(&instance, policy.clone(), policy,
            PathBuf::from(env!("CARGO_BIN_EXE_triai-reader"))).unwrap();
        let ids = |v: &Value| ["target", "site", "callee"].map(|key| v[key].as_str().unwrap().to_owned());
        let valid = ids(&call);
        let missing = ids(&recursive);
        let approved = BTreeSet::from([valid.clone(), missing.clone()]);
        let args = valid.each_ref().map(String::as_str);
        let handle = call["honey_id"].as_str().unwrap();
        assert!(matches!(registry.dispatch_slot_source(&service, Caller::Desktop("search"),
            "a", args, handle, &approved), Err(Error::Forbidden)));
        assert!(matches!(registry.dispatch_slot_source(&service, caller,
            "a", args, handle, &BTreeSet::new()), Err(Error::Forbidden)));
        assert!(matches!(registry.dispatch_slot_source(&service, caller, "a",
            missing.each_ref().map(String::as_str), recursive["honey_id"].as_str().unwrap(),
            &approved), Err(Error::ReplayMismatch)));
        assert!(!registry.consumers().values().flatten().any(|e| e.observed));
        let snippet = registry.dispatch_slot_source(&service, caller, "a", args, handle, &approved).unwrap();
        assert_eq!((snippet.start, snippet.end), (offset, offset + 6));
        assert_eq!(snippet.bytes, b"lookup");
    }
    let grant = json!({"workspace":"w","release":"a","calls":[call, recursive]});
    Daemon::start(store, &grant, false).denied();
    for approved in [Value::Null, json!([])] {
        let mut mixed = grant.clone();
        mixed["approved"] = approved;
        Daemon::start(store, &mixed, true).denied();
    }
    let mut forged = grant.clone();
    forged["calls"][0]["honey_id"] = wrong_target["honey_id"].clone();
    Daemon::start(store, &forged, true).denied();
    let mut repeated = grant.clone();
    repeated["calls"] = json!([call, call]);
    Daemon::start(store, &repeated, true).denied();

    let mut daemon = Daemon::start(store, &grant, true);
    daemon.ready();
    let subject = request(call);
    let mut expected = subject.clone();
    expected["offset"] = json!(offset.to_string());
    expected["chunk"] = json!("bG9va3Vw"); // lookup, without the argument list
    assert_eq!(daemon.exchange(&subject), expected);
    let forbidden = json!({"error":"FORBIDDEN"});
    assert_eq!(daemon.exchange(&request(wrong_target)), forbidden);
    // An explicit grant and matching digest cannot manufacture an R18 edge.
    assert_eq!(daemon.exchange(&request(recursive)), json!({"error":"BAD_SOURCE"}));
    for (field, replacement) in [
        ("workspace", json!("other")), ("release", json!("b")),
        ("target", subject["site"].clone()), ("site", subject["callee"].clone()),
        ("callee", subject["target"].clone()), ("honey_id", json!("0".repeat(64))),
        ("site", json!(format!("0{}", subject["site"].as_str().unwrap()))),
        ("callee", json!("1".repeat(129))), ("target", json!(1)),
        ("file", json!("1")), ("entity", json!("2")), ("offset", json!("0")),
    ] {
        let mut changed = subject.clone();
        changed[field] = replacement;
        assert_eq!(daemon.exchange(&changed), forbidden);
    }
    assert_eq!(daemon.exchange(&subject), expected);
    let object = store.join("objects").join(format!("{:x}", Sha256::digest(MAIN)));
    let removed = store.join("removed-call-object");
    fs::rename(&object, &removed).unwrap();
    let result = daemon.exchange(&subject);
    fs::rename(&removed, object).unwrap();
    assert_eq!(result, json!({"error":"BAD_SOURCE"}));
    assert_eq!(daemon.exchange(&subject), expected);

    let policy = store.join("policy.json");
    fs::rename(&policy, &removed).unwrap();
    let result = daemon.exchange(&subject);
    fs::rename(removed, policy).unwrap();
    assert_eq!(result, forbidden);
    assert_eq!(daemon.exchange(&subject), forbidden, "restored policy revived retired R18 grant");
    let observed: Vec<_> = registry.consumers().values().flatten().filter(|e| e.observed)
        .map(|e| (e.caller, e.op, e.variant)).collect();
    assert_eq!(observed, [(caller, "call_source", Some("api-slot/1"))]);
    println!("{}", registry.export().unwrap());
}

#[test]
#[ignore = "requires Git, native storage and a trusted precompiled dual grammar bundle"]
fn explicit_api_slot_is_bound_to_the_installed_release() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let (app, main) = repository(&root, "app-src", "src/main.ets", MAIN);
    let (lib, api) = repository(&root, "api-src", "api.ets", API);
    let grants = [app.as_path(), lib.as_path()];
    let selection = root.join("selection");
    fs::create_dir(&selection).unwrap();
    fs::set_permissions(&selection, fs::Permissions::from_mode(0o700)).unwrap();
    let profile = selection.join("profile.json");
    let recorded = json!({"schema":"triai-selection/1","repositories":[main,api]});
    let bytes = serde_json::to_vec(&recorded).unwrap();
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(&profile).unwrap().write_all(&bytes).unwrap();
    let store = root.join("bound");
    let plain = root.join("plain");
    let reject = |allowed: &[&Path], flags: &[&str], expected: &[u8], code: &str| {
        let destination = root.join("denied");
        let reply = bootstrap_with(&profile, &destination, allowed, Some(expected), flags);
        assert_eq!(reply.status.code(), Some(1));
        assert!(reply.stdout.is_empty());
        assert_eq!(String::from_utf8(reply.stderr).unwrap().trim(), format!("triAI bootstrap: {code}"));
        assert!(!destination.try_exists().unwrap());
    };
    let flag = ["--api-slot"];
    reject(&grants[..1], &flag, &bytes, "NO_GRANT");
    reject(&grants, &["--api-slot", "--api-slot"], &bytes, "ARGUMENTS");
    for (destination, flags) in [(&plain, &flag[..0]), (&store, &flag[..])] {
        let reply = bootstrap_with(&profile, destination, &grants, Some(&bytes), flags);
        assert!(reply.status.success(), "{}", String::from_utf8_lossy(&reply.stderr));
        assert_eq!(serde_json::from_slice::<Value>(&reply.stdout).unwrap(),
            json!({"workspace":"w","release":"a","files":2,"spans":3}));
    }
    // Keep the dependency bytes unchanged and update both selection records
    // to the new tip. This must fail on the path, not a stale receipt.
    git(&lib, &["restore", "api.ets"]);
    git(&lib, &["mv", "api.ets", "other.ets"]);
    git(&lib, &["commit", "-qm", "move entry"]);
    let mut moved = recorded.clone();
    moved["repositories"][1]["commit"] = json!(git(&lib, &["rev-parse", "HEAD"]));
    let changed = serde_json::to_vec(&moved).unwrap();
    fs::write(&profile, &changed).unwrap();
    reject(&grants, &flag, &changed, "BUILD");
    for dir in [app, lib, selection] {
        fs::remove_dir_all(dir).unwrap();
    }
    let (syntax, [plain_call, ..]) = replay_store(&plain, &recorded, false);
    let (bound, calls) = replay_store(&store, &recorded, true);
    assert_ne!(syntax, bound);
    {
        let grant = json!({"workspace":"w","release":"a","calls":[plain_call]});
        let mut daemon = Daemon::start(&plain, &grant, true);
        daemon.ready();
        assert_eq!(daemon.exchange(&request(plain_call)), json!({"error":"FORBIDDEN"}));
    }
    private_calls(&store, calls);
}
