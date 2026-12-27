//! Start the installed daemon after both disposable repositories are gone.
//! The standalone service imports its own release, builds its own text index
//! and resolves honey handles only on the connection that received them.
use super::*;
use serde_json::Value as Json;
use std::{
    io::{BufRead, BufReader},
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    process::{Child, Stdio},
    sync::mpsc,
};
use triai_daemon::{
    instance::Instance,
    protocol::{Error, Hello, MAX_FRAME, Request, Response, VERSION},
    transport::{read_frame, write_frame},
};

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(root: &Path) -> Daemon {
    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_triai-daemon"))
            .env("TRIAI_STORE", root)
            .env("TRIAI_WORKSPACE", "w")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = daemon.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(55)).unwrap().trim(),
        "READY"
    );
    daemon
}

fn session(root: &Path, release: &str) -> impl FnMut(&str, Json) -> Result<Json, Error> {
    let mut socket: UnixStream = Instance::connect(root).unwrap().into_stream();
    let timeout = Some(Duration::from_secs(35));
    socket.set_read_timeout(timeout).unwrap();
    socket.set_write_timeout(timeout).unwrap();
    write_frame(
        &mut socket,
        &Hello {
            protocol: VERSION,
            max_frame: MAX_FRAME,
        },
        MAX_FRAME,
    )
    .unwrap();
    let hello = read_frame::<Hello>(&mut socket, MAX_FRAME).unwrap();
    assert_eq!((hello.protocol, hello.max_frame), (VERSION, MAX_FRAME));
    let mut sequence = 0;
    move |op: &str, mut args: Json| {
        sequence += 1;
        args["workspace"] = json!("w");
        if op != "context" {
            args["release"] = json!(release);
        }
        let req = Request {
            id: sequence.to_string(),
            op: op.into(),
            args,
        };
        write_frame(&mut socket, &req, MAX_FRAME).unwrap();
        let reply = read_frame::<Response>(&mut socket, MAX_FRAME).unwrap();
        assert_eq!(reply.id(), req.id);
        match reply {
            Response::Failure { error, .. } => Err(error),
            Response::Success { result, .. } => {
                assert_eq!(result["workspace"], "w");
                assert_eq!(result["release"], release);
                Ok(result)
            }
        }
    }
}

pub(super) fn verify(root: &Path, p: &Package) {
    assert_eq!(p.release, RELEASE);
    let mut spans = Vec::new();
    let mut expected = BTreeMap::new();
    let mut originals = BTreeSet::from([APP, LIB]);
    for ((_, fields), object, lo, hi, _) in p.sources.iter().filter(|s| s.0.0 == "calleeName") {
        let site = &fields[0];
        let bytes = p
            .objects
            .iter()
            .find(|(id, _)| id == object)
            .unwrap()
            .1
            .as_slice();
        assert!(originals.remove(bytes));
        assert_eq!(&bytes[num(lo)..num(hi)], b"lookup");
        // Expected IDs come from the original declarations in this same
        // archived object, independently of the daemon's call resolution.
        let declaration = |name: &[u8]| {
            let mut ids = p.sources.iter().filter(|((table, _), id, a, b, _)| {
                table == "rangeAt"
                    && id == object
                    && &bytes[num(a)..num(b)] == name
                    && bytes[num(b)..].starts_with(b"(id:")
            });
            let ((_, row), _, a, b, _) = ids.next().expect("missing local declaration");
            assert!(ids.next().is_none());
            Span {
                entity: row[0].clone(),
                kind: Kind::Symbol,
                object: object.clone(),
                lo: num(a),
                hi: num(b),
            }
        };
        let owner = declaration(b"resolve");
        let pair = (
            owner.entity.to_string(),
            declaration(b"lookup").entity.to_string(),
        );
        assert!(expected.insert(site.to_string(), pair).is_none());
        for entity in [site, &owner.entity] {
            assert!(
                p.dictionary
                    .iter()
                    .any(|(id, kind, _)| id == entity && kind == "occurrence")
            );
        }
        spans.push(owner);
        spans.push(Span {
            entity: site.clone(),
            kind: Kind::Symbol,
            object: object.clone(),
            lo: num(lo),
            hi: num(hi),
        });
    }
    assert!(originals.is_empty());
    assert_eq!(verify_session(root, p, spans, expected).len(), 2);
}

