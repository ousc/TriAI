//! A signed decision record may point to an exact archived quotation.
//! The original span backs all three quote predicates. The issuer's record
//! remains an additional source for the reason's polarity and chosen option.
use super::approvals::archived;
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    decision: Nat,
    object: Nat,
    adopted: Nat,
    considered: Vec<Nat>,
    dependencies: Vec<Nat>,
    objections: Vec<(Nat, Nat, Nat)>,
    reasons: Vec<Reason>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reason {
    evidence: Nat,
    choice: Nat,
    reason: Nat,
    sign: bool,
    quote: Option<Quote>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quote {
    object: ObjectId,
    fragment: Nat,
    start: usize,
    end: usize,
    text: String,
}

fn evidence(p: &Package, id: &Nat) -> bool {
    // The envelope and scope have already been admitted by the claims importer.
    ["scopeOf", "envelope"].iter().all(|name| {
        p.sources.iter().any(|(row, object, _, _, _)| {
            row.0 == *name
                && row.1.first() == Some(id)
                && p.rows.contains(row)
                && archived(p, object).is_ok()
        })
    })
}

pub fn import(
    base: &Package,
    id: &ObjectId,
    producer: &str,
    verify: impl FnOnce(&Package, &ObjectId, &str, &[u8]) -> bool,
) -> Result<Vec<Source>, Error> {
    let bytes = archived(base, id)?;
    if producer.trim().is_empty() || !verify(base, id, producer, bytes) {
        return Err(Error::BadSource);
    }
    let d: Decision = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
    if !d.considered.contains(&d.adopted) {
        return Err(Error::BadPackage);
    }
    let mut result = BTreeSet::new();
    let record = |name: &str, args: Vec<Nat>| -> Source {
        (
            (name.into(), args),
            id.clone(),
            0.into(),
            Nat::from(bytes.len() as u64),
            producer.into(),
        )
    };
    result.insert(record("decisionObject", vec![d.decision.clone(), d.object]));
    result.insert(record("adopted", vec![d.decision.clone(), d.adopted]));
    for option in &d.considered {
        result.insert(record(
            "considered",
            vec![d.decision.clone(), option.clone()],
        ));
    }
    for assumption in d.dependencies {
        result.insert(record("dependsOn", vec![d.decision.clone(), assumption]));
    }
    for (ev, reason, alternative) in d.objections {
        if !d.considered.contains(&alternative) || !evidence(base, &ev) {
            return Err(Error::BadSource);
        }
        result.insert(record(
            "arguesAgainst",
            vec![ev, reason, d.decision.clone(), alternative],
        ));
    }
    for r in d.reasons {
        if !d.considered.contains(&r.choice) || !evidence(base, &r.evidence) {
            return Err(Error::BadSource);
        }
        let args = vec![
            r.evidence.clone(),
            d.decision.clone(),
            r.choice,
            r.reason.clone(),
            u64::from(r.sign).into(),
        ];
        result.insert(record("reasonStatement", args.clone()));
        if let Some(q) = r.quote {
            let raw = archived(base, &q.object)?;
            let lo = Nat::from(q.start as u64);
            let hi = Nat::from(q.end as u64);
            if q.text.trim().is_empty()
                || raw.get(q.start..q.end) != Some(q.text.as_bytes())
                || !base.sources.iter().any(|(row, key, start, end, _)| {
                    row.0 == "rangeAtDoc"
                        && row.1.first() == Some(&q.fragment)
                        && *key == q.object
                        && *start <= lo
                        && hi <= *end
                        && base.rows.contains(row)
                })
            {
                return Err(Error::BadSource);
            }
            for (name, params) in [
                ("reasonStatement", args),
                ("directQuote", vec![q.fragment.clone(), r.reason]),
                ("quotedAt", vec![r.evidence, q.fragment]),
            ] {
                result.insert((
                    (name.into(), params),
                    q.object.clone(),
                    lo.clone(),
                    hi.clone(),
                    producer.into(),
                ));
            }
        }
    }
    Ok(result.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::claims;
    use triai_core::{interpreter::Evaluator, plan::Plan};
    fn key(s: &str) -> ObjectId {
        ObjectId::Name(s.into())
    }
    fn n(args: &[u64]) -> Vec<Nat> {
        args.iter().copied().map(Nat::from).collect()
    }
    fn fixture() -> Package {
        let mut p=Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        p.objects=vec![
            (key("doc"),b"# stable reads\r\n".to_vec()),
            (key("ledger"),br#"{"snapshot":0,"rules":[],"evidence":[
                {"id":0,"scope":2,"valid":[0,3],"known":[0,3],"statements":[[1,true],[2,false]],"mappings":[]},
                {"id":1,"scope":2,"valid":[0,3],"known":[1,3],"statements":[],"mappings":[]}
            ]}"#.to_vec()),
            (key("decision"),br#"{"decision":1,"object":3,"adopted":2,"considered":[2,3],
                "dependencies":[2],"objections":[[0,1,3]],"reasons":[
                    {"evidence":0,"choice":2,"reason":0,"sign":true,"quote":{"object":"doc","fragment":1,"start":2,"end":14,"text":"stable reads"}},
                    {"evidence":1,"choice":2,"reason":0,"sign":false},
                    {"evidence":0,"choice":3,"reason":0,"sign":false}
            ]}"#.to_vec()),
        ];
        p.rows.push(("rangeAtDoc".into(), n(&[1, 2])));
        p.sources.push((
            p.rows[0].clone(),
            key("doc"),
            0.into(),
            16.into(),
            "markdown/1".into(),
        ));
        p.rows.push(("docRange".into(), n(&[2, 0, 3])));
        for snap in [0, 1] {
            p.rows.push(("asOf".into(), n(&[snap, 1, snap])));
            p.rows.push(("releaseNo".into(), n(&[snap, snap])));
            p.rows.push(("enabledIn".into(), n(&[snap, 2])));
        }
        for src in
            claims::import(&p, &0.into(), &key("ledger"), "claims/1", |_, _, _, _| true).unwrap()
        {
            p.rows.push(src.0.clone());
            p.sources.push(src);
        }
        p
    }
    fn load(p: &Package) -> Result<Vec<Source>, Error> {
        import(p, &key("decision"), "author/1", |_, _, _, _| true)
    }
    #[test]
    fn same_span_supports_replay_until_the_counterstatement_arrives() {
        let mut p = fixture();
        let sources = load(&p).unwrap();
        assert_eq!(
            sources
                .iter()
                .filter(|s| s.1 == key("doc") && s.2 == 2.into() && s.3 == 14.into())
                .count(),
            3
        );
        p.rows.extend(sources.into_iter().map(|s| s.0));
        p.rows.sort();
        p.rows.dedup();
        assert!(!p.rows.iter().any(|r| r.0 == "rejected"));
        let plan = Plan::embedded().unwrap();
        let ev = Evaluator::new(&plan, &p.ids, &p.rows, 5_000_000).unwrap();
        for (snap, choice, reason, state) in
            [(0, 2, 0, 1), (1, 2, 0, 3), (0, 3, 0, 2), (0, 2, 1, 0)]
        {
            assert_eq!(
                ev.member("R79", &n(&[snap, 1, choice, reason, state])),
                Ok(true)
            );
        }
        assert_eq!(ev.member("R80", &n(&[0, 3, 1, 2, 0, 1, 0])), Ok(true));
        assert_eq!(ev.member("R62", &n(&[0, 3, 1, 2, 0, 1])), Ok(true));
        assert_eq!(ev.member("R62", &n(&[1, 3, 1, 2, 0, 1])), Ok(false));
        assert_eq!(ev.member("R67", &n(&[0, 1, 3, 1])), Ok(true));
        assert_eq!(ev.member("R74", &n(&[0, 1, 1, 3])), Ok(true));
        p.rows.push(("statement".into(), n(&[0, 2, 1])));
        let conflict = Evaluator::new(&plan, &p.ids, &p.rows, 5_000_000).unwrap();
        assert_eq!(conflict.member("R74", &n(&[0, 1, 1, 3])), Ok(false));
    }
    #[test]
    fn altered_or_out_of_fragment_text_is_refused() {
        let mut p = fixture();
        p.objects[0].1[2] = b'X';
        assert_eq!(load(&p), Err(Error::BadSource));
        p.objects[0].1[2] = b's';
        p.sources[0].3 = 13.into();
        assert_eq!(load(&p), Err(Error::BadSource));
    }
}
