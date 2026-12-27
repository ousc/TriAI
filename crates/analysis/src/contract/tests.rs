use super::*;
use triai_core::workspace::{Inputs, Mount, Revision, Selection};
fn lock() -> Snapshot {
    let mount = |repository: &str| Mount {
        repository: repository.into(),
        selection: Selection::Branch("main".into()),
    };
    Inputs {
        workspace: "atlas".into(),
        root: mount("app"),
        dependencies: [("api".into(), mount("library"))].into(),
        configuration: b"debug".to_vec(),
        producer: "workspace/1".into(),
        coverage: b"src".to_vec(),
    }
    .resolve(|m| {
        Some(Revision {
            commit: if m.repository == "app" { "a" } else { "b" }.repeat(40),
            tree: "c".repeat(40),
            parents: vec![],
            changes: BTreeMap::new(),
        })
    })
    .unwrap()
}
struct Adapter(&'static str, usize, usize);
impl Analyzer for Adapter {
    fn analyze(&self, _: &Input<'_>) -> Report {
        Report {
            facts: vec![((self.0.into(), vec![0.into(); self.1]), 0..self.2)],
            diagnostics: vec![Diagnostic {
                span: 0..0,
                message: "syntax only".into(),
            }],
            covered: std::iter::once(0..self.2).collect(),
        }
    }
}
fn fixture(w: &Snapshot) -> Input<'_> {
    Input {
        workspace: w,
        slot: None,
        target: "debug",
        language: Language::Cangjie,
        path: b"src/a.cj",
        bytes: include_bytes!("../../../../fixtures/languages/cangjie/before.cj"),
        producer: "syntax",
        version: "1",
    }
}
#[test]
fn every_catalog_signature_has_an_owner() {
    for name in ARITY.keys() {
        assert!(owner(name).is_some(), "{name}");
    }
    assert_eq!(owner("unknown"), None);
}
#[test]
fn origin_includes_target_revision_language_and_bytes() {
    let w = lock();
    let mut input = fixture(&w);
    let adapter = Adapter("tokenRole", 2, 4);
    let first = input.run(&adapter).unwrap();
    input.target = "release";
    let second = input.run(&adapter).unwrap();
    assert_ne!(first.origin(), second.origin());
    assert_eq!(first.report(), second.report());
    input.slot = Some("api");
    input.language = Language::ArkTs;
    input.path = b"src/a.ets";
    input.bytes = include_bytes!("../../../../fixtures/languages/arkts/before.ets");
    let third = input.run(&adapter).unwrap();
    assert_eq!(third.origin().revision, "b".repeat(40));
    assert_ne!(second.origin().digest, third.origin().digest);
    assert_eq!(third.origin().language, Language::ArkTs);
}
#[test]
fn reject_invalid_adapter_output_and_untrusted_assertions() {
    let w = lock();
    let mut i = fixture(&w);
    for (name, n) in [
        ("judgement", 6),
        ("completeScope", 2),
        ("captured", 2),
        ("published", 2),
        ("treeOf", 2),
    ] {
        assert_eq!(
            i.run(&Adapter(name, n, 0)),
            Err(Error::Unauthorized(name.into()))
        );
    }
    assert_eq!(
        i.run(&Adapter("unknown", 1, 1)),
        Err(Error::UnknownPredicate("unknown".into()))
    );
    assert_eq!(
        i.run(&Adapter("rangeAt", 1, 1)),
        Err(Error::WrongArity("rangeAt".into()))
    );
    assert_eq!(
        i.run(&Adapter("rangeAt", 4, usize::MAX)),
        Err(Error::InvalidSpan)
    );
    i.slot = Some("wrong");
    assert_eq!(i.run(&Adapter("rangeAt", 4, 0)), Err(Error::UnknownSlot));
    i.version = " ";
    assert_eq!(
        i.run(&Adapter("rangeAt", 4, 0)),
        Err(Error::MissingProducer)
    );
}
