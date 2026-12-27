use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use triai_core::{
    honey::{Error, Honey, Projection, explain},
    interpreter::EvalError,
    package::{Nat, Package},
};

const BUDGET: usize = 2_000_000;

fn args(ns: &[u64]) -> Vec<Nat> {
    ns.iter().copied().map(Nat::from).collect()
}

// Use the production parser, not an artificial evaluator with missing sources.
fn pack(rows: Value) -> Package {
    let mut dictionary = Vec::new();
    for id in 256..=264 {
        dictionary.push(json!([
            id,
            "fixture",
            format!(r#"["compiler","r1","{id}"]"#)
        ]));
    }
    let mut sources: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let id = if row[0] == "typeDecl" {
                "excluded"
            } else {
                "proof"
            };
            json!([row, id, 0, 2, "compiler/1"])
        })
        .collect();
    if let Some(first) = rows.as_array().unwrap().first() {
        sources.push(json!([first, "secondary", 1, 2, "audit/2"]));
    }
    let package = json!({
        "schema":"triai/1","release":"r1","parent":null,
        "ids":[0,1,2,3,4,256,257,258,259,260,261,262,263,264],
        "rows":rows,"dictionary":dictionary,
        "objects":[["proof","AP8="],["secondary","YWJj"],["excluded","eHk="]],
        "sources":sources,"approvals":[]
    });
    Package::parse(&serde_json::to_vec(&package).unwrap()).unwrap()
}

fn negative() -> Package {
    pack(json!([
        ["coveredInstance", [258, 259]],
        ["fullCapture", [256, 257, 258, 260]],
        ["fullCapture", [256, 257, 258, 261]],
        ["typeDecl", [264]]
    ]))
}

fn check(rule: &str, params: &[Nat], p: &Package) -> Honey {
    let honey = explain(p, rule, params, BUDGET).unwrap();
    let data = honey.encode().unwrap();
    let mut streamed = vec![];
    honey.write_to(&mut streamed).unwrap();
    assert_eq!(streamed, data);
    let copy = Honey::decode(&data).unwrap();
    assert_eq!(
        copy.verify_against(p, rule, params, BUDGET).unwrap(),
        copy.projection().member
    );
    copy
}

#[test]
fn replay_negative_from_complete_read_set_including_empty_tables() {
    let query = args(&[256, 257, 258, 260, 0]);
    let honey = check("R65", &query, &negative());
    let projection = honey.projection();
    assert_eq!(
        projection.tables,
        [
            "captured",
            "coveredInstance",
            "eventKey",
            "eventRow",
            "fullCapture"
        ]
    );
    assert_eq!(projection.rows.len(), 3);
    assert_eq!(projection.sources.len(), 4);
    assert_eq!(projection.objects.len(), 2);
    assert_eq!(projection.objects[0].1, "AP8=");
    assert_eq!(projection.ids.last(), Some(&Nat::from(264)));
    assert_eq!(honey.replay(BUDGET), Ok(true));
    assert_eq!(honey.replay(0), Err(Error::Evaluation(EvalError::Budget)));
    let unsupported = args(&[256, 257, 258, 262, 0]);
    assert_eq!(
        honey.verify_against(&negative(), "R65", &unsupported, BUDGET),
        Err(Error::ReplayMismatch)
    );
    assert_eq!(
        check("R65", &unsupported, &negative()).replay(BUDGET),
        Ok(false)
    );
}

#[test]
fn reason_quotes_are_the_r80_witnesses() {
    let package = pack(json!([
        ["adopted", [257, 258]],
        ["asOf", [256, 1, 1]],
        ["decisionObject", [257, 259]],
        ["directQuote", [260, 261]],
        ["docRange", [262, 0, 2]],
        ["enabledIn", [256, 264]],
        ["envelope", [263, 0, 2, 0, 2]],
        ["quotedAt", [263, 260]],
        ["rangeAtDoc", [260, 262]],
        ["reasonStatement", [263, 257, 258, 261, 1]],
        ["releaseNo", [256, 1]],
        ["scopeOf", [263, 264]],
        ["statement", [263, 257, 1]]
    ]));
    let honey = check("R62", &args(&[256, 259, 257, 258, 261, 260]), &package);
    assert_eq!(honey.projection().quotes, args(&[263]));
    assert_eq!(honey.replay(BUDGET), Ok(true));
}

// An attacker can recompute the envelope checksum. Self-consistency and
// comparison to the trusted source package are separate operations.
fn reseal(mut h: Value) -> Result<Honey, Error> {
    let p: Projection =
        serde_json::from_slice(&serde_json::to_vec(&h["projection"]).unwrap()).unwrap();
    h["sha256"] = json!(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&p).unwrap())
    ));
    Honey::decode(&serde_json::to_vec(&h).unwrap())
}

