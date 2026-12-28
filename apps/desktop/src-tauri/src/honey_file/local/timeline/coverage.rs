//! R65 is about a capture window, never the cardinality of a trace page.
//! Group IDs and windows are explicitly authorized by the recorder grant.
use super::{Deserialize, Evaluator, Nat, Value, json, number};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Package;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Window { snapshot: String, scope: String, key: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Parent { event: String, group: String }

pub(super) fn states(eval: &Evaluator<'_>, run: &Nat, windows: &[Window]) -> Option<Vec<Value>> {
    if windows.len() > 64 { return None; }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for w in windows {
        if !seen.insert((&w.snapshot, &w.scope, &w.key)) { return None; }
        let mut args = [number(&w.snapshot)?, run.clone(), number(&w.scope)?, number(&w.key)?, Nat::from(0)];
        let mut state = None;
        for value in 0..=2u64 {
            args[4] = Nat::from(value);
            if eval.member("R65", &args).ok()? && state.replace(value).is_some() { return None; }
        }
        out.push(json!([w.snapshot, w.scope, w.key, state?.to_string()]));
    }
    Some(out)
}

pub(super) fn groups(p: &Package, eval: &Evaluator<'_>, endpoints: &BTreeSet<Nat>,
    grants: &[Parent]) -> Option<Vec<Value>>
{
    if grants.len() > 256 { return None; }
    let mut selected = BTreeMap::new();
    for grant in grants {
        let event = number(&grant.event)?;
        let group = number(&grant.group)?;
        if endpoints.contains(&event) && selected.insert((event, group), Vec::new()).is_some() {
            return None;
        }
    }
    let mut remaining = 2048usize;
    for (name, fields) in &p.rows {
        if name != "parentInput" { continue; }
        let [event, group, _, parent] = fields.as_slice() else { return None };
        if let Some(inputs) = selected.get_mut(&(event.clone(), group.clone())) {
            remaining = remaining.checked_sub(1)?;
            inputs.push(parent);
        }
    }
    let mut out = Vec::new();
    for ((event, group), inputs) in selected {
        let closed = p.rows.binary_search(&("closedGroup".into(), vec![event.clone(), group.clone()])).is_ok();
        let mut missing = 0;
        for &parent in &inputs {
            if !eval.member("R34", &[event.clone(), Nat::from(1), parent.clone()]).ok()? { missing += 1; }
        }
        let complete = eval.member("R66", &[event.clone(), group.clone()]).ok()?;
        if complete != (closed && !inputs.is_empty() && missing == 0) { return None; }
        out.push(json!([event.to_string(), group.to_string(), closed, inputs.len(), missing]));
    }
    Some(out)
}
