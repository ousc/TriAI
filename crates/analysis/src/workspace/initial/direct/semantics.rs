//! Semantic witnesses for one checked named import. The syntax producer
//! owns occurrence ranges and call tokens. Only the coverage producer may
//! close the lookup after both files and the inventory have been checked.
use super::*;
use Value::{Id, Scalar};

fn scope(target: &Key, file: &Key) -> Key {
    ("scope".into(), identity_key(&[&target.1, &file.1]))
}

fn fact(name: &str, values: Vec<Value>, span: Range<usize>) -> Fact {
    Fact {
        name: name.into(),
        values,
        span,
    }
}

fn spelling(source: &Capture, position: &Key, span: Range<usize>) -> Fact {
    // parse established ASCII identifiers in these exact source buffers.
    // Read each side independently so both witnesses have their own origin.
    let token = std::str::from_utf8(&source.bytes[span.clone()])
        .expect("checked ArkTS identifier");
    let name = ("name".into(), identity_key(&[token]));
    let namespace = ("namespace".into(), identity_key(&["value"]));
    fact("spelling", vec![Id(position.clone()), Id(name), Id(namespace)], span)
}

fn capture(source: &Capture, facts: Vec<Fact>) -> Capture {
    Capture {
        object: source.object.clone(),
        bytes: source.bytes.clone(),
        producer: SEM.into(),
        version: VERSION.into(),
        facts,
    }
}

pub(super) fn derive(pair: &Pair<'_>, a: &Anchors) -> [Capture; 2] {
    let spans = &pair.spans;
    let app = scope(&pair.target, &a.app_file);
    let lib = scope(&pair.target, &a.lib_file);
    let caller = vec![
        fact(
            "scopeFile",
            vec![Id(app.clone()), Id(a.app_file.clone())],
            0..pair.app.bytes.len(),
        ),
        // The import opens only the caller's lookup into the dependency.
        fact(
            "scopeLink",
            vec![Id(app.clone()), Scalar(1.into()), Id(lib.clone())],
            spans.import.clone(),
        ),
        fact(
            "lexical",
            vec![Id(a.reference.clone()), Id(app), Scalar(1.into())],
            spans.reference.clone(),
        ),
        spelling(pair.app, &a.reference, spans.reference.clone()),
        fact(
            "enclosing",
            vec![Id(a.site.clone()), Id(a.owner.clone())],
            spans.owner.start..spans.call.end,
        ),
    ];
    let dependency = vec![
        fact(
            "scopeFile",
            vec![Id(lib.clone()), Id(a.lib_file.clone())],
            0..pair.lib.bytes.len(),
        ),
        fact(
            "lexical",
            vec![Id(a.declaration.clone()), Id(lib), Scalar(0.into())],
            spans.declaration.clone(),
        ),
        spelling(pair.lib, &a.declaration, spans.declaration.clone()),
        fact(
            "exported",
            vec![Id(a.declaration.clone())],
            spans.export_start..spans.declaration.end,
        ),
        fact(
            "staticMethod",
            vec![Id(a.declaration.clone())],
            spans.declaration.clone(),
        ),
    ];
    [capture(pair.app, caller), capture(pair.lib, dependency)]
}
