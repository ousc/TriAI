//! Trusted scope-coverage reports. Neither syntax hits nor a unique candidate
//! replace an independent assertion from each producer.
use std::collections::BTreeMap;
use triai_core::package::{Nat, Row};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Lookup {
    pub target: Nat,
    pub reference: Nat,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Layer {
    Syntax,
    Semantics,
    Dependencies,
}

#[derive(Clone, Debug)]
pub struct Evidence {
    pub lookup: Lookup,
    pub layer: Layer,
    pub input: [u8; 32],
    pub producer_version: String,
    pub report_key: String,
    pub complete: bool,
}

#[derive(Default)]
pub struct Certificates {
    entries: BTreeMap<Lookup, ([u8; 32], BTreeMap<Layer, Evidence>)>,
}

impl Certificates {
    /// Called on every change to the lookup's own inputs and search ranges.
    /// An unrelated file must not enter that fingerprint.
    pub fn select(&mut self, key: Lookup, input: [u8; 32]) {
        let entry = self
            .entries
            .entry(key)
            .or_insert_with(|| (input, BTreeMap::new()));
        if entry.0 != input {
            *entry = (input, BTreeMap::new());
        }
    }
    /// Reject stale reports. A same-input failure supersedes earlier success.
    pub fn observe(&mut self, evidence: Evidence) -> bool {
        let Some((current, by_layer)) = self.entries.get_mut(&evidence.lookup) else {
            return false;
        };
        if *current != evidence.input {
            return false;
        }
        if evidence.producer_version.trim().is_empty() || evidence.report_key.trim().is_empty() {
            by_layer.remove(&evidence.layer);
            return false;
        }
        by_layer.insert(evidence.layer, evidence);
        true
    }
    pub fn certificate(&self, key: &Lookup) -> Option<(Row, [&Evidence; 3])> {
        let (_, reports) = self.entries.get(key)?;
        let proof = [
            reports.get(&Layer::Syntax)?,
            reports.get(&Layer::Semantics)?,
            reports.get(&Layer::Dependencies)?,
        ];
        proof.iter().all(|e| e.complete).then(|| {
            (
                (
                    "completeScope".into(),
                    vec![key.target.clone(), key.reference.clone()],
                ),
                proof,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{interpreter::Evaluator, plan::Plan};
    fn key(id: u64) -> Lookup {
        Lookup {
            target: 0.into(),
            reference: id.into(),
        }
    }
    fn ev(layer: Layer) -> Evidence {
        Evidence {
            lookup: key(1),
            layer,
            input: [1; 32],
            producer_version: "bridge/1".into(),
            report_key: "capture".into(),
            complete: true,
        }
    }
    #[test]
    fn incomplete_type_coverage_preserves_candidates_only() {
        let mut c = Certificates::default();
        c.select(key(1), [1; 32]);
        c.observe(ev(Layer::Syntax));
        c.observe(ev(Layer::Dependencies));
        c.observe(Evidence {
            complete: false,
            ..ev(Layer::Semantics)
        });
        assert!(c.certificate(&key(1)).is_none());
        let plan = Plan::embedded().unwrap();
        let domain: Vec<Nat> = (0..=2u64).map(Nat::from).collect();
        let mut rows = vec![];
        let mut add = |name: &str, values: &[u64]| {
            rows.push((
                name.to_owned(),
                values.iter().copied().map(Nat::from).collect::<Vec<_>>(),
            ))
        };
        add("targetUnit", &[0, 0]);
        add("memberOf", &[0, 0]);
        add("buildPath", &[0, 0, 0]);
        add("validTarget", &[0]);
        add("fileIn", &[0, 0, 0, 0]);
        add("byteSize", &[0, 2]);
        for (id, role) in [(1, 1), (2, 0)] {
            add("rangeAt", &[id, 0, 0, 1]);
            add("lexical", &[id, 0, role]);
            add("spelling", &[id, 0, 0]);
        }
        let args = [0.into(), 1.into(), 2.into()];
        let before = Evaluator::new(&plan, &domain, &rows, 2_000_000).unwrap();
        assert_eq!(before.member("R09", &args), Ok(true));
        assert_eq!(before.member("R10", &args), Ok(false));
        c.observe(ev(Layer::Semantics));
        rows.push(c.certificate(&key(1)).unwrap().0);
        let after = Evaluator::new(&plan, &domain, &rows, 2_000_000).unwrap();
        assert_eq!(after.member("R10", &args), Ok(true));
    }
    #[test]
    fn changing_inputs_revoke_only_the_affected_key() {
        let mut c = Certificates::default();
        c.select(key(1), [1; 32]);
        for l in [Layer::Syntax, Layer::Semantics, Layer::Dependencies] {
            assert!(c.observe(ev(l)))
        }
        c.select(key(2), [3; 32]);
        assert!(c.certificate(&key(1)).is_some());
        c.select(key(1), [2; 32]);
        assert!(!c.observe(ev(Layer::Syntax)));
        assert!(c.certificate(&key(1)).is_none());
    }
}
