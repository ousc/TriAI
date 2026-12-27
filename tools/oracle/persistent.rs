// Offline differential worker. The import subprocess
// alone receives package bytes. Reopened queries receive only case inputs.
use lbug::{Database, SystemConfig};
use serde_json::{json, value::RawValue};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Read},
    path::Path,
    time::{Duration, Instant},
};
use triai_core::{
    package::{Approval, EvidenceVerifier, Nat, Package, Source},
    plan::Plan,
    query::BoundQuery,
    session::Target,
};
use triai_store::{
    archive::Archive,
    catalog::{Catalog, Error, commit::{Native, query::Route}},
};

mod core_data {
    include!("persistent_core.rs");
}

struct Fixture;
impl EvidenceVerifier for Fixture {
    fn source(&self, p: &Package, source: &Source, excerpt: &[u8]) -> bool {
        source.4 == "fixture/1" && serde_json::to_vec(&p.rows).is_ok_and(|b| b == excerpt)
    }

    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}

fn sha(b: &[u8]) -> String { format!("{:x}", Sha256::digest(b)) }

fn digest(p: &Package) -> String {
    // All nested structures in triai/1 use positional arrays.
    let payload = serde_json::to_vec(p).unwrap();
    let sorted: BTreeMap<String, &RawValue> = serde_json::from_slice(&payload).unwrap();
    sha(&serde_json::to_vec(&sorted).unwrap())
}

fn atom(raw: &str) -> Option<(String, Vec<Nat>)> {
    let args: Vec<&RawValue> = serde_json::from_str(raw).ok()?;
    let [op, name, values @ ..] = args.as_slice() else { return None };
    if serde_json::from_str::<String>(op.get()).ok()? != "atom" { return None; }
    let name: String = serde_json::from_str(name.get()).ok()?;
    let numbers = values.iter().map(|n| serde_json::from_str(n.get()).ok()).collect::<Option<Vec<Nat>>>()?;
    Some((name, numbers))
}

pub fn run() {
    let mode = std::env::args().nth(1).unwrap();
    let db_path = Path::new("oracle.lbug");
    if matches!(mode.as_str(), "import" | "core-import") {
        assert!(!db_path.exists(), "oracle needs a fresh private workspace");
        std::fs::create_dir("objects").unwrap();
    } else {
        assert!(matches!(mode.as_str(), "query" | "core-query") && db_path.exists() && Path::new("objects").is_dir());
    }
    let db = Database::new(db_path, SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128 << 20)
        .max_db_size(1 << 34).throw_on_wal_replay_failure(true)).unwrap();
    let mut stdin = Vec::new();
    io::stdin().read_to_end(&mut stdin).unwrap();
    let rules = sha(include_bytes!("../rules/plan.json"));
    if mode.starts_with("core-") {
        return core_data::execute(db, &mode, &stdin, &rules);
    }
    let store = Native::open(db, Archive::open("objects").unwrap(), Fixture).unwrap();
    let grant = store.connect("oracle".into()).unwrap();
    if mode == "import" {
        let packages: Vec<&RawValue> = serde_json::from_slice(&stdin).unwrap();
        assert!(!packages.is_empty());
        for (i, input) in packages.iter().enumerate() {
            let bytes = input.get().as_bytes();
            let target = Target { generation: i as u64 + 1, fingerprint: sha(bytes) };
            store.observe(target.clone()).unwrap();
            match store.stage(&grant, bytes, target, &rules) {
                Ok(prepared) => { store.publish(&grant, prepared).unwrap(); }
                Err(Error::Package(e)) if i+1 == packages.len() => {
                    println!("{}", json!({"error":e.code(),"rules_sha256":rules}));
                    return;
                }
                Err(err) => panic!("failed to stage package {i}: {err:?}"),
            }
        }
        println!("{}", json!({"head":store.current(&grant).unwrap(), "rules_sha256":rules}));
        return;
    }
    let queries: Vec<(String, String, String, &RawValue)> = serde_json::from_slice(&stdin).unwrap();
    let plan = Plan::embedded().unwrap();
    let budget = 100_000_000;
    let mut observations = Vec::new();
    for (id, release, op, input) in queries {
        let expiry = Instant::now() + Duration::from_secs(300);
        let snapshot = match store.snapshot(&grant, &release, &rules, expiry) {
            Ok(value) => value,
            Err(Error::NoRelease) => {
                observations.push(json!([id,release,"error","NO_RELEASE","no-release",null]));
                continue;
            }
            Err(err) => panic!("cannot read {release}: {err:?}"),
        };
        let package = snapshot.package(&grant).unwrap();
        let package_sha = digest(package);
        let query = BoundQuery::new(&release, Some(package), &plan, budget).unwrap();
        let raw = input.get();
        let mut route = String::from("Fact+Keyed/BoundQuery");
        let answer = if op == "ask" {
            if let Some((name, args)) = atom(raw).filter(|(s, v)| plan.arity(s) == Some(v.len())) {
                let reader = store.reader(&grant, &release, &rules, expiry).unwrap();
                let mut answers = reader.batch(&[(name, args)], budget).unwrap();
                let result = answers.pop().unwrap();
                assert_eq!(result.release, release);
                route = match result.route {
                    Route::ExactTuple(table) => format!("Fact+Keyed/exact/{table}"),
                    Route::Interpreter => "Fact+Keyed/Interpreter".into(),
                };
                Ok(("member", result.member.to_string()))
            } else {
                query.ask(raw).map(|yes| ("member",yes.to_string()))
            }
        } else {
            assert_eq!(op, "select");
            serde_json::from_str::<(String, &RawValue)>(raw)
                .map_err(|_| triai_core::query::Error::BadQuery)
                .and_then(|(name, args)| query.select(&name, args.get()))
                .map(|rows| ("rows", serde_json::to_string(&rows).unwrap()))
        };
        let (kind,value) = answer.unwrap_or_else(|e| {
            assert_eq!(e.code(), "BAD_QUERY", "incomplete evaluation: {e:?}");
            ("error", e.code().to_owned())
        });
        observations.push(json!([id,release,kind,value,route,package_sha]));
    }
    println!("{}", json!(observations));
}
