//! Positive Horn inference for one validated snapshot. Recompute after
//! retractions so an unseeded cycle cannot retain stale support.

use std::collections::{BTreeMap, BTreeSet};

/// Exact grounded body in active-domain order, plus the source rule ID.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step<I> {
    pub rule: I,
    pub head: I,
    pub body: Vec<I>,
}

impl<I> Step<I> {
    pub fn borrowed(&self) -> Step<&I> {
        Step { rule: &self.rule, head: &self.head, body: self.body.iter().collect() }
    }
}

#[derive(Debug)]
pub struct Horn<I> {
    positive: BTreeSet<I>,
    negative: BTreeSet<I>,
    heads: BTreeSet<(I, I)>,
    bodies: BTreeMap<I, BTreeSet<I>>,
    known: BTreeSet<I>,
    trace: Vec<Step<I>>,
}

impl<I: Ord + Clone> Horn<I> {
    /// The caller supplies both polarities after visibility and scope checks.
    /// Heads and premises each use (rule, atom) pairs from the same snapshot.
    pub fn new(
        supports: impl IntoIterator<Item = I>,
        refutations: impl IntoIterator<Item = I>,
        heads: impl IntoIterator<Item = (I, I)>,
        premises: impl IntoIterator<Item = (I, I)>,
    ) -> Self {
        Self::try_new(supports, refutations, heads, premises, || {
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap()
    }

    /// Charge before retaining each input and before expanding each ground
    /// rule. An interruption drops the entire partial closure and its trace.
    pub fn try_new<E>(
        supports: impl IntoIterator<Item = I>,
        refutations: impl IntoIterator<Item = I>,
        heads: impl IntoIterator<Item = (I, I)>,
        premises: impl IntoIterator<Item = (I, I)>,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut result = Self {
            known: BTreeSet::new(),
            positive: BTreeSet::new(),
            negative: BTreeSet::new(),
            heads: BTreeSet::new(),
            bodies: BTreeMap::new(),
            trace: Vec::new(),
        };
        for atom in supports {
            charge()?;
            result.known.insert(atom.clone());
            result.positive.insert(atom);
        }
        for atom in refutations {
            charge()?;
            result.negative.insert(atom);
        }
        for head in heads {
            charge()?;
            result.heads.insert(head);
        }
        for (rule, atom) in premises {
            charge()?;
            result.bodies.entry(rule).or_default().insert(atom);
        }
        result.saturate(&mut charge)?;
        charge()?;
        Ok(result)
    }

    fn saturate<E>(&mut self, charge: &mut impl FnMut() -> Result<(), E>) -> Result<(), E> {
        // Match Lean ground order (rule, head). After each step an earlier
        // rule may become ready, taking priority over already pending rules.
        let mut rules = Vec::new();
        let mut waiting: BTreeMap<&I, Vec<usize>> = BTreeMap::new();
        let mut missing = Vec::new();
        let mut ready = BTreeSet::new();
        for (rule, head) in &self.heads {
            charge()?;
            if self.known.contains(head) {
                continue;
            }
            let i = rules.len();
            rules.push((rule, head));
            missing.push(0usize);
            for atom in self.bodies.get(rule).into_iter().flatten() {
                charge()?;
                if !self.known.contains(atom) {
                    charge()?;
                    waiting.entry(atom).or_default().push(i);
                    missing[i] += 1;
                }
            }
            if missing[i] == 0 {
                charge()?;
                ready.insert(i);
            }
        }
        while let Some(i) = ready.pop_first() {
            charge()?;
            let (rule, head) = rules[i];
            if !self.known.insert(head.clone()) {
                continue; // Another justification already supplied this head.
            }
            let mut body = Vec::new();
            for atom in self.bodies.get(rule).into_iter().flatten() {
                charge()?;
                body.push(atom.clone());
            }
            charge()?;
            self.trace.push(Step {
                rule: rule.clone(),
                head: head.clone(),
                body,
            });
            for j in waiting.remove(head).into_iter().flatten() {
                charge()?;
                missing[j] -= 1;
                if missing[j] == 0 {
                    charge()?;
                    ready.insert(j);
                }
            }
        }
        Ok(())
    }

    /// R45 checks the full body even if another rule proved this head.
    pub fn applies(&self, rule: &I, claim: &I) -> bool {
        self.heads.contains(&(rule.clone(), claim.clone()))
            && self
                .bodies
                .get(rule)
                .into_iter()
                .flatten()
                .all(|p| self.known.contains(p))
    }

    /// R46 counts only direct support (bit 0) and refutation (bit 1).
    pub fn direct_state(&self, claim: &I) -> u8 {
        u8::from(self.positive.contains(claim)) | (u8::from(self.negative.contains(claim)) << 1)
    }

    /// R47 by Horn.certificateIff. A seed admits the empty trace.
    pub fn proved(&self, claim: &I) -> bool {
        self.known.contains(claim)
    }

    /// R78 retains derivability even in the presence of a refutation.
    pub fn conflict(&self, claim: &I) -> bool {
        self.negative.contains(claim) && self.proved(claim)
    }

    /// Complete deterministic trace. As in Lean, unrelated steps are allowed.
    pub fn trace(&self) -> &[Step<I>] {
        &self.trace
    }

    /// R47 asks whether a trace exists. To export a witness, walk backwards
    /// from its conclusion and retain only the steps on which it depends.
    /// None denotes no proof; an empty vector denotes direct support.
    pub fn certificate(&self, claim: &I) -> Option<Vec<Step<I>>> {
        self.try_certificate(claim, || Ok::<(), std::convert::Infallible>(()))
            .unwrap()
    }

    /// Bound the reverse proof walk as well as the copies of selected bodies.
    pub fn try_certificate<E>(
        &self,
        claim: &I,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Vec<Step<I>>>, E> {
        charge()?;
        if !self.proved(claim) {
            return Ok(None);
        }
        let mut required = BTreeSet::from([claim.clone()]);
        let mut trace = Vec::new();
        for step in self.trace.iter().rev() {
            charge()?;
            if required.remove(&step.head) {
                let mut body = Vec::new();
                for atom in &step.body {
                    charge()?;
                    required.insert(atom.clone());
                    body.push(atom.clone());
                }
                charge()?;
                trace.push(Step {
                    rule: step.rule.clone(),
                    head: step.head.clone(),
                    body,
                });
            }
        }
        for i in 0..trace.len() / 2 {
            charge()?;
            let other = trace.len() - i - 1;
            trace.swap(i, other);
        }
        charge()?;
        Ok(Some(trace))
    }

    fn replay(&self, trace: &[Step<I>]) -> Option<BTreeSet<I>> {
        // Check only against seeds and prior steps, never the cached closure.
        let mut facts = self.positive.clone();
        for step in trace {
            if !self.heads.contains(&(step.rule.clone(), step.head.clone()))
                || !self
                    .bodies
                    .get(&step.rule)
                    .into_iter()
                    .flatten()
                    .eq(&step.body)
                || !step.body.iter().all(|p| facts.contains(p))
                || !facts.insert(step.head.clone())
            {
                return None;
            }
        }
        Some(facts)
    }

    pub fn check(&self, trace: &[Step<I>]) -> bool {
        self.replay(trace).is_some()
    }

    pub fn certifies(&self, trace: &[Step<I>], claim: &I) -> bool {
        self.replay(trace)
            .is_some_and(|facts| facts.contains(claim))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_applicability_and_conflicts_after_seed_withdrawal() {
        use crate::{
            interpreter::Evaluator,
            package::{Nat, Row},
            plan::Plan,
        };
        fn r<const N: usize>(name: &str, values: [u64; N]) -> Row {
            (name.into(), values.map(Nat::from).to_vec())
        }
        let plan = Plan::embedded().unwrap();
        let ids = [0, 1, 2, 3, 4, 5].map(Nat::from);
        let mut rows = vec![
            r("asOf", [0, 0, 0]),
            r("asOf", [1, 0, 1]),
            r("scopeOf", [0, 0]),
            r("scopeOf", [1, 0]),
            r("envelope", [0, 0, 2, 0, 1]),
            r("envelope", [1, 0, 2, 0, 2]),
            r("statement", [0, 1, 1]),
            r("statement", [1, 1, 0]),
            r("statement", [1, 2, 0]),
        ];
        for s in [0, 1] {
            rows.push(r("enabledIn", [s, 0]));
            // 0 is unconditional. 1 and 2 form a cycle. Rule 4 has the
            // same head as 0 but an unsatisfied premise even before withdrawal.
            for (rule, head) in [(0, 0), (1, 1), (2, 2), (3, 3), (4, 0)] {
                rows.push(r("ruleHead", [s, rule, head]));
            }
            for (rule, atom) in [(1, 2), (2, 1), (3, 0), (3, 1), (3, 1), (3, 2), (4, 5)] {
                rows.push(r("premise", [s, rule, atom]));
            }
        }
        let e = Evaluator::new(&plan, &ids, &rows, 2_000_000).unwrap();
        for snap in [0, 1, 0] {
            let s = &ids[snap];
            let horn = e.snapshot_horn(s).unwrap();
            for (i, claim) in ids.iter().enumerate() {
                let state = match (snap, i) {
                    (0, 1) => 3,
                    (_, 1 | 2) => 2,
                    _ => 0,
                };
                let proved = i == 0 || (snap == 0 && i <= 3);
                let conflict = snap == 0 && (i == 1 || i == 2);
                assert_eq!(horn.direct_state(&claim), state);
                assert_eq!(horn.proved(&claim), proved);
                assert_eq!(horn.conflict(&claim), conflict);
                assert_eq!(
                    e.member(
                        "R46",
                        &[s.clone(), claim.clone(), Nat::from(u64::from(state))]
                    ),
                    Ok(true)
                );
                assert_eq!(e.member("R47", &[s.clone(), claim.clone()]), Ok(proved));
                let certificate = horn.certificate(&claim);
                assert_eq!(certificate.is_some(), proved);
                if let Some(steps) = certificate {
                    let bytes = serde_json::to_vec(&steps).unwrap();
                    let decoded: Vec<Step<Nat>> = serde_json::from_slice(&bytes).unwrap();
                    let trace: Vec<_> = decoded.iter().map(Step::borrowed).collect();
                    assert!(horn.certifies(&trace, &claim));
                }
                assert_eq!(e.member("R78", &[s.clone(), claim.clone()]), Ok(conflict));
                for (j, rule) in ids.iter().enumerate() {
                    let active = i == j && proved;
                    assert_eq!(horn.applies(&rule, &claim), active);
                    assert_eq!(
                        e.member("R45", &[s.clone(), rule.clone(), claim.clone()]),
                        Ok(active)
                    );
                }
            }
        }
    }

    fn step(rule: u8, head: u8, body: &[u8]) -> Step<u8> {
        Step {
            rule,
            head,
            body: body.to_vec(),
        }
    }

    #[test]
    fn conjunction_cycle_and_retraction() {
        let heads = [(1, 4), (2, 3), (3, 3)];
        let premises = [(1, 3), (2, 4), (3, 1), (3, 2), (3, 2)];
        let full = Horn::new([1, 2], [4], heads, premises);
        assert!(full.applies(&3, &3));
        assert!(full.applies(&2, &3));
        assert!(full.certifies(full.trace(), &4));
        assert_eq!(full.direct_state(&4), 2);
        assert!(full.conflict(&4));
        let withdrawn = Horn::new([1], [4], heads, premises);
        assert!(withdrawn.trace().is_empty());
        assert!(!withdrawn.applies(&3, &3));
        assert!(!withdrawn.proved(&4));
        assert!(!withdrawn.conflict(&4));
        assert!(!withdrawn.check(full.trace()));
        assert!(!withdrawn.check(&[step(1, 4, &[3]), step(2, 3, &[4])]));
    }

    #[test]
    fn first_ready_order_and_alternative_heads() {
        let m = Horn::new(
            [],
            [],
            [(4, 3), (2, 2), (2, 1), (1, 3), (5, 3)],
            [(1, 1), (5, 9)],
        );
        assert_eq!(
            m.trace(),
            [step(2, 1, &[]), step(1, 3, &[1]), step(2, 2, &[])]
        );
        assert!(m.applies(&4, &3));
        assert!(!m.applies(&5, &3));
        assert!(!m.applies(&4, &2));
        assert!(m.check(m.trace()));
        assert!(m.certifies(&[step(4, 3, &[])], &3));
        assert!(!m.certifies(&m.trace()[..1], &3));
    }

    #[test]
    fn direct_and_derived_polarities_remain_separate() {
        let id = |s: &str| s.to_owned();
        let m = Horn::new(
            [id("a"), id("b")],
            [id("b")],
            [(id("r"), id("c"))],
            [(id("r"), id("b"))],
        );
        assert_eq!(m.direct_state(&id("a")), 1);
        assert_eq!(m.direct_state(&id("b")), 3);
        assert!(m.conflict(&id("b")));
        assert_eq!(m.direct_state(&id("c")), 0);
        assert!(m.proved(&id("c")));
        assert!(!m.conflict(&id("c")));
        assert!(m.certifies(&[], &id("a")));
        assert!(!m.certifies(&[], &id("c")));
    }

    #[test]
    fn reject_forged_unordered_and_duplicate_steps() {
        let m = Horn::new([1], [], [(1, 2), (2, 3), (3, 1)], [(1, 1), (2, 2)]);
        assert!(!m.check(&[step(2, 3, &[2]), step(1, 2, &[1])]));
        assert!(!m.check(&[step(1, 2, &[1]), step(1, 2, &[1])]));
        assert!(!m.check(&[step(3, 1, &[])]));
        assert!(!m.check(&[step(1, 2, &[])]));
        assert!(!m.check(&[step(99, 2, &[1])]));
    }

    #[test]
    fn export_reachable_steps_and_replay_against_fresh_inputs() {
        let facts = || Horn::new([1u8, 2], [], [(1, 9), (2, 3), (3, 4), (4, 5)],
            [(2, 1), (2, 2), (3, 3), (4, 3), (4, 4)]);
        let model = facts();
        assert_eq!(model.certificate(&1), Some(vec![]));
        assert_eq!(model.certificate(&8), None);
        let trace = model.certificate(&5).unwrap();
        assert_eq!(trace, [step(2,3,&[1,2]),step(3,4,&[3]),step(4,5,&[3,4])]);
        let bytes = serde_json::to_vec(&trace).unwrap();
        drop(model);
        let fresh = facts();
        let restored: Vec<Step<u8>> = serde_json::from_slice(&bytes).unwrap();
        assert!(fresh.certifies(&restored, &5));
        let mut missing = restored.clone();
        missing[0].body.pop();
        let mut forged = restored.clone();
        forged[1].head = 5;
        let mut reordered = restored.clone();
        reordered.swap(0, 1);
        for edited in [missing, forged, reordered, restored[1..].to_vec()] {
            assert!(fresh.proved(&5));
            assert!(!fresh.certifies(&edited, &5));
        }
    }
}
