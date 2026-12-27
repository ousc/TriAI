//! Entity endpoints evaluated against a single validated package. Handles are
//! issued by the host in the same authenticated lease as the query.
pub mod desktop;

use crate::protocol::{
    Error, Permission, Request, Scope,
    local::{LocalInput, LocalOutput},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use triai_core::{
    interpreter::EvalError,
    package::{Nat, Package},
    plan::Plan,
    query::{self, BoundQuery},
};

fn failure(e: query::Error<EvalError>) -> Error {
    match e {
        query::Error::NoRelease => Error::NoRelease,
        query::Error::BadQuery => Error::BadQuery,
        query::Error::Evaluation(EvalError::Budget) => Error::Timeout,
        query::Error::Evaluation(EvalError::InvalidBase) => Error::InvalidBase,
        query::Error::Evaluation(EvalError::InvalidRule) => Error::Internal,
    }
}

pub struct Entities<'a> {
    plan: &'a Plan,
    package: &'a Package,
    workspace: &'a str,
}
impl<'a> Entities<'a> {
    pub fn new(workspace: &'a str, package: &'a Package, plan: &'a Plan) -> Self {
        Self {
            workspace,
            package,
            plan,
        }
    }

    /// Materialize all requested display values in one scan per archive table.
    pub fn symbols(
        &self,
        scope: &Scope<'_>,
        requests: &[LocalInput],
    ) -> Result<Vec<LocalOutput>, Error> {
        if scope.workspace != self.workspace || !scope.permissions.contains(&Permission::Read) {
            return Err(Error::Forbidden);
        }
        let symbols = requests
            .iter()
            .map(|request| {
                let LocalInput::Symbol {
                    workspace,
                    release,
                    symbol,
                } = request
                else {
                    return Err(Error::BadQuery);
                };
                if workspace != self.workspace {
                    return Err(Error::Forbidden);
                }
                if release != &self.package.release {
                    return Err(Error::NoRelease);
                }
                if !symbol.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Error::BadQuery);
                }
                serde_json::from_str::<Nat>(symbol).map_err(|_| Error::BadQuery)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if symbols.is_empty() {
            return Ok(Vec::new());
        }
        // Store only requested IDs, preserving duplicates and input order in
        // the result. Never pick an arbitrary location by archive row order.
        let mut wanted: BTreeMap<_, _> = symbols.iter().map(|id| (id, (None, None))).collect();
        for (id, _, key) in &self.package.dictionary {
            if wanted
                .get_mut(id)
                .is_some_and(|(label, _)| label.replace(key).is_some())
            {
                return Err(Error::InvalidBase);
            }
        }
        for (name, args) in &self.package.rows {
            if name != "rangeAt" || args.len() != 4 {
                continue;
            }
            if let Some((_, location)) = wanted.get_mut(&args[0]) {
                if location.is_some() {
                    return Err(Error::BadSource);
                }
                *location = Some(
                    json!({
                        "file":args[1].to_string(), "start":args[2].to_string(), "end":args[3].to_string()
                    })
                    .to_string(),
                );
            }
        }
        symbols
            .iter()
            .map(|id| {
                let (label, location) = wanted.get(id).ok_or(Error::BadQuery)?;
                Ok(LocalOutput::Symbol {
                    release: self.package.release.clone(),
                    label: label.ok_or(Error::BadQuery)?.clone(),
                    location: location.clone().ok_or(Error::BadSource)?,
                })
            })
            .collect()
    }

