//! Protocol field identity and consumption are separate inputs to R30/R35.
//! The importer must supply version-qualified IDs. Never infer a mapping
//! from spelling, array position, or a matching field number.
use super::{Error, Nat, Report, Row};
use serde::Deserialize;
use std::collections::BTreeSet;

pub mod wire;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    protocol: Nat,
    group: Nat,
    slots: Vec<(Nat, Nat)>, // explicit (number, field)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    sender: Nat,
    receiver: Nat,
    field: Nat,
    target: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    records: Vec<Record>,
    sends: Vec<(Nat, Nat, Nat)>,
    mappings: Vec<Mapping>,
    reads: Vec<(Nat, Nat)>,
}

/// Each row is attributable to this exact declaration excerpt. Independently
/// sourced protocol, mapping and read reports can supply empty sibling lists.
pub fn project(report: &Report) -> Result<Vec<Row>, Error> {
    let Ok(fields) = report.declaration::<Fields>() else {
        return wire::project(report);
    };
    let mut rows = BTreeSet::new();
    for record in fields.records {
        rows.insert((
            "recordBody".into(),
            vec![record.protocol, record.group.clone()],
        ));
        for (number, field) in record.slots {
            rows.insert((
                "fieldSlot".into(),
                vec![record.group.clone(), number, field],
            ));
        }
    }
    for (sender, protocol, field) in fields.sends {
        rows.insert(("sendsField".into(), vec![sender, protocol, field]));
    }
    for m in fields.mappings {
        rows.insert((
            "fieldMapping".into(),
            vec![m.sender, m.receiver, m.field, m.target],
        ));
    }
    for (receiver, target) in fields.reads {
        rows.insert(("readsField".into(), vec![receiver, target]));
    }
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Owner, owner};
    use crate::runtime::{
        fixture::{check, check_owners, declaration},
        routes, rpc,
    };
    use serde_json::json;

    #[test]
    fn renamed_field_requires_mapping_read_and_active_route() {
        let mut base = Vec::new();
        for (endpoint, direction) in [(0, "send"), (1, "receive")] {
            let op = json!({"service":1,"verb":0,"path":0,"version":1});
            let binding = rpc::project(&declaration(json!({
                "binding":{"instance":endpoint,"endpoint":endpoint,"attribute":endpoint,
                           "operation":0,"direction":direction},
                "descriptor":op,"endpoint_spec":op
            })))
            .unwrap();
            check_owners(&binding);
            base.push(binding.annotation);
            base.extend(binding.protocol);
        }
        for case in [
            "rename",
            "same_number",
            "same_field",
            "unread",
            "closed",
            "other_receiver",
        ] {
            let mut input = json!({
                "records":[{"protocol":0,"group":0,"slots":[[2,0]]},
                           {"protocol":1,"group":1,"slots":[[2,1]]}],
                "sends":[[0,0,0]],
                "mappings":[{"sender":0,"receiver":1,"field":0,"target":1}],
                "reads":[[1,1]]
            });
            match case {
                "same_number" => input["mappings"] = json!([]),
                "same_field" => {
                    input["mappings"] = json!([]);
                    input["reads"] = json!([[1, 0]]);
                }
                "unread" => input["reads"] = json!([[1, 2]]),
                "other_receiver" => input["mappings"][0]["receiver"] = json!(2),
                _ => {}
            }
            let mut rows = project(&declaration(input)).unwrap();
            assert!(
                rows.iter()
                    .all(|(name, _)| owner(name) == Some(Owner::Runtime))
            );
            rows.extend(base.iter().cloned());
            rows.extend(
                routes::project(&declaration(json!({
                    "contexts":[[0,1]], "emits":[[0,0]], "accepts":[[1,0]],
                    "routes":[{"operation":0,"sender":0,"receiver":1,"gate":0}],
                    "inputs":[{"deployment":1,"build":1,"context":0,"key":"active","value":case!="closed"}],
                    "gates":[{"gate":0,"context":0,"evidence":{"deployment":1,"build":1,"context":0,"gate":0,
                        "routes":[[0,0,1]],"when":{"flag":"active"}}}]
                })))
                .unwrap(),
            );
            check(&rows, "R30", &[0, 0, 2], true);
            check(&rows, "R30", &[0, 0, 0], false);
            check(&rows, "R35", &[0, 1], case == "rename");
        }
    }
}
