//! A self-contained loopback method, subprocess pipe and shared byte.
//! The two received results are joint inputs of the observed write.
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    sync::atomic::{AtomicU8, Ordering},
    thread,
    time::Duration,
};
use triai_analysis::runtime::{
    Report, causality, coverage::Capture, events::Events, fields, ipc, regions, routes, rpc,
};
use triai_core::{
    honey::{Honey, explain},
    interpreter::Evaluator,
    package::{Nat, ObjectId, Package, Row, identity_key},
    plan::Plan,
};

const BUDGET: usize = 20_000_000;

#[test]
fn pipe_worker() {
    if std::env::var_os("TRIAI_PIPE_WORKER").is_none() {
        return;
    }
    let mut request = [0; 2];
    std::io::stdin().read_exact(&mut request).unwrap();
    assert_eq!(request[0], 1);
    eprintln!("pipe-response={}", request[1] + 1);
}

fn collect() -> (u8, u8) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let timeout = Some(Duration::from_secs(5));
    let mut client = TcpStream::connect(addr).unwrap();
    client.set_read_timeout(timeout).unwrap();
    let service = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(timeout).unwrap();
        let mut request = [0; 2];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(request[0], 0);
        socket.write_all(&[request[1] + 1]).unwrap();
    });
    client.write_all(&[0, 0]).unwrap();
    let mut worker = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pipe_worker", "--nocapture"])
        .env("TRIAI_PIPE_WORKER", "1")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    worker.stdin.take().unwrap().write_all(&[1, 1]).unwrap();
    let mut reply = [0];
    client.read_exact(&mut reply).unwrap();
    service.join().unwrap();
    let output = worker.wait_with_output().unwrap();
    assert!(output.status.success());
    let received = std::str::from_utf8(&output.stderr)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("pipe-response="))
        .unwrap()
        .parse::<u8>()
        .unwrap();
    (reply[0], received)
}

