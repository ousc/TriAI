//! Construct symbolic parser observations without the grammar bundle. The
//! ranges here come directly from the source text, not the production parser.
use super::*;
use sha2::{Digest, Sha256};
use Value::{Id, Scalar};

const APP: &str = "import { meter2 } from 'api';\nexport function readMeter_1(): number { return meter2(); }\n";
const LIB: &str = "\nexport function meter2(): number { return 19; }\n";

fn tag(slot: Option<&str>, path: &[u8]) -> String {
    serde_json::to_string(&(slot, path)).unwrap()
}

fn spans() -> Spans {
    let imported = APP.find("meter2").unwrap();
    let owner = APP.find("readMeter_1").unwrap();
    let reference = APP.rfind("meter2").unwrap();
    let declaration = LIB.find("meter2").unwrap();
    Spans {
        import: 0..APP.find(';').unwrap(),
        imported: imported..imported + "meter2".len(),
        owner: owner..owner + "readMeter_1".len(),
        reference: reference..reference + "meter2".len(),
        call: reference..reference + "meter2()".len(),
        declaration: declaration..declaration + "meter2".len(),
        export_start: LIB.find("export").unwrap(),
    }
}

fn capture(text: &str) -> Capture {
    let digest = format!("{:x}", Sha256::digest(text.as_bytes()));
    Capture {
        object: ("blob".into(), identity_key(&[digest])),
        bytes: text.as_bytes().to_vec(),
        producer: "triai-syntax".into(),
        version: "d".repeat(64),
        facts: vec![],
    }
}

fn file(tag: &str, capture: &Capture) -> Key {
    ("file".into(), identity_key(&[tag, &capture.object.1]))
}

fn range(capture: &mut Capture, tag: &str, role: &str, span: Range<usize>) -> Key {
    let local = identity_key(&["1", &span.start.to_string(), &span.end.to_string(), role, "0"]);
    let occurrence: Key = ("occurrence".into(), identity_key(&[tag, &capture.object.1, &local]));
    let owner = file(tag, capture);
    capture.facts.push(Fact {
        name: "rangeAt".into(),
        values: vec![Id(occurrence.clone()), Id(owner), Scalar(Nat::from(span.start as u64)),
                     Scalar(Nat::from(span.end as u64))],
        span,
    });
    occurrence
}

// Override the reference everywhere, including its identity and calleeName,
// to model a consistently re-keyed but semantically wrong observation.
fn observations(reference: Range<usize>) -> (Capture, Capture, Anchors) {
    let mut app = capture(APP);
    let mut lib = capture(LIB);
    let root = tag(None, b"main.ets");
    let api = tag(Some("api"), b"api.ets");
    let s = spans();
    let owner = range(&mut app, &root, "decl", s.owner);
    let site = range(&mut app, &root, "call", s.call.clone());
    let name = range(&mut app, &root, "ref", reference.clone());
    let declaration = range(&mut lib, &api, "decl", s.declaration);
    app.facts.push(Fact {
        name: "calleeName".into(), values: vec![Id(site.clone()), Id(name.clone())], span: reference,
    });
    app.facts.push(Fact {
        name: "tokenRole".into(), values: vec![Id(site.clone()), Scalar(3.into())], span: s.call,
    });
    let expected = Anchors {
        owner, site, reference: name, declaration, app_file: file(&root, &app), lib_file: file(&api, &lib),
    };
    (app, lib, expected)
}

fn pair<'a>(app: &'a Capture, lib: &'a Capture) -> Pair<'a> {
    Pair {
        app, lib, app_tag: tag(None, b"main.ets"), lib_tag: tag(Some("api"), b"api.ets"),
        target: ("target".into(), identity_key(&["e".repeat(64)])), spans: spans(),
    }
}

fn check_row(rows: &Capture, name: &str, values: &[Value], span: Range<usize>) {
    let mut found = rows.facts.iter().filter(|f| f.name == name);
    let row = found.next().unwrap_or_else(|| panic!("missing {name}"));
    assert!(found.next().is_none(), "duplicate {name}");
    assert_eq!(row.span, span, "{name}");
    assert_eq!(row.values.len(), values.len(), "{name}");
    for (actual, expected) in row.values.iter().zip(values) {
        match (actual, expected) {
            (Id(a), Id(b)) => assert_eq!(a, b, "{name}"),
            (Scalar(a), Scalar(b)) => assert_eq!(a, b, "{name}"),
            _ => panic!("wrong value kind in {name}"),
        }
    }
}

