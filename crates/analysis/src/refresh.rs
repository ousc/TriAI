//! One-workspace, immutable analysis contributions. The publisher must still
//! compare the expected parent and revalidate the target under its write lock.
mod reads;
pub use reads::*;
mod subscriptions;
pub use subscriptions::Footprint;
pub(crate) use subscriptions::Subscribers;

use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    incremental::Patch,
    package::{Nat, Row},
    workspace::Target,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inputs {
    pub bytes: [u8; 32],
    pub grammar: String,
    pub compiler: String,
    pub options: [u8; 32],
    pub dependencies: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Probe {
    pub scope: Nat,
    pub namespace: Nat,
    pub name: Nat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contribution {
    pub inputs: Inputs,
    /// Every lookup is recorded, including those returning the empty set.
    pub probes: BTreeSet<Probe>,
    /// Archive object and original range for each fact (including certificates).
    pub facts: BTreeSet<(Row, String, usize, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    parts: BTreeMap<String, Contribution>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Stale,
    MissingOrExtra,
    WrongInputs,
    BadSource,
}

pub struct Refresh<'a> {
    previous: &'a Index,
    target: Target,
    requested: BTreeMap<String, Inputs>,
    dirty: BTreeSet<String>,
}

impl Index {
    pub fn plan(
        &self,
        target: &Target,
        requested: BTreeMap<String, Inputs>,
        changed: &BTreeSet<Probe>,
    ) -> Refresh<'_> {
        let dirty = requested
            .iter()
            .filter(|(key, inputs)| {
                self.parts.get(*key).is_none_or(|previous| {
                    &previous.inputs != *inputs || !previous.probes.is_disjoint(changed)
                })
            })
            .map(|(key, _)| key.clone())
            .collect();
        Refresh {
            previous: self,
            target: target.clone(),
            requested,
            dirty,
        }
    }

    pub fn sources(&self, row: &Row) -> BTreeSet<(&str, &str, usize, usize)> {
        let mut result = BTreeSet::new();
        for (producer, part) in &self.parts {
            for (r, key, lo, hi) in &part.facts {
                if r == row {
                    result.insert((producer.as_str(), key.as_str(), *lo, *hi));
                }
            }
        }
        result
    }
    fn rows(&self) -> BTreeSet<&Row> {
        self.parts
            .values()
            .flat_map(|p| p.facts.iter().map(|f| &f.0))
            .collect()
    }
}

impl Refresh<'_> {
    pub fn required(&self) -> &BTreeSet<String> {
        &self.dirty
    }

    /// Input is the full set of replacements, never a best-effort subset.
    pub fn finish(
        self,
        current: &Target,
        updates: BTreeMap<String, Contribution>,
        ids: Vec<Nat>,
    ) -> Result<(Index, Patch), Error> {
        if current != &self.target {
            return Err(Error::Stale);
        }
        if !updates.keys().eq(self.dirty.iter()) {
            return Err(Error::MissingOrExtra);
        }
        let mut parts = self.previous.parts.clone();
        parts.retain(|k, _| self.requested.contains_key(k));
        for (producer, part) in updates {
            if Some(&part.inputs) != self.requested.get(&producer) {
                return Err(Error::WrongInputs);
            }
            if producer.is_empty()
                || part
                    .facts
                    .iter()
                    .any(|(_, key, lo, hi)| key.is_empty() || lo > hi)
            {
                return Err(Error::BadSource);
            }
            parts.insert(producer, part);
        }
        let next = Index { parts };
        let old = self.previous.rows();
        let new = next.rows();
        let remove = old.difference(&new).map(|r| (*r).clone()).collect();
        let insert = new.difference(&old).map(|r| (*r).clone()).collect();
        Ok((
            next,
            Patch {
                ids,
                insert,
                remove,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_probes_shared_honey_and_stale_generations() {
        let t = Target {
            generation: 1,
            fingerprint: "a".into(),
        };
        let probe = Probe {
            scope: 1.into(),
            namespace: 0.into(),
            name: 1.into(),
        };
        let input = Inputs {
            bytes: [1; 32],
            grammar: "g".into(),
            compiler: "c".into(),
            options: [2; 32],
            dependencies: [3; 32],
        };
        let row: Row = ("tokenRole".into(), vec![0.into(), 1.into()]);
        let cert: Row = ("completeScope".into(), vec![0.into(), 1.into()]);
        let a = Contribution {
            inputs: input.clone(),
            probes: [probe.clone()].into(),
            facts: [
                (row.clone(), "src".into(), 0, 1),
                (cert.clone(), "coverage".into(), 0, 1),
            ]
            .into(),
        };
        let b = Contribution {
            inputs: input.clone(),
            probes: BTreeSet::new(),
            facts: [(row.clone(), "other".into(), 0, 2)].into(),
        };
        let initial = Index::default();
        let ids = || vec![0.into(), 1.into()];
        let both = || BTreeMap::from([("a".into(), input.clone()), ("b".into(), input.clone())]);
        let (parent, _) = initial
            .plan(&t, both(), &BTreeSet::new())
            .finish(
                &t,
                [("a".into(), a.clone()), ("b".into(), b.clone())].into(),
                ids(),
            )
            .unwrap();
        let changed = [probe].into();
        let refresh = parent.plan(&t, both(), &changed);
        assert_eq!(refresh.required(), &BTreeSet::from(["a".to_owned()]));
        let newer = Target {
            generation: 2,
            ..t.clone()
        };
        assert_eq!(
            refresh.finish(&newer, BTreeMap::new(), ids()).unwrap_err(),
            Error::Stale
        );
        let empty = Contribution {
            facts: BTreeSet::new(),
            ..a
        };
        let (next, patch) = parent
            .plan(&newer, both(), &changed)
            .finish(&newer, [("a".into(), empty.clone())].into(), ids())
            .unwrap();
        assert_eq!(patch.remove, [cert]);
        assert!(patch.insert.is_empty());
        assert_eq!(next.sources(&row), [("b", "other", 0, 2)].into());
        let (rebuilt, _) = initial
            .plan(&newer, both(), &changed)
            .finish(&newer, [("a".into(), empty), ("b".into(), b)].into(), ids())
            .unwrap();
        assert_eq!(next, rebuilt);
        let (_, patch) = next
            .plan(&newer, BTreeMap::new(), &changed)
            .finish(&newer, BTreeMap::new(), ids())
            .unwrap();
        assert_eq!(patch.remove, [row]);
    }
}
