//! Read-only, explicitly supplied files, independent of the workspace service.
use std::fs;
use triai_core::{
    honey::{Honey, explain},
    interpreter::Evaluator,
    package::{Nat, Package},
    plan::Plan,
    query::Snapshot,
};
const LIMIT: usize = 1_000_000;

pub fn run(args: &[String]) -> Result<String, String> {
    let bad = || "BAD_QUERY".to_owned();
    if let [op, path] = args {
        if op == "replay" {
            let bytes = fs::read(path).map_err(|_| "READ_ERROR")?;
            let honey = Honey::decode(&bytes).map_err(|e| format!("{e:?}"))?;
            return honey
                .replay(LIMIT)
                .map(|v| v.to_string())
                .map_err(|e| format!("{e:?}"));
        }
    }
    let [op, path, release, tail @ ..] = args else {
        return Err(bad());
    };
    let bytes = fs::read(path).map_err(|_| "READ_ERROR")?;
    let package = Package::parse(&bytes).map_err(|e| e.to_string())?;
    let snapshot = Snapshot::new(release, Some(&package)).map_err(|_| "NO_RELEASE")?;
    let plan = Plan::embedded()?;
    let evaluator =
        Evaluator::new(&plan, &package.ids, &package.rows, LIMIT).map_err(|e| format!("{e:?}"))?;
    let arity = |name: &str| plan.arity(name);
    let member = |name: &str, args: &[Nat]| evaluator.member(name, args);
    match (op.as_str(), tail) {
        ("ask", [query]) => snapshot
            .ask(query, arity, member)
            .map(|v| v.to_string())
            .map_err(|e| format!("{e:?}")),
        ("select", [name, params]) => {
            let result = snapshot
                .select(name, params, arity, member)
                .map_err(|e| format!("{e:?}"))?;
            serde_json::to_string(&result).map_err(|_| bad())
        }
        ("explain", [name, params]) => {
            let args: Vec<Nat> = serde_json::from_str(params).map_err(|_| bad())?;
            let bytes = explain(&package, name, &args, LIMIT)
                .and_then(|h| h.encode())
                .map_err(|e| format!("{e:?}"))?;
            String::from_utf8(bytes).map_err(|_| bad())
        }
        _ => Err(bad()),
    }
}
