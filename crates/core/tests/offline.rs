//! Synthetic metadata and provider rankings only. No live index or model.
use triai_core::search::{
    Batch, Coverage, Error, Index, Mode, Plan, Scope, Source, TextConfig, VectorConfig,
};

fn scope() -> Scope {
    Scope {
        workspace: "ws".into(),
        release: "P18".into(),
        rules: "rules".into(),
        build: "linux".into(),
        manifest: "partition-digest".into(),
    }
}

fn text() -> TextConfig {
    TextConfig {
        tokenizer: "words/1".into(),
        chunker: "chunks/1".into(),
        generation: "T1".into(),
    }
}

fn vector() -> VectorConfig {
    VectorConfig {
        model: "weight-digest".into(),
        tokenizer: "tokens/2".into(),
        chunker: "chunks/1".into(),
        dimensions: 512,
        distance: "cosine".into(),
        generation: "V1".into(),
    }
}

fn pin(mode: Mode, t: Index<TextConfig>, v: Index<VectorConfig>) -> Result<Plan, Error> {
    Plan::pin(&scope(), "request", mode, (&text(), &t), (&vector(), &v))
}

fn hybrid() -> Plan {
    pin(
        Mode::Hybrid,
        Index::Ready(scope(), text()),
        Index::Ready(scope(), vector()),
    )
    .unwrap()
}

fn replies(plan: &Plan) -> Vec<Batch> {
    plan.jobs()
        .iter()
        .map(|job| Batch {
            job: job.clone(),
            coverage: Coverage::Complete,
            ranked: Vec::new(),
        })
        .collect()
}

#[test]
fn exact_survives_missing_or_unfinished_indexes() {
    for v in [Index::Missing, Index::Building] {
        let error = pin(Mode::Vector, Index::Missing, v.clone()).unwrap_err();
        assert_eq!(error.code(), "INDEX_NOT_READY");
        let plan = pin(Mode::Exact, Index::Missing, v.clone()).unwrap();
        assert_eq!(plan.jobs()[0].source, Source::Exact);
        let batches = replies(&plan);
        let exact = plan.merge(batches).unwrap();
        assert_eq!(exact.coverage, Coverage::Complete);
        assert!(exact.unavailable.is_empty());
        let plan = pin(Mode::Hybrid, Index::Missing, v).unwrap();
        let batches = replies(&plan);
        let result = plan.merge(batches).unwrap();
        assert_eq!(result.unavailable, [Mode::Text, Mode::Vector]);
        assert_eq!(result.coverage, Coverage::Partial);
    }
}

#[test]
fn version_scope_and_manifest_must_match_for_both_indexes() {
    for wrong in [
        Scope {
            workspace: "ws2".into(),
            ..scope()
        },
        Scope {
            release: "P17".into(),
            ..scope()
        },
        Scope {
            rules: "rules2".into(),
            ..scope()
        },
        Scope {
            build: "mac".into(),
            ..scope()
        },
        Scope {
            manifest: "incomplete".into(),
            ..scope()
        },
    ] {
        let t = Index::Ready(wrong.clone(), text());
        let v = Index::Ready(wrong, vector());
        for mode in [Mode::Text, Mode::Vector] {
            assert_eq!(
                pin(mode, t.clone(), v.clone()).unwrap_err(),
                Error::IndexNotReady
            );
        }
        let plan = pin(Mode::Hybrid, Index::Ready(scope(), text()), v).unwrap();
        let batches = replies(&plan);
        let result = plan.merge(batches).unwrap();
        assert_eq!(result.unavailable, [Mode::Vector]);
        assert_eq!(result.jobs.len(), 2);
        assert_eq!(result.jobs[1].source, Source::Text(text()));
    }
}

#[test]
fn reject_incompatible_embeddings_and_stale_tokenizers_independently() {
    for v in [
        VectorConfig {
            model: "new".into(),
            ..vector()
        },
        VectorConfig {
            tokenizer: "old".into(),
            ..vector()
        },
        VectorConfig {
            chunker: "old".into(),
            ..vector()
        },
        VectorConfig {
            dimensions: 768,
            ..vector()
        },
        VectorConfig {
            distance: "euclidean".into(),
            ..vector()
        },
        VectorConfig {
            generation: "V2".into(),
            ..vector()
        },
    ] {
        assert_eq!(
            pin(Mode::Vector, Index::Missing, Index::Ready(scope(), v)).unwrap_err(),
            Error::IndexNotReady
        );
    }
    let bad = VectorConfig {
        dimensions: 0,
        ..vector()
    };
    assert_eq!(
        Plan::pin(
            &scope(),
            "q",
            Mode::Vector,
            (&text(), &Index::Missing),
            (&bad, &Index::Ready(scope(), bad.clone()))
        )
        .unwrap_err(),
        Error::IndexNotReady
    );
    for t in [
        TextConfig {
            tokenizer: "old".into(),
            ..text()
        },
        TextConfig {
            chunker: "old".into(),
            ..text()
        },
        TextConfig {
            generation: "T2".into(),
            ..text()
        },
    ] {
        let plan = pin(
            Mode::Hybrid,
            Index::Ready(scope(), t),
            Index::Ready(scope(), vector()),
        )
        .unwrap();
        let mut batches = replies(&plan);
        batches[1].coverage = Coverage::Unknown;
        let result = plan.merge(batches).unwrap();
        assert_eq!(result.unavailable, [Mode::Text]);
        assert_eq!(result.jobs[1].source, Source::Vector(vector()));
        assert_eq!(result.coverage, Coverage::Unknown);
    }
}

