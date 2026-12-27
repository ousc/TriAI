//! Project one deployment manifest. Endpoint declarations remain independent:
//! R33 requires both directed R32 bindings as well as this deployment evidence.
use super::{Error, Nat, Report, Row};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deployment {
    contexts: Vec<(Nat, Nat)>,
    routes: Vec<Route>,
    emits: Vec<(Nat, Nat)>,
    accepts: Vec<(Nat, Nat)>,
    gates: Vec<Gate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    operation: Nat,
    sender: Nat,
    receiver: Nat,
    gate: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gate {
    gate: Nat,
    context: Nat,
    enabled: bool,
    /// Reference to the frozen evaluation input in the deployment archive.
    evidence: Option<String>,
}

pub fn project(report: &Report) -> Result<Vec<Row>, Error> {
    let manifest: Deployment = report.declaration()?;
    let deployment = &report.header().deployment;
    let mut rows = BTreeSet::new();
    let mut contexts = BTreeSet::new();
    for (context, owner) in manifest.contexts {
        if &owner != deployment {
            return Err(Error::Invalid("context outside deployment"));
        }
        contexts.insert(context.clone());
        rows.insert(("inDeployment".into(), vec![context, owner]));
    }
    for route in manifest.routes {
        rows.insert((
            "route".into(),
            vec![
                deployment.clone(),
                route.operation,
                route.sender,
                route.receiver,
                route.gate,
            ],
        ));
    }
    for (name, entries) in [("emits", manifest.emits), ("accepts", manifest.accepts)] {
        for (endpoint, context) in entries {
            if !contexts.contains(&context) {
                return Err(Error::Invalid("endpoint outside deployment"));
            }
            rows.insert((name.into(), vec![endpoint, context]));
        }
    }
    let mut decisions = BTreeMap::new();
    for gate in manifest.gates {
        if !contexts.contains(&gate.context) {
            return Err(Error::Invalid("gate outside deployment"));
        }
        if gate.evidence.as_deref().is_none_or(|s| s.trim().is_empty()) {
            continue;
        }
        let key = (gate.gate, gate.context);
        if decisions
            .insert(key, gate.enabled)
            .is_some_and(|old| old != gate.enabled)
        {
            return Err(Error::Invalid("conflicting gate decisions"));
        }
    }
    for ((gate, context), enabled) in decisions {
        rows.insert((
            "gateValue".into(),
            vec![gate, context, Nat::from(u64::from(enabled))],
        ));
    }
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{
        fixture::{check, declaration},
        ipc, rpc,
    };
    use serde_json::{Value, json};

    fn manifest() -> Value {
        json!({
            "contexts": [[0,1],[1,1]],
            "routes": [{"operation":0,"sender":0,"receiver":1,"gate":0}],
            "emits": [[0,0]], "accepts": [[1,0]],
            "gates": [{"gate":0,"context":0,"enabled":true,"evidence":"deployment-policy"}]
        })
    }

    #[test]
    fn rpc_and_ipc_require_direction_and_an_open_gate_in_the_same_context() {
        for protocol in ["rpc", "ipc"] {
            let mut endpoints = Vec::new();
            for (id, direction) in [(0, "send"), (1, "receive")] {
                let binding = json!({"instance":id,"endpoint":id,"attribute":id,
                                     "operation":0,"direction":direction});
                let endpoint = if protocol == "rpc" {
                    let op = json!({"service":1,"verb":0,"path":0,"version":1});
                    rpc::project(&declaration(json!({"binding":binding,
                                "descriptor":op,"endpoint_spec":op})))
                } else {
                    let op = json!({"channel":1,"code":0,"interface":0,"version":1});
                    ipc::project(&declaration(json!({"binding":binding,
                                "channel_spec":op,"endpoint_spec":op})))
                }
                .unwrap();
                endpoints.push(endpoint.annotation);
                endpoints.extend(endpoint.protocol);
            }
            for case in [
                "valid",
                "closed",
                "missing",
                "context",
                "operation",
                "reverse",
            ] {
                let mut v = manifest();
                match case {
                    "closed" => v["gates"][0]["enabled"] = json!(false),
                    "missing" => v["gates"][0]["evidence"] = Value::Null,
                    "context" => v["accepts"][0][1] = json!(1),
                    "operation" => v["routes"][0]["operation"] = json!(1),
                    "reverse" => v["routes"][0]["sender"] = json!(1),
                    _ => {}
                }
                let mut rows = project(&declaration(v)).unwrap();
                rows.extend(endpoints.iter().cloned());
                check(&rows, "R33", &[0, 1, 0], case == "valid");
            }
        }
    }

    #[test]
    fn conflicts_do_not_depend_on_input_order() {
        let mut v = manifest();
        v["contexts"] = json!([[0, 1], [0, 2]]);
        assert!(project(&declaration(v)).is_err());
        let mut v = manifest();
        v["gates"]
            .as_array_mut()
            .unwrap()
            .push(json!({"gate":0,"context":0,"enabled":false,"evidence":"opposite"}));
        assert!(project(&declaration(v)).is_err());
    }
}
