//! Production package probes for R49/R50 and R62/R79/R80.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use triai_core::{
    honey::{Honey, explain},
    package::{Error, Nat, ObjectId, Package, Row},
    plan::Plan,
    query::BoundQuery,
};

const BUDGET: usize = 20_000_000;
const ARCHIVE: &str = include_str!("../../../fixtures/reasons/conflict/archive.txt");
const QUOTE: &str = "理由：同一次读取必须固定知识版本。";

fn args(ns: &[u64]) -> Vec<Nat> {
    ns.iter().copied().map(Nat::from).collect()
}

fn fact(name: &str, ns: &[u64]) -> Row {
    (name.into(), args(ns))
}

fn wire(release: &str, mut rows: Vec<Row>, last: u64, archive: &[u8]) -> Value {
    rows.sort();
    let ids = (0..=4).chain(256..=last).collect::<Vec<_>>();
    let dictionary = (256..=last)
        .map(|id| json!([id, "fixture", format!(r#"["fixture","v1","{id}"]"#)]))
        .collect::<Vec<_>>();
    let sources = rows
        .iter()
        .map(|row| {
            let (lo, hi) = if matches!(row.0.as_str(), "directQuote" | "quotedAt") {
                let start = ARCHIVE.find(QUOTE).unwrap();
                (start, start + QUOTE.len())
            } else {
                (0, archive.len())
            };
            json!([row, "archive", lo, hi, "fixture/1"])
        })
        .collect::<Vec<_>>();
    json!({"schema":"triai/1","release":release,"parent":null,"ids":ids,
           "rows": rows,"dictionary":dictionary,"sources":sources,
           "objects":[["archive",STANDARD.encode(archive)]],"approvals":[]})
}

fn parse(value: &Value) -> Result<Package, Error> {
    Package::parse(&serde_json::to_vec(value).unwrap())
}

fn features(vote: bool) -> Value {
    let declarations = include_bytes!("../../../fixtures/change/feature-votes/declarations.json");
    type Declaration = (u64, String, Option<String>, Option<Vec<String>>);
    let entries: Vec<Declaration> = serde_json::from_slice(declarations).unwrap();
    let mut rows = vec![
        fact("baseline", &[256, 257]),
        fact("proposed", &[256, 258]),
        fact("manifestAt", &[257, 257]),
        fact("manifestAt", &[258, 258]),
        fact("weights", &[256, 1, 1, 1, 2]),
        fact("asOf", &[258, 1, 1]),
        fact("envelope", &[265, 0, 2, 0, 2]),
    ];
    if vote {
        rows.push(fact("judgement", &[265, 257, 259, 258, 261, 1]));
    }
    let mut identities = BTreeMap::new();
    for (decl, signature, body, scope) in entries {
        let snapshot = if decl == 259 { 257 } else { 258 };
        let kind = u64::from(decl == 264);
        rows.push(fact("declKind", &[snapshot, decl, kind]));
        let parts = [
            Some(signature.into_bytes()),
            body.map(String::into_bytes),
            scope.map(|names| serde_json::to_vec(&names).unwrap()),
        ];
        for (part, bytes) in parts.into_iter().enumerate() {
            if let Some(bytes) = bytes {
                let next = 266 + identities.len() as u64;
                let content = *identities.entry(bytes).or_insert(next);
                rows.push(fact("feature", &[decl, part as u64, content]));
            }
        }
    }
    wire(
        if vote { "voted" } else { "proposed" },
        rows,
        265 + identities.len() as u64,
        declarations,
    )
}

#[test]
fn tied_candidates_are_not_judgements() {
    let plan = Plan::embedded().unwrap();
    for vote in [false, true] {
        let p = parse(&features(vote)).unwrap();
        let q = BoundQuery::new(&p.release, Some(&p), &plan, BUDGET).unwrap();
        // Same signature/body; overload with same body/scope; missing body but same signature/scope.
        assert_eq!(
            q.select("R50", "[256,259,null]").unwrap(),
            [260, 261, 263].map(|dest| args(&[256, 259, dest]))
        );
        // 262 differs by CRLF and lacks scope, 264 has a distinct declaration kind.
        let expected = if vote {
            vec![args(&[256, 259, 261, 1])]
        } else {
            vec![]
        };
        assert_eq!(q.select("R49", "[256,259,null,1]").unwrap(), expected);
        assert!(q.select("R49", "[256,259,null,0]").unwrap().is_empty());
    }
}

#[test]
fn threshold_and_weights_are_import_invariants() {
    for (slot, replacement) in [(1usize, 2), (2, 0), (3, 2), (4, 1), (4, 3)] {
        let mut changed = features(false);
        let i = changed["rows"]
            .as_array()
            .unwrap()
            .iter()
            .position(|r| r[0] == "weights")
            .unwrap();
        changed["rows"][i][1][slot] = json!(replacement);
        changed["sources"][i][0] = changed["rows"][i].clone();
        assert_eq!(parse(&changed), Err(Error::BadPackage));
    }
}

fn reasons(known: u64) -> Package {
    let rows = vec![
        fact("adopted", &[257, 258]),
        fact("asOf", &[256, 1, known]),
        fact("decisionObject", &[257, 259]),
        fact("directQuote", &[260, 261]),
        fact("docRange", &[262, 0, 2]),
        fact("enabledIn", &[256, 264]),
        fact("envelope", &[263, 0, 3, 0, 3]),
        fact("envelope", &[265, 0, 3, 0, 2]),
        fact("quotedAt", &[263, 260]),
        fact("rangeAtDoc", &[260, 262]),
        fact("reasonStatement", &[263, 257, 258, 261, 1]),
        fact("reasonStatement", &[265, 257, 258, 261, 0]),
        fact("releaseNo", &[256, 1]),
        fact("scopeOf", &[263, 264]),
        fact("scopeOf", &[265, 264]),
        fact("statement", &[263, 257, 1]),
    ];
    parse(&wire(
        &format!("known-{known}"),
        rows,
        265,
        ARCHIVE.as_bytes(),
    ))
    .unwrap()
}

#[test]
fn only_uncontested_reasons_replay_with_their_original_bytes() {
    let plan = Plan::embedded().unwrap();
    let query = args(&[256, 259, 257, 258, 261, 260]);
    for known in [1, 2] {
        let p = reasons(known);
        let q = BoundQuery::new(&p.release, Some(&p), &plan, BUDGET).unwrap();
        let active = known == 2;
        let state = if active { 1 } else { 3 };
        assert_eq!(
            q.select("R79", "[256,257,258,261,null]").unwrap(),
            vec![args(&[256, 257, 258, 261, state])]
        );
        let witnesses = if active {
            vec![args(&[256, 259, 257, 258, 261, 260, 263])]
        } else {
            vec![]
        };
        assert_eq!(
            q.select("R80", "[256,259,257,258,261,260,null]").unwrap(),
            witnesses
        );
        let expected = if active { vec![query.clone()] } else { vec![] };
        assert_eq!(
            q.select("R62", "[256,259,257,258,261,260]").unwrap(),
            expected
        );
        let bytes = explain(&p, "R62", &query, BUDGET)
            .unwrap()
            .encode()
            .unwrap();
        let h = Honey::decode(&bytes).unwrap();
        assert_eq!(h.replay(BUDGET), Ok(active));
        let proof = h.projection();
        assert_eq!(proof.quotes, if active { args(&[263]) } else { vec![] });
        let (_, key, lo, hi, _) = proof
            .sources
            .iter()
            .find(|s| s.0.0 == "directQuote")
            .unwrap();
        assert_eq!(key, &ObjectId::Name("archive".into()));
        let object = &proof.objects.iter().find(|x| &x.0 == key).unwrap().1;
        let raw = STANDARD.decode(object).unwrap();
        assert_eq!(
            &raw[usize::try_from(&lo.0).unwrap()..usize::try_from(&hi.0).unwrap()],
            QUOTE.as_bytes()
        );
    }
}

// Exercise two pinned local ranking descriptors with opposite precomputed
// retrieval outcomes. Neither replay nor fact evaluation may consult rankings.
#[test]
fn changing_the_local_search_index_cannot_rewrite_a_reason() {
    use sha2::{Digest, Sha256};
    use triai_core::search::{
        Batch, Coverage, Index, Mode, Plan as Search, Scope, TextConfig, VectorConfig,
    };
    for known in [1, 2] {
        let p = reasons(known);
        let scope = Scope {
            workspace: "fixture".into(),
            release: p.release.clone(),
            rules: p.schema.clone(),
            build: "offline".into(),
            manifest: format!("{:x}", Sha256::digest(serde_json::to_vec(&p).unwrap())),
        };
        let text = TextConfig {
            tokenizer: "t".into(),
            chunker: "c".into(),
            generation: "g".into(),
        };
        let query = args(&[256, 259, 257, 258, 261, 260]);
        let saved = explain(&p, "R62", &query, BUDGET)
            .unwrap()
            .encode()
            .unwrap();
        let mut observed = Vec::new();
        for (model, top) in [("local-a", 263), ("local-b", 265)] {
            let cfg = VectorConfig {
                model: model.into(),
                tokenizer: "t".into(),
                chunker: "c".into(),
                dimensions: 3,
                distance: "cosine".into(),
                generation: model.into(),
            };
            let plan = Search::pin(
                &scope,
                "decision-257",
                Mode::Vector,
                (&text, &Index::Missing),
                (&cfg, &Index::Ready(scope.clone(), cfg.clone())),
            )
            .unwrap();
            let batch = Batch {
                job: plan.jobs()[0].clone(),
                coverage: Coverage::Complete,
                ranked: vec![(Nat::from(top), 1.0)],
            };
            let result = plan.merge(vec![batch]).unwrap();
            observed.push(result.candidates[0].entity.clone());
            let frozen = Honey::decode(&saved).unwrap();
            assert_eq!(frozen.replay(BUDGET), Ok(known == 2));
            assert_eq!(
                explain(&p, "R62", &query, BUDGET)
                    .unwrap()
                    .encode()
                    .unwrap(),
                saved
            );
        }
        assert_eq!(observed, args(&[263, 265]));
    }
}
