//! Project one deployment manifest. Endpoint declarations remain independent:
//! R33 requires both directed R32 bindings as well as this deployment evidence.
use super::{Error, Nat, Report, Row};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deployment {
    contexts: Vec<(Nat, Nat)>,
    routes: Vec<Route>,
    emits: Vec<(Nat, Nat)>,
    accepts: Vec<(Nat, Nat)>,
    #[serde(default)]
    inputs: Vec<Input>,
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
    // A producer's claimed result is at most a consistency check.
    enabled: Option<bool>,
    evidence: Option<Box<RawValue>>,
}

// Both the condition and the input bytes are in the declaration excerpt.
// No external reference or ambient environment participates in replay.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    deployment: Nat,
    build: Nat,
    context: Nat,
    key: String,
    value: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    deployment: Nat,
    build: Nat,
    context: Nat,
    gate: Nat,
    // gateValue is shared by every route using this gate in the context.
    // Require the complete set of (operation, sender, receiver) triples.
    routes: Vec<[Nat; 3]>,
    when: Condition,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Condition {
    Flag(String),
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
}

type Flags = BTreeMap<String, bool>;

impl Condition {
    fn evaluate(&self, flags: &Flags, remaining: &mut usize) -> Option<bool> {
        *remaining = remaining.checked_sub(1)?;
        match self {
            Self::Flag(key) => flags.get(key).copied(),
            Self::Not(inner) => Some(!inner.evaluate(flags, remaining)?),
            Self::All(items) | Self::Any(items) => {
                // Require every operand, even behind a true OR or false AND.
                // An empty conjunction cannot grant a route.
                let (first, rest) = items.split_first()?;
                let mut value = first.evaluate(flags, remaining)?;
                for item in rest {
                    let next = item.evaluate(flags, remaining)?;
                    if matches!(self, Self::All(_)) {
                        value &= next;
                    } else {
                        value |= next;
                    }
                }
                Some(value)
            }
        }
    }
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
    let mut routes: BTreeMap<Nat, BTreeSet<[Nat; 3]>> = BTreeMap::new();
    for route in manifest.routes {
        routes.entry(route.gate.clone()).or_default().insert([
            route.operation.clone(),
            route.sender.clone(),
            route.receiver.clone(),
        ]);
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
    let emits: BTreeSet<_> = manifest.emits.into_iter().collect();
    let accepts: BTreeSet<_> = manifest.accepts.into_iter().collect();
    for (name, entries) in [("emits", &emits), ("accepts", &accepts)] {
        for (endpoint, context) in entries {
            if !contexts.contains(context) {
                return Err(Error::Invalid("endpoint outside deployment"));
            }
            rows.insert((name.into(), vec![endpoint.clone(), context.clone()]));
        }
    }
    let mut flags: BTreeMap<Nat, Flags> = BTreeMap::new();
    for input in manifest.inputs {
        if input.deployment != *deployment || input.build != report.header().build
            || !contexts.contains(&input.context)
            || input.key.is_empty() || input.key.len() > 256
            || input.key.trim() != input.key || input.key.chars().any(char::is_control)
        {
            return Err(Error::Invalid("invalid deployment input"));
        }
        if flags.entry(input.context).or_default().insert(input.key, input.value).is_some() {
            return Err(Error::Invalid("duplicate deployment input"));
        }
    }
    let mut seen = BTreeSet::new();
    for gate in manifest.gates {
        if !contexts.contains(&gate.context) {
            return Err(Error::Invalid("gate outside deployment"));
        }
        if !seen.insert((gate.gate.clone(), gate.context.clone())) {
            return Err(Error::Invalid("duplicate gate rule"));
        }
        let Some(raw) = gate.evidence else { continue };
        if raw.get().starts_with('"') {
            // Historic evidence labels have no reproducible input.
            continue;
        }
        let rule: Rule = serde_json::from_str(raw.get()).map_err(|e| Error::Decode(e.to_string()))?;
        if rule.deployment != *deployment || rule.build != report.header().build
            || rule.context != gate.context || rule.gate != gate.gate
        {
            return Err(Error::Invalid("misbound gate rule"));
        }
        let Some(expected) = routes.get(&gate.gate) else { continue };
        let count = rule.routes.len();
        if count != expected.len() { continue; }
        let targets: BTreeSet<_> = rule.routes.into_iter().collect();
        if &targets != expected || targets.iter().any(|[_, sender, receiver]| {
            !emits.contains(&(sender.clone(), gate.context.clone()))
                || !accepts.contains(&(receiver.clone(), gate.context.clone()))
        }) {
            continue;
        }
        let Some(inputs) = flags.get(&gate.context) else { continue };
        let mut budget = 1024;
        let Some(enabled) = rule.when.evaluate(inputs, &mut budget) else { continue };
        if gate.enabled.is_some_and(|claimed| claimed != enabled) {
            return Err(Error::Invalid("gate result differs from frozen inputs"));
        }
        rows.insert((
            "gateValue".into(),
            vec![gate.gate, gate.context, Nat::from(u64::from(enabled))],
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
            "inputs": [
                {"deployment":1,"build":1,"context":0,"key":"active","value":true},
                {"deployment":1,"build":1,"context":0,"key":"paused","value":false}
            ],
            "gates": [{"gate":0,"context":0,"evidence":{
                "deployment":1,"build":1,"gate":0,"context":0,"routes":[[0,0,1]],
                "when":{"all":[{"flag":"active"},{"not":{"flag":"paused"}}]}
            }}]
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
                    "closed" => v["inputs"][1]["value"] = json!(true),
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
    fn unresolved_inputs_never_prove_either_decision() {
        for case in ["legacy", "missing", "other_context", "empty", "short_circuit", "extra_route"] {
            let mut v = manifest();
            v["gates"][0]["enabled"] = json!(true);
            match case {
                "legacy" => v["gates"][0]["evidence"] = json!("deployment-policy"),
                "missing" => v["inputs"] = json!([]),
                "other_context" => v["inputs"][1]["context"] = json!(1),
                "empty" => v["gates"][0]["evidence"]["when"] = json!({"all":[]}),
                "short_circuit" => v["gates"][0]["evidence"]["when"] =
                    json!({"any":[{"flag":"active"},{"flag":"missing"}]}),
                "extra_route" => v["routes"].as_array_mut().unwrap().push(
                    json!({"operation":1,"sender":0,"receiver":1,"gate":0}),
                ),
                _ => unreachable!(),
            }
            let rows = project(&declaration(v)).unwrap();
            assert!(!rows.iter().any(|(name, _)| name == "gateValue"), "{case}");
        }
    }

    #[test]
    fn recompute_decisions_from_the_exact_scope() {
        let mut v = manifest();
        v["inputs"][0]["value"] = json!(false);
        let rows = project(&declaration(v.clone())).unwrap();
        assert!(rows.contains(&("gateValue".into(), vec![0.into(), 0.into(), 0.into()])));
        v["gates"][0]["enabled"] = json!(true);
        assert!(project(&declaration(v)).is_err());
        for field in ["deployment", "build", "context", "gate"] {
            let mut v = manifest();
            v["gates"][0]["evidence"][field] = json!(2);
            assert!(project(&declaration(v)).is_err());
        }
        for field in ["deployment", "build"] {
            let mut v = manifest();
            v["inputs"][0][field] = json!(2);
            assert!(project(&declaration(v)).is_err());
        }
        let mut v = manifest();
        v["inputs"][1]["key"] = json!("active");
        assert!(project(&declaration(v)).is_err());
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
