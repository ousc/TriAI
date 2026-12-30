use serde_json::{Value, json};
use triai_core::SIGNATURES;
use triai_core::package::{
    Approval, Error, EvidenceVerifier, History, KEYED, Nat, Package, Source, identity_key,
    validate_base,
};

fn base() -> Value {
    json!({
        "schema":"triai/1","release":"r1","parent":null,
        "ids":[0,1,2,3,4,256,257,258],
        "rows":[],
        "dictionary":[[256,"file",r#"["t","p"]"#],[257,"symbol",r#"["a","v","s"]"#],[258,"task",r#"["a","v","t"]"#]],
        "objects":[[256,"YWJj"],["report","AP8="]],
        "sources":[],"approvals":[]
    })
}

fn rows(p: &mut Value, rows: Value) {
    p["sources"] = Value::Array(
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| json!([r, "report", 0, 2, "compiler/1"]))
            .collect(),
    );
    p["rows"] = rows;
}

fn parse(p: &Value) -> Result<Package, Error> {
    Package::parse(&serde_json::to_vec(p).unwrap())
}

fn accept(h: &mut History, p: &Value) -> Result<Package, Error> {
    h.accept(&serde_json::to_vec(p).unwrap())
}

#[test]
fn strict_json_envelope() {
    let p = base();
    assert!(parse(&p).is_ok());
    for key in p.as_object().unwrap().keys() {
        let mut missing = p.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert_eq!(parse(&missing), Err(Error::BadPackage), "{key}");
        let duplicate = format!("{{\"{key}\":{},{}", p[key], &p.to_string()[1..]);
        assert_eq!(Package::parse(duplicate.as_bytes()), Err(Error::BadPackage));
    }
    let mut malformed = p.clone();
    malformed["extra"] = json!(0);
    assert_eq!(parse(&malformed), Err(Error::BadPackage));
    let v = p.to_string();
    for bad in [
        "-0", "-1", "0.0", "0e0", "0E+1", "\"0\"", "false", "01", "null", "[]", "{}",
    ] {
        let input = v.replace("[0,1,2", &format!("[{bad},1,2"));
        assert_eq!(
            Package::parse(input.as_bytes()),
            Err(Error::BadPackage),
            "{bad}"
        );
    }
    assert_eq!(Package::parse(b"[]"), Err(Error::BadPackage));
    assert_eq!(Package::parse(&[b'{', 0xff, b'}']), Err(Error::BadPackage));
}

#[test]
fn arbitrary_precision_and_numeric_order() {
    let integer = "123456789012345678901234567890123456789012345678901234567890";
    let mut p = base();
    p["ids"] = json!([0, 1, 2, 3, 4, 10, 256, 257, 258, 999]);
    rows(&mut p, json!([["callArity", [256, 999]]]));
    let raw = p.to_string().replace("999", integer);
    let parsed = Package::parse(raw.as_bytes()).unwrap();
    assert_eq!(parsed.rows[0].1[1].to_string(), integer);
    let bytes = serde_json::to_vec(&parsed).unwrap();
    assert_eq!(Package::parse(&bytes).unwrap(), parsed);
    let mut p = base();
    rows(
        &mut p,
        json!([["childAt", [256, 2, 257]], ["childAt", [256, 10, 257]]]),
    );
    p["ids"] = json!([0, 1, 2, 3, 4, 10, 256, 257, 258]);
    parse(&p).unwrap();
    p["rows"].as_array_mut().unwrap().reverse();
    assert_eq!(parse(&p), Err(Error::BadPackage));
}

#[test]
fn domain_and_error_precedence() {
    let mut p = base();
    for bad in [
        json!([0, 1, 2, 3, 256, 257, 258]),
        json!([0, 1, 2, 3, 4, 256, 256, 257, 258]),
        json!([0, 1, 2, 3, 4, 257, 256, 258]),
    ] {
        p["ids"] = bad;
        assert_eq!(parse(&p), Err(Error::BadPackage));
    }
    let mut p = base();
    for bad in [
        json!([["typeDecl", [999]]]),
        json!([["typeDecl", []]]),
        json!([["xyz", [256]]]),
    ] {
        rows(&mut p, bad);
        assert_eq!(parse(&p), Err(Error::InvalidBase));
        p["sources"] = json!([]);
        assert_eq!(parse(&p), Err(Error::BadSource));
    }
    rows(&mut p, json!([["typeDecl", [3]]]));
    assert_eq!(parse(&p), Err(Error::BadPackage));
    rows(&mut p, json!([["typeDecl", [256]], ["typeDecl", [256]]]));
    assert_eq!(parse(&p), Err(Error::BadPackage));
}

#[test]
fn dictionary_canonicality_and_history_replay() {
    assert_eq!(identity_key(&["中 \"\\\n\t"]), r#"["中 \"\\\u000a\u0009"]"#);
    let mut history = History::default();
    let p = base();
    for key in [
        "[]",
        r#"[1]"#,
        r#"["t", "p"]"#,
        r#"["\n"]"#,
        r#"["\u000A"]"#,
        r#"["\u0061"]"#,
    ] {
        let mut invalid = p.clone();
        invalid["dictionary"][0][2] = json!(key);
        assert_eq!(
            accept(&mut history, &invalid),
            Err(Error::BadPackage),
            "{key}"
        );
    }
    let mut invalid = p.clone();
    invalid["dictionary"][0][0] = json!(258);
    assert_eq!(accept(&mut history, &invalid), Err(Error::BadPackage));
    assert!(history.allocations().is_empty());
    accept(&mut history, &p).unwrap();
    assert_eq!(accept(&mut history, &p), Err(Error::StaleParent));
    let mut q = p.clone();
    q["parent"] = json!("r1");
    assert_eq!(accept(&mut history, &q), Err(Error::DuplicateRelease));
    q["release"] = json!("r2");
    q["dictionary"] = json!([]);
    q["objects"] = json!([]);
    accept(&mut history, &q).unwrap();
    let mut r = p.clone();
    r["parent"] = json!("r2");
    r["release"] = json!("r3");
    r["dictionary"][2][2] = json!(r#"["new"]"#);
    assert_eq!(accept(&mut history, &r), Err(Error::BadPackage));
    r["dictionary"][2][0] = json!(259);
    r["ids"] = json!([0, 1, 2, 3, 4, 256, 257, 259]);
    r["objects"][0][1] = json!("YWJk");
    assert_eq!(accept(&mut history, &r), Err(Error::BadSource));
    assert_eq!(history.head(), Some("r2"));
    r["objects"][0][1] = json!("YWJj");
    accept(&mut history, &r).unwrap();
    assert_eq!(history.allocations()[2].added.len(), 1);
    assert_eq!(history.allocations()[2].added[0].0, Nat::from(259));
    let mut replay = History::default();
    let mut decoded = History::default();
    for input in [p, q, r] {
        let pkg = accept(&mut replay, &input).unwrap();
        decoded.accept_decoded(&pkg).unwrap();
    }
    assert_eq!(history.allocations(), decoded.allocations());
    assert_eq!(history.allocations(), replay.allocations());
}

#[test]
fn object_ranges_and_coverage() {
    let mut p = base();
    rows(&mut p, json!([["byteSize", [256, 3]]]));
    p["sources"].as_array_mut().unwrap().push(json!([
        ["byteSize", [256, 3]],
        256,
        3,
        3,
        "archive/2"
    ]));
    let parsed = parse(&p).unwrap();
    assert_eq!(parsed.objects[1].1, &[0, 255]);
    for bad in [
        json!(["missing", 0, 0, "a"]),
        json!([256, 2, 1, "a"]),
        json!([256, 0, 4, "a"]),
        json!([256, 0, 2, ""]),
    ] {
        let mut q = p.clone();
        for n in 0..4 {
            q["sources"][1][n + 1] = bad[n].clone();
        }
        assert_eq!(parse(&q), Err(Error::BadSource));
    }
    for bad in ["AP8", "AP8==", "A P8=", "AP9="] {
        let mut q = p.clone();
        q["objects"][1][1] = json!(bad);
        assert_eq!(parse(&q), Err(Error::BadPackage));
    }
    let mut q = p.clone();
    q["objects"][0][1] = json!("YQ==");
    assert_eq!(parse(&q), Err(Error::BadSource));
    rows(&mut p, json!([["byteSize", [256, 2]]]));
    assert_eq!(parse(&p), Err(Error::BadSource));
}

struct Reviewer(bool);

impl EvidenceVerifier for Reviewer {
    fn source(&self, _: &Package, _: &Source, excerpt: &[u8]) -> bool {
        excerpt == [0, 255]
    }
    fn approval(
        &self,
        _: &Package,
        _: &Approval,
        input: &[u8],
        response: &[u8],
        decision: &[u8],
    ) -> bool {
        self.0 && input == b"abc" && response == [0, 255] && decision == b"ok"
    }
}

#[test]
fn independent_review_precedes_history_update() {
    let mut p = base();
    rows(&mut p, json!([["typeDecl", [256]]]));
    p["approvals"] = json!([[258, 256, "report", "decision"]]);
    assert_eq!(parse(&p), Err(Error::BadSource));
    p["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!(["decision", "b2s="]));
    let bytes = serde_json::to_vec(&p).unwrap();
    let mut history = History::default();
    assert_eq!(
        history.accept_verified(&bytes, &Reviewer(false)),
        Err(Error::BadSource)
    );
    assert_eq!(history.head(), None);
    history.accept_verified(&bytes, &Reviewer(true)).unwrap();
    p["approvals"][0][3] = json!("report");
    assert_eq!(parse(&p), Err(Error::BadSource));
}

#[test]
fn all_signatures_and_unique_keys() {
    let mut p = base();
    let mut facts = Vec::new();
    for line in SIGNATURES.lines() {
        let (name, args) = line.split_once('(').unwrap();
        let mut args = vec![256u64; args.split(',').count()];
        match name {
            "weights" => args[1..].copy_from_slice(&[1, 1, 1, 2]),
            "byteSize" => args[1] = 3,
            "feature" => args[1] = 1,
            "finished" | "rejected" => args[1] = 257,
            "failedTask" => args[1] = 258,
            _ => {}
        }
        facts.push(json!([name, args]));
    }
    rows(&mut p, Value::Array(facts));
    let pkg = parse(&p).unwrap();
    assert_eq!(pkg.rows.len(), 162);
    assert_eq!(pkg.rows.iter().map(|r| r.1.len()).sum::<usize>(), 425);
    assert_eq!(KEYED.len(), 12);
    for keyed in KEYED {
        let mut facts = pkg.rows.clone();
        let mut duplicate = facts.iter().find(|r| r.0 == keyed).unwrap().clone();
        duplicate.1[1] = Nat::from(258);
        facts.push(duplicate);
        assert_eq!(
            validate_base(&pkg.ids, &facts),
            Err(Error::InvalidBase),
            "{keyed}"
        );
    }
}

#[test]
fn task_state_and_candidate_exclusion() {
    let mut p = base();
    for (a, b) in [
        ("failedTask", "finished"),
        ("failedTask", "pending"),
        ("finished", "pending"),
    ] {
        rows(&mut p, json!([[a, [256, 257]], [b, [256, 257]]]));
        assert_eq!(parse(&p), Err(Error::InvalidBase));
    }
    rows(
        &mut p,
        json!([["published", [256, 257]], ["rejected", [256, 257]]]),
    );
    assert_eq!(parse(&p), Err(Error::BadPackage));
    rows(
        &mut p,
        json!([["published", [256, 257]], ["rejected", [258, 257]]]),
    );
    parse(&p).unwrap();
}

#[test]
fn r77_uses_active_domain_in_lean_projection() {
    let mut ids = vec![Nat::from(0), Nat::from(1)];
    let row = |name: &str, args: &[u64]| {
        (
            name.to_owned(),
            args.iter().copied().map(Nat::from).collect::<Vec<_>>(),
        )
    };
    let facts = vec![
        row("pending", &[0, 1]),
        row("finished", &[0, 1]),
        row("candidateItem", &[1, 0, 0]),
        row("published", &[0, 0]),
    ];
    validate_base(&ids, &facts).unwrap();
    ids.push(Nat::from(3));
    assert_eq!(validate_base(&ids, &facts), Err(Error::InvalidBase));
}

#[test]
fn later_allocations_can_sort_before_existing_keys() {
    let mut history = History::default();
    accept(&mut history, &base()).unwrap();
    let mut next = base();
    next["release"] = json!("r2");
    next["parent"] = json!("r1");
    next["ids"] = json!([0, 1, 2, 3, 4, 256, 257, 258, 259]);
    next["dictionary"]
        .as_array_mut()
        .unwrap()
        .push(json!([259, "artifact", r#"["a","b","c"]"#]));
    accept(&mut history, &next).unwrap();
    assert_eq!(history.allocations()[1].added[0].0, Nat::from(259));
}

#[test]
fn fixed_weights_and_time_sentinel() {
    let mut p = base();
    rows(&mut p, json!([["weights", [256, 1, 1, 1, 3]]]));
    assert_eq!(parse(&p), Err(Error::BadPackage));
    rows(
        &mut p,
        json!([["feature", [256, 1, 257]], ["feature", [256, 1, 258]]]),
    );
    assert_eq!(parse(&p), Err(Error::BadPackage));
    p["ids"] = json!([0, 1, 2, 3, 4, 256, 257, 258, u64::MAX]);
    rows(
        &mut p,
        json!([["envelope", [256, 0, u64::MAX, 0, u64::MAX]]]),
    );
    parse(&p).unwrap();
    rows(&mut p, json!([["asOf", [256, 0, u64::MAX]]]));
    assert_eq!(parse(&p), Err(Error::BadPackage));
}

#[test]
fn candidate_membership_has_a_single_source_task() {
    let mut p = base();
    for task in [257, 258] {
        rows(
            &mut p,
            json!([
                ["candidateAt", [256, 257, 256, 258]],
                ["candidateItem", [258, 258, 256]],
                ["taskInput", [task, 257]]
            ]),
        );
        assert_eq!(parse(&p).is_ok(), task == 258);
    }
}

#[test]
fn failed_review_does_not_consume_release_or_identity() {
    let mut h = History::default();
    accept(&mut h, &base()).unwrap();
    let old = h.allocations().to_vec();
    let mut pending = base();
    pending["release"] = json!("r2");
    pending["parent"] = json!("r1");
    for (id, kind) in [
        (259, "claim"),
        (260, "fragment"),
        (261, "item"),
        (262, "snap"),
        (263, "task"),
    ] {
        pending["ids"].as_array_mut().unwrap().push(json!(id));
        pending["dictionary"].as_array_mut().unwrap().push(json!([
            id,
            kind,
            identity_key(&[kind, "v2", "local"])
        ]));
    }
    rows(
        &mut pending,
        json!([
            ["candidateAt", [262, 260, 259, 261]],
            ["candidateItem", [258, 261, 259]],
            ["taskInput", [258, 260]]
        ]),
    );
    pending["sources"].as_array_mut().unwrap().push(json!([
        ["candidateAt", [262, 260, 259, 261]],
        256,
        0,
        3,
        "review/1"
    ]));
    for conflict in [false, true] {
        let mut bad = pending.clone();
        if conflict {
            for (i, name) in [(2, "published"), (3, "rejected")] {
                let row = json!([name, [262, 261]]);
                bad["rows"].as_array_mut().unwrap().insert(i, row.clone());
                bad["sources"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!([row, "report", 0, 2, "review/1"]));
            }
        } else {
            bad["rows"][2][1][0] = json!(263);
            bad["sources"][2][0] = bad["rows"][2].clone();
        }
        assert_eq!(accept(&mut h, &bad), Err(Error::BadPackage));
        assert_eq!(h.head(), Some("r1"));
        assert_eq!(h.allocations(), old);
    }
    let valid = accept(&mut h, &pending).unwrap();
    assert_eq!(valid.sources.len(), 4);
    assert_eq!(h.head(), Some("r2"));
    assert_eq!(h.allocations()[1].added, valid.dictionary[3..]);
}

#[test]
fn decoded_replay_rejects_invalid_wire_values_before_recording() {
    let mut p = base();
    rows(&mut p, json!([["byteSize", [256, 3]]]));
    let package = parse(&p).unwrap();
    let mut history = History::default();
    let mut bad = package.clone();
    bad.objects[1].0 = triai_core::package::ObjectId::Name(String::new());
    assert_eq!(history.accept_decoded(&bad), Err(Error::BadPackage));
    let mut bad = package.clone();
    bad.sources.clear();
    assert_eq!(history.accept_decoded(&bad), Err(Error::BadSource));
    assert!(history.head().is_none());
    history.accept_decoded(&package).unwrap();
    let mut child = package;
    child.parent = Some("r1".into());
    child.release = "r2".into();
    child.objects[0].1[0] ^= 1;
    assert_eq!(history.accept_decoded(&child), Err(Error::BadSource));
    assert_eq!(history.head(), Some("r1"));
}
