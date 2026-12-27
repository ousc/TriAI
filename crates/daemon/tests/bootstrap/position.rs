//! Explicit approval is independent of a text match or knowledge of a handle.
use super::*;
use std::{
    io::{BufRead, BufReader, Read},
    process::Child,
    sync::mpsc::{self, Receiver},
    thread,
};
use triai_daemon::{coverage::{Caller, Registry}, instance::Instance, protocol::Error, service::Service};

pub(super) fn check(store: &Path) {
    let offset = APP.windows(7).position(|bytes| bytes == b"resolve").unwrap();
    let policy = Policy::read(store, "w").unwrap();
    let (args, handle, other) = {
        let db = lbug::Database::new(store.join("catalog.lbug"), lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
            .throw_on_wal_replay_failure(true)).unwrap();
        let catalog = Native::open(db, Archive::open(store.join("objects")).unwrap(), policy.clone()).unwrap();
        let grant = catalog.connect("position-approval".into()).unwrap();
        let pin = catalog.snapshot(&grant, "a", "triai/1", Instant::now()+Duration::from_secs(60)).unwrap();
        let p = pin.package(&grant).unwrap();
        let position = |body: &[u8]| {
            let start = body.windows(7).position(|bytes| bytes == b"resolve").unwrap();
            let object = &p.objects.iter().find(|(_, bytes)| bytes.as_slice() == body).unwrap().0;
            let ((_, row), ..) = p.sources.iter().find(|((name, fields), source, ..)| {
                name == "rangeAt" && source == object && fields[2] == (start as u64).into()
                    && fields[3] == ((start+7) as u64).into()
            }).unwrap();
            let pair = [&row[1], &row[0]];
            let raw = serde_json::to_vec(&("w", "a", "R04", pair)).unwrap();
            (pair.map(ToString::to_string), format!("{:x}", Sha256::digest(raw)))
        };
        let (args, handle) = position(APP);
        let ([file, entity], other_id) = position(LIB);
        let other = json!({"workspace":"w","release":"a","file":file,"entity":entity,"honey_id":other_id});
        catalog.revoke(&grant).unwrap();
        (args, handle, other)
    };
    let instance = Instance::acquire(store).unwrap();
    let service = Service::open(&instance, policy.clone(), policy,
        PathBuf::from(env!("CARGO_BIN_EXE_triai-reader"))).unwrap();
    let approved = BTreeSet::from([args.clone()]);
    let pair = args.each_ref().map(String::as_str);
    let mut registry = Registry::<()>::catalog().unwrap();
    let caller = Caller::Desktop("search");
    assert!(matches!(registry.dispatch_position_source(&service, caller, "a", pair, &handle,
        &BTreeSet::new()), Err(Error::Forbidden)));
    assert!(matches!(registry.dispatch_position_source(&service, Caller::Desktop("honey"),
        "a", pair, &handle, &approved), Err(Error::Forbidden)));
    assert!(service.position_source("b", pair, &handle, &approved).is_err());
    assert!(service.position_source("a", [pair[1],pair[0]], &handle, &approved).is_err());
    assert!(service.position_source("a", pair, &"0".repeat(64), &approved).is_err());
    assert!(!registry.consumers().values().flatten().any(|e| e.observed));
    let snippet = registry.dispatch_position_source(&service, caller, "a", pair, &handle, &approved).unwrap();
    assert_eq!((snippet.start,snippet.end), (offset,offset+7));
    assert_eq!(snippet.bytes, b"resolve");
    let read = || service.position_source("a", pair, &handle, &approved);
    let object = store.join("objects").join(format!("{:x}", Sha256::digest(APP)));
    let absent = store.join("missing-test-object");
    fs::rename(&object, &absent).unwrap();
    assert!(matches!(read(), Err(Error::BadSource)));
    fs::rename(&absent, &object).unwrap();
    assert_eq!(read().unwrap(), snippet);
    fs::rename(store.join("policy.json"), store.join("revoked-policy")).unwrap();
    assert!(matches!(read(), Err(Error::Forbidden)));
    fs::rename(store.join("revoked-policy"), store.join("policy.json")).unwrap();
    drop(service);
    drop(instance);
    child_channel(store, args, &handle, offset, &object, &other);
    let observed: Vec<_> = registry.consumers().values().flatten().filter(|e| e.observed)
        .map(|e| (e.caller, e.op, e.variant)).collect();
    assert_eq!(observed, [(caller, "position_source", Some("position"))]);
    println!("{}", registry.export().unwrap());
}

const WAIT: Duration = Duration::from_secs(55);
const RESPONSE_LIMIT: usize = 98_304;