#[test]
fn one_directed_link_preserves_both_files_and_precise_byte_witnesses() {
    let (mut app, lib, expected) = observations(spans().reference);
    app.facts.reverse(); // Grammar output order carries no identity.
    let pair = pair(&app, &lib);
    let actual = anchors::checked(&pair).expect("complete syntax observations");
    assert_eq!(actual.owner, expected.owner);
    assert_eq!(actual.site, expected.site);
    assert_eq!(actual.reference, expected.reference);
    assert_eq!(actual.declaration, expected.declaration);
    assert_eq!(actual.app_file, expected.app_file);
    assert_eq!(actual.lib_file, expected.lib_file);
    let [root, api] = semantics::derive(&pair, &actual);
    for (rows, origin) in [(&root, &app), (&api, &lib)] {
        assert_eq!(rows.producer, SEM);
        assert_eq!(rows.version, VERSION);
        assert_eq!(rows.bytes, origin.bytes);
        assert_eq!(rows.object, origin.object);
        assert_eq!(rows.facts.len(), 5);
    }
    let scope = |file: &Key| -> Key {
        ("scope".into(), identity_key(&[&pair.target.1, &file.1]))
    };
    let outer = scope(&expected.app_file);
    let nested = scope(&expected.lib_file);
    assert_ne!(outer, nested);
    let spelling: Key = ("name".into(), identity_key(&["meter2"]));
    let namespace: Key = ("namespace".into(), identity_key(&["value"]));
    let s = spans();
    check_row(&root, "scopeFile", &[Id(outer.clone()), Id(expected.app_file)], 0..APP.len());
    check_row(&api, "scopeFile", &[Id(nested.clone()), Id(expected.lib_file)], 0..LIB.len());
    check_row(&root, "scopeLink", &[Id(outer.clone()), Scalar(1.into()), Id(nested.clone())], s.import);
    check_row(&root, "lexical", &[Id(expected.reference.clone()), Id(outer), Scalar(1.into())],
              s.reference.clone());
    check_row(&root, "spelling", &[Id(expected.reference), Id(spelling.clone()), Id(namespace.clone())],
              s.reference);
    check_row(&root, "enclosing", &[Id(expected.site), Id(expected.owner)], s.owner.start..s.call.end);
    check_row(&api, "lexical", &[Id(expected.declaration.clone()), Id(nested), Scalar(0.into())],
              s.declaration.clone());
    check_row(&api, "spelling", &[Id(expected.declaration.clone()), Id(spelling), Id(namespace)],
              s.declaration.clone());
    check_row(&api, "exported", &[Id(expected.declaration.clone())], s.export_start..s.declaration.end);
    check_row(&api, "staticMethod", &[Id(expected.declaration)], s.declaration);
}

#[test]
fn every_observation_is_required_unique_and_bound_to_its_original_span() {
    for dependency in [false, true] {
        let (mut app, mut lib, _) = observations(spans().reference);
        let count = if dependency { lib.facts.len() } else { app.facts.len() };
        for i in 0..count {
            let mut edit = |change: fn(&mut Vec<Fact>, usize)| {
                let rows = if dependency { &mut lib.facts } else { &mut app.facts };
                let saved = rows.clone();
                change(rows, i);
                assert!(anchors::checked(&pair(&app, &lib)).is_none(), "accepted changed row {i}");
                if dependency { lib.facts = saved; } else { app.facts = saved; }
            };
            edit(|rows, i| { rows.remove(i); });
            edit(|rows, i| rows.push(rows[i].clone()));
            if !dependency {
                edit(|rows, i| rows[i] = rows[(i + 1) % rows.len()].clone());
            }
            edit(|rows, i| rows[i].span.end += 1);
            edit(|rows, i| rows[i].values.swap(0, 1));
            edit(|rows, i| { rows[i].values.pop(); });
        }
    }
}

#[test]
fn imported_spelling_or_expression_range_cannot_replace_the_actual_reference() {
    for wrong in [spans().imported, spans().call] {
        let (app, lib, _) = observations(wrong);
        assert!(anchors::checked(&pair(&app, &lib)).is_none());
    }
    let (mut app, lib, expected) = observations(spans().reference);
    let mut forged = pair(&app, &lib);
    forged.spans.imported = forged.spans.reference.clone();
    assert!(anchors::checked(&forged).is_none());
    app.facts[3].values[1] = Id(expected.declaration);
    assert!(anchors::checked(&pair(&app, &lib)).is_none());
    app.facts[3].values[1] = Id(expected.reference);
    app.facts[4].values[1] = Scalar(1.into());
    assert!(anchors::checked(&pair(&app, &lib)).is_none());
    app.facts[4].values[1] = Scalar(3.into());
    app.facts[4].name = "calleeName".into();
    assert!(anchors::checked(&pair(&app, &lib)).is_none());
}

#[test]
fn identical_files_do_not_share_scopes_across_targets() {
    let (app, lib, _) = observations(spans().reference);
    let mut pair = pair(&app, &lib);
    let anchors = anchors::checked(&pair).unwrap();
    let first = semantics::derive(&pair, &anchors);
    pair.target = ("target".into(), identity_key(&["f".repeat(64)]));
    let second = semantics::derive(&pair, &anchors);
    fn scopes(rows: &[Capture; 2]) -> Vec<Key> {
        rows.iter().map(|capture| {
            let row = capture.facts.iter().find(|r| r.name == "scopeFile").unwrap();
            let Id(scope) = &row.values[0] else { panic!("non-symbolic scope") };
            scope.clone()
        }).collect()
    }
    let old = scopes(&first);
    let current = scopes(&second);
    assert!(current.iter().all(|scope| !old.contains(scope)));
    check_row(&second[0], "scopeLink",
              &[Id(current[0].clone()), Scalar(1.into()), Id(current[1].clone())], pair.spans.import);
}

#[test]
fn swapped_files_slots_or_foreign_parser_runs_do_not_join() {
    let (mut app, mut lib, _) = observations(spans().reference);
    assert!(anchors::checked(&pair(&lib, &app)).is_none());
    let mut switched = pair(&app, &lib);
    std::mem::swap(&mut switched.app_tag, &mut switched.lib_tag);
    assert!(anchors::checked(&switched).is_none());
    lib.version = "f".repeat(64);
    assert!(anchors::checked(&pair(&app, &lib)).is_none());
    lib.version = app.version.clone();
    app.producer = SEM.into();
    assert!(anchors::checked(&pair(&app, &lib)).is_none());
    app.producer = "triai-syntax".into();
    lib.bytes.push(b'\n');
    assert!(anchors::checked(&pair(&app, &lib)).is_none());
}
