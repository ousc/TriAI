//! Project one run's complete parent inventory before evaluating R66.
//! A changed inventory replaces both outputs. Unioning old certificates
//! with new inputs could close a group that the issuer never inspected.
use super::{Error, Nat, Report, Row, certificate, events::Events};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Input {
    role: Nat,
    parent: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    child: Nat,
    group: Nat,
    inputs: Vec<Input>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    parent: Nat,
    child: Nat,
    role: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    run: Nat,
    revision: Nat,
    groups: Vec<Group>,
    correlations: Vec<Link>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    producer: String,
    version: String,
    run: Nat,
    revision: Nat,
    groups: Vec<Group>,
}

type Groups = BTreeMap<(Nat, Nat), BTreeSet<Input>>;

fn indexed(groups: Vec<Group>) -> Result<Groups, Error> {
    let mut out = Groups::new();
    for g in groups {
        let count = g.inputs.len();
        let entries: BTreeSet<_> = g.inputs.into_iter().collect();
        if entries.len() != count || out.insert((g.child, g.group), entries).is_some() {
            return Err(Error::Invalid("duplicate parent input or group"));
        }
    }
    Ok(out)
}

#[derive(Debug)]
pub struct Causality {
    pub runtime: Vec<Row>,
    pub certificates: Vec<Row>,
}

/// Correlation records are independent of the parent inventory. R81 joins
/// them on the exact role and checks stages from the event rows.
pub fn project(
    events: &Events,
    source: &Report,
    proof: Option<&Report>,
    authorize: impl FnOnce(&Report) -> bool,
) -> Result<Causality, Error> {
    let input: Inventory = source.declaration()?;
    let groups = indexed(input.groups)?;
    let expected = if let Some(proof) = proof {
        let m: Manifest = certificate(source, proof, authorize)?;
        if m.producer != source.header().producer
            || m.version != source.header().version
            || m.run != input.run
            || m.revision != input.revision
        {
            return Err(Error::Invalid("stale parent inventory"));
        }
        indexed(m.groups)?
    } else {
        Groups::new()
    };
    // A deployment may contain several service builds. Check the deployment
    // of each endpoint, not equality of the endpoints' binary versions.
    let in_scope = |id: &Nat| {
        events.key(id).is_some_and(|k| k.run == input.run)
            && events.sources(id).first().is_some_and(|event| {
                event.header().deployment == source.header().deployment
            })
    };
    let mut runtime = BTreeSet::new();
    let mut certificates = Vec::new();
    for (key, entries) in &groups {
        let (child, group) = key;
        if !in_scope(child) {
            return Err(Error::Invalid("child outside parent inventory"));
        }
        for p in entries {
            if events.key(&p.parent).is_some() && !in_scope(&p.parent) {
                return Err(Error::Invalid("parent outside parent inventory"));
            }
            runtime.insert((
                "parentInput".into(),
                vec![
                    child.clone(),
                    group.clone(),
                    p.role.clone(),
                    p.parent.clone(),
                ],
            ));
        }
        if !entries.is_empty()
            && expected.get(key) == Some(entries)
            && entries
                .iter()
                .all(|p| in_scope(&p.parent) && &p.parent != child)
        {
            certificates.push(("closedGroup".into(), vec![child.clone(), group.clone()]));
        }
    }
    for link in input.correlations {
        if !in_scope(&link.parent) || !in_scope(&link.child) {
            return Err(Error::Invalid("correlation outside parent inventory"));
        }
        runtime.insert((
            "correlation".into(),
            vec![input.run.clone(), link.parent, link.child, link.role],
        ));
    }
    Ok(Causality {
        runtime: runtime.into_iter().collect(),
        certificates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::fixture::{check_domain, declaration, report};
    use serde_json::json;

    #[test]
    fn exact_union_and_each_directional_hop_are_required() {
        let mut events = Events::default();
        let mut base = Vec::new();
        for (id, stage) in [(0, 0), (1, 1), (2, 2), (3, 0)] {
            let obs = if stage == 2 {
                json!([{"object":1,"effect":1,"value":0}])
            } else {
                json!([])
            };
            let event = report(
                "collector",
                json!({"event":{"run":0,"instance":stage,"attempt":0,"sequence":id}}),
                json!({"key":0,"stage":stage,"observations":obs}),
            );
            base.extend(events.insert(Nat::from(id), event).unwrap());
        }
        let groups = json!([
            {"child":1,"group":0,"inputs":[{"role":0,"parent":0},{"role":1,"parent":3}]},
            {"child":2,"group":1,"inputs":[{"role":1,"parent":1}]},
            {"child":1,"group":2,"inputs":[]}
        ]);
        let proof = report(
            "auditor",
            json!("coverage"),
            json!({"producer":"fixture","version":"1","run":0,"revision":1,"groups":groups}),
        );
        let inventory = json!({"run":0,"revision":1,"groups":groups,"correlations":[
            {"parent":0,"child":1,"role":0},{"parent":3,"child":1,"role":1},{"parent":1,"child":2,"role":1}
        ]});
        for fault in [
            "none",
            "missing",
            "parent_role",
            "first",
            "second",
            "absent",
        ] {
            let mut source = inventory.clone();
            match fault {
                "missing" => {
                    source["groups"][0]["inputs"].as_array_mut().unwrap().pop();
                }
                "parent_role" => source["groups"][0]["inputs"][1]["role"] = json!(2),
                "first" => source["correlations"][0]["role"] = json!(1),
                "second" => source["correlations"][2]["role"] = json!(0),
                _ => {}
            }
            let out = project(
                &events,
                &declaration(source),
                (fault != "absent").then_some(&proof),
                |p| p.header().producer == "auditor",
            )
            .unwrap();
            let mut rows = base.clone();
            rows.extend(out.runtime);
            rows.extend(out.certificates);
            check_domain(
                &rows,
                "R66",
                &[1, 0],
                matches!(fault, "none" | "first" | "second"),
                3,
            );
            check_domain(&rows, "R66", &[1, 2], false, 3);
            check_domain(&rows, "R81", &[0, 0, 2, 1], fault == "none", 3);
            check_domain(&rows, "R82", &[0, 0, 2, 1], fault != "none", 3);
        }
        assert!(project(&events, &declaration(inventory), Some(&proof), |_| false).is_err());
    }
}
