//! Same-stack dependence for one target, following `TriAI.Balanced.Valid`.
//! Callers supply localFlow, enterCall and leaveCall already filtered by target.
//! The two outer endpoints may be outside the active domain. Only intermediate
//! vertices and call-site IDs are quantified over that domain.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Neighbors<I> = BTreeMap<I, BTreeSet<I>>;
type Sites<I> = BTreeMap<I, Neighbors<I>>;

/// Counts exclude implicit zero-step paths that were never queued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub domain_size: usize,
    pub materialized_pairs: usize,
    pub peak_queue: usize,
}

/// Materialized directed pairs for a single target. Identity holds for any ID.
#[derive(Debug)]
pub struct Balanced<I> {
    pairs: Neighbors<I>,
    stats: Stats,
}

impl<I: Ord + Clone> Balanced<I> {
    /// Local edges use (source, destination). Both call edge kinds use
    /// (site, source, destination) in the direction of flow.
    pub fn solve(
        ids: impl IntoIterator<Item = I>,
        local: impl IntoIterator<Item = (I, I)>,
        enter: impl IntoIterator<Item = (I, I, I)>,
        leave: impl IntoIterator<Item = (I, I, I)>,
    ) -> Self {
        Self::try_solve(ids, local, enter, leave, || {
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap()
    }

    /// Charge even unsuccessful joins and duplicate candidates. Nothing
    /// escapes the workspace if the caller cancels or runs out of budget.
    pub fn try_solve<E>(
        ids: impl IntoIterator<Item = I>,
        local: impl IntoIterator<Item = (I, I)>,
        enter: impl IntoIterator<Item = (I, I, I)>,
        leave: impl IntoIterator<Item = (I, I, I)>,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut domain = BTreeSet::new();
        for id in ids {
            charge()?;
            domain.insert(id);
        }
        let mut callers = Sites::new();
        let mut returns = Sites::new();
        for (site, from, entry) in enter {
            charge()?;
            if domain.contains(&site) && domain.contains(&entry) {
                callers
                    .entry(entry)
                    .or_default()
                    .entry(site)
                    .or_default()
                    .insert(from);
            }
        }
        for (site, exit, to) in leave {
            charge()?;
            if domain.contains(&site) && domain.contains(&exit) {
                returns
                    .entry(exit)
                    .or_default()
                    .entry(site)
                    .or_default()
                    .insert(to);
            }
        }

        let mut result = Self {
            pairs: Neighbors::new(),
            stats: Stats {
                domain_size: domain.len(),
                ..Stats::default()
            },
        };
        let mut queue = VecDeque::new();
        let mut enqueue = |queue: &mut VecDeque<(I, I)>, x: &I, y: &I| {
            if result.pairs.entry(x.clone()).or_default().insert(y.clone()) {
                queue.push_back((x.clone(), y.clone()));
                result.stats.materialized_pairs += 1;
                result.stats.peak_queue = result.stats.peak_queue.max(queue.len());
            }
        };
        for (x, y) in local {
            charge()?;
            enqueue(&mut queue, &x, &y);
        }
        // A stay only generates new paths when wrapped by a call and return.
        for entry in callers.keys().filter(|a| returns.contains_key(*a)) {
            charge()?;
            enqueue(&mut queue, entry, entry);
        }

        // Join each new pair with processed neighbors in both directions.
        // If a neighbor is still queued, its own turn will perform the join.
        let mut predecessors = Neighbors::<I>::new();
        let mut successors = Neighbors::<I>::new();
        while let Some((x, y)) = queue.pop_front() {
            charge()?;
            if domain.contains(&x) {
                if let Some(froms) = predecessors.get(&x) {
                    for from in froms {
                        charge()?;
                        enqueue(&mut queue, from, &y);
                    }
                }
                successors.entry(x.clone()).or_default().insert(y.clone());
            }
            if domain.contains(&y) {
                if let Some(tos) = successors.get(&y) {
                    for to in tos {
                        charge()?;
                        enqueue(&mut queue, &x, to);
                    }
                }
                predecessors.entry(y.clone()).or_default().insert(x.clone());
            }

            if let (Some(ins), Some(outs)) = (callers.get(&x), returns.get(&y)) {
                for (site, froms) in ins {
                    charge()?;
                    if let Some(tos) = outs.get(site) {
                        for from in froms {
                            for to in tos {
                                charge()?;
                                enqueue(&mut queue, from, to);
                            }
                        }
                    }
                }
            }
        }
        Ok(result)
    }

    pub fn contains(&self, x: &I, y: &I) -> bool {
        x == y || self.pairs.get(x).is_some_and(|ys| ys.contains(y))
    }

    /// R27 also requires the two endpoint roles on the same function.
    pub fn summary(
        &self,
        function: &I,
        x: &I,
        y: &I,
        input_of: impl FnOnce(&I, &I) -> bool,
        output_of: impl FnOnce(&I, &I) -> bool,
    ) -> bool {
        input_of(function, x) && output_of(function, y) && self.contains(x, y)
    }

    /// R28. Unknown directions fail even for a zero-step path.
    pub fn slice(&self, direction: u8, x: &I, y: &I) -> bool {
        match direction {
            0 => self.contains(x, y),
            1 => self.contains(y, x),
            _ => false,
        }
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_recursive_budget_interrupt_and_clean_retry() {
        let local: Vec<_> = (0..8).map(|x| (x, (x + 1) % 8)).collect();
        let calls: Vec<_> = (0..8).map(|x| (0, x, 0)).collect();
        let returns: Vec<_> = (0..8).map(|x| (0, 0, x)).collect();
        let reference = Balanced::solve(0..8, local.clone(), calls.clone(), returns.clone());
        let solve = |mut remaining: usize| {
            Balanced::try_solve(0..8, local.clone(), calls.clone(), returns.clone(), || {
                remaining = remaining
                    .checked_sub(1)
                    .ok_or(crate::interpreter::EvalError::Budget)?;
                Ok::<_, crate::interpreter::EvalError>(())
            })
        };
        for budget in [0, 32, 64, 128] {
            assert_eq!(
                solve(budget).unwrap_err(),
                crate::interpreter::EvalError::Budget
            );
        }
        let retry = solve(10_000).unwrap();
        assert_eq!(retry.pairs, reference.pairs);
        assert_eq!(retry.stats(), reference.stats());
        assert_eq!(retry.stats().materialized_pairs, 64);
        assert!((8..=64).contains(&retry.stats().peak_queue));
    }
    use crate::{
        interpreter::Evaluator,
        package::{Nat, Row},
        plan::Plan,
    };

    fn row<const N: usize>(name: &str, values: [u64; N]) -> Row {
        (name.to_owned(), values.map(Nat::from).to_vec())
    }

    // Sites 1 and 10 call the same function 3. Its recursive site 9 takes
    // argument 2 and yields 6. Only the optional base case terminates it.
    fn recursive_rows(base_case: bool) -> Vec<Row> {
        let mut rows = vec![
            row("targetUnit", [0, 0]),
            row("memberOf", [0, 0]),
            row("buildPath", [0, 0, 0]),
            row("validTarget", [0]),
            row("fileIn", [0, 0, 0, 0]),
            row("byteSize", [0, 1]),
            row("lexical", [2, 0, 1]),
            row("lexical", [3, 0, 0]),
            row("spelling", [2, 1, 0]),
            row("spelling", [3, 1, 0]),
            row("completeScope", [0, 2]),
            row("staticMethod", [3]),
            row("formalAt", [3, 0, 0]),
            row("pureRole", [2]),
            row("tokenRole", [2, 2]),
            row("tokenRole", [3, 2]),
            row("operandAt", [2, 0]),
            row("operandAt", [3, 6]),
        ];
        for pos in [1, 2, 3, 9, 10] {
            rows.push(row("rangeAt", [pos, 0, 0, 1]));
        }
        for (site, owner, arg, result) in [(1, 0, 4, 5), (10, 1, 7, 8), (9, 3, 2, 6)] {
            rows.extend([
                row("tokenRole", [site, 3]),
                row("enclosing", [site, owner]),
                row("calleeName", [site, 2]),
                row("childAt", [site, 0, arg]),
                row("syntaxChild", [site, 4, arg]),
                row("returnSlot", [site, result]),
            ]);
        }
        for (f, x, y) in [(0, 4, 5), (1, 7, 8), (3, 0, 3), (4, 4, 8), (5, 0, 0)] {
            rows.extend([row("inputOf", [f, x]), row("outputOf", [f, y])]);
        }
        if base_case {
            rows.push(row("operandAt", [3, 0]));
        }
        rows
    }

    #[test]
    fn recursive_summary_and_slice_match_rule_evaluation() {
        let plan = Plan::embedded().unwrap();
        let ids = (0..=10).map(Nat::from).collect::<Vec<_>>();
        for seeded in [false, true] {
            let rows = recursive_rows(seeded);
            let eval = Evaluator::new(&plan, &ids, &rows, 20_000_000).unwrap();
            let mut local = vec![(0, 2), (6, 3)];
            if seeded {
                local.push((0, 3));
            }
            let paths = Balanced::solve(
                0..=10,
                local,
                [(1, 4, 0), (10, 7, 0), (9, 2, 0)],
                [(1, 3, 5), (10, 3, 8), (9, 3, 6)],
            );
            let inputs = [(0, 4), (1, 7), (3, 0), (4, 4), (5, 0)];
            let outputs = [(0, 5), (1, 8), (3, 3), (4, 8), (5, 0)];
            let mut summaries = BTreeSet::new();
            for (f, x) in inputs {
                for (_, y) in outputs {
                    let actual = paths.summary(
                        &f,
                        &x,
                        &y,
                        |g, a| inputs.contains(&(*g, *a)),
                        |g, b| outputs.contains(&(*g, *b)),
                    );
                    assert_eq!(eval.member("R27", &[0, f, x, y].map(Nat::from)), Ok(actual));
                    if actual {
                        summaries.insert((f, x, y));
                    }
                }
            }
            let mut expected = BTreeSet::from([(5, 0, 0)]);
            if seeded {
                expected.extend([(0, 4, 5), (1, 7, 8), (3, 0, 3)]);
            }
            assert_eq!(summaries, expected);
            let mut pairs = BTreeSet::from([(0, 2), (6, 3)]);
            if seeded {
                pairs.extend([(0, 3), (0, 6), (2, 6), (2, 3), (4, 5), (7, 8)]);
            }
            let endpoints = [0, 2, 3, 4, 5, 6, 7, 8, 99];
            for x in endpoints {
                for y in endpoints {
                    let expected = x == y || pairs.contains(&(x, y));
                    for (direction, a, b) in [(0, x, y), (1, y, x)] {
                        assert_eq!(paths.slice(direction, &a, &b), expected);
                        let query =
                            |t| eval.member("R28", &[t, u64::from(direction), a, b].map(Nat::from));
                        assert_eq!(query(0), Ok(expected), "{direction}: {a} -> {b}");
                        assert_eq!(query(1), Ok(x == y));
                    }
                    assert!(!paths.slice(2, &x, &y));
                    assert_eq!(eval.member("R28", &[0, 2, x, y].map(Nat::from)), Ok(false));
                }
            }
        }
    }

    #[test]
    fn identity_and_empty_body() {
        let empty = Balanced::<u32>::solve([], [], [], []);
        assert!(empty.contains(&55, &55));
        assert!(!empty.slice(2, &55, &55));
        assert!(!empty.contains(&55, &56));
        let paths = Balanced::solve([1, 2], [], [(1, 7, 2)], [(1, 2, 8)]);
        assert!(paths.contains(&7, &8));
        assert!(!paths.contains(&7, &2));
        assert!(!paths.contains(&2, &8));
    }

    #[test]
    fn separate_callers_and_directions() {
        let paths = Balanced::solve(
            1..=4,
            [(3, 4)],
            [(1, 10, 3), (2, 20, 3)],
            [(1, 4, 11), (2, 4, 21)],
        );
        assert!(paths.slice(0, &10, &11));
        assert!(paths.slice(1, &11, &10));
        assert!(!paths.slice(1, &10, &11));
        assert!(paths.contains(&20, &21));
        assert!(!paths.contains(&10, &21));
        assert!(!paths.contains(&20, &11));
        let input = |f: &i32, x: &i32| (*f, *x) == (9, 10);
        let output = |f: &i32, y: &i32| (*f, *y) == (9, 11);
        assert!(paths.summary(&9, &10, &11, input, output));
        assert!(!paths.summary(&8, &10, &11, input, output));
        assert!(!paths.summary(&9, &10, &10, input, output));
        assert!(!paths.summary(&9, &11, &11, input, output));
        assert!(!paths.summary(&9, &10, &21, input, |_, _| true));
    }

    #[test]
    fn nested_calls_recursion_and_concatenation() {
        // Site 9 re-enters the same body. No finite return without the seed.
        let enter = [(8, 1, 2), (9, 3, 2)];
        let leave = [(8, 5, 6), (9, 5, 4)];
        let local = [(0, 1), (2, 3), (4, 5), (6, 7)];
        let cyclic = Balanced::solve(0..10, local, enter, leave);
        assert!(!cyclic.contains(&0, &7));
        let paths = Balanced::solve(0..10, local.into_iter().chain([(2, 5)]), enter, leave);
        assert!(paths.contains(&0, &7));
        assert!(paths.contains(&3, &4));
        assert!(!paths.contains(&0, &4));
        assert!(paths.stats().materialized_pairs <= 100);
        assert!(paths.stats().peak_queue > 0);
    }

    #[test]
    fn nested_summary_must_feed_outer_call() {
        let paths = Balanced::solve(
            1..=8,
            [(4, 5), (2, 3), (6, 7)],
            [(1, 10, 2), (8, 3, 4)],
            [(1, 7, 11), (8, 5, 6)],
        );
        assert!(paths.contains(&10, &11));
        assert!(!paths.contains(&10, &6));
    }

    #[test]
    fn domain_guards_on_join_site_entry_and_exit() {
        let compute = |skip| {
            Balanced::solve(
                (1..=4).filter(|&x| x != skip),
                [(2, 3), (3, 4)],
                [(1, 10, 2)],
                [(1, 4, 11)],
            )
        };
        assert!(compute(0).contains(&10, &11));
        for skip in 1..=4 {
            assert!(!compute(skip).contains(&10, &11));
        }
        assert!(compute(3).contains(&2, &3));
        assert!(!compute(3).contains(&2, &4));
    }
}