pub(super) fn cross(root: &Path, p: &Package) -> Json {
    use super::cross::{APP, LIB};
    // Select the invocation by its full spelling, excluding the import.
    // Resolve the expected callee by the dependency's typed declaration.
    let anchor = |body: &[u8], pattern: &[u8], token: &[u8]| {
        assert!(pattern.starts_with(token));
        let mut objects = p.objects.iter().filter(|(_, bytes)| bytes.as_slice() == body);
        let (object, _) = objects.next().expect("missing archived module");
        assert!(objects.next().is_none());
        let mut starts = body.windows(pattern.len()).enumerate()
            .filter_map(|(i, bytes)| (bytes == pattern).then_some(i));
        let lo = starts.next().expect("missing fixture anchor");
        assert!(starts.next().is_none());
        let hi = lo + token.len();
        let mut matches = p.sources.iter().filter(|((table, _), id, a, b, _)| {
            table == "rangeAt" && id == object && num(a) == lo && num(b) == hi
        });
        let ((_, row), _, a, b, _) = matches.next().expect("missing archived range");
        assert!(matches.next().is_none());
        let [entity, _, start, end] = row.as_slice() else { panic!("invalid rangeAt") };
        assert_eq!((start, end), (a, b));
        Span {entity:entity.clone(), kind:Kind::Symbol, object:object.clone(), lo, hi}
    };
    let owner = anchor(APP, b"resolve(id:", b"resolve");
    let site = anchor(APP, b"lookup(id)", b"lookup(id)");
    let declaration = anchor(LIB, b"lookup(id:", b"lookup");
    assert_eq!(site.object, owner.object);
    assert_ne!(site.object, declaration.object);
    assert_ne!(site.entity, declaration.entity);
    let mut names = p.sources.iter().filter(|s| s.0.0 == "calleeName" && s.0.1[0] == site.entity);
    let (_, object, lo, hi, _) = names.next().expect("missing imported name");
    assert!(names.next().is_none());
    assert_eq!(object, &site.object);
    assert_eq!((num(lo), num(hi)), (site.lo, site.lo + b"lookup".len()));
    let expected = BTreeMap::from([(
        site.entity.to_string(), (owner.entity.to_string(), declaration.entity.to_string())
    )]);
    let name = Span {lo:num(lo), hi:num(hi), ..site};
    let mut edges = verify_session(root, p, vec![owner, name], expected);
    assert_eq!(edges.len(), 1);
    edges.pop().unwrap()
}