// Each immutable source object includes its original event header after
// the payload. The excerpt spans only the payload, preserving its exact bytes.
fn report(producer: &str, kind: Value, body: Value) -> Report {
    let mut raw = body.to_string().into_bytes();
    let header = json!({"producer":producer,"version":"1","build":256,"deployment":256,
        "kind":kind,"lo":0,"hi":raw.len()})
    .to_string();
    raw.push(b'\n');
    raw.extend_from_slice(header.as_bytes());
    Report::decode(header.as_bytes(), raw.into()).unwrap()
}
fn declaration(body: Value) -> Report {
    report("collector", json!("declaration"), body)
}
fn add(p: &mut Package, source: &Report, rows: impl IntoIterator<Item = Row>) {
    let id = ObjectId::Name(format!("raw-{}", p.objects.len()));
    p.objects.push((id.clone(), source.raw().to_vec()));
    for row in rows {
        p.sources.push(source.source(row.clone(), id.clone()));
        p.rows.push(row);
    }
}
fn archive() -> Package {
    let (rpc_reply, ipc_reply) = collect();
    assert_eq!((rpc_reply, ipc_reply), (1, 2));
    let byte = AtomicU8::new(0);
    let address = byte.as_ptr() as usize;
    let value = thread::scope(|scope| {
        scope
            .spawn(|| byte.store(rpc_reply + ipc_reply, Ordering::Release))
            .join()
            .unwrap();
        byte.load(Ordering::Acquire)
    });
    let mut p = Package {
        schema: "triai/1".into(),
        release: "capture".into(),
        parent: None,
        ids: (0..=4).chain(256..=259).map(Nat::from).collect(),
        dictionary: (256..=259)
            .map(|id| {
                (
                    Nat::from(id),
                    "fixture".into(),
                    identity_key(&[id.to_string()]),
                )
            })
            .collect(),
        rows: vec![],
        objects: vec![],
        sources: vec![],
        approvals: vec![],
    };
    for (op, sender, receiver) in [(256, 256, 257), (257, 258, 259)] {
        for (endpoint, direction) in [(sender, "send"), (receiver, "receive")] {
            let binding = json!({"operation":op,"attribute":endpoint,"endpoint":endpoint,
                               "instance":endpoint,"direction":direction});
            let (source, b) = if op == 256 {
                let spec = json!({"service":256,"verb":256,"path":257,"version":256});
                let r =
                    declaration(json!({"binding":binding,"descriptor":spec,"endpoint_spec":spec}));
                let b = rpc::project(&r).unwrap();
                (r, b)
            } else {
                let spec = json!({"channel":257,"code":257,"interface":256,"version":256});
                let r = declaration(
                    json!({"binding":binding,"channel_spec":spec,"endpoint_spec":spec}),
                );
                let b = ipc::project(&r).unwrap();
                (r, b)
            };
            add(&mut p, &source, b.protocol);
            let language = report(
                "language",
                json!("declaration"),
                json!({"endpoint":endpoint,"attribute":endpoint}),
            );
            add(&mut p, &language, [b.annotation]);
        }
    }
    let manifest = declaration(json!({
        "contexts":[[256,256]],"emits":[[256,256],[258,256]],"accepts":[[257,256],[259,256]],
        "routes":[{"operation":256,"sender":256,"receiver":257,"gate":256},
                  {"operation":257,"sender":258,"receiver":259,"gate":256}],
        "inputs":[{"deployment":256,"build":256,"context":256,"key":"active","value":true}],
        "gates":[{"gate":256,"context":256,"evidence":{"deployment":256,"build":256,"context":256,"gate":256,
            "routes":[[256,256,257],[257,258,259]],"when":{"flag":"active"}}}]
    }));
    add(&mut p, &manifest, routes::project(&manifest).unwrap());
    let wire = declaration(json!({
        "records":[{"protocol":256,"group":256,"slots":[[1,256]]}],
        "sends":[[256,256,256]],"reads":[[257,257]],
        "mappings":[{"sender":256,"receiver":257,"field":256,"target":257}]
    }));
    add(&mut p, &wire, fields::project(&wire).unwrap());
    let memory = declaration(json!({"context":256,"owners":[[256,1]],
        "mappings":[{"instance":257,"object":256,"generation":1,"base":address,"offset":0,"length":1}],
        "accesses":[{"instance":257,"endpoint":257,"address":address,"size":1,"write":true},
                    {"instance":257,"endpoint":258,"address":address,"size":1,"write":false}]
    }));
    add(&mut p, &memory, regions::project(&memory).unwrap());
    let mut events = Events::default();
    for (id, stage, instance) in [(256, 0, 256), (259, 0, 258), (257, 1, 257), (258, 2, 257)] {
        let observations = if stage == 2 {
            json!([{"object":256,"effect":1,"value":value}])
        } else {
            json!([])
        };
        let r = report(
            "collector",
            json!({"event":{"run":256,"instance":instance,"attempt":0,"sequence":id}}),
            json!({"stage":stage,"key":256,"observations":observations}),
        );
        add(&mut p, &r, events.insert(Nat::from(id), r.clone()).unwrap());
    }
    let parents = declaration(json!({"run":256,"revision":1,"groups":[
        {"child":257,"group":256,"inputs":[{"parent":256,"role":256},{"parent":259,"role":257}]},
        {"child":258,"group":256,"inputs":[{"parent":257,"role":256}]}],
        "correlations":[{"parent":256,"child":257,"role":256},{"parent":259,"child":257,"role":257},
                        {"parent":257,"child":258,"role":256}]}));
    let proof = report(
        "observer",
        json!("coverage"),
        json!({"run":256,"revision":1,"producer":"collector","version":"1","groups":[
        {"child":257,"group":256,"inputs":[{"parent":259,"role":257},{"parent":256,"role":256}]},
        {"child":258,"group":256,"inputs":[{"parent":257,"role":256}]}]}),
    );
    let out =
        causality::project(&events, &parents, Some(&proof), |r| r.raw() == proof.raw()).unwrap();
    add(&mut p, &parents, out.runtime);
    add(&mut p, &proof, out.certificates);
    let inventory = json!({"window":{"snapshot":256,"run":256,"scope":256,"key":256,"revision":1},
        "instances":[256,257,258],"captured":[256,257,258,259],"dropped":0});
    let capture = declaration(inventory.clone());
    let audit = report(
        "observer",
        json!("coverage"),
        json!({"producer":"collector","version":"1",
        "inventory":inventory,"complete":true}),
    );
    let mut window = Capture::default();
    window
        .replace(&events, &capture, Some(&audit), |r| r.raw() == audit.raw())
        .unwrap();
    add(&mut p, &capture, window.runtime().iter().cloned());
    add(&mut p, &audit, window.certificate().cloned());
    p.rows.sort();
    p.rows.dedup();
    Package::parse(&serde_json::to_vec(&p).unwrap()).unwrap()
}