pub(super) struct Daemon {
    child: Child,
    lines: Receiver<Vec<u8>>,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

impl Daemon {
    pub(super) fn start(store: &Path, grant: &Value, owner: bool) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_triai-daemon"));
        cmd.env_clear().current_dir("/")
            .env("TRIAI_STORE", store).env("TRIAI_WORKSPACE", "w")
            .env("TRIAI_POSITION_GRANT", grant.to_string())
            .stdin(Stdio::piped()).stdout(Stdio::piped());
        if owner {
            cmd.env("TRIAI_OWNER_PID", std::process::id().to_string());
        }
        if let Some(libs) = env::var_os("LD_LIBRARY_PATH") {
            cmd.env("LD_LIBRARY_PATH", libs);
        }
        let (tx, lines) = mpsc::sync_channel(2);
        let mut daemon = Self { child: cmd.spawn().unwrap(), lines };
        let mut reader = BufReader::new(daemon.child.stdout.take().unwrap());
        thread::spawn(move || loop {
            let mut line = Vec::new();
            let limit = RESPONSE_LIMIT as u64 + 1;
            if !matches!(reader.by_ref().take(limit).read_until(b'\n', &mut line), Ok(n) if n > 0)
                || tx.try_send(line).is_err()
            {
                break;
            }
        });
        daemon
    }

    pub(super) fn denied(mut self) {
        // Invalid launch grants must fail before any READY or source bytes.
        drop(self.child.stdin.take());
        assert!(matches!(self.lines.recv_timeout(WAIT), Err(mpsc::RecvTimeoutError::Disconnected)));
        let end = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(1));
                break;
            }
            assert!(Instant::now() < end, "rejected daemon failed to exit");
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub(super) fn ready(&self) {
        assert_eq!(self.lines.recv_timeout(WAIT).unwrap(), b"READY\n");
    }

    pub(super) fn exchange(&mut self, request: &Value) -> Value {
        let mut bytes = serde_json::to_vec(request).unwrap();
        bytes.push(b'\n');
        assert!(bytes.len() <= 4096);
        self.child.stdin.as_mut().unwrap().write_all(&bytes).unwrap();
        self.response()
    }

    fn response(&self) -> Value {
        let line = self.lines.recv_timeout(WAIT).expect("position response");
        assert!(line.len() <= RESPONSE_LIMIT && line.ends_with(b"\n"));
        serde_json::from_slice(&line).unwrap()
    }
}

fn child_channel(store: &Path, [file, entity]: [String; 2], handle: &str, offset: usize,
    object: &Path, other: &Value) {
    let grant = json!({"workspace":"w","release":"a","approved":[
        {"file":file,"entity":entity,"honey_id":handle}
    ]});
    let mut empty = grant.clone();
    empty["approved"] = json!([]);
    Daemon::start(store, &empty, true).denied();
    Daemon::start(store, &grant, false).denied();
    let mut forged = grant.clone();
    forged["approved"][0]["honey_id"] = json!("0".repeat(64));
    Daemon::start(store, &forged, true).denied();

    let mut daemon = Daemon::start(store, &grant, true);
    daemon.ready();
    let request = json!({"workspace":"w","release":"a","file":file,"entity":entity,"honey_id":handle});
    let mut expected = request.clone();
    expected["offset"] = json!(offset.to_string());
    expected["chunk"] = json!("cmVzb2x2ZQ=="); // exactly the original seven bytes of resolve
    assert_eq!(daemon.exchange(&request), expected);
    let forbidden = json!({"error":"FORBIDDEN"});
    // The dependency has a valid resolve declaration and a genuine R04
    // handle. Only the root declaration was approved for this process.
    assert_ne!(other["honey_id"], handle);
    assert_eq!(daemon.exchange(other), forbidden);
    for (key, wrong) in [
        ("workspace", json!("other")), ("release", json!("b")),
        ("file", json!(entity)), ("entity", json!(file)),
        ("file", json!(format!("0{file}"))), ("entity", json!("9".repeat(129))),
        ("entity", json!(42)), ("honey_id", json!("0".repeat(64))),
        ("offset", json!("0")),
    ] {
        let mut changed = request.clone();
        changed[key] = wrong;
        assert_eq!(daemon.exchange(&changed), forbidden);
    }
    // A successful earlier lookup must not hide subsequent archive damage.
    let missing = store.join("removed-test-object");
    fs::rename(object, &missing).unwrap();
    let absent = daemon.exchange(&request);
    fs::rename(missing, object).unwrap();
    assert_eq!(absent, json!({"error":"BAD_SOURCE"}));
    assert_eq!(daemon.exchange(&request), expected);
    let policy = store.join("policy.json");
    let removed = store.join("removed-test-policy");
    fs::rename(&policy, &removed).unwrap();
    let revoked = daemon.exchange(&request);
    fs::rename(removed, policy).unwrap();
    assert_eq!(revoked, forbidden);
    assert_eq!(daemon.exchange(&request), forbidden, "restoring policy revived the old grant");

    // Even a valid object must never be honored as an unterminated final line.
    let mut stdin = daemon.child.stdin.take().unwrap();
    stdin.write_all(&serde_json::to_vec(&request).unwrap()).unwrap();
    drop(stdin);
    assert_eq!(daemon.response(), forbidden);
}
