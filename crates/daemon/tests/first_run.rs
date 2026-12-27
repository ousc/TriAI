//! Fresh dual-repository installation through offline call-site replay.
//! Grammar anchors, the two closed fixture scopes and their completeness
//! checks have separate producers. No general compiler coverage is inferred.
#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    feature = "native",
    feature = "repository-sync",
    feature = "search-text"
))]

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    ops::Range,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};
use triai_analysis::{
    contract::Owner,
    git::repository::Registry,
    grammar::Tool,
    publish::{
        self, Fact, Key,
        Value::{self, Id, Scalar},
    },
    workspace::{
        bindings::{self, Binding},
        capture::{Capture, File},
        sync_build::{Producer, Source},
        sync_language::{Languages, SyntaxVerifier},
    },
};
use triai_core::{
    honey::Honey,
    package::{EvidenceVerifier, History, Nat, Package, identity_key},
    plan::Plan,
    query::BoundQuery,
    search::{Job, Scope as SearchScope, Source as SearchSource, TextConfig},
    session::Target,
    workspace::{Inputs, Mount, Selection, Snapshot, snapshot::Publication},
};
use triai_daemon::{
    protocol::{
        Permission, Scope,
        local::{LocalInput, LocalOutput},
    },
    retrieval,
    service::Policy,
};
use triai_search::{
    catalog::Catalog as TextCatalog,
    chunks::{Corpus, Kind, Span},
    text::{TOKENIZER, Text},
};
use triai_store::{
    archive::Archive,
    catalog::{self, Catalog, commit::Native},
    honey::{reads::export, verify::verify},
};

#[path = "first_run/cert.rs"]
mod cert;
#[path = "first_run/cross.rs"]
mod cross;
#[path = "first_run/excerpt.rs"]
mod excerpt;
#[path = "first_run/flat.rs"]
mod flat;
#[path = "first_run/installed.rs"]
mod installed;
#[path = "first_run/window_export.rs"]
mod window_export;
#[path = "first_run/resolved.rs"]
mod resolved;

const APP: &[u8] = include_bytes!("../../../fixtures/languages/cangjie/before.cj");
const LIB: &[u8] = include_bytes!("../../../fixtures/languages/arkts/before.ets");
const BUDGET: usize = 2_000_000;
const RELEASE: &str = "first";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn key(kind: &str, value: &str) -> Key {
    (kind.into(), identity_key(&[value]))
}
fn git_repo(dir: &Path, name: &str, bytes: &[u8]) -> String {
    fs::create_dir(dir).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(dir)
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
            .output()
            .unwrap();
        assert!(out.status.success(), "git {}", args[0]);
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    run(&["init", "--template=", "-q", "-b", "main"]);
    fs::write(dir.join(name), bytes).unwrap();
    run(&["add", name]);
    run(&["commit", "-qm", "first"]);
    run(&["rev-parse", "main"])
}
fn fact(name: &str, values: Vec<Value>, span: Range<usize>) -> Fact {
    Fact {
        name: name.into(),
        values,
        span,
    }
}
fn id(f: &Fact, index: usize) -> Key {
    let Id(k) = &f.values[index] else {
        panic!("expected identity")
    };
    k.clone()
}

