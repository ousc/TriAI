// Core fixtures intentionally omit publication metadata and use reserved
// values as logical identities. Store that exact finite model in a separate
// database, never invent a production dictionary or evidence to import it.
use super::sha;
use lbug::{Connection, Database, Value};
use serde_json::{json, value::RawValue};
use std::collections::BTreeMap;
use triai_core::{
    package::{Nat, Package, Row, validate_base},
    plan::Plan,
    query::BoundQuery,
};
use triai_store::catalog::schema::native;

fn load(c: &Connection<'_>, bytes: &[u8], rules: &str) {
    let packages: Vec<&RawValue> = serde_json::from_slice(bytes).unwrap();
    assert!(!packages.is_empty());
    native::install(c).unwrap();
    c.query("CREATE NODE TABLE OracleDomain(rev STRING, payload STRING, PRIMARY KEY(rev))").unwrap();
    c.query("BEGIN TRANSACTION").unwrap();
    let mut statuses = BTreeMap::new();
    let mut statement = c.prepare("CREATE (:OracleDomain {rev:$rev, payload:$payload})").unwrap();
    for raw in packages {
        let p: BTreeMap<String, &RawValue> = serde_json::from_str(raw.get()).unwrap();
        assert_eq!(p.len(), 3);
        let release: String = serde_json::from_str(p["release"].get()).unwrap();
        let ids: Vec<Nat> = serde_json::from_str(p["ids"].get()).unwrap();
        let rows: Vec<Row> = serde_json::from_str(p["rows"].get()).unwrap();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        assert!(rows.windows(2).all(|w| w[0] < w[1]));
        let error = validate_base(&ids, &rows).err().map(|e| e.code());
        assert!(statuses.insert(release.clone(), error).is_none());
        if error.is_some() { continue; }
        let payload = serde_json::to_string(&(ids, rules, sha(raw.get().as_bytes()))).unwrap();
        c.execute(&mut statement, vec![("rev", Value::String(release.clone())), ("payload", Value::String(payload))]).unwrap();
        native::append(c, &release, &rows).unwrap();
    }
    c.query("COMMIT").unwrap();
    println!("{}", json!({"rules_sha256": rules, "status": statuses}));
}

fn read(c: &Connection<'_>, release: String, rules: &str) -> (Package, String) {
    let mut statement = c.prepare("MATCH (d:OracleDomain) WHERE d.rev=$rev RETURN d.payload").unwrap();
    let mut records = c.execute(&mut statement, vec![("rev", Value::String(release.clone()))]).unwrap();
    let values = records.next().expect("domain missing after reopen").unwrap();
    assert!(records.next().is_none());
    let [Value::String(raw)] = values.as_slice() else { panic!("invalid domain") };
    let (ids, rule_id, expected): (Vec<Nat>, String, String) = serde_json::from_str(raw).unwrap();
    assert_eq!(rule_id, rules);
    let rows = native::read(c, &release).unwrap();
    validate_base(&ids, &rows).unwrap();
    let encoded = format!("{{\"ids\":{},\"release\":{},\"rows\":{}}}",
        serde_json::to_string(&ids).unwrap(), serde_json::to_string(&release).unwrap(),
        serde_json::to_string(&rows).unwrap());
    let digest = sha(encoded.as_bytes());
    assert_eq!(digest, expected, "physical projection differs");
    let package = Package { schema: "triai/1".into(), release, parent: None,
        ids, rows, dictionary: vec![], objects: vec![], sources: vec![], approvals: vec![] };
    (package, digest)
}

pub(super) fn execute(db: Database, mode: &str, bytes: &[u8], rules: &str) {
    let c = Connection::new(&db).unwrap();
    if mode == "core-import" { return load(&c, bytes, rules); }
    let requests: Vec<(String, String, String, &RawValue)> = serde_json::from_slice(bytes).unwrap();
    let plan = Plan::embedded().unwrap();
    let mut observations = Vec::new();
    for (id, release, op, input) in requests {
        let (package, digest) = read(&c, release.clone(), rules);
        let query = BoundQuery::new(&release, Some(&package), &plan, 100_000_000).unwrap();
        let answer = if op == "ask" {
            query.ask(input.get()).map(|yes| ("member", yes.to_string()))
        } else {
            assert_eq!(op, "select");
            serde_json::from_str::<(String, &RawValue)>(input.get())
                .map_err(|_| triai_core::query::Error::BadQuery)
                .and_then(|(name, args)| query.select(&name, args.get()))
                .map(|rows| ("rows", serde_json::to_string(&rows).unwrap()))
        };
        let (kind, value) = answer.unwrap_or_else(|e| {
            assert_eq!(e.code(), "BAD_QUERY", "evaluation incomplete: {e:?}");
            ("error", e.code().to_owned())
        });
        observations.push(json!([id, release, kind, value, "core/Fact+Keyed/BoundQuery", digest]));
    }
    println!("{}", json!(observations));
}