    /// The compact endpoint returns only a bounded prefix. It explicitly marks
    /// truncation; callers needing every row use the paged relation endpoint.
    pub fn query(
        &self,
        scope: &Scope<'_>,
        req: &Request,
        budget: usize,
        mut check: impl FnMut() -> Result<(), Error>,
        mut issue: impl FnMut(&str, &[Nat]) -> Result<String, Error>,
    ) -> Result<Value, Error> {
        if scope.workspace != self.workspace {
            return Err(Error::Forbidden);
        }
        if !matches!(req.op.as_str(), "references" | "calls" | "trace" | "impact") {
            return Err(Error::BadQuery);
        }
        req.validate(scope, |_, r| r == self.package.release, self.plan)?;
        let a = &req.args;
        if a.get("cursor").is_some() {
            return Err(Error::BadCursor);
        }
        let limit = a["limit"].as_u64().unwrap_or(100) as usize;
        check()?;
        // Reserve one scan for the impact candidates. All membership checks
        // below share the remainder and the same evaluator's R53 projection.
        let budget = if req.op == "impact" {
            budget.checked_sub(self.package.rows.len()).ok_or(Error::Timeout)?
        } else {
            budget
        };
        let q = BoundQuery::new(&self.package.release, Some(self.package), self.plan, budget)
            .map_err(failure)?;
        let mut select = |rule: &str, args: &str, after: Option<&[Nat]>, count: usize| {
            check()?;
            q.select_page(rule, args, after, count.max(1))
                .map_err(failure)
        };
        let id = |key: &str| a[key].as_str().ok_or(Error::BadQuery);
        let mut items = Vec::new();
        // Never issue a honey handle for a hidden successor or count it
        // against the session quota.
        let mut truncated = false;
        match req.op.as_str() {
            "references" => {
                let page = select(
                    "R11",
                    &format!("[{},{},null]", id("target")?, id("declaration")?),
                    None,
                    limit,
                )?;
                truncated = page.next.is_some();
                for row in page.rows {
                    items.push(
                        json!({"reference":row[2].to_string(),"honey_id":issue("R11",&row)?}),
                    );
                }
            }
            "calls" => {
                let (t, s) = (id("target")?, id("symbol")?);
                let outgoing = a["direction"] == "outgoing";
                let pattern = if outgoing {
                    format!("[{t},{s},null]")
                } else {
                    format!("[{t},null,{s}]")
                };
                if a["scope"] == "reachable" {
                    let page = select("R19", &pattern, None, limit)?;
                    truncated = page.next.is_some();
                    for row in page.rows {
                        items.push(json!({"caller":row[1].to_string(),"callee":row[2].to_string(),"honey_id":issue("R19",&row)?}));
                    }
                } else {
                    // Page through unresolved sites until a real extra edge
                    // proves truncation. A site alone is not a call result.
                    let seed_rule = if outgoing { "R14" } else { "R18" };
                    let mut after: Option<Vec<Nat>> = None;
                    'sites: loop {
                        let sites = select(seed_rule, &pattern, after.as_deref(), limit.min(64))?;
                        for seed in sites.rows {
                            let (relation, pattern) = if outgoing {
                                ("R18", format!("[{t},{},null]", seed[2]))
                            } else {
                                ("R14", format!("[{t},null,{}]", seed[1]))
                            };
                            let remaining = limit - items.len();
                            let page = select(relation, &pattern, None, remaining)?;
                            truncated = page.next.is_some() || page.rows.len() > remaining;
                            for matched in page.rows.into_iter().take(remaining) {
                                let (owner, binding) = if outgoing {
                                    (&seed, &matched)
                                } else {
                                    (&matched, &seed)
                                };
                                items.push(json!({"caller":owner[1].to_string(),"callee":binding[2].to_string(),
                                    "site":owner[2].to_string(),"honey_id":issue("R18",binding)?}));
                            }
                            if truncated {
                                break 'sites;
                            }
                        }
                        after = sites.next;
                        if after.is_none() {
                            break;
                        }
                    }
                }
            }
            "trace" => {
                let pattern = format!("[{},{},null,null]", id("run")?, id("send")?);
                for rule in ["R81", "R82"] {
                    let remaining = limit - items.len();
                    let page = select(rule, &pattern, None, remaining)?;
                    truncated = page.next.is_some() || page.rows.len() > remaining;
                    for row in page.rows.into_iter().take(remaining) {
                        items.push(json!({"relation":rule,"write":row[2].to_string(),"object":row[3].to_string(),"honey_id":issue(rule,&row)?}));
                    }
                    if truncated {
                        break;
                    }
                }
            }
            "impact" => {
                let change = id("change")?;
                let key: Nat = serde_json::from_str(change).map_err(|_| Error::BadQuery)?;
                let (mut old, mut new) = (None, None);
                let mut mappings = Vec::new();
                let yes = Nat::from(1);
                for (name, fields) in &self.package.rows {
                    match (name.as_str(), fields.as_slice()) {
                        ("baseline", [c, s]) if c == &key => old = Some(s),
                        ("proposed", [c, s]) if c == &key => new = Some(s),
                        ("judgement", [_, left, usage, right, _, sign]) if sign == &yes => {
                            mappings.push((left, usage, right));
                        }
                        _ => {}
                    }
                }
                // validate_base in BoundQuery::new enforces the first-column
                // key on both tables. R48 still checks both manifest bindings.
                let (Some(old), Some(new)) = (old, new) else {
                    return Err(Error::BadQuery);
                };
                let baseline = select("R48", &format!("[{change},{old},{new}]"), None, 1)?;
                if baseline.rows.len() != 1 || baseline.next.is_some() {
                    return Err(Error::BadQuery);
                }
                // R53 requires R49(change, oldUse, newUse, 1). Judgements
                // only narrow the search. The core verifies visibility,
                // conflicts, scope completeness and the actual loss.
                let uses = mappings.into_iter()
                    .filter_map(|(left, usage, right)| (left == old && right == new).then_some(usage))
                    .collect::<std::collections::BTreeSet<_>>();
                let mut hits = Vec::new();
                for usage in uses {
                    let page = select("R53", &format!("[{change},{usage}]"), None, 1)?;
                    let Some(row) = page.rows.into_iter().next() else { continue };
                    if hits.len() == limit {
                        truncated = true;
                        break;
                    }
                    hits.push(row);
                }
                check()?;
                for row in hits {
                    items.push(json!({"old_use":row[1].to_string(),"honey_id":issue("R53",&row)?}));
                }
            }
            _ => return Err(Error::BadQuery),
        }
        check()?;
        // Query exhaustion alone does not certify extraction completeness.
        let coverage = if truncated {
            "partial"
        } else {
            "unknown"
        };
        Ok(
            json!({"workspace":scope.workspace,"release":q.release(),"items":items,"coverage":coverage,"next_cursor":null}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    fn package(rows: &[(&str, &[u64])]) -> Package {
        let mut p =
            Package::parse(include_bytes!("../../../fixtures/packages/minimal.json")).unwrap();
        p.rows = rows
            .iter()
            .map(|(n, a)| (n.to_string(), a.iter().copied().map(Nat::from).collect()))
            .collect();
        p
    }
    fn run(p: &Package, op: &str, mut args: Value) -> Result<Value, Error> {
        let plan = Plan::embedded().unwrap();
        let e = Entities::new("w", p, &plan);
        let scope = Scope {
            workspace: "w",
            permissions: &BTreeSet::from([Permission::Read]),
        };
        args["workspace"] = json!("w");
        args["release"] = json!("demo");
        let request = Request {
            id: "1".into(),
            op: op.into(),
            args,
        };
        let issue = |r: &str, a: &[Nat]| Ok(format!("{r}-{}", a[1]));
        assert_eq!(
            e.query(&scope, &request, 2_000_000, || Err(Error::Cancelled), issue),
            Err(Error::Cancelled)
        );
        e.query(&scope, &request, 2_000_000, || Ok(()), issue)
    }
    #[test]
    fn observed_missing_and_foreign_run() {
        let mut p = package(&[
            ("eventRow", &[0, 0, 0, 0, 0]),
            ("eventRow", &[0, 1, 1, 1, 1]),
            ("eventRow", &[0, 2, 0, 2, 2]),
            ("parentInput", &[1, 0, 1, 0]),
            ("parentInput", &[2, 0, 2, 1]),
            ("closedGroup", &[1, 0]),
            ("closedGroup", &[2, 0]),
            ("correlation", &[0, 0, 1, 1]),
            ("correlation", &[0, 1, 2, 2]),
            ("observation", &[2, 2, 0, 1, 1]),
        ]);
        let args = json!({"run":"0","send":"0"});
        assert_eq!(
            run(&p, "trace", args.clone()).unwrap()["items"][0]["relation"],
            "R81"
        );
        p.rows.retain(|(name, _)| name != "closedGroup");
        assert_eq!(
            run(&p, "trace", args).unwrap()["items"][0]["relation"],
            "R82"
        );
        assert_eq!(
            run(&p, "trace", json!({"run":"1","send":"0"})).unwrap()["items"],
            json!([])
        );
        assert_eq!(
            run(&p, "impact", json!({"change":"0"})),
            Err(Error::BadQuery)
        );
    }
    #[test]
    fn direct_sites_are_never_folded_into_reachability() {
        let p = package(&[
            ("targetUnit", &[0, 0]),
            ("validTarget", &[0]),
            ("memberOf", &[0, 0]),
            ("buildPath", &[0, 0, 0]),
            ("fileIn", &[0, 0, 0, 0]),
            ("byteSize", &[0, 4]),
            ("rangeAt", &[0, 0, 0, 1]),
            ("rangeAt", &[1, 0, 1, 2]),
            ("rangeAt", &[2, 0, 2, 3]),
            ("lexical", &[0, 0, 1]),
            ("lexical", &[1, 0, 1]),
            ("lexical", &[2, 0, 0]),
            ("spelling", &[0, 1, 0]),
            ("spelling", &[1, 1, 0]),
            ("spelling", &[2, 1, 0]),
            ("completeScope", &[0, 0]),
            ("completeScope", &[0, 1]),
            ("staticMethod", &[2]),
            ("calleeName", &[0, 0]),
            ("calleeName", &[1, 1]),
            ("tokenRole", &[0, 3]),
            ("tokenRole", &[1, 3]),
            ("enclosing", &[0, 3]),
            ("enclosing", &[1, 3]),
        ]);
        let mut args = json!({"target":"0","symbol":"3","direction":"outgoing","scope":"direct"});
        let direct = run(&p, "calls", args.clone()).unwrap();
        assert_eq!(direct["items"].as_array().unwrap().len(), 2);
        assert_ne!(direct["items"][0]["site"], direct["items"][1]["site"]);
        args["symbol"] = json!("2");
        args["direction"] = json!("incoming");
        assert_eq!(run(&p, "calls", args.clone()).unwrap(), direct);
        args["limit"] = json!(1);
        assert_eq!(
            run(&p, "calls", args.clone()).unwrap()["coverage"],
            "partial"
        );
        args["scope"] = json!("reachable");
        let reach = run(&p, "calls", args.clone()).unwrap();
        assert_eq!(reach["items"][0]["honey_id"], "R19-3");
        assert!(reach["items"][0].get("site").is_none());
        args["target"] = json!("1");
        assert_eq!(run(&p, "calls", args).unwrap()["items"], json!([]));
    }
}
