//! Offline differential collector. Feed canonical exchange.encode(batch) bytes.
//! TRIAI_ORACLE_INPUT and TRIAI_ORACLE_OUTPUT are optional as a pair.
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, io::Write};
use triai_core::{
    interpreter::EvalError,
    package::{Nat, Package, Row, validate_base},
    plan::Plan,
    query::{BoundQuery, Error, Page},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    cases: Vec<Case>,
    commit: String,
    package: Box<RawValue>,
    package_sha256: String,
    rules: String,
    scope: String,
    seed: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    input: Box<RawValue>,
    op: String,
    release: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Projection {
    ids: Vec<Nat>,
    release: String,
    rows: Vec<Row>,
}

#[derive(Serialize)]
struct Report {
    batch_sha256: String,
    backend: &'static str,
    version: String,
    answers: Vec<Answer>,
}

#[derive(Serialize)]
struct Answer {
    id: String,
    release: String,
    kind: &'static str,
    value: Box<RawValue>,
}

fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn read_package(b: &Batch) -> Result<Package, &'static str> {
    let raw = b.package.get();
    if b.scope == "production" {
        return Package::parse(raw.as_bytes()).map_err(|e| e.code());
    }
    assert_eq!(b.scope, "core");
    let core: Projection = serde_json::from_str(raw).expect("invalid projection");
    assert!(core.ids.windows(2).all(|pair| pair[0] < pair[1]));
    validate_base(&core.ids, &core.rows).map_err(|e| e.code())?;
    Ok(Package {
        schema: "triai/1".into(),
        release: core.release,
        parent: None,
        ids: core.ids,
        rows: core.rows,
        dictionary: vec![],
        objects: vec![],
        sources: vec![],
        approvals: vec![],
    })
}

type QueryError = Error<EvalError>;

fn pages(
    mut next: impl FnMut(Option<&[Nat]>) -> Result<Page, QueryError>,
) -> Result<Vec<Vec<Nat>>, QueryError> {
    let mut result: Vec<Vec<Nat>> = Vec::new();
    loop {
        let page = next(result.last().map(Vec::as_slice))?;
        if !page.rows.windows(2).all(|pair| pair[0] < pair[1])
            || result
                .last()
                .zip(page.rows.first())
                .is_some_and(|(last, first)| last >= first)
            || (page.next.is_some() && page.next.as_ref() != page.rows.last())
            || (!result.is_empty() && page.rows.is_empty())
        {
            return Err(Error::Evaluation(EvalError::InvalidRule));
        }
        result.extend(page.rows);
        if page.next.is_none() {
            return Ok(result);
        }
    }
}

fn execute(
    case: &Case,
    package: &Package,
    plan: &Plan,
) -> Result<(&'static str, Box<RawValue>), QueryError> {
    let query = BoundQuery::new(&case.release, Some(package), plan, 10_000_000)?;
    let input = case.input.get();
    if case.op == "ask" {
        return Ok(("member", to_raw_value(&query.ask(input)?).unwrap()));
    }
    let (name, args): (String, &RawValue) =
        serde_json::from_str(input).map_err(|_| Error::BadQuery)?;
    let rows = pages(|after| query.select_page(&name, args.get(), after, 2))?;
    Ok(("rows", to_raw_value(&rows).unwrap()))
}

fn collect(data: &[u8]) -> Report {
    let b: Batch = serde_json::from_slice(data).unwrap();
    assert_eq!(b.package_sha256, sha(b.package.get().as_bytes()));
    assert!(
        matches!(b.commit.len(), 40 | 64)
            && b.commit
                .bytes()
                .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
    );
    assert!(!b.rules.is_empty() && !b.cases.is_empty());
    let _seed = &b.seed;
    let plan = Plan::embedded().unwrap();
    let package = read_package(&b);
    let mut seen = BTreeSet::new();
    let mut answers = vec![];
    for case in b.cases {
        assert!(!case.id.is_empty() && seen.insert(case.id.clone()));
        assert!(!case.release.is_empty() && matches!(case.op.as_str(), "ask" | "select"));
        let outcome = match &package {
            Err(code) => Err(*code),
            Ok(p) => {
                if b.scope == "core" {
                    assert_eq!(p.release, case.release);
                }
                execute(&case, p, &plan).map_err(|e| match e {
                    Error::Evaluation(_) => panic!("{} incomplete: {e:?}", case.id),
                    _ => e.code(),
                })
            }
        };
        let (kind, value) = outcome.unwrap_or_else(|code| ("error", to_raw_value(&code).unwrap()));
        answers.push(Answer {
            id: case.id,
            release: case.release,
            kind,
            value,
        });
    }
    Report {
        batch_sha256: sha(data),
        backend: "rust-full",
        version: env!("CARGO_PKG_VERSION").into(),
        answers,
    }
}

