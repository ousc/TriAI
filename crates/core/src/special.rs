//! Bridges between the finite-domain interpreter and specialized solvers.
//! Evaluator::new validates base rows (including arity and domain membership).
use crate::{
    balanced::Balanced,
    horn::Horn,
    interpreter::{EvalError, Evaluator},
    package::Nat,
    typed::TypeSolution,
};
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet},
};

// An evaluator fixes the plan, facts and active domain for its lifetime.
// R27 and both directions of R28 differ only in how they read the pairs.
// Intern IDs once so dense closures do not retain a big integer per endpoint
// or borrow the evaluator's owned tables.
#[derive(Default)]
pub(crate) struct FlowCache<'a> {
    slots: OnceCell<BTreeMap<&'a Nat, usize>>,
    targets: RefCell<BTreeMap<Nat, Balanced<usize>>>,
}

struct FlowEdges<'a> {
    local: BTreeSet<(&'a Nat, &'a Nat)>,
    enter: Vec<(&'a Nat, &'a Nat, &'a Nat)>,
    leave: Vec<(&'a Nat, &'a Nat, &'a Nat)>,
}

impl<'base> Evaluator<'base> {
    pub(crate) fn specialized(&self, name: &str, args: &[Nat]) -> Result<bool, EvalError> {
        match (name, args) {
            ("typed", [target, var, ty]) => self.has_type(target, var, ty),
            ("balanced", [target, x, y]) => self.has_flow(target, x, y),
            ("proved", [snapshot, atom]) => self.derivable(snapshot, atom),
            // Horn.certificateIff: a finite proof exists iff the atom is derived.
            ("certificate", [_, _]) => self.call("proved", args),
            _ => Err(EvalError::InvalidRule),
        }
    }

    fn solver_rows(&self, name: &str) -> Result<&[Vec<Nat>], EvalError> {
        let rows = self.scan_rows(name);
        for _ in rows {
            self.tick()?;
        }
        Ok(rows)
    }

    fn has_type(&self, t: &Nat, var: &Nat, ty: &Nat) -> Result<bool, EvalError> {
        if let Some(solution) = self.types.borrow().get(t) {
            return Ok(solution.has_type(var, ty));
        }
        // R13 recursively evaluates rules, so no RefCell borrow is held while
        // generating constraints. Cache inconsistent solutions but never errors.
        let solution = self.solve_target(t)?;
        let answer = solution.has_type(var, ty);
        self.types.borrow_mut().insert(t.clone(), solution);
        Ok(answer)
    }

    fn solve_target(&self, t: &Nat) -> Result<TypeSolution<Nat>, EvalError> {
        let unary = |name| -> Result<Vec<Nat>, EvalError> {
            Ok(self
                .solver_rows(name)?
                .iter()
                .map(|r| r[0].clone())
                .collect())
        };
        let pairs = |name| -> Result<Vec<(Nat, Nat)>, EvalError> {
            Ok(self
                .solver_rows(name)?
                .iter()
                .map(|r| (r[0].clone(), r[1].clone()))
                .collect())
        };
        let mut fixed = pairs("literalType")?;
        // R13 implies syntaxChild(decl,2,raw). The annotation must also be
        // visible for this target. Constrain all variables, not just the query.
        let annotation = Nat::from(2);
        for child in self.solver_rows("syntaxChild")? {
            if child[1] == annotation
                && self.call("R13", &[t.clone(), child[0].clone(), child[2].clone()])?
            {
                for row in self.solver_rows("renderedType")? {
                    if row[0] == child[2] {
                        fixed.push((child[0].clone(), row[1].clone()));
                    }
                }
            }
        }
        Ok(TypeSolution::solve(
            &Nat::default(),
            &unary("typeVariable")?,
            &unary("typeDecl")?,
            &pairs("sameType")?,
            &fixed,
        ))
    }

    fn derivable(&self, s: &Nat, atom: &Nat) -> Result<bool, EvalError> {
        Ok(self.ground_horn(s, false)?.proved(&atom))
    }

    /// Build both polarities for R45, R46, R47 and R78 over one snapshot.
    /// Every call starts from direct support, never a prior derived closure.
    pub fn snapshot_horn(&self, s: &Nat) -> Result<Horn<&Nat>, EvalError> {
        self.ground_horn(s, true)
    }

    fn ground_horn(&self, s: &Nat, include_negative: bool) -> Result<Horn<&Nat>, EvalError> {
        let positive = Nat::from(1);
        // A claim can be supported by many distinct envelopes. Probe once
        // per claim, letting supports bind visibility and scope to one event.
        let mut candidates = BTreeSet::new();
        for row in self.scan_rows("statement") {
            self.tick()?;
            if row[2] == positive || (include_negative && row[2] == Nat::default()) {
                candidates.insert((&row[1], &row[2]));
            }
        }
        let mut seeds = Vec::new();
        let mut refutations = Vec::new();
        for (claim, sign) in candidates {
            if self.call("supports", &[s.clone(), claim.clone(), sign.clone()])? {
                self.tick()?;
                if *sign == positive {
                    seeds.push(claim);
                } else {
                    refutations.push(claim);
                }
            }
        }
        let ground = |name| -> Result<Vec<_>, EvalError> {
            let mut pairs = Vec::new();
            for row in self.scan_rows(name) {
                self.tick()?;
                if &row[0] == s {
                    pairs.push((&row[1], &row[2]));
                }
            }
            Ok(pairs)
        };
        Horn::try_new(
            seeds,
            refutations,
            ground("ruleHead")?,
            ground("premise")?,
            || self.tick(),
        )
    }

    fn flow_slots(&self) -> Result<&BTreeMap<&'base Nat, usize>, EvalError> {
        if let Some(slots) = self.flows.slots.get() {
            return Ok(slots);
        }
        // Reference fixtures may contain duplicate or unsorted IDs.
        let mut slots = BTreeMap::new();
        for id in self.ids {
            self.tick()?;
            let next = slots.len();
            slots.entry(id).or_insert(next);
        }
        self.flows.slots.set(slots).map_err(|_| EvalError::InvalidBase)?;
        self.flows.slots.get().ok_or(EvalError::InvalidBase)
    }

    fn has_flow(&self, t: &Nat, source: &Nat, dest: &Nat) -> Result<bool, EvalError> {
        // Balanced.Valid permits a zero-step path even outside the active domain.
        if source == dest {
            return Ok(true);
        }
        let slots = self.flow_slots()?;
        let (Some(x), Some(y)) = (slots.get(source), slots.get(dest)) else {
            // The outer destination can also be probed by localFlow outside
            // the quantified domain. Never mix such extra edges into a cache.
            let FlowEdges { local, enter, leave } = self.flow_edges(t, dest)?;
            return Ok(Balanced::try_solve(self.ids, local, enter, leave, || self.tick())?
                .contains(&source, &dest));
        };
        if let Some(paths) = self.flows.targets.borrow().get(t) {
            return Ok(paths.contains(x, y));
        }
        // No cache borrow during recursive rule evaluation. All edges here
        // come from validated table columns or the active domain itself.
        let FlowEdges { local, enter, leave } = self.flow_edges(t, dest)?;
        let triple = |(site, a, b): (&Nat, &Nat, &Nat)| (slots[site], slots[a], slots[b]);
        let paths = Balanced::try_solve(
            0..slots.len(),
            local.into_iter().map(|(a, b)| (slots[a], slots[b])),
            enter.into_iter().map(triple),
            leave.into_iter().map(triple),
            || self.tick(),
        )?;
        let answer = paths.contains(x, y);
        self.check_running()?;
        self.flows.targets.borrow_mut().insert(t.clone(), paths);
        Ok(answer)
    }

    fn flow_edges<'a>(&'a self, t: &Nat, dest: &'a Nat) -> Result<FlowEdges<'a>, EvalError> {
        // R23 and R25 both require R20 at the source. The third localFlow
        // alternative instead starts at the operand of the destination.
        let mut local = BTreeSet::new();
        // Control dependence requires an exit, reaching definitions need a write.
        let may_control = self.solver_rows("exitOf")?.iter().any(|r| &r[0] == t);
        let may_write = self
            .solver_rows("operand")?
            .iter()
            .any(|r| r[1] == Nat::from(1));
        if may_control || may_write {
            for role in self.solver_rows("tokenRole")? {
                for y in self.ids.iter().chain(std::iter::once(dest)) {
                    if self.call("localFlow", &[t.clone(), role[0].clone(), y.clone()])? {
                        local.insert((&role[0], y));
                    }
                }
            }
        }
        for row in self.solver_rows("operandAt")? {
            if self.call("localFlow", &[t.clone(), row[1].clone(), row[0].clone()])? {
                local.insert((&row[1], &row[0]));
            }
        }
        // Only generate candidate edges here. Resolve each via the target's
        // actual rules so receivers, method, slot and scope stay correlated.
        let mut enter = Vec::new();
        for child in self.solver_rows("childAt")? {
            for formal in self.solver_rows("formalAt")? {
                if child[1] == formal[1]
                    && self.call(
                        "enterCall",
                        &[
                            t.clone(),
                            child[0].clone(),
                            child[2].clone(),
                            formal[2].clone(),
                        ],
                    )?
                {
                    enter.push((&child[0], &child[2], &formal[2]));
                }
            }
        }
        let mut leave = Vec::new();
        for slot in self.solver_rows("returnSlot")? {
            for output in self.solver_rows("outputOf")? {
                if self.call(
                    "leaveCall",
                    &[
                        t.clone(),
                        slot[0].clone(),
                        output[1].clone(),
                        slot[1].clone(),
                    ],
                )? {
                    leave.push((&slot[0], &output[1], &slot[1]));
                }
            }
        }
        Ok(FlowEdges {
            local,
            enter,
            leave,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{package::Row, plan::Plan};

    fn row<const N: usize>(name: &str, values: [u64; N]) -> Row {
        (name.to_owned(), values.map(Nat::from).to_vec())
    }

    fn file() -> Vec<Row> {
        vec![
            row("targetUnit", [0, 0]),
            row("memberOf", [0, 0]),
            row("buildPath", [0, 0, 0]),
            row("validTarget", [0]),
            row("fileIn", [0, 0, 0, 0]),
            row("byteSize", [0, 1]),
            row("rangeAt", [1, 0, 0, 1]),
            row("rangeAt", [2, 0, 0, 1]),
            row("rangeAt", [3, 0, 0, 1]),
        ]
    }

    #[test]
    fn target_specific_annotation_and_joint_assignment() {
        let p = Plan::embedded().unwrap();
        let ids = (0..=3).map(Nat::from).collect::<Vec<_>>();
        let mut rows = file();
        rows.extend([
            row("typeVariable", [1]),
            row("typeVariable", [2]),
            row("typeDecl", [1]),
            row("typeDecl", [2]),
            row("sameType", [1, 2]),
            row("lexical", [1, 0, 0]),
            row("syntaxChild", [1, 2, 3]),
            row("renderedType", [3, 2]),
        ]);
        let e = Evaluator::new(&p, &ids, &rows, 200_000).unwrap();
        assert_eq!(e.member("R17", &[0, 2, 1].map(Nat::from)), Ok(false));
        assert_eq!(e.member("R17", &[0, 2, 2].map(Nat::from)), Ok(true));
        assert_eq!(e.member("R17", &[1, 2, 1].map(Nat::from)), Ok(true));
        rows.push(row("literalType", [2, 1]));
        let e = Evaluator::new(&p, &ids, &rows, 200_000).unwrap();
        assert_eq!(e.member("R17", &[0, 1, 2].map(Nat::from)), Ok(false));
    }

    #[test]
    fn reuse_one_complete_solution_per_target_and_rebuild_on_update() {
        let p = Plan::embedded().unwrap();
        let ids = (0..=4).map(Nat::from).collect::<Vec<_>>();
        let mut rows = vec![
            row("typeVariable", [0]),
            row("typeVariable", [1]),
            row("typeVariable", [2]),
            row("typeDecl", [3]),
            row("typeDecl", [4]),
            row("literalType", [1, 3]),
            row("literalType", [2, 4]),
            row("sameType", [1, 2]),
        ];
        let old = Evaluator::new(&p, &ids, &rows, 200).unwrap();
        for var in 0..3 {
            for ty in 3..=4 {
                assert!(!old.member("R17", &[0, var, ty].map(Nat::from)).unwrap());
            }
        }
        assert_eq!(old.types.borrow().len(), 1);
        assert!(!old.member("R17", &[1, 0, 3].map(Nat::from)).unwrap());
        assert_eq!(old.types.borrow().len(), 2);
        rows.pop();
        let fresh = Evaluator::new(&p, &ids, &rows, 200).unwrap();
        for (var, ty, want) in [(0, 3, true), (0, 4, true), (1, 4, false), (2, 4, true)] {
            assert_eq!(fresh.member("R17", &[0, var, ty].map(Nat::from)), Ok(want));
        }
        assert_eq!(fresh.types.borrow().len(), 1);
        // An exact row is memoized separately. A second variable must also
        // succeed when only enough budget remains for the lookup itself.
        let limited = Evaluator::new(&p, &ids, &rows, 7).unwrap();
        assert!(limited.has_type(&ids[0], &ids[0], &ids[3]).unwrap());
        assert!(limited.has_type(&ids[0], &ids[2], &ids[4]).unwrap());
        assert_eq!(
            limited.has_type(&ids[1], &ids[0], &ids[3]),
            Err(EvalError::Budget)
        );
        assert_eq!(limited.types.borrow().len(), 1);
    }

    #[test]
    fn only_visible_support_obeys_both_clocks_scope_and_snapshot() {
        let p = Plan::embedded().unwrap();
        let ids = (0..=8).map(Nat::from).collect::<Vec<_>>();
        let mut rows = vec![
            row("statement", [0, 1, 1]),
            row("statement", [1, 1, 1]),
            row("statement", [2, 2, 0]),
            row("statement", [3, 3, 1]),
            row("statement", [4, 3, 1]),
            // Event 3 is visible but out of scope. Event 4 is in scope
            // but already withdrawn at the first visible instant of 3.
            row("scopeOf", [3, 8]),
            row("scopeOf", [4, 7]),
            row("envelope", [4, 0, 4, 0, 2]),
            // Rule 5 has different bodies. Snapshot 1 cannot borrow
            // snapshot 0's empty-body rule for atom 6 or its premise 1.
            row("ruleHead", [0, 6, 6]),
            row("ruleHead", [0, 5, 5]),
            row("premise", [0, 5, 1]),
            row("ruleHead", [1, 5, 5]),
            row("premise", [1, 5, 6]),
        ];
        for ev in 0..=3 {
            rows.push(row("envelope", [ev, 1, 4, 2, 5]));
            if ev != 3 {
                rows.push(row("scopeOf", [ev, 7]));
            }
        }
        let windows = [
            (0, 1, 2, true),
            (1, 3, 4, true),
            (2, 0, 2, false),
            (3, 4, 2, false),
            (4, 1, 1, false),
            (5, 1, 5, false),
        ];
        for (s, valid, known, _) in windows {
            rows.push(row("asOf", [s, valid, known]));
            rows.push(row("enabledIn", [s, 7]));
        }
        let e = Evaluator::new(&p, &ids, &rows, 2_000_000).unwrap();
        for (s, _, _, expected) in windows {
            assert_eq!(e.call("proved", &[s, 1].map(Nat::from)), Ok(expected));
            assert_eq!(e.call("proved", &[s, 2].map(Nat::from)), Ok(false));
            assert_eq!(e.member("R46", &[s, 2, 2].map(Nat::from)), Ok(expected));
            assert_eq!(e.call("proved", &[s, 3].map(Nat::from)), Ok(s == 4));
        }
        for claim in [5, 6] {
            assert_eq!(e.member("R47", &[0, claim].map(Nat::from)), Ok(true));
            assert_eq!(e.member("R47", &[1, claim].map(Nat::from)), Ok(false));
        }
    }

    #[test]
    fn only_visible_support_seeds_horn_and_certificate() {
        let p = Plan::embedded().unwrap();
        let ids = (0..=3).map(Nat::from).collect::<Vec<_>>();
        let rows = [
            row("asOf", [0, 1, 1]),
            row("asOf", [1, 1, 2]),
            row("envelope", [0, 0, 3, 1, 2]),
            row("statement", [0, 1, 1]),
            row("scopeOf", [0, 3]),
            row("enabledIn", [0, 3]),
            row("enabledIn", [1, 3]),
            row("ruleHead", [0, 1, 2]),
            row("premise", [0, 1, 1]),
            row("ruleHead", [1, 1, 2]),
            row("premise", [1, 1, 1]),
            row("ruleHead", [1, 2, 3]),
        ];
        let e = Evaluator::new(&p, &ids, &rows, 200_000).unwrap();
        for rel in ["proved", "certificate", "R47"] {
            assert_eq!(e.call(rel, &[0, 2].map(Nat::from)), Ok(true));
            assert_eq!(e.call(rel, &[1, 2].map(Nat::from)), Ok(false));
            assert_eq!(e.call(rel, &[1, 3].map(Nat::from)), Ok(true));
            assert_eq!(e.call(rel, &[0, 3].map(Nat::from)), Ok(false));
        }
    }

    #[test]
    fn operand_flows_to_pure_operation_even_without_its_own_token_role() {
        let p = Plan::embedded().unwrap();
        let ids = (0..=3).map(Nat::from).collect::<Vec<_>>();
        let mut rows = file();
        rows.extend([
            row("tokenRole", [1, 2]),
            row("pureRole", [2]),
            row("operandAt", [1, 0]),
        ]);
        let e = Evaluator::new(&p, &ids, &rows, 200_000).unwrap();
        assert_eq!(e.member("R28", &[0, 0, 0, 1].map(Nat::from)), Ok(true));
        assert_eq!(e.member("R28", &[0, 0, 1, 0].map(Nat::from)), Ok(false));
    }

    #[test]
    fn control_then_reaching_definition_then_untyped_operand() {
        let p = Plan::embedded().unwrap();
        let ids = [0, 1, 2, 3, 4].map(Nat::from);
        let mut rows = file();
        rows.extend([
            row("rangeAt", [0, 0, 0, 1]),
            row("rangeAt", [4, 0, 0, 1]),
            row("tokenRole", [0, 1]),
            row("tokenRole", [1, 1]),
            row("tokenRole", [2, 1]),
            row("tokenRole", [3, 2]),
            row("exitOf", [0, 4]),
            row("branchArm", [0, 1]),
            row("branchArm", [0, 2]),
            row("branchArm", [1, 2]),
            row("branchArm", [2, 4]),
            row("allocation", [1, 1]),
            row("operand", [1, 1, 1, 0]),
            row("operand", [2, 0, 1, 0]),
            row("pureRole", [2]),
            row("operandAt", [3, 2]),
            row("operandAt", [3, 4]),
        ]);
        let e = Evaluator::new(&p, &ids, &rows, 5_000_000).unwrap();
        let edges = e.flow_edges(&ids[0], &ids[3]).unwrap();
        for (x, y) in [(0, 1), (1, 2), (2, 3), (4, 3)] {
            assert!(edges.local.contains(&(&ids[x], &ids[y])));
        }
        assert!(!edges.local.contains(&(&ids[0], &ids[3])));
        assert!(e.has_flow(&ids[0], &ids[0], &ids[3]).unwrap());
        assert!(e.flow_edges(&ids[1], &ids[3]).unwrap().local.is_empty());
    }

    #[test]
    fn balanced_call_return_roles_and_outside_identity() {
        let p = Plan::embedded().unwrap();
        let ids = (0..=5).map(Nat::from).collect::<Vec<_>>();
        let mut rows = file();
        rows.extend([
            row("tokenRole", [1, 3]),
            row("enclosing", [1, 0]),
            row("calleeName", [1, 2]),
            row("lexical", [2, 0, 1]),
            row("lexical", [3, 0, 0]),
            row("spelling", [2, 1, 0]),
            row("spelling", [3, 1, 0]),
            row("completeScope", [0, 2]),
            row("staticMethod", [3]),
            row("childAt", [1, 0, 4]),
            row("syntaxChild", [1, 4, 4]),
            row("formalAt", [3, 0, 0]),
            row("outputOf", [3, 0]),
            row("returnSlot", [1, 5]),
            row("inputOf", [0, 4]),
            row("outputOf", [0, 5]),
        ]);
        let e = Evaluator::new(&p, &ids, &rows, 2_000_000).unwrap();
        let edges = e.flow_edges(&ids[0], &ids[5]).unwrap();
        assert_eq!(edges.enter, [(&ids[1], &ids[4], &ids[0])]);
        assert_eq!(edges.leave, [(&ids[1], &ids[0], &ids[5])]);
        let other = e.flow_edges(&ids[1], &ids[5]).unwrap();
        assert!(other.enter.is_empty() && other.leave.is_empty());
        assert_eq!(e.member("R27", &[0, 0, 4, 5].map(Nat::from)), Ok(true));
        assert_eq!(e.member("R28", &[0, 1, 5, 4].map(Nat::from)), Ok(true));
        assert_eq!(e.member("R28", &[0, 0, 4, 0].map(Nat::from)), Ok(false));
        assert_eq!(e.member("R28", &[0, 0, 99, 99].map(Nat::from)), Ok(true));
        assert_eq!(e.member("R28", &[1, 0, 4, 5].map(Nat::from)), Ok(false));
        rows.retain(|(name, _)| name != "returnSlot");
        let missing = Evaluator::new(&p, &ids, &rows, 2_000_000).unwrap();
        let edges = missing.flow_edges(&ids[0], &ids[5]).unwrap();
        assert_eq!(edges.enter.len(), 1);
        assert!(edges.leave.is_empty());
        assert_eq!(
            missing.member("R27", &[0, 0, 4, 5].map(Nat::from)),
            Ok(false)
        );
    }

    #[test]
    fn invalid_special_and_short_budget_are_not_negative_answers() {
        let p = Plan::embedded().unwrap();
        let ids = [0, 1].map(Nat::from);
        let rows = [row("typeVariable", [1])];
        let e = Evaluator::new(&p, &ids, &rows, 0).unwrap();
        assert_eq!(e.specialized("typed", &ids), Err(EvalError::InvalidRule));
        assert_eq!(e.specialized("other", &ids), Err(EvalError::InvalidRule));
        assert_eq!(
            e.specialized("typed", &[0, 1, 1].map(Nat::from)),
            Err(EvalError::Budget)
        );
    }
}