fn verify_session(root:&Path, p:&Package, spans:Vec<Span>, mut expected:BTreeMap<String,(String,String)>) -> Vec<Json> {
    assert!(!root.join("app").exists() && !root.join("lib").exists());
    let installed = root.join("installed");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&installed)
        .unwrap();
    let release = p.release.as_str();
    let bytes = serde_json::to_vec(p).unwrap();
    let policy = json!({
        "workspace":"w","replay":false,"approved":{(release):digest(&bytes)},
        "text_search":[{"release":release,"build":"debug","spans":spans}]
    });
    for (name, data) in [
        ("initial.json", bytes),
        ("policy.json", serde_json::to_vec(&policy).unwrap()),
    ] {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(installed.join(name))
            .unwrap()
            .write_all(&data)
            .unwrap();
    }
    let _daemon = launch(&installed);
    fs::remove_file(installed.join("initial.json")).unwrap();
    let mut call = session(&installed,release);
    let context = call("context", json!({})).unwrap();
    assert_eq!(context["rule_version"], "triai/1");
    let target = p
        .rows
        .iter()
        .find(|(table, _)| table == "validTarget")
        .unwrap()
        .1[0]
        .to_string();
    assert_eq!(context["targets"], json!([target]));
    let mut search = |text: &str| {
        let found = call("search", json!({"text":text,"mode":"text","limit":10})).unwrap();
        assert_eq!(found["coverage"], "complete");
        assert!(found["next_cursor"].is_null());
        let hits = found["items"].as_array().unwrap();
        assert_eq!(hits.len(), expected.len());
        let mut ids = BTreeSet::new();
        for hit in hits {
            assert_eq!(hit["source"], "text");
            assert_eq!(hit["kind"], "occurrence");
            assert!(ids.insert(hit["entity"].as_str().unwrap().to_owned()));
        }
        ids
    };
    let sites = search("lookup");
    let mut callers = search("resolve");
    let mut verified = Vec::new();
    for site in sites {
        let (declared_owner, callee) = expected.remove(&site).expect("unrelated search hit");
        let owners = call(
            "query",
            json!({"request":{
                "op":"select","relation":"R14","args":[target,null,site],"limit":10
            }}),
        )
        .unwrap();
        assert_eq!(
            owners["result"]["rows"],
            json!([[target, declared_owner, site]])
        );
        assert!(owners["result"]["next_cursor"].is_null());
        let owner = callers
            .take(&declared_owner)
            .expect("R14 owner missing from text index");
        let calls = call(
            "calls",
            json!({
                "target":target,"symbol":owner,"direction":"outgoing","scope":"direct","limit":10
            }),
        )
        .unwrap();
        assert_eq!(calls["coverage"], "unknown");
        let [edge] = calls["items"].as_array().unwrap().as_slice() else {
            panic!("expected one direct call")
        };
        assert_eq!(edge["caller"], owner);
        assert_eq!(edge["site"], site);
        assert_eq!(edge["callee"], callee);
        let reverse = call(
            "calls",
            json!({
                "target":target,"symbol":callee,"direction":"incoming","scope":"direct","limit":10
            }),
        )
        .unwrap();
        assert_eq!(reverse["items"], calls["items"]);
        assert!(reverse["next_cursor"].is_null() && calls["next_cursor"].is_null());
        let handle = edge["honey_id"].as_str().unwrap();
        assert!(!handle.is_empty());
        let summary = call(
            "explain",
            json!({"view":"summary","subject":{"honey_id":handle}}),
        )
        .unwrap();
        assert_eq!(summary["rule_version"], "triai/1");
        assert_eq!(
            summary["result"],
            json!({
                "view":"summary","honey_id":handle,"relation":"R18","args":[target,site,callee],"member":true
            })
        );
        assert_eq!(
            call(
                "explain",
                json!({"view":"replay","subject":{"honey_id":handle}})
            ),
            Err(Error::Forbidden)
        );
        let mut edge = edge.clone();
        edge["target"] = summary["result"]["args"][0].clone();
        verified.push(edge);
    }
    assert!(expected.is_empty());
    assert!(callers.is_empty());
    verified
}