// Adapt only these two known, flat fixture files. Require both declarations,
// a single body containing the call, and exact parser-provided byte anchors.
// No extra row is attributed to the external grammar producer.
fn containing(bytes: &[u8], facts: &[Fact]) -> Fact {
    assert!(bytes == APP || bytes == LIB);
    let calls: Vec<_> = facts.iter().filter(|f| f.name == "tokenRole").collect();
    let [call] = calls.as_slice() else {
        panic!("expected a single call")
    };
    assert_eq!(&bytes[call.span.clone()], b"lookup(id)");
    let name = facts.iter().find(|f| f.name == "calleeName").unwrap();
    assert_eq!(id(name, 0), id(call, 0));
    let mut declarations: Vec<_> = facts
        .iter()
        .filter(|f| f.name == "rangeAt" && id(f, 0) != id(call, 0) && id(f, 0) != id(name, 1))
        .collect();
    assert_eq!(declarations.len(), 2);
    declarations.sort_by_key(|f| f.span.start);
    let owner = declarations
        .into_iter()
        .rev()
        .find(|f| f.span.end <= call.span.start)
        .unwrap();
    let prefix = &bytes[owner.span.start..call.span.start];
    assert_eq!(prefix.iter().filter(|&&c| c == b'{').count(), 1);
    assert!(!prefix.contains(&b'}'));
    assert!(bytes[call.span.end..].contains(&b'}'));
    fact(
        "enclosing",
        vec![Id(id(call, 0)), Id(id(owner, 0))],
        owner.span.start..call.span.end,
    )
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Fixture {
    Local,
    Import,
}

impl Fixture {
    fn inputs(self) -> (&'static str, &'static [u8], &'static [u8]) {
        match self {
            Self::Local => ("main.cj", APP, LIB),
            Self::Import => ("main.ets", cross::APP, cross::LIB),
        }
    }
    fn calls(self) -> usize {
        match self {
            Self::Local => 2,
            Self::Import => 1,
        }
    }
}

fn build(root: &Path, tool: Arc<Tool>, fixture:Fixture) -> (Package, Publication, [String; 2]) {
    let (entry,caller,dependency)=fixture.inputs();
    let app = root.join("app");
    let lib = root.join("lib");
    let commits = [
        git_repo(&app, entry, caller),
        git_repo(&lib, "api.ets", dependency),
    ];
    let mut registry = Registry::default();
    registry.grant("app", &app).unwrap();
    registry.grant("lib", &lib).unwrap();
    let inputs = Inputs {
        workspace: "w".into(),
        root: Mount {
            repository: "app".into(),
            selection: Selection::Branch("main".into()),
        },
        dependencies: BTreeMap::new(),
        configuration: b"debug".to_vec(),
        producer: "git".into(),
        coverage: b"explicit".to_vec(),
    };
    let binding = Binding {
        workspace: "w".into(),
        from: None,
        slot: "api".into(),
        target: Mount {
            repository: "lib".into(),
            selection: Selection::Commit(commits[1].clone()),
        },
    };
    let locked = bindings::resolve(&registry, inputs, [binding]).unwrap();
    let capture = Capture::from_snapshot(&registry, locked.snapshot).unwrap();
    let snapshot = capture.snapshot();
    let publication = Publication {
        release: RELEASE.into(),
        review_manifest: "empty/1".into(),
        runs: BTreeSet::new(),
        target: triai_core::workspace::Target {
            generation: 1,
            fingerprint: snapshot.fingerprint(),
        },
    };
    let manifest = snapshot.archive(&publication).unwrap();
    let files = vec![
        File {
            slot: None,
            path: entry.as_bytes().to_vec(),
        },
        File {
            slot: Some("api".into()),
            path: b"api.ets".to_vec(),
        },
    ];
    let mut parser = Languages::new(tool.clone(), files.clone());
    let mut policy = parser.policy();
    policy
        .versions
        .insert("inventory".into(), ("1".into(), Owner::Build));
    let (language_producer, certificate_producer)=match fixture {
        Fixture::Local => ("flat-body","flat-scope"),
        Fixture::Import => ("import-body","import-scope"),
    };
    policy.versions.insert(language_producer.into(), ("1".into(), Owner::Language));
    let target = key("target", &snapshot.fingerprint());
    let mut inventory = vec![fact(
        "validTarget",
        vec![Id(target.clone())],
        0..manifest.len(),
    )];
    policy
        .versions
        .insert(certificate_producer.into(), ("1".into(), Owner::Certificate));
    let mut scopes = Vec::new();
    let mut captures = Vec::new();
    for unit in parser.units(&capture).unwrap() {
        let slot = unit.source.slot.as_deref();
        let bytes = capture.source(slot, &unit.source.path).unwrap();
        let blob = key("blob", &digest(bytes));
        let facts = parser
            .facts(
                Source {
                    unit: &unit,
                    capture: &capture,
                    blob: blob.clone(),
                    bytes,
                },
                &|| false,
            )
            .unwrap();
        if fixture==Fixture::Local {
            let mut language = vec![containing(bytes, &facts)];
            language.extend(flat::semantics(bytes, &facts, &target));
            scopes.push((blob.clone(), flat::reference(&facts), bytes));
            captures.push(publish::Capture{
                object:blob.clone(),bytes:bytes.to_vec(),producer:language_producer.into(),
                version:"1".into(),facts:language,
            });
        }
        let range = facts.iter().find(|f| f.name == "rangeAt").unwrap();
        let file = id(range, 1);
        let tree = match slot {
            Some(s) => &snapshot.dependency(s).unwrap().tree,
            None => &snapshot.root().tree,
        };
        let path = key("path", &unit.id);
        let build = key("unit", &unit.id);
        for (name, args) in [
            ("targetUnit", vec![target.clone(), build.clone()]),
            ("memberOf", vec![build.clone(), file.clone()]),
            ("buildPath", vec![build, file.clone(), path.clone()]),
            ("fileIn", vec![key("tree", tree), file, path, blob.clone()]),
        ] {
            inventory.push(fact(
                name,
                args.into_iter().map(Id).collect(),
                0..manifest.len(),
            ));
        }
        let size = fact(
            "byteSize",
            vec![Id(blob.clone()), Scalar((bytes.len() as u64).into())],
            0..bytes.len(),
        );
        for (producer, rows) in [
            (unit.producer, facts),
            ("inventory".into(), vec![size]),
        ] {
            captures.push(publish::Capture {
                object: blob.clone(),
                bytes: bytes.to_vec(),
                version: policy.versions[&producer].0.clone(),
                producer,
                facts: rows,
            });
        }
    }
    if fixture==Fixture::Import {
        cross::add_semantics(&mut captures,&target);
    }
    captures.push(publish::Capture {
        object: key("manifest", &digest(&manifest)),
        producer: "inventory".into(),
        version: "1".into(),
        bytes: manifest,
        facts: inventory,
    });
    let p = publish::prepare(&History::default(), RELEASE, &policy, &captures).unwrap();
    let verifier = SyntaxVerifier::new(tool, files, || true);
    let mut checked = 0;
    for source in &p.sources {
        if !matches!(source.0.0.as_str(), "rangeAt" | "calleeName" | "tokenRole") {
            continue;
        }
        let bytes = &p.objects.iter().find(|(k, _)| k == &source.1).unwrap().1;
        assert!(verifier.source(&p, source, &bytes[num(&source.2)..num(&source.3)]));
        checked += 1;
    }
    match fixture {
        Fixture::Local => {
            assert_eq!(checked,12);
            resolved::verify(&p,false);
        }
        Fixture::Import => {
            assert_eq!(checked,6);
            captures.push(cross::certify(&p));
        }
    }
    for (blob, reference, bytes) in scopes {
        let row = cert::certify(&p, &target, &reference, bytes).expect("complete closed fixture");
        cert::check_rejections(&p, &target, &reference, bytes);
        captures.push(publish::Capture {
            object: blob,
            producer: certificate_producer.into(),
            version: "1".into(),
            bytes: bytes.to_vec(),
            facts: vec![row],
        });
    }
    let certified = publish::prepare(&History::default(), RELEASE, &policy, &captures).unwrap();
    assert_eq!(certified.dictionary, p.dictionary);
    assert_eq!(certified.objects, p.objects);
    assert_eq!(certified.ids, p.ids);
    assert_eq!(certified.sources.len(), p.sources.len() + fixture.calls());
    assert!(
        certified
            .sources
            .iter()
            .filter(|s| s.0.0 != "completeScope")
            .eq(&p.sources)
    );
    assert!(
        certified
            .rows
            .iter()
            .filter(|r| r.0 != "completeScope")
            .eq(&p.rows)
    );
    match fixture {
        Fixture::Local => resolved::verify(&certified,true),
        Fixture::Import => cross::resolved(&certified),
    }
    (certified, publication, commits)
}

fn num(n: &Nat) -> usize {
    usize::try_from(&n.0).unwrap()
}
fn partition(p: &Package) -> (Corpus, TextConfig) {
    let spans = p
        .sources
        .iter()
        .filter(|s| s.0.0 == "calleeName")
        .map(|s| Span {
            entity: s.0.1[0].clone(),
            kind: Kind::Symbol,
            object: s.1.clone(),
            lo: num(&s.2),
            hi: num(&s.3),
        });
    let scope = SearchScope {
        workspace: "w".into(),
        release: p.release.clone(),
        build: "debug".into(),
        rules: p.schema.clone(),
        manifest: digest(&serde_json::to_vec(p).unwrap()),
    };
    let corpus = Corpus::build(&scope, p, "policy/1", 4096, spans).unwrap();
    let config = TextConfig {
        tokenizer: TOKENIZER.into(),
        chunker: corpus.chunker().into(),
        generation: scope.manifest.clone(),
    };
    (corpus, config)
}
fn open(root: &Path) -> Native<Policy> {
    let db = lbug::Database::new(
        root.join("catalog.lbug"),
        lbug::SystemConfig::default()
            .max_num_threads(2)
            .buffer_pool_size(128 << 20)
            .max_db_size(1 << 34)
            .throw_on_wal_replay_failure(true),
    )
    .unwrap();
    Native::open(
        db,
        Archive::open(root.join("objects")).unwrap(),
        Policy::read(root, "w").unwrap(),
    )
    .unwrap()
}

#[test]
#[ignore = "requires the pinned dual-language grammar bundle and native storage"]
fn two_repositories_to_detached_call_sites_and_verified_bytes() {
    detached(Fixture::Local);
}

#[test]
#[ignore = "requires the pinned ArkTS grammar bundle and native storage"]
fn two_repositories_to_detached_arkts_import_and_verified_bytes() {
    detached(Fixture::Import);
}

fn detached(fixture:Fixture) {
    let (entry,caller,dependency)=fixture.inputs();
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let root = dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(root.join("objects")).unwrap();
    fs::create_dir(root.join("text")).unwrap();
    let rules = digest(include_bytes!("../../../tools/rules/plan.json"));
    let (publication, commits) = {
        let tool = Tool::bundle(
            &PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").unwrap()),
            &env::var("TRIAI_GRAMMAR_SHA256").unwrap(),
        )
        .unwrap();
        let (package, publication, commits) = build(root, Arc::new(tool),fixture);
        let bytes = serde_json::to_vec(&package).unwrap();
        let policy = json!({"workspace":"w","replay":true,"approved":{"first":digest(&bytes)}});
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(root.join("policy.json"))
            .unwrap()
            .write_all(&serde_json::to_vec(&policy).unwrap())
            .unwrap();
        let store = open(root);
        let writer = store.connect("first-build".into()).unwrap();
        assert_eq!(store.current(&writer).unwrap(), None);
        let target = Target {
            generation: 1,
            fingerprint: publication.target.fingerprint.clone(),
        };
        store.observe(target.clone()).unwrap();
        let stage = store.stage(&writer, &bytes, target, &rules).unwrap();
        assert_eq!(store.publish(&writer, stage).unwrap(), RELEASE);
        let lease = store
            .pin(
                &writer,
                RELEASE,
                &rules,
                Instant::now() + Duration::from_secs(120),
            )
            .unwrap();
        let saved = store.read(&writer, &lease).unwrap();
        assert_eq!(saved, package);
        let (corpus, config) = partition(&saved);
        let index = TextCatalog::open(&root.join("text")).unwrap();
        Text::build(&index, &corpus, &config).unwrap();
        store.revoke(&writer).unwrap();
        (publication, commits)
    };
    // Remove both disposable Git histories, not just the worktree paths.
    // Reopen the native database, index and grants without a parser or registry.
    for name in ["app", "lib"] {
        fs::remove_dir_all(root.join(name)).unwrap();
    }
    let store = open(root);
    let reader = store.connect("offline".into()).unwrap();
    let expires = Instant::now() + Duration::from_secs(300);
    let pin = store.snapshot(&reader, RELEASE, &rules, expires).unwrap();
    let package = pin.package(&reader).unwrap();
    let manifest = &package
        .objects
        .iter()
        .find(|(_, bytes)| Snapshot::restore(bytes, &publication).is_ok())
        .unwrap()
        .1;
    let restored = Snapshot::restore(manifest, &publication).unwrap();
    assert_eq!(restored.root().commit, commits[0]);
    let directory = pin.directory(&reader, &publication, "w", "app", &commits[0]).unwrap();
    let listing = directory.list("", None, 20).unwrap();
    assert!(listing.next.is_none());
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].name, fixture.inputs().0);
    assert!(!listing.entries[0].directory);
    assert!(pin.directory(&reader, &publication, "w", "lib", &commits[1]).is_err());
    drop(directory);
    assert_eq!(restored.dependency("api").unwrap().commit, commits[1]);
    assert_eq!(
        restored.fingerprint(),
        pin.lease().revision(&reader).unwrap().target.fingerprint
    );
    let window_edge = match fixture {
        Fixture::Local => {
            excerpt::verify(&pin, &reader);
            installed::verify(root, package);
            None
        }
        Fixture::Import => {
            cross::replay(&pin,&reader);
            Some(installed::cross(root,package))
        }
    };
    let (corpus, config) = partition(package);
    let index = TextCatalog::open(&root.join("text")).unwrap();
    let search = Text::open(&index, &corpus, &config).unwrap();
    let job = Job {
        scope: corpus.scope().clone(),
        request: "lookup".into(),
        source: SearchSource::Text(config),
    };
    let (_, hits) = search
        .search_checked(&job, "lookup", || pin.lease().revision(&reader).is_ok())
        .unwrap();
    assert_eq!(hits.len(), fixture.calls());
    let plan = Plan::embedded().unwrap();
    let query = BoundQuery::new(RELEASE, Some(package), &plan, BUDGET).unwrap();
    let target = &package
        .rows
        .iter()
        .find(|(name, _)| name == "validTarget")
        .unwrap()
        .1[0];
    let mut observed = BTreeSet::new();
    let scope = Scope {
        workspace: "w",
        permissions: &BTreeSet::from([Permission::Read, Permission::Replay]),
    };
    for hit in hits {
        let rows = query
            .select("R14", &format!("[{target},null,{}]", hit.entity))
            .unwrap();
        let [args] = rows.as_slice() else {
            panic!("expected one enclosing function per syntax site")
        };
        assert_eq!(args[2], hit.entity);
        let honey = export(&pin, &reader, "R14", args, BUDGET).unwrap();
        let raw = honey.encode().unwrap();
        assert!(verify(&pin, &reader, "R14", args, &raw, BUDGET).unwrap());
        let detached = Honey::decode(&raw).unwrap();
        assert!(detached.replay(BUDGET).unwrap());
        let proof = detached.projection();
        let find = |entity: &Nat| {
            proof
                .sources
                .iter()
                .find(|s| s.0.0 == "rangeAt" && s.0.1[0] == *entity)
                .unwrap()
        };
        let owner = find(&args[1]);
        let site = find(&args[2]);
        assert_eq!(owner.1, site.1);
        let full = STANDARD
            .decode(&proof.objects.iter().find(|(k, _)| k == &site.1).unwrap().1)
            .unwrap();
        assert_eq!(&full[num(&owner.2)..num(&owner.3)], b"resolve");
        assert_eq!(&full[hit.lo..hit.hi], b"lookup");
        let (lo, hi) = (num(&site.2), num(&site.3));
        assert!(lo <= hit.lo && hit.hi <= hi);
        let handles = BTreeMap::from([("site".into(), site.1.clone())]);
        let result = retrieval::source(
            &scope,
            package,
            &handles,
            LocalInput::Source {
                workspace: "w".into(),
                release: RELEASE.into(),
                object_id: "site".into(),
                offset: lo.to_string(),
                length: (hi - lo).to_string(),
            },
        )
        .unwrap();
        let LocalOutput::Source { chunk, .. } = result else {
            panic!("expected original bytes")
        };
        let excerpt = STANDARD.decode(chunk).unwrap();
        assert_eq!(excerpt, &full[lo..hi]);
        assert_eq!(excerpt, b"lookup(id)");
        observed.insert(digest(&full));
    }
    let expected=match fixture {
        Fixture::Local => BTreeSet::from([digest(caller),digest(dependency)]),
        Fixture::Import => BTreeSet::from([digest(caller)]),
    };
    assert_eq!(observed, expected);

    // A decoy at the old source path must not rescue a damaged archive.
    let mut archives = vec![("app",entry,caller)];
    if fixture==Fixture::Import {
        archives.push(("lib","api.ets",dependency));
    }
    for (repository,path,body) in archives {
    fs::create_dir(root.join(repository)).unwrap();
    fs::write(root.join(repository).join(path), body).unwrap();
    let (blob_id, _) = package
        .objects
        .iter()
        .find(|(_, b)| b.as_slice() == body)
        .unwrap();
    let object = root
        .join("objects")
        .join(pin.objects(&reader).unwrap()[blob_id].key.as_str());
    let original = fs::read(&object).unwrap();
    assert_eq!(original, body);
    fs::remove_file(&object).unwrap();
    let reread = || store.snapshot(&reader, RELEASE, &rules, expires);
    assert!(matches!(reread(), Err(catalog::Error::Storage(_))));
    assert!(!object.exists());
    let mut corrupt = original.clone();
    corrupt[0] ^= 1;
    fs::write(&object, &corrupt).unwrap();
    assert!(matches!(reread(), Err(catalog::Error::Storage(_))));
    assert_eq!(fs::read(&object).unwrap(), corrupt);
    fs::write(&object, original).unwrap();
    let restored = reread().unwrap();
    assert_eq!(restored.package(&reader).unwrap(), package);
    match fixture {
        Fixture::Local => excerpt::verify(&restored,&reader),
        Fixture::Import => cross::replay(&restored,&reader),
    }
    }
    if let Some(edge) = window_edge {
        window_export::if_requested(root, package, &commits, &edge);
    }
    store.revoke(&reader).unwrap();
}
