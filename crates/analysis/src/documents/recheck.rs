//! Range subscriptions are captured even when the old lookup returned no
//! rows. Expand them over BOTH manifests before comparing the snapshots.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{Error, Nat, ObjectId, Source},
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Key,
    Range,
    Rule,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub step: Nat,
    pub kind: Kind,
    pub dependency: Nat,
    /// Original hits are diagnostic. A miss still subscribes the reader.
    pub hits: Vec<Nat>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub query: Nat,
    pub fragment: Nat,
    pub probes: Vec<Probe>,
}

pub struct Log {
    pub object: (ObjectId, Vec<u8>),
    pub sources: Vec<Source>,
}

impl Subscription {
    /// The resolver supplies the range membership from both frozen manifests.
    /// Failure is distinct from an empty range and cannot yield a partial log.
    pub fn capture(
        &self,
        change: &Nat,
        producer: &str,
        mut expand: impl FnMut(&Nat) -> Result<(BTreeSet<Nat>, BTreeSet<Nat>), Error>,
    ) -> Result<Log, Error> {
        if producer.trim().is_empty() {
            return Err(Error::BadSource);
        }
        let mut rows =
            BTreeSet::from([("tracks", vec![self.query.clone(), self.fragment.clone()])]);
        let mut ranges = Vec::new();
        for probe in &self.probes {
            rows.insert(("queryStep", vec![self.query.clone(), probe.step.clone()]));
            let dep = &probe.dependency;
            let kind = match probe.kind {
                Kind::Key => 0u64,
                Kind::Range => {
                    let (old, new) = expand(dep)?;
                    for key in old.union(&new) {
                        rows.insert(("rangeKey", vec![dep.clone(), key.clone()]));
                    }
                    ranges.push((dep, old, new));
                    1
                }
                Kind::Rule => 2,
            };
            rows.insert(("probe", vec![probe.step.clone(), kind.into(), dep.clone()]));
        }
        let bytes = serde_json::to_vec(&(change, self, ranges)).map_err(|_| Error::BadSource)?;
        let id = ObjectId::Name(format!("{:x}", Sha256::digest(&bytes)));
        let sources = rows
            .into_iter()
            .map(|(table, args)| {
                (
                    (table.into(), args),
                    id.clone(),
                    0.into(),
                    Nat::from(bytes.len() as u64),
                    producer.into(),
                )
            })
            .collect();
        Ok(Log {
            object: (id, bytes),
            sources,
        })
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Work {
    pub fragments: BTreeSet<Nat>,
    pub claims: BTreeSet<(Nat, Nat)>,
    pub lost_links: BTreeSet<(Nat, Nat)>,
}

impl Work {
    /// The evaluator includes the subscriptions and the two release manifests.
    /// Keep newly satisfiable unresolved lookups even if no claim was published.
    pub fn collect(
        ev: &Evaluator<'_>,
        change: &Nat,
        subscriptions: &[Subscription],
        claims: &[(Nat, Nat)],
        old_links: &[(Nat, Nat)],
    ) -> Result<Self, EvalError> {
        let mut work = Self::default();
        for s in subscriptions {
            if ev.member("R52", &[change.clone(), s.query.clone()])? {
                work.fragments.insert(s.fragment.clone());
            }
        }
        for (fragment, claim) in claims {
            if ev.member("R64", &[change.clone(), fragment.clone(), claim.clone()])? {
                work.fragments.insert(fragment.clone());
                work.claims.insert((fragment.clone(), claim.clone()));
            }
        }
        for (fragment, object) in old_links {
            if ev.member("R75", &[change.clone(), fragment.clone(), object.clone()])? {
                work.fragments.insert(fragment.clone());
                work.lost_links.insert((fragment.clone(), object.clone()));
            }
        }
        Ok(work)
    }

    /// Stage all refreshed imports before exposing any of them to publication.
    pub fn reparse<T, E>(
        &self,
        mut parse: impl FnMut(&Nat) -> Result<T, E>,
    ) -> Result<Vec<(Nat, T)>, E> {
        self.fragments
            .iter()
            .map(|id| parse(id).map(|v| (id.clone(), v)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{package::Row, plan::Plan};
    fn row(name: &str, nums: &[u64]) -> Row {
        (name.into(), nums.iter().copied().map(Nat::from).collect())
    }
    fn sub(id: u64, dep: u64, kind: Kind) -> Subscription {
        Subscription {
            query: id.into(),
            fragment: id.into(),
            probes: vec![Probe {
                step: id.into(),
                kind,
                dependency: dep.into(),
                hits: vec![],
            }],
        }
    }
    #[test]
    fn new_entity_in_previously_empty_scope_reopens_only_its_reader() {
        let subs = [sub(1, 2, Kind::Range), sub(2, 0, Kind::Key)];
        let mut rows = vec![
            row("baseline", &[0, 0]),
            row("proposed", &[0, 1]),
            row("manifestAt", &[0, 2]),
            row("manifestAt", &[1, 3]),
            row("rangeAtDoc", &[1, 2]),
            row("docRange", &[2, 0, 3]),
            row("releaseNo", &[0, 0]),
            row("taskInput", &[0, 1]),
            row("candidateItem", &[0, 3, 2]),
            row("published", &[0, 3]),
            row("tagAt", &[3, 1]),
            row("category", &[0, 1]),
        ];
        for s in &subs {
            let log = s
                .capture(&0.into(), "reader/1", |_| {
                    Ok((BTreeSet::new(), BTreeSet::from([3.into()])))
                })
                .unwrap();
            assert!(log.sources.iter().all(|src| src.1 == log.object.0));
            rows.extend(log.sources.into_iter().map(|src| src.0));
        }
        let plan = Plan::embedded().unwrap();
        let ids = row("ids", &[0, 1, 2, 3]).1;
        let run = |rows: &[Row]| {
            let ev = Evaluator::new(&plan, &ids, rows, 4_000_000).unwrap();
            assert_eq!(ev.member("R44", &[1.into(), 2.into()]), Ok(true));
            Work::collect(
                &ev,
                &0.into(),
                &subs,
                &[(1.into(), 2.into())],
                &[(1.into(), 3.into())],
            )
            .unwrap()
        };
        assert_eq!(run(&rows), Work::default());
        rows.push(row("attributeAt", &[1, 3, 2]));
        let queue = run(&rows);
        assert_eq!(queue.fragments, BTreeSet::from([1.into()]));
        assert_eq!(queue.claims, BTreeSet::from([(1.into(), 2.into())]));
        assert!(queue.lost_links.is_empty());
        let newly_matching = queue
            .reparse(|id| Ok::<_, Error>(*id == Nat::from(1)))
            .unwrap();
        assert_eq!(newly_matching, vec![(1.into(), true)]);
        assert!(
            subs[0]
                .capture(&0.into(), "reader/1", |_| Err(Error::BadSource))
                .is_err()
        );
        let exhausted = Evaluator::new(&plan, &ids, &rows, 0).unwrap();
        assert_eq!(
            Work::collect(&exhausted, &0.into(), &subs, &[], &[]),
            Err(EvalError::Budget)
        );
    }
}
