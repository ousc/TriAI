//! Translate virtual ranges only through a mapping belonging to the same process.
//! The owner list is independent of the observed accesses. A missing record does
//! not establish ownership, even when the two virtual addresses happen to match.
use super::{Error, Nat, Report, Row};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Regions {
    context: Nat,
    owners: Vec<(Nat, Nat)>,
    mappings: Vec<Mapping>,
    accesses: Vec<Access>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    instance: Nat,
    object: Nat,
    generation: Nat,
    base: u64,
    offset: u64,
    length: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Access {
    instance: Nat,
    endpoint: Nat,
    address: u64,
    size: u64,
    write: bool,
}

fn end(start: u64, len: u64) -> Result<u64, Error> {
    start
        .checked_add(len)
        .ok_or(Error::Invalid("region overflow"))
}

/// Decode a single coherent mapping inventory, indexed by instance and base.
/// Reject ambiguous virtual mappings before converting any endpoint.
pub fn project(report: &Report) -> Result<Vec<Row>, Error> {
    let Regions {
        context,
        owners,
        mappings,
        accesses,
    } = report.declaration()?;
    let mut rows = BTreeSet::from([(
        "inDeployment".into(),
        vec![context.clone(), report.header().deployment.clone()],
    )]);
    for (object, generation) in owners {
        rows.insert((
            "regionOwner".into(),
            vec![context.clone(), object, generation],
        ));
    }
    let mut by_instance: BTreeMap<Nat, BTreeMap<u64, Mapping>> = BTreeMap::new();
    for m in mappings {
        let hi = end(m.base, m.length)?;
        end(m.offset, m.length)?;
        let segments = by_instance.entry(m.instance.clone()).or_default();
        if m.length == 0
            || segments
                .range(..hi)
                .next_back()
                .is_some_and(|(_, prev)| prev.base + prev.length > m.base)
        {
            return Err(Error::Invalid("empty or overlapping mapping"));
        }
        segments.insert(m.base, m);
    }
    for a in accesses {
        let (_, m) = by_instance
            .get(&a.instance)
            .and_then(|map| map.range(..=a.address).next_back())
            .ok_or(Error::Invalid("unmapped access"))?;
        if end(a.address, a.size)? > m.base + m.length {
            return Err(Error::Invalid("access crosses mapping"));
        }
        let lo = m.offset + (a.address - m.base);
        let hi = end(lo, a.size)?;
        let name = if a.write { "writeRegion" } else { "readRegion" };
        rows.insert((
            name.into(),
            vec![
                a.endpoint,
                m.object.clone(),
                m.generation.clone(),
                lo.into(),
                hi.into(),
                context.clone(),
            ],
        ));
    }
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::fixture::{check, declaration};
    use serde_json::{Value, json};

    fn sample() -> Value {
        json!({"context":0, "owners":[[2,1]],"mappings":[
            {"instance":0,"object":2,"generation":1,"base":4096,"offset":0,"length":2},
            {"instance":1,"object":2,"generation":1,"base":8192,"offset":1,"length":1}
        ],"accesses":[
            {"instance":0,"endpoint":0,"address":4097,"size":1,"write":true},
            {"instance":1,"endpoint":1,"address":8192,"size":1,"write":false}
        ]})
    }

    #[test]
    fn same_byte_across_processes_requires_matching_owner_and_generation() {
        for case in ["same", "adjacent", "empty", "stale", "unknown"] {
            let mut v = sample();
            match case {
                "adjacent" => v["accesses"][0]["address"] = json!(4096),
                "empty" => v["accesses"][0]["size"] = json!(0),
                "stale" => v["mappings"][1]["generation"] = json!(2),
                "unknown" => v["owners"] = json!([]),
                _ => {}
            }
            let rows = project(&declaration(v)).unwrap();
            check(&rows, "R33", &[0, 1, 0], case == "same");
        }
    }

    #[test]
    fn unmapped_overlapping_or_wrapped_ranges_do_not_publish() {
        for (table, field, value) in [
            ("accesses", "size", 2),
            ("accesses", "instance", 2),
            ("accesses", "address", u64::MAX),
            ("mappings", "offset", u64::MAX),
            ("mappings", "base", u64::MAX),
            ("mappings", "length", 0),
        ] {
            let mut v = sample();
            v[table][0][field] = json!(value);
            assert!(project(&declaration(v)).is_err());
        }
        let mut v = sample();
        v["mappings"][1]["base"] = json!(4097);
        v["mappings"][1]["instance"] = json!(0);
        assert!(project(&declaration(v)).is_err());
    }
}