#[test]
fn collect_external_batch() {
    match (
        env::var_os("TRIAI_ORACLE_INPUT"),
        env::var_os("TRIAI_ORACLE_OUTPUT"),
    ) {
        (None, None) => (),
        (Some(input), Some(output)) => {
            let input = std::path::PathBuf::from(input);
            let output = std::path::PathBuf::from(output);
            let collect_file = |source, target| {
                let report = collect(&fs::read(source).unwrap());
                let bytes = serde_json::to_vec(&report).unwrap();
                fs::File::create_new(target)
                    .unwrap()
                    .write_all(&bytes)
                    .unwrap();
            };
            if input.is_dir() {
                let mut files = fs::read_dir(input)
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .collect::<Vec<_>>();
                assert!(!files.is_empty());
                files.sort();
                fs::create_dir(&output).unwrap();
                for file in files {
                    assert!(file.is_file() && !file.is_symlink());
                    let target = output.join(file.file_name().unwrap());
                    collect_file(file, target);
                }
            } else {
                collect_file(input, output);
            }
        }
        _ => panic!("supply both input and output paths"),
    }
}

#[test]
fn numeric_order_and_independent_pages() {
    let raw = r#"{"ids":[0,1,2,10,18446744073709551616],"release":"r","rows":[["refAt",[0,0,0,10]],["refAt",[0,0,0,2]],["refAt",[0,0,0,18446744073709551616]],["treeOf",[10,0]],["treeOf",[2,0]],["treeOf",[18446744073709551616,0]]]}"#;
    let data = format!(
        r#"{{"cases":[{{"id":"a","input":["atom","R01",0,0,2],"op":"ask","release":"r"}},{{"id":"s","input":["R01",[0,0,null]],"op":"select","release":"r"}},{{"id":"bad","input":[],"op":"ask","release":"r"}}],"commit":"{}","package":{raw},"package_sha256":"{}","rules":"triai/1","scope":"core","seed":0}}"#,
        "a".repeat(40),
        sha(raw.as_bytes())
    );
    let report = collect(data.as_bytes());
    let batch: Batch = serde_json::from_str(&data).unwrap();
    let package = read_package(&batch).unwrap();
    let plan = Plan::embedded().unwrap();
    let all = BoundQuery::new("r", Some(&package), &plan, 10_000_000)
        .unwrap()
        .select("R01", "[0,0,null]")
        .unwrap();
    assert_eq!(report.answers[0].value.get(), "true");
    assert_eq!(
        report.answers[1].value.get(),
        serde_json::to_string(&all).unwrap()
    );
    assert_eq!(
        report.answers[1].value.get(),
        "[[0,0,2],[0,0,10],[0,0,18446744073709551616]]"
    );
    assert_eq!(report.answers[2].value.get(), r#""BAD_QUERY""#);
}

#[test]
fn interrupted_or_repeated_pages_do_not_return_a_prefix() {
    let row = vec![Nat::from(2)];
    for repeat in [true, false] {
        let result = pages(|cursor| {
            if cursor.is_some() && !repeat {
                return Err(Error::Evaluation(EvalError::Budget));
            }
            Ok(Page {
                rows: vec![row.clone()],
                next: Some(row.clone()),
            })
        });
        assert!(matches!(result, Err(Error::Evaluation(_))));
    }
}
