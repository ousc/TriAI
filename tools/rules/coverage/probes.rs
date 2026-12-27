//! Test-only probes include negative lookups; conservative declarations can be larger.
use super::*;
use crate::plan::Rule;

const SUPPORT: &str = include_str!("../../../lean/TriAI/Support.lean");
const HELPERS: &str = include_str!("../../../spec/predicates.md");

fn lean_reads() -> BTreeMap<String, BTreeSet<String>> {
    let mut result = BTreeMap::new();
    for line in SUPPORT.lines().filter_map(|s| s.trim().strip_prefix("| .R")) {
        let (arguments, names) = line.split_once(" => ").unwrap();
        let Some(id) = arguments.split_whitespace().next() else { continue };
        if id.len() == 2 && names.starts_with('[') {
            let tables = serde_json::from_str(names).unwrap();
            assert!(result.insert(format!("R{id}"), tables).is_none());
        }
    }
    assert_eq!(result.len(), 85);
    result
}

#[derive(Default)]
struct Edges {
    tables: BTreeSet<String>,
    calls: BTreeSet<String>,
}

fn links(expr: &Expr, out: &mut Edges) {
    match expr {
        Expr::Scan { name, .. } => { out.tables.insert(name.clone()); }
        Expr::Call { name, .. } => { out.calls.insert(name.clone()); }
        Expr::And { args } | Expr::Or { args } => {
            for child in args { links(child, out); }
        }
        Expr::Exists { body, .. } | Expr::Not { body } => links(body, out),
        Expr::Special { name, inputs } => {
            out.calls.extend(inputs.iter().cloned());
            let direct: &[&str] = match name.as_str() {
                "typed" => &["literalType", "renderedType", "sameType", "typeDecl", "typeVariable"],
                "proved" => &["premise", "ruleHead"],
                "balanced" | "certificate" => &[],
                path if path.ends_with("Path") => &[],
                other => panic!("unaudited solver {other}"),
            };
            out.tables.extend(direct.iter().map(|s| s.to_string()));
        }
        Expr::Eq {..} | Expr::Lt {..} | Expr::Le {..} => {}
    }
}

// Recursive graph exploration is bounded by rule identities. Runtime paths
// recurse over domain values, never by re-expanding the same rule declaration.
fn closure(plan: &Plan, name: &str) -> Edges {
    let mut out = Edges::default();
    let mut todo = vec![name.to_owned()];
    while let Some(key) = todo.pop() {
        if !out.calls.insert(key.clone()) { continue; }
        let mut direct = Edges::default();
        links(&plan.rule(&key).unwrap().body, &mut direct);
        todo.extend(direct.calls);
        out.tables.extend(direct.tables);
    }
    out
}

fn observed(plan: &Plan, rule: &Rule, rows: &[Row]) -> BTreeSet<String> {
    let ids = [0,1,2].map(Nat::from);
    let ev = Evaluator::new(plan, &ids, rows, 10_000_000).unwrap();
    let mut args = vec![Nat::from(0); rule.params.len()];
    if rule.name == "balanced" || rule.name == "R28" {
        *args.last_mut().unwrap() = Nat::from(1);
    }
    ev.call(&rule.name, &args).unwrap_or_else(|e| panic!("{}: {e:?}", rule.name));
    ev.probes.into_inner()
}

fn missing(reads: &BTreeSet<String>, declared: &BTreeSet<String>, callers: &[String]) -> Vec<(String,String)> {
    reads.difference(declared).flat_map(|t| callers.iter().map(move |r| (r.clone(), t.clone()))).collect()
}

#[test]
fn all_helpers_and_public_scans_fit_lean_dependencies() {
    let plan = Plan::embedded().unwrap();
    let public = lean_reads();
    let helpers: BTreeSet<_> = HELPERS.lines().filter_map(|s| s.strip_prefix("### ")).collect();
    assert_eq!(helpers.len(), 39);
    let roots: BTreeMap<_,_> = public.keys().map(|r| (r.clone(), closure(&plan,r))).collect();
    let mut omissions = 0;
    for key in public.keys().map(String::as_str).chain(helpers) {
        let rule = plan.rule(key).unwrap();
        let declared: BTreeSet<_> = rule.reads.iter().cloned().collect();
        let expected = closure(&plan, key).tables;
        assert_eq!(declared, expected, "{key}");
        let callers = roots.iter().filter(|(_, graph)| graph.calls.contains(key))
            .map(|(name,_)| name.clone()).collect::<Vec<_>>();
        assert!(!callers.is_empty(), "unreachable {key}");
        for root in &callers {
            assert!(expected.is_subset(&public[root]), "{key} under {root}");
        }
        if let Some(lean) = public.get(key) {
            assert_eq!(lean, &expected, "{key}");
        }
        let probes = observed(&plan, rule, &[]);
        assert!(probes.is_subset(&declared), "{key}: unexpected {probes:?}");
        eprintln!("{key} callers={callers:?} empty probes={probes:?}");
        for table in &expected {
            let mut damaged = declared.clone();
            damaged.remove(table);
            let errors = missing(&expected, &damaged, &callers);
            assert_eq!(errors.len(), callers.len());
            for (root, lost) in errors {
                assert_eq!(lost, *table);
                assert!(public[&root].contains(&lost));
            }
            omissions += 1;
        }
    }
    eprintln!("individually removed {omissions} read declarations");
}

#[test]
fn specialized_branches_record_even_empty_probes() {
    let plan = Plan::embedded().unwrap();
    for (name, names) in [
        ("typed", &["literalType","syntaxChild","sameType","typeDecl","typeVariable"][..]),
        ("balanced", &["exitOf","operand","operandAt","childAt","returnSlot"]),
        ("proved", &["ruleHead","premise","statement"]),
        ("certificate", &["ruleHead","premise","statement"]),
        ("depPath", &["exposed"]),
    ] {
        let rule = plan.rule(name).unwrap();
        let seen = observed(&plan,rule,&[]);
        for table in names {
            assert!(seen.contains(*table), "{name} failed to probe {table}: {seen:?}");
        }
    }
    let rows = [
        ("childAt".into(), [0,0,1].map(Nat::from).to_vec()),
        ("returnSlot".into(), [0,1].map(Nat::from).to_vec()),
        ("exitOf".into(), [0,1].map(Nat::from).to_vec()),
    ];
    let rule = plan.rule("balanced").unwrap();
    let seen = observed(&plan,rule,&rows);
    for table in ["outputOf","formalAt","tokenRole"] {
        assert!(seen.contains(table), "missing gated read of {table}");
    }
    assert!(seen.is_subset(&rule.reads.iter().cloned().collect()));
}

#[test]
fn corrupt_helper_declarations_never_load() {
    let original: serde_json::Value = serde_json::from_str(include_str!("../plan.json")).unwrap();
    for (name, table) in [("typed", "sameType"), ("proved", "premise"),
                          ("balanced", "returnSlot"), ("depPath", "exposed"),
                          ("reasonAttestation", "envelope")] {
        let mut doc = original.clone();
        let rule = doc["rules"].as_array_mut().unwrap().iter_mut()
            .find(|r| r["name"] == name).unwrap();
        rule["reads"].as_array_mut().unwrap().retain(|v| v != table);
        let message = Plan::parse(&doc.to_string()).unwrap_err();
        assert_eq!(message, format!("read set mismatch for {name}"), "{table}");
    }
}
