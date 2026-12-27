//! Declaration similarity supplies candidates only. A separate reviewer signs
//! correspondence and call-site votes for a specific pair of manifests.
use super::approvals::{Authority, Role, archived};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Error, Nat, ObjectId, Package, Source, identity_key};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    id: Nat,
    kind: Nat,
    signature: Option<Vec<u8>>,
    body: Option<Vec<u8>>,
    scope: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    change: Nat,
    old: Nat,
    new: Nat,
    before: Vec<Declaration>,
    after: Vec<Declaration>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    archive: ObjectId,
    reviewer: String,
    mappings: Vec<(Nat, Nat, Nat, bool)>,
    votes: Vec<(Nat, Nat, Nat, bool)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Certificate {
    archive: ObjectId,
    decision: ObjectId,
    issuer: String,
}

pub struct Input<'a> {
    pub base: &'a Package,
    pub archive: &'a ObjectId,
    pub decision: Option<&'a ObjectId>,
    pub coverage: Option<&'a ObjectId>,
}

impl Input<'_> {
    /// Content IDs come from the workspace allocation pass. Each feature uses
    /// exact bytes, and the scope key stores outer-to-inner names in order.
    pub fn project(
        &self,
        host: &dyn Authority,
        mut resolve: impl FnMut(&[u8]) -> Option<Nat>,
    ) -> Result<Vec<Source>, Error> {
        let p = self.base;
        let bytes = archived(p, self.archive)?;
        let a: Archive = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
        let contains = |name: &str, args: Vec<Nat>| p.rows.contains(&(name.into(), args));
        if !contains("baseline", vec![a.change.clone(), a.old.clone()])
            || !contains("proposed", vec![a.change.clone(), a.new.clone()])
            || [&a.old, &a.new].iter().any(|side| {
                !p.rows
                    .iter()
                    .any(|(name, args)| name == "manifestAt" && args.first() == Some(*side))
            })
            || contains("completeOccurrenceMap", vec![a.change.clone()])
        {
            return Err(Error::BadPackage);
        }
        let mut sources = BTreeSet::new();
        let mut emit = |table: &str, args: Vec<Nat>, id: &ObjectId, len: usize, version: &str| {
            sources.insert((
                (table.into(), args),
                id.clone(),
                0.into(),
                Nat::from(len as u64),
                version.into(),
            ));
        };
        emit(
            "weights",
            vec![a.change.clone(), 1.into(), 1.into(), 1.into(), 2.into()],
            self.archive,
            bytes.len(),
            "migration/1",
        );
        let mut contents = BTreeMap::new();
        let mut identifiers = BTreeMap::new();
        let mut features = BTreeMap::new();
        for (snap, declarations) in [(&a.old, a.before), (&a.new, a.after)] {
            let mut seen = BTreeSet::new();
            for d in declarations {
                if !seen.insert(d.id.clone()) {
                    return Err(Error::BadPackage);
                }
                emit(
                    "declKind",
                    vec![snap.clone(), d.id.clone(), d.kind],
                    self.archive,
                    bytes.len(),
                    "migration/1",
                );
                let scope = d.scope.map(|names| identity_key(&names).into_bytes());
                for (part, value) in [d.signature, d.body, scope].into_iter().enumerate() {
                    let Some(raw) = value else {
                        continue;
                    };
                    let content = resolve(&raw).ok_or(Error::BadPackage)?;
                    if contents
                        .insert(content.clone(), raw.clone())
                        .is_some_and(|old| old != raw)
                        || identifiers
                            .insert(raw, content.clone())
                            .is_some_and(|old| old != content)
                        || features
                            .insert((d.id.clone(), part), content.clone())
                            .is_some_and(|old| old != content)
                    {
                        return Err(Error::BadPackage);
                    }
                    emit(
                        "feature",
                        vec![d.id.clone(), Nat::from(part as u64), content],
                        self.archive,
                        bytes.len(),
                        "migration/1",
                    );
                }
            }
        }
        if let Some(id) = self.decision {
            let signed = archived(p, id)?;
            let decision: Decision =
                serde_json::from_slice(signed).map_err(|_| Error::BadSource)?;
            if decision.archive != *self.archive
                || decision.reviewer.trim().is_empty()
                || !host.authorized(p, Role::Reviewer, &decision.reviewer, id, signed)
            {
                return Err(Error::BadSource);
            }
            let evidenced = |ev: &Nat| {
                p.sources.iter().any(|(row, key, _, _, _)| {
                    row.0 == "envelope"
                        && row.1.first() == Some(ev)
                        && p.rows.contains(row)
                        && archived(p, key).is_ok()
                })
            };
            for (ev, left, right, sign) in decision.mappings {
                if !evidenced(&ev) {
                    return Err(Error::BadSource);
                }
                emit(
                    "judgement",
                    vec![
                        ev,
                        a.old.clone(),
                        left,
                        a.new.clone(),
                        right,
                        u64::from(sign).into(),
                    ],
                    id,
                    signed.len(),
                    "migration-review/1",
                );
            }
            for (ev, site, dest, sign) in decision.votes {
                if !evidenced(&ev) {
                    return Err(Error::BadSource);
                }
                emit(
                    "migrationAdvice",
                    vec![ev, a.change.clone(), site, dest, u64::from(sign).into()],
                    id,
                    signed.len(),
                    "migration-review/1",
                );
            }
        }
        if let Some(id) = self.coverage {
            let proof = archived(p, id)?;
            let cert: Certificate = serde_json::from_slice(proof).map_err(|_| Error::BadSource)?;
            if cert.archive != *self.archive
                || Some(&cert.decision) != self.decision
                || cert.issuer.trim().is_empty()
                || !host.authorized(p, Role::Issuer, &cert.issuer, id, proof)
            {
                return Err(Error::BadSource);
            }
            emit(
                "completeOccurrenceMap",
                vec![a.change],
                id,
                proof.len(),
                "migration-coverage/1",
            );
        }
        Ok(sources.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{interpreter::Evaluator, package::Row, plan::Plan};
    struct Host;
    impl Authority for Host {
        fn authorized(&self, _: &Package, role: Role, user: &str, _: &ObjectId, _: &[u8]) -> bool {
            matches!(
                (role, user),
                (Role::Reviewer, "editor") | (Role::Issuer, "coverage")
            )
        }
    }
    fn key(name: &str) -> ObjectId {
        ObjectId::Name(name.into())
    }
    fn n(v: &[u64]) -> Vec<Nat> {
        v.iter().copied().map(Nat::from).collect()
    }
    fn fixture(votes: &[[u64; 3]]) -> Package {
        let mut p=Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        let choices = votes
            .iter()
            .map(|[site, dest, sign]| (0, *site, *dest, *sign == 1))
            .collect::<Vec<_>>();
        let decision = serde_json::json!({"archive":"pair","reviewer":"editor","mappings":[[0,0,3,true],[0,0,4,true],[0,1,2,true]],"votes":choices});
        p.objects = vec![
            (
                key("pair"),
                br#"{"change":0,"old":0,"new":1,
            "before":[{"id":0,"kind":0,"signature":[65],"body":[66],"scope":["lib"]}],
            "after":[{"id":3,"kind":0,"signature":[65],"body":[67],"scope":["lib"]},
                     {"id":4,"kind":0,"signature":[65],"body":[68],"scope":["lib"]}]}"#
                    .to_vec(),
            ),
            (key("review"), serde_json::to_vec(&decision).unwrap()),
            (
                key("cert"),
                br#"{"archive":"pair","decision":"review","issuer":"coverage"}"#.to_vec(),
            ),
            (key("clock"), vec![1]),
        ];
        let mut add = |name: &str, args: &[u64]| p.rows.push((name.into(), n(args)));
        add("baseline", &[0, 0]);
        add("proposed", &[0, 1]);
        add("manifestAt", &[0, 0]);
        add("manifestAt", &[1, 1]);
        add("asOf", &[1, 1, 1]);
        add("envelope", &[0, 0, 2, 0, 2]);
        add("validTarget", &[0]);
        add("targetUnit", &[0, 0]);
        add("memberOf", &[0, 0]);
        add("buildPath", &[0, 0, 0]);
        add("fileIn", &[0, 0, 0, 0]);
        add("byteSize", &[0, 1]);
        add("rangeAt", &[0, 0, 0, 1]);
        add("rangeAt", &[1, 0, 0, 1]);
        add("lexical", &[0, 0, 0]);
        add("lexical", &[1, 0, 1]);
        add("spelling", &[0, 1, 0]);
        add("spelling", &[1, 1, 0]);
        add("completeScope", &[0, 1]);
        add("occurrenceKey", &[0, 1]);
        add("completeScope", &[1, 2]);
        p.sources.push((
            ("envelope".into(), n(&[0, 0, 2, 0, 2])),
            key("clock"),
            0.into(),
            1.into(),
            "clock/1".into(),
        ));
        p
    }
    fn project(p: &Package, review: bool, cert: bool) -> Vec<Row> {
        let review_id = key("review");
        let cert_id = key("cert");
        let input = Input {
            base: p,
            archive: &key("pair"),
            decision: review.then_some(&review_id),
            coverage: cert.then_some(&cert_id),
        };
        let mut rows = p.rows.clone();
        rows.extend(
            input
                .project(&Host, |bytes| match bytes {
                    b"A" => Some(0.into()),
                    b"B" => Some(1.into()),
                    b"C" => Some(2.into()),
                    b"D" => Some(3.into()),
                    br#"["lib"]"# => Some(4.into()),
                    _ => None,
                })
                .unwrap()
                .into_iter()
                .map(|s| s.0),
        );
        rows
    }
    #[test]
    fn matching_features_retain_ties_without_judgements() {
        let p = fixture(&[]);
        let rows = project(&p, false, false);
        let plan = Plan::embedded().unwrap();
        let ev = Evaluator::new(&plan, &p.ids, &rows, 20_000_000).unwrap();
        for dest in [3, 4] {
            assert_eq!(ev.member("R50", &n(&[0, 0, dest])), Ok(true));
            assert_eq!(ev.member("R49", &n(&[0, 0, dest, 1])), Ok(false));
        }
    }
    #[test]
    fn split_requires_one_unopposed_vote_and_complete_deletion_coverage() {
        let plan = Plan::embedded().unwrap();
        for (votes, expected) in [
            (vec![], [false, false, true]),
            (vec![[1, 3, 1]], [true, false, false]),
            (vec![[1, 3, 1], [1, 3, 0]], [false, true, false]),
            (vec![[1, 3, 1], [1, 4, 1]], [false, true, false]),
        ] {
            let p = fixture(&votes);
            let mut rows = project(&p, true, true);
            let ev = Evaluator::new(&plan, &p.ids, &rows, 20_000_000).unwrap();
            assert_eq!(ev.member("R83", &n(&[0, 1, 3])), Ok(expected[0]));
            for (name, want) in [
                ("R84", expected[1]),
                ("R85", expected[2]),
                ("R53", expected[0]),
            ] {
                assert_eq!(ev.member(name, &n(&[0, 1])), Ok(want));
            }
            let mut removed = rows.clone();
            removed.retain(|r| r.0 != "judgement" || r.1[2] != Nat::from(1));
            let deletion = Evaluator::new(&plan, &p.ids, &removed, 20_000_000).unwrap();
            assert_eq!(deletion.member("R70", &n(&[0, 1])), Ok(true));
            rows.push(("occurrenceKey".into(), n(&[1, 2])));
            let mapped = Evaluator::new(&plan, &p.ids, &rows, 20_000_000).unwrap();
            assert_eq!(mapped.member("R70", &n(&[0, 1])), Ok(false));
            removed.retain(|r| r.0 != "completeOccurrenceMap");
            let unknown = Evaluator::new(&plan, &p.ids, &removed, 20_000_000).unwrap();
            assert_eq!(unknown.member("R70", &n(&[0, 1])), Ok(false));
            rows.retain(|r| {
                r.0 != "completeOccurrenceMap" && *r != ("completeScope".into(), n(&[1, 2]))
            });
            let partial = Evaluator::new(&plan, &p.ids, &rows, 20_000_000).unwrap();
            assert_eq!(partial.member("R70", &n(&[0, 1])), Ok(false));
            assert_eq!(partial.member("R53", &n(&[0, 1])), Ok(false));
        }
    }
}