/// Exercise the same general syntax builder for both repositories. This test
/// deliberately supplies no fixture-specific resolver or scope certificate.
#[test]
#[ignore = "requires native catalog, standalone reader and approved grammar bundle"]
fn initial_syntax_service_after_detach() {
    use triai_analysis::workspace::initial::{Selected, build};
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::DirBuilder::new().mode(0o700).create(root.join("objects")).unwrap();
    let mut grants = Registry::default();
    let mut init = |name: &str, path: &str, source: &[u8]| {
        let dir = root.join(name);
        let commit = git_repo(&dir, path, source);
        grants.grant(name, &dir).unwrap();
        Selected { repository: name.into(), branch: "main".into(), commit }
    };
    let app = init("app", "main.cj", APP);
    let lib = init("lib", "api.ets", LIB);
    let grammar = Tool::bundle(
        &PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").unwrap()),
        &env::var("TRIAI_GRAMMAR_SHA256").unwrap(),
    ).unwrap();
    let initial = build(&grants, "w", RELEASE, &app, Some(&lib), Arc::new(grammar), &|| false).unwrap();
    assert_eq!(initial.files.len(), 2);
    let p = &initial.package;
    // Derive the expected file and handle from the archived source anchors
    // before detaching. The service must discover the file from the position.
    let mut expected = BTreeMap::new();
    let spans: Vec<_> = p.sources.iter().filter_map(|((name, fields), object, lo, hi, _)| {
        if name != "rangeAt" { return None; }
        let bytes = &p.objects.iter().find(|(id, _)| id == object).unwrap().1;
        if &bytes[num(lo)..num(hi)] != b"resolve" { return None; }
        let [pos, file, start, end] = fields.as_slice() else { panic!("invalid rangeAt") };
        assert_eq!((start, end), (lo, hi));
        let handle = digest(&serde_json::to_vec(&("w", RELEASE, "R04", [file, pos])).unwrap());
        assert!(expected.insert(pos.to_string(), (file.to_string(), handle)).is_none());
        Some(Span { entity: fields[0].clone(), kind: Kind::Symbol,
                    object: object.clone(), lo: num(lo), hi: num(hi) })
    }).collect();
    assert_eq!(spans.len(), 2);
    assert_eq!(expected.len(), 2);
    let bytes = serde_json::to_vec(p).unwrap();
    let policy = json!({"workspace":"w","replay":false,"approved":{(RELEASE):digest(&bytes)},
        "text_search":[{"release":RELEASE,"build":"syntax","spans":spans}]});
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(root.join("policy.json")).unwrap().write_all(&serde_json::to_vec(&policy).unwrap()).unwrap();
    {
        let mut store = open(root);
        let writer = store.connect("test-only".into()).unwrap();
        let target = Target {
            generation: initial.publication.target.generation,
            fingerprint: initial.publication.target.fingerprint.clone(),
        };
        store.observe(target.clone()).unwrap();
        assert_eq!(store.init(&writer, &bytes, target, "triai/1").unwrap(), RELEASE);
        store.revoke(&writer).unwrap();
    }
    for name in ["app", "lib"] {
        grants.revoke(name);
        fs::remove_dir_all(root.join(name)).unwrap();
    }
    assert!(!root.join("initial.json").exists());
    let _daemon = launch(root);
    let mut call = session(root, RELEASE);
    let result = call("search", json!({"text":"resolve", "mode":"text", "limit":10})).unwrap();
    assert_eq!(result["coverage"], "complete");
    assert_eq!(result.get("next_cursor"), Some(&Json::Null));
    let hits = result["items"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    let mut files = BTreeSet::new();
    let mut handles = BTreeSet::new();
    for hit in hits {
        assert_eq!(hit["source"], "text");
        assert_eq!(hit["kind"], "occurrence");
        let pos = hit["entity"].as_str().unwrap();
        let (file, handle) = expected.remove(pos).expect("unexpected or duplicate resolve position");
        let page = call("query", json!({"request":{
            "op":"select","relation":"R04","args":[null,pos],"limit":2
        }})).unwrap();
        assert_eq!(page["result"], json!({"op":"select","rows":[[file,pos]],"next_cursor":null}));
        let args = &page["result"]["rows"][0];
        let summary = call("explain", json!({
            "view":"summary","subject":{"relation":"R04","args":args}
        })).unwrap();
        assert_eq!(summary["rule_version"], "triai/1");
        assert_eq!(summary["result"], json!({
            "view":"summary","relation":"R04","args":[file,pos],"honey_id":handle,"member":true
        }));
        let subject = json!({"honey_id":handle});
        assert_eq!(call("explain", json!({"view":"summary","subject":subject})).unwrap(), summary);
        assert_eq!(call("explain", json!({"view":"replay","subject":subject})), Err(Error::Forbidden));
        assert!(files.insert(file));
        assert!(handles.insert(handle));
    }
    assert!(expected.is_empty());
}
