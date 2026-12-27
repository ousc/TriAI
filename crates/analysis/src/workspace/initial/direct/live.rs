//! Pinned native grammar, two real Git repositories and production queries.
use super::*;
use super::super::{Selected, build, build_api_slot};
use crate::git::repository::{Registry, tests::Fixture};
use std::{env, fs, path::PathBuf};
use triai_core::{plan::Plan, query::BoundQuery};

fn commit(repo: &Fixture, repository: &str) -> Selected {
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-qm", "selected sources"]);
    Selected {
        repository: repository.into(),
        branch: "main".into(),
        commit: repo.git(&["rev-parse", "HEAD"]),
    }
}

fn unique<T>(mut values: impl Iterator<Item = T>) -> T {
    let first = values.next().expect("missing witness");
    assert!(values.next().is_none(), "ambiguous witness");
    first
}

// Locate the spelling in the archived bytes, without using the resolver's
// own spans or IDs. The last occurrence skips the import list in the app.
fn anchor(p: &Package, body: &str, token: &str) -> Nat {
    let start = body.rfind(token).unwrap();
    let bounds = (Nat::from(start as u64), Nat::from((start + token.len()) as u64));
    let (object, _) = unique(p.objects.iter().filter(|(_, bytes)| bytes.as_slice() == body.as_bytes()));
    unique(p.sources.iter().filter_map(|((name, row), id, lo, hi, _)| {
        if name != "rangeAt" || id != object || (lo, hi) != (&bounds.0, &bounds.1) {
            return None;
        }
        assert_eq!(&row[2..], &[lo.clone(), hi.clone()]);
        Some(row[0].clone())
    }))
}

fn verify(p: &Package, app: &str, lib: &str, caller: &str, name: &str) {
    let owner = anchor(p, app, caller);
    let reference = anchor(p, app, name);
    let site = anchor(p, app, &format!("{name}()"));
    let declaration = anchor(p, lib, name);
    let target = unique(p.rows.iter().filter(|(n, _)| n == "validTarget").map(|(_, r)| &r[0]));
    let seal = unique(p.rows.iter().filter(|(n, _)| n == "completeScope").map(|(_, r)| r));
    assert_eq!(seal.as_slice(), &[target.clone(), reference.clone()]);
    let plan = Plan::embedded().unwrap();
    let query = BoundQuery::new(&p.release, Some(p), &plan, 2_000_000).unwrap();
    for (relation, from, to) in [
        ("R14", &owner, &site),
        ("R10", &reference, &declaration),
        ("R11", &declaration, &reference),
        ("R18", &site, &declaration),
    ] {
        assert_ne!(from, to);
        let expected = vec![vec![target.clone(), from.clone(), to.clone()]];
        for args in [format!("[{target},{from},null]"), format!("[{target},null,{to}]")] {
            assert_eq!(query.select(relation, &args).unwrap(), expected, "{relation} {args}");
        }
        let reverse = format!(r#"["atom","{relation}",{target},{to},{from}]"#);
        assert!(!query.ask(&reverse).unwrap(), "{reverse}");
    }
    // The same syntax and spelling remain after removing the scope proof.
    // Only the candidate may survive. Check the open endpoint as well.
    let mut unsigned = p.clone();
    unsigned.rows.retain(|row| row.0 != "completeScope");
    unsigned.sources.retain(|source| source.0.0 != "completeScope");
    let unsigned = Package::parse(&serde_json::to_vec(&unsigned).unwrap()).unwrap();
    let open = BoundQuery::new(&p.release, Some(&unsigned), &plan, 2_000_000).unwrap();
    assert_eq!(open.select("R09", &format!("[{target},{reference},null]")).unwrap(),
        vec![vec![target.clone(), reference.clone(), declaration.clone()]]);
    for (relation, id) in [("R10", &reference), ("R11", &declaration), ("R18", &site)] {
        assert!(open.select(relation, &format!("[{target},{id},null]")).unwrap().is_empty());
    }
}

#[test]
#[ignore = "requires a trusted, precompiled dual grammar bundle"]
fn pinned_api_slot_resolves_only_the_closed_pair() {
    let directory = PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").expect("trusted native bundle"));
    let pin = env::var("TRIAI_GRAMMAR_SHA256").expect("manifest SHA-256 from build receipt");
    let tool = Arc::new(Tool::bundle(&directory, &pin).unwrap());
    let app = Fixture::new();
    let lib = Fixture::new();
    for repo in [&app, &lib] {
        repo.git(&["rm", "-qf", "one"]);
    }
    let mut registry = Registry::default();
    registry.grant("app", &app.0).unwrap();
    registry.grant("library", &lib.0).unwrap();
    for (caller, name, value, separator) in [
        ("resolve", "lookup", 42, "; "),
        ("run7", "read_2", 0, "\n\n"),
    ] {
        let body = format!(
            "import {{ {name} }} from 'api'{separator}export function {caller}(): number {{ return {name}(); }}\n"
        );
        let export = format!("export function {name}(): number {{ return {value}; }}\n");
        fs::write(app.0.join("main.ets"), &body).unwrap();
        fs::write(lib.0.join("api.ets"), &export).unwrap();
        let root = commit(&app, "app");
        let dep = commit(&lib, "library");
        let syntax = build(&registry, "w", "first", &root, Some(&dep), tool.clone(), &|| false).unwrap();
        assert!(!syntax.package.rows.iter().any(|(name, _)| name == "completeScope"));
        let bound = build_api_slot(&registry, "w", "first", &root, Some(&dep), tool.clone(), &|| false).unwrap();
        assert_ne!(syntax.publication.target.fingerprint, bound.publication.target.fingerprint);
        verify(&bound.package, &body, &export, caller, name);
    }

    fs::write(app.0.join("third.ets"), "export function other(): number { return 1; }\n").unwrap();
    let root = commit(&app, "app");
    let dep = Selected {
        repository: "library".into(),
        branch: "main".into(),
        commit: lib.git(&["rev-parse", "HEAD"]),
    };
    let reject = |root: &Selected, dep: &Selected| {
        assert_eq!(
            build_api_slot(&registry, "w", "first", root, Some(dep), tool.clone(), &|| false),
            Err(Failure::Invalid),
        );
    };
    reject(&root, &dep);
    app.git(&["rm", "-q", "third.ets"]);
    let path = app.0.join("main.ets");
    let body = fs::read_to_string(&path).unwrap();
    fs::write(&path, body.replace("'api'", "'./api'")).unwrap();
    reject(&commit(&app, "app"), &dep);
    fs::write(&path, body).unwrap();
    let root = commit(&app, "app");
    lib.git(&["mv", "api.ets", "other.ets"]);
    let dep = commit(&lib, "library");
    reject(&root, &dep);
}
