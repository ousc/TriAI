//! Import a complete authenticated claim ledger. Visibility is evaluated at
//! query time, preserving both polarities and retracted evidence for replay.
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    id: Nat,
    scope: Nat,
    valid: [u64; 2],
    known: [u64; 2],
    statements: Vec<(Nat, bool)>,
    mappings: Vec<(Nat, Nat, bool)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: Nat,
    head: Nat,
    premises: Vec<Nat>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    snapshot: Nat,
    evidence: Vec<Evidence>,
    rules: Vec<Rule>,
}

/// Input authority must check the producer against the exact ledger and
/// release. An input task's response never suffices for this authorization.
pub fn import(
    base: &Package,
    snapshot: &Nat,
    object: &ObjectId,
    producer: &str,
    verify: impl FnOnce(&Package, &ObjectId, &str, &[u8]) -> bool,
) -> Result<Vec<Source>, Error> {
    let bytes = &base
        .objects
        .iter()
        .find(|(id, _)| id == object)
        .ok_or(Error::BadSource)?
        .1;
    if producer.trim().is_empty() || !verify(base, object, producer, bytes) {
        return Err(Error::BadSource);
    }
    let ledger: Ledger = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
    if &ledger.snapshot != snapshot {
        return Err(Error::BadSource);
    }
    let mut rows = BTreeSet::new();
    let mut emit = |table: &str, args: Vec<Nat>| {
        rows.insert((
            (table.into(), args),
            object.clone(),
            0.into(),
            Nat::from(bytes.len() as u64),
            producer.to_owned(),
        ));
    };
    let mut seen = BTreeSet::new();
    for evidence in ledger.evidence {
        let id = evidence.id;
        if !seen.insert(id.clone())
            || base.rows.iter().any(|(name, args)| {
                matches!(
                    name.as_str(),
                    "scopeOf" | "envelope" | "mappingRecord" | "statement"
                ) && args.first() == Some(&id)
            })
        {
            return Err(Error::BadPackage);
        }
        for [lo, hi] in [evidence.valid, evidence.known] {
            if lo == u64::MAX || lo > hi {
                return Err(Error::BadSource);
            }
        }
        emit(
            "envelope",
            vec![
                id.clone(),
                evidence.valid[0].into(),
                evidence.valid[1].into(),
                evidence.known[0].into(),
                evidence.known[1].into(),
            ],
        );
        emit("scopeOf", vec![id.clone(), evidence.scope]);
        for (claim, sign) in evidence.statements {
            emit("statement", vec![id.clone(), claim, u64::from(sign).into()]);
        }
        for (concept, entity, sign) in evidence.mappings {
            emit(
                "mappingRecord",
                vec![id.clone(), concept, entity, u64::from(sign).into()],
            );
        }
    }
    seen.clear();
    for rule in ledger.rules {
        if !seen.insert(rule.id.clone())
            || base.rows.iter().any(|(name, args)| {
                matches!(name.as_str(), "ruleHead" | "premise")
                    && args.first() == Some(snapshot)
                    && args.get(1) == Some(&rule.id)
            })
        {
            return Err(Error::BadPackage);
        }
        emit(
            "ruleHead",
            vec![snapshot.clone(), rule.id.clone(), rule.head],
        );
        for premise in rule.premises {
            emit("premise", vec![snapshot.clone(), rule.id.clone(), premise]);
        }
    }
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{interpreter::Evaluator, package::Row, plan::Plan};
    fn n(args: &[u64]) -> Vec<Nat> {
        args.iter().copied().map(Nat::from).collect()
    }
    fn fixture() -> Vec<Row> {
        let mut p=Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        let id = ObjectId::Name("ledger".into());
        p.objects.push((id.clone(),br#"{"snapshot":1,"evidence":[
            {"id":0,"scope":0,"valid":[0,3],"known":[0,3],"statements":[[0,true],[1,true]],"mappings":[[1,2,true],[1,3,true]]},
            {"id":1,"scope":0,"valid":[1,2],"known":[1,2],"statements":[[1,false],[2,false]],"mappings":[[1,2,false]]}
        ],"rules":[{"id":0,"head":2,"premises":[0]},{"id":1,"head":3,"premises":[4]},
            {"id":2,"head":4,"premises":[3]}]}"#.to_vec()));
        assert_eq!(
            import(&p, &1.into(), &id, "review/1", |_, _, _, _| false),
            Err(Error::BadSource)
        );
        let records = import(&p, &1.into(), &id, "review/1", |_, _, _, _| true).unwrap();
        let mut rows = Vec::new();
        for src in records {
            assert_eq!(src.1, id);
            assert_eq!(src.3, Nat::from(p.objects[0].1.len() as u64));
            rows.push(src.0);
        }
        for (snap, v, k) in [(0, 1, 0), (1, 1, 1), (2, 2, 1), (3, 1, 2)] {
            rows.push(("asOf".into(), n(&[snap, v, k])));
            rows.push(("enabledIn".into(), n(&[snap, 0])));
        }
        rows
    }

    #[test]
    fn mapping_conflicts_are_specific_to_object_and_both_windows() {
        let plan = Plan::embedded().unwrap();
        let ids = n(&[0, 1, 2, 3, 4]);
        let ev = Evaluator::new(&plan, &ids, &fixture(), 3_000_000).unwrap();
        for snap in 0..=3 {
            assert_eq!(ev.member("R58", &n(&[snap, 1, 2])), Ok(snap != 1));
            assert_eq!(ev.member("R73", &n(&[snap, 1, 2])), Ok(snap == 1));
            assert_eq!(ev.member("R58", &n(&[snap, 1, 3])), Ok(true));
        }
    }

    #[test]
    fn derived_support_and_refutation_coexist_but_a_cycle_has_no_seed() {
        let plan = Plan::embedded().unwrap();
        let ids = n(&[0, 1, 2, 3, 4]);
        let rows = fixture();
        let ev = Evaluator::new(&plan, &ids, &rows, 3_000_000).unwrap();
        for (claim, state) in [(0, 1), (1, 3), (2, 2), (3, 0)] {
            for code in 0..=3 {
                assert_eq!(ev.member("R46", &n(&[1, claim, code])), Ok(state == code));
            }
        }
        assert_eq!(ev.member("R45", &n(&[1, 0, 2])), Ok(true));
        assert_eq!(ev.member("R47", &n(&[1, 2])), Ok(true));
        assert_eq!(ev.member("R78", &n(&[1, 2])), Ok(true));
        assert_eq!(ev.member("R47", &n(&[1, 3])), Ok(false));
        let mut disabled = rows;
        disabled.retain(|r| *r != ("enabledIn".into(), n(&[1, 0])));
        let other = Evaluator::new(&plan, &ids, &disabled, 3_000_000).unwrap();
        assert_eq!(other.member("R47", &n(&[1, 2])), Ok(false));
    }
}