#[test]
fn archived_endpoints_are_distinct_from_a_witnessed_path() {
    let package = archive();
    let plan = Plan::embedded().unwrap();
    let args = [256, 256, 258, 256].map(Nat::from);
    for (case, observed, gap) in [
        ("complete", true, false),
        ("no-closure", false, true),
        ("no-sender", false, false),
        ("no-write", false, false),
        ("different-run", false, true),
        ("static-only", false, false),
    ] {
        let mut rows = package.rows.clone();
        match case {
            "no-closure" => rows.retain(|(n, a)| n != "closedGroup" || a[0] != 257.into()),
            "no-sender" => rows.retain(|(n, a)| n != "eventRow" || a[1] != 256.into()),
            "no-write" => rows.retain(|(n, a)| n != "eventRow" || a[1] != 258.into()),
            "different-run" => {
                rows.iter_mut()
                    .find(|(n, a)| n == "eventRow" && a[1] == 259.into())
                    .unwrap()
                    .1[0] = 257.into()
            }
            "static-only" => rows.retain(|(n, _)| n != "eventRow"),
            _ => {}
        }
        let ev = Evaluator::new(&plan, &package.ids, &rows, BUDGET).unwrap();
        for pair in [[256, 257, 256], [258, 259, 256], [257, 258, 256]] {
            assert_eq!(ev.member("R33", &pair.map(Nat::from)), Ok(true));
        }
        assert_eq!(ev.member("R81", &args), Ok(observed), "{case}");
        assert_eq!(ev.member("R82", &args), Ok(gap), "{case}");
    }
}

// Close and reopen each archive independently. Never replace an existing
// file in the host's temporary directory.
fn reopen(bytes: &[u8]) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!(
        "triai-runtime-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut output = std::fs::File::create_new(&path).unwrap();
    output.write_all(bytes).unwrap();
    output.sync_all().unwrap();
    drop(output);
    let restored = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    restored
}

#[test]
fn source_objects_and_honey_replay_without_a_running_collector() {
    let bytes = reopen(&serde_json::to_vec(&archive()).unwrap());
    let p = Package::parse(&bytes).unwrap();
    for (name, params) in [
        ("R33", &[256, 257, 256][..]),
        ("R34", &[257, 1, 259]),
        ("R35", &[256, 257]),
        ("R65", &[256, 256, 256, 256, 1]),
        ("R66", &[257, 256]),
        ("R81", &[256, 256, 258, 256]),
    ] {
        let args: Vec<_> = params.iter().copied().map(Nat::from).collect();
        let encoded = explain(&p, name, &args, BUDGET).unwrap().encode().unwrap();
        let honey = Honey::decode(&reopen(&encoded)).unwrap();
        assert_eq!(honey.replay(BUDGET), Ok(true));
        assert_eq!(honey.verify_against(&p, name, &args, BUDGET), Ok(true));
        let mut origins = BTreeSet::new();
        for (row, id, _, _, _) in &honey.projection().sources {
            let raw = &p.objects.iter().find(|o| &o.0 == id).unwrap().1;
            let split = raw.iter().position(|b| *b == b'\n').unwrap();
            let report = Report::decode(&raw[split + 1..], raw.clone().into()).unwrap();
            let src = report.source(row.clone(), id.clone());
            assert!(honey.projection().sources.contains(&src));
            origins.insert(row.0.as_str());
        }
        if name == "R81" {
            for table in [
                "parentInput",
                "correlation",
                "closedGroup",
                "eventRow",
                "observation",
            ] {
                assert!(origins.contains(table));
            }
        }
    }
}