#[test]
fn no_cross_request_or_late_index_substitution() {
    let mut inputs = replies(&hybrid());
    inputs[0].job.request = "other query".into();
    assert_eq!(hybrid().merge(inputs), Err(Error::WrongBatch));
    let mut inputs = replies(&hybrid());
    inputs[2].job.scope.release = "P17".into();
    assert_eq!(hybrid().merge(inputs), Err(Error::WrongBatch));
    let mut inputs = replies(&hybrid());
    inputs[2].job.source = Source::Vector(VectorConfig {
        generation: "V2".into(),
        ..vector()
    });
    assert_eq!(hybrid().merge(inputs), Err(Error::WrongBatch));
    let mut inputs = replies(&hybrid());
    inputs[1].job = inputs[0].job.clone();
    assert_eq!(hybrid().merge(inputs), Err(Error::WrongBatch));
    assert_eq!(hybrid().merge(vec![]), Err(Error::WrongBatch));
}

#[test]
fn order_is_deterministic_and_raw_scores_are_retained() {
    let mut inputs = replies(&hybrid());
    inputs[0].ranked = vec![(7.into(), 1.0)];
    inputs[1].ranked = vec![(10.into(), 900.0), (7.into(), 2.4)];
    inputs[2].ranked = vec![(2.into(), 0.01), (7.into(), 0.84)];
    inputs.reverse();
    let result = hybrid().merge(inputs).unwrap();
    let ids: Vec<_> = result
        .candidates
        .iter()
        .map(|c| c.entity.to_string())
        .collect();
    assert_eq!(ids, ["7", "2", "10"]);
    let c = &result.candidates[0];
    assert_eq!(c.contributions.len(), 3);
    assert_eq!(c.contributions[2].source, Mode::Vector);
    assert_eq!(c.contributions[2].rank, 2);
    assert_eq!(c.contributions[2].raw_score, 0.84);
    assert_eq!(result.coverage, Coverage::Complete);
}

#[test]
fn reject_nonfinite_or_duplicate_hits_in_a_channel() {
    for scores in [vec![f64::NAN], vec![f64::INFINITY], vec![1.0, 2.0]] {
        let mut inputs = replies(&hybrid());
        inputs[2].ranked = scores.into_iter().map(|x| (1.into(), x)).collect();
        assert_eq!(hybrid().merge(inputs), Err(Error::InvalidHit));
    }
}

#[test]
fn server_grant_request_window_and_channel_generation_are_bound() {
    use triai_core::search::Request;
    let base = Request {
        text: "调用",
        mode: Mode::Hybrid,
        authorization: "user-a/4",
        window: "window1",
        limit: 25,
    };
    let make = |r: &Request<'_>, cfg: &VectorConfig| {
        r.plan(
            &scope(),
            (&text(), &Index::Ready(scope(), text())),
            (cfg, &Index::Ready(scope(), cfg.clone())),
        )
    };
    let original = make(&base, &vector()).unwrap();
    for request in [
        Request {
            authorization: "user-a/5",
            ..base
        },
        Request {
            window: "window2",
            ..base
        },
        Request {
            text: "调用点",
            ..base
        },
        Request { limit: 20, ..base },
    ] {
        assert_eq!(
            make(&request, &vector()).unwrap().merge(replies(&original)),
            Err(Error::WrongBatch)
        );
    }
    let rolled = make(
        &base,
        &VectorConfig {
            generation: "V2".into(),
            ..vector()
        },
    )
    .unwrap();
    let mut batches = replies(&rolled);
    batches[0].job = original.jobs()[0].clone();
    assert_eq!(rolled.merge(batches), Err(Error::WrongBatch));
    for bad in [
        Request {
            authorization: "",
            ..base
        },
        Request { text: "", ..base },
        Request { limit: 0, ..base },
        Request { limit: 101, ..base },
    ] {
        assert_eq!(make(&bad, &vector()).unwrap_err().code(), "BAD_QUERY");
    }
}

#[test]
fn exposed_modes_track_agent_contract_and_failure_codes() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../integrations/v1/tools/search.json")).unwrap();
    assert_eq!(
        schema["inputSchema"]["properties"]["mode"]["enum"],
        serde_json::json!(["exact", "text", "vector", "hybrid"])
    );
    assert_eq!(
        schema["outputSchema"]["properties"]["coverage"]["enum"],
        serde_json::json!(["complete", "partial", "unknown"])
    );
    for (mode, expected) in [
        (Mode::Exact, 1),
        (Mode::Text, 1),
        (Mode::Vector, 1),
        (Mode::Hybrid, 3),
    ] {
        let plan = pin(
            mode,
            Index::Ready(scope(), text()),
            Index::Ready(scope(), vector()),
        )
        .unwrap();
        assert_eq!(plan.jobs().len(), expected);
        match pin(mode, Index::Missing, Index::Missing) {
            Ok(fallback) => {
                assert!(matches!(mode, Mode::Exact | Mode::Hybrid));
                assert_eq!(fallback.jobs().len(), 1);
                assert_eq!(fallback.jobs()[0].source, Source::Exact);
            }
            Err(error) => {
                assert!(matches!(mode, Mode::Text | Mode::Vector));
                assert_eq!(error.code(), "INDEX_NOT_READY");
            }
        }
    }
    let ipc: serde_json::Value =
        serde_json::from_str(include_str!("../../daemon/protocol.json")).unwrap();
    let operation = &ipc["operations"]["search"];
    assert_eq!(operation["permission"], "read");
    assert_eq!(operation["required"], schema["inputSchema"]["required"]);
    assert_eq!(operation["output"], schema["outputSchema"]["required"]);
    for error in [
        Error::WrongBatch,
        Error::InvalidHit,
        Error::IndexNotReady,
        Error::InvalidRequest,
    ] {
        assert!(
            ipc["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|code| code == error.code())
        );
    }
}
