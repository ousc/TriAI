//! Run with --features text --test offline -- --ignored --nocapture.
//! TRIAI_TINY_DIR is the fresh export of deterministic_onnx_and_wordlevel_assets.
//! Only the separately pinned worker and ONNX Runtime are executable inputs.
#![cfg(all(feature = "text", target_os = "linux", target_arch = "x86_64"))]

use sha2::{Digest, Sha256};
use std::{env, fs, path::{Path, PathBuf}, time::Duration};
use triai_core::{
    package::{Nat, ObjectId, Package, identity_key},
    plan::Plan,
    query::BoundQuery,
    search::{Coverage, Error, Mode, Request, Scope, Source, TextConfig, VectorConfig},
};
use triai_search_lance::{
    catalog::{Catalog, Key},
    chunks::{Corpus, Kind, Span},
    embedding::preflight,
    text::{TOKENIZER, Text},
    vector::{LocalEncoder, LocalSession, Result},
};

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn installation(root: &Path) -> Result<String> {
    let fixture = PathBuf::from(env::var("TRIAI_TINY_DIR")?);
    let mut fields = vec![r#""model":"triai-fixture-wordlevel-onnx-1","license_id":"Apache-2.0","dimensions":2"#.to_owned()];
    for (role, name, pin) in [
        ("license", "LICENSE", None),
        ("weights", "model.onnx", None),
        ("tokenizer", "tokenizer.json", None),
        ("runtime", "libonnxruntime.so", Some("TRIAI_ORT_LIBRARY")),
        ("launcher", "worker", Some("TRIAI_FASTEMBED_WORKER")),
    ] {
        let source = match pin {
            Some(var) => PathBuf::from(env::var(var)?),
            None => fixture.join(name),
        };
        assert!(source.is_absolute() && source.is_file());
        let dest = root.join(name);
        fs::copy(source, &dest)?;
        let hash = digest(&fs::read(dest)?);
        if let Some(var) = pin {
            assert_eq!(hash, env::var(format!("{var}_SHA256"))?, "unapproved {role}");
        }
        // All field names and basenames are literals. Only computed hex
        // digests enter the manifest, never environment-provided JSON.
        fields.push(format!(r#""{role}":{{"file":"{name}","sha256":"{hash}"}}"#));
    }
    let manifest = format!("{{{}}}", fields.join(","));
    fs::write(root.join("installation.json"), &manifest)?;
    Ok(manifest)
}

fn release(id: &str, symbol: &str, document: &str) -> (Package, Corpus) {
    let code = ObjectId::Name("unit.cj".into());
    let docs = ObjectId::Name("contract.md".into());
    let row = ("treeOf".into(), vec![256.into(), 257.into()]);
    let package = Package {
        schema: "triai/1".into(), release: id.into(), parent: None,
        ids: (0..=4).chain(256..=257).map(Nat::from).collect(),
        dictionary: vec![
            (256.into(), "revision".into(), identity_key(&[id])),
            (257.into(), "tree".into(), identity_key(&[id])),
        ],
        rows: vec![row.clone()],
        objects: vec![
            (code.clone(), format!("func {symbol}() {{}}\n").into_bytes()),
            (docs.clone(), document.as_bytes().to_vec()),
            (ObjectId::Name("private".into()), b"secret".to_vec()),
        ],
        sources: vec![(row, code.clone(), 0.into(), 4.into(), "capture".into())],
        approvals: vec![],
    };
    let scope = Scope {
        workspace: "w".into(), release: id.into(), rules: "triai/1".into(),
        build: "local".into(), manifest: digest(format!("{id}\0{symbol}\0{document}").as_bytes()),
    };
    let corpus = Corpus::build(&scope, &package, "utf8", 256, [
        Span { entity: 256.into(), kind: Kind::Symbol, object: code, lo: 5, hi: 5 + symbol.len() },
        Span { entity: 257.into(), kind: Kind::Document, object: docs, lo: 0, hi: document.len() },
    ]).unwrap();
    (package, corpus)
}

#[tokio::test]
#[ignore = "requires exported tiny ONNX fixture, approved CPU runtime and isolated fastembed worker"]
async fn isolated_model_ranks_two_releases_and_survives_partition_loss() -> Result<()> {
    let model = tempfile::tempdir()?;
    let manifest = installation(model.path())?;
    let bytes = manifest.as_bytes();
    let pin = digest(bytes);
    let spec = preflight(model.path(), bytes, &pin)?;
    let (_, a) = release("a", "API", "配置文件中的版本约束");
    let (package, b) = release("b", "配置文件中的版本约束", "API");
    let text = TextConfig {
        tokenizer: TOKENIZER.into(), chunker: a.chunker().into(), generation: "one".into(),
    };
    let vector = VectorConfig {
        model: format!("{}@{}", spec.model, spec.weights.sha256),
        tokenizer: spec.tokenizer.sha256, dimensions: spec.dimensions,
        chunker: a.chunker().into(), distance: "cosine".into(), generation: "one".into(),
    };
    let encoder = LocalEncoder::open(model.path(), bytes, &pin, Duration::from_secs(120), &vector)?;
    let dir = tempfile::tempdir()?;
    {
        let catalog = Catalog::open(dir.path())?;
        for corpus in [&a, &b] {
            drop(Text::build(&catalog, corpus, &text)?);
            drop(encoder.build(&catalog, corpus).await?);
        }
    }
    let catalog = Catalog::open(dir.path())?;
    let old = LocalSession::new(&catalog, &a, &text, &vector, "reader", || true);
    let new = LocalSession::new(&catalog, &b, &text, &vector, "reader", || true);
    let query = Request {
        text: "查询 API 调用链", authorization: "reader", mode: Mode::Vector, window: "rank", limit: 1,
    };
    let (left, right) = tokio::join!(
        old.search(&query, Some(&encoder)), new.search(&query, Some(&encoder))
    );
    let (left, right) = (left.unwrap(), right.unwrap());
    for (window, corpus, order) in [(&left, &a, [256, 257]), (&right, &b, [257, 256])] {
        let result = window.result();
        assert_eq!(result.coverage, Coverage::Complete);
        assert_eq!(result.jobs.len(), 1);
        assert_eq!(&result.jobs[0].scope, corpus.scope());
        assert_eq!(result.jobs[0].source, Source::Vector(vector.clone()));
        assert_eq!(result.candidates.len(), 2);
        for (i, hit) in result.candidates.iter().enumerate() {
            assert_eq!(hit.entity, Nat::from(order[i]));
            assert_eq!(hit.contributions.len(), 1);
            let score = &hit.contributions[0];
            assert_eq!(score.source, Mode::Vector);
            assert_eq!(score.rank, i + 1);
            assert!((score.raw_score - i as f64).abs() < 1e-5);
        }
        println!("release={} ranking={:?}", corpus.scope().release, result.candidates);
    }
    let next = left.page("reader", 0).unwrap().next.unwrap();
    let plan = Plan::embedded().unwrap();
    let bound = BoundQuery::new("b", Some(&package), &plan, 1_000).unwrap();
    let relation = r#"["atom","R03",256,1,257]"#;
    assert_eq!(bound.ask(relation), Ok(true));
    let partition = Key::new(b.scope(), &Source::Vector(vector.clone()))?;
    let path = catalog.lease(&partition)?.unwrap().path().join("fragments.lance");
    for (reason, model) in [("encoder", None), ("partition", Some(&encoder))] {
        if model.is_some() { fs::remove_dir_all(&path)?; }
        assert!(matches!(new.search(&query, model).await, Err(Error::IndexNotReady)));
        let fallback = Request { text: "API", mode: Mode::Hybrid, window: reason, ..query };
        let window = new.search(&fallback, model).await.unwrap();
        let result = window.result();
        assert_eq!(result.coverage, Coverage::Partial);
        assert_eq!(result.unavailable, [Mode::Vector]);
        assert_eq!(result.candidates.len(), 1);
        assert_eq!(result.candidates[0].entity, Nat::from(257));
        let sources: Vec<_> = result.candidates[0].contributions.iter().map(|c| c.source).collect();
        assert_eq!(sources, [Mode::Exact, Mode::Text]);
        assert_eq!(bound.ask(relation), Ok(true));
        println!("release=b absent={reason} vector=IndexNotReady hybrid={sources:?} R03=true");
    }
    assert!(left.page("foreign", next).is_err());
    assert_eq!(left.page("reader", next).unwrap().items[0].entity, Nat::from(257));
    assert_eq!(old.search(&query, Some(&encoder)).await.unwrap().result(), left.result());
    assert!(!fs::read_to_string("/proc/self/maps")?.contains("libonnxruntime"));
    println!("manifest={pin} model={} tokenizer={} old_reader_continues=true", vector.model, vector.tokenizer);
    Ok(())
}