#[test]
fn corruption_incomplete_sources_and_recomputed_checksum() {
    let p = negative();
    let q = args(&[256, 257, 258, 260, 0]);
    let h = check("R65", &q, &p);
    let json: Value = serde_json::from_slice(&h.encode().unwrap()).unwrap();
    let mut bad = json.clone();
    bad["projection"]["objects"][0][1] = json!("AQ8=");
    assert_eq!(
        Honey::decode(&serde_json::to_vec(&bad).unwrap()).unwrap_err(),
        Error::Corrupt
    );
    let altered = reseal(bad).unwrap();
    assert_eq!(altered.replay(BUDGET), Ok(true));
    assert_eq!(
        altered.verify_against(&p, "R65", &q, BUDGET),
        Err(Error::ReplayMismatch)
    );
    for field in ["objects", "sources", "tables"] {
        let mut missing = json.clone();
        missing["projection"][field]
            .as_array_mut()
            .unwrap()
            .remove(1);
        assert!(reseal(missing).is_err(), "{field}");
    }
    let mut other = json.clone();
    other["projection"]["rules_sha256"] = json!("another-plan");
    assert_eq!(reseal(other).unwrap_err(), Error::WrongRules);
    let mut changed = json.clone();
    changed["projection"]["member"] = json!(false);
    assert_eq!(
        reseal(changed).unwrap().replay(BUDGET),
        Err(Error::ReplayMismatch)
    );
    for field in ["release", "ids", "rows"] {
        let mut modified = json.clone();
        let inner = &mut modified["projection"];
        match field {
            "release" => inner["release"] = json!("newer"),
            "ids" => {
                inner["ids"].as_array_mut().unwrap().pop();
            }
            _ => {
                let removed = inner["rows"].as_array_mut().unwrap().remove(2);
                inner["sources"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|source| source[0] != removed);
            }
        }
        assert_eq!(
            reseal(modified)
                .unwrap()
                .verify_against(&p, "R65", &q, BUDGET),
            Err(Error::ReplayMismatch)
        );
    }
}

#[test]
fn invalid_queries_or_missing_bytes_cannot_create_an_answer() {
    let mut p = negative();
    assert!(matches!(
        explain(&p, "R65", &[], BUDGET),
        Err(Error::Evaluation(EvalError::InvalidRule))
    ));
    assert!(matches!(
        explain(&p, "callPath", &args(&[256, 257, 258]), BUDGET),
        Err(Error::Evaluation(EvalError::InvalidRule))
    ));
    p.objects.clear();
    assert!(matches!(
        explain(&p, "R65", &args(&[256, 257, 258, 260, 0]), BUDGET),
        Err(Error::BadSource)
    ));
}

#[test]
fn approval_archives_are_included_for_referenced_tasks() {
    let mut p = pack(json!([["failedTask", [256, 257]]]));
    let ids: Vec<_> = p.objects.iter().map(|(id, _)| id.clone()).collect();
    p.approvals.push((
        Nat::from(257),
        ids[0].clone(),
        ids[1].clone(),
        ids[2].clone(),
    ));
    let parsed = Package::parse(&serde_json::to_vec(&p).unwrap()).unwrap();
    let h = check("R76", &args(&[256, 257, 2]), &parsed);
    assert_eq!(h.projection().objects.len(), 3);
    assert_eq!(h.projection().approvals, p.approvals);
    assert_eq!(h.replay(BUDGET), Ok(true));
}

#[test]
fn canonical_honey_orders_sources_and_rejects_unknown_fields() {
    let mut p = negative();
    let q = args(&[256, 257, 258, 260, 0]);
    let encoded = explain(&p, "R65", &q, BUDGET).unwrap().encode().unwrap();
    p.sources.reverse();
    p.objects.reverse();
    p.dictionary.reverse();
    assert_eq!(
        encoded,
        explain(&p, "R65", &q, BUDGET).unwrap().encode().unwrap()
    );
    for projection in [true, false] {
        let mut malformed: Value = serde_json::from_slice(&encoded).unwrap();
        let target = if projection {
            &mut malformed["projection"]
        } else {
            &mut malformed
        };
        target["extension"] = json!(0);
        assert_eq!(
            Honey::decode(&serde_json::to_vec(&malformed).unwrap()).unwrap_err(),
            Error::BadEncoding
        );
    }
}

#[test]
fn secondary_source_loss_requires_a_trusted_snapshot_to_detect() {
    let p = negative();
    let q = args(&[256, 257, 258, 260, 0]);
    let h = check("R65", &q, &p);
    let mut value: Value = serde_json::from_slice(&h.encode().unwrap()).unwrap();
    let projection = &mut value["projection"];
    projection["sources"]
        .as_array_mut()
        .unwrap()
        .retain(|s| s[1] != "secondary");
    projection["objects"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o[0] != "secondary");
    let altered = reseal(value).unwrap();
    assert_eq!(altered.replay(BUDGET), Ok(true));
    assert_eq!(
        altered.verify_against(&p, "R65", &q, BUDGET),
        Err(Error::ReplayMismatch)
    );
}
