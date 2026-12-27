//! R17 projections of joint assignments for one target (lean/model/typed.inc).

use std::collections::BTreeMap;

/// A free variable shares the full domain. A fixed variable stores one domain index.
/// An inconsistent target has no projections, even for unrelated variables.
#[derive(Debug)]
pub struct TypeSolution<T> {
    domain: Vec<T>,
    bindings: BTreeMap<T, Option<usize>>,
    satisfiable: bool,
}

impl<T: Ord + Clone> TypeSolution<T> {
    /// Pass the canonical numeric zero, typeVariable, typeDecl and sameType.
    /// Include both literalType(x,y) and every (x,y) obtained by joining this
    /// target's R13(t,x,raw) with renderedType(raw,y) in `fixed`.
    pub fn solve(
        zero: &T,
        variables: &[T],
        types: &[T],
        same_type: &[(T, T)],
        fixed: &[(T, T)],
    ) -> Self {
        let mut domain = types.to_vec();
        domain.sort_unstable();
        domain.dedup();
        if domain.is_empty() && !variables.is_empty() {
            return Self::inconsistent();
        }

        let mut ids = BTreeMap::new();
        for v in variables {
            let next = ids.len();
            ids.entry(v.clone()).or_insert(next);
        }
        // All non-variables evaluate to zero, including those never mentioned
        // in an equality. This slot is distinct from a variable with ID zero.
        let padding = ids.len();
        let index = |x: &T| ids.get(x).copied().unwrap_or(padding);
        let mut sets = Components::new(padding + 1);
        for (x, y) in same_type {
            sets.union(index(x), index(y));
        }

        let mut values = vec![None; padding + 1];
        values[sets.root(padding)] = Some(zero);
        for (x, ty) in fixed {
            let slot = &mut values[sets.root(index(x))];
            if slot.replace(ty).is_some_and(|previous| previous != ty) {
                return Self::inconsistent();
            }
        }

        // Only components with variables need a declared type. Zero itself
        // need not be declared when the padding component has no variables.
        let mut bindings = BTreeMap::new();
        for (variable, id) in ids {
            let value = values[sets.root(id)];
            let Ok(binding) = value.map(|ty| domain.binary_search(ty)).transpose() else {
                return Self::inconsistent();
            };
            bindings.insert(variable, binding);
        }
        Self {
            domain,
            bindings,
            satisfiable: true,
        }
    }

    fn inconsistent() -> Self {
        Self {
            domain: Vec::new(),
            bindings: BTreeMap::new(),
            satisfiable: false,
        }
    }

    pub fn is_satisfiable(&self) -> bool {
        self.satisfiable
    }

    fn project(&self, binding: Option<usize>) -> &[T] {
        match binding {
            Some(i) => &self.domain[i..=i],
            None => &self.domain,
        }
    }

    /// Sorted possible values across all satisfying assignments.
    pub fn candidates(&self, variable: &T) -> &[T] {
        match self.bindings.get(variable) {
            Some(&binding) => self.project(binding),
            None => &[],
        }
    }

    pub fn has_type(&self, variable: &T, ty: &T) -> bool {
        self.candidates(variable).binary_search(ty).is_ok()
    }

    /// Enumerate distinct R17 rows in (variable, type) order on demand.
    pub fn pairs(&self) -> impl Iterator<Item = (&T, &T)> {
        self.bindings
            .iter()
            .flat_map(|(x, &binding)| self.project(binding).iter().map(move |ty| (x, ty)))
    }
}

struct Components {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl Components {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
            size: vec![1; len],
        }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    fn union(&mut self, x: usize, y: usize) {
        let (mut a, mut b) = (self.root(x), self.root(y));
        if a == b {
            return;
        }
        if self.size[a] < self.size[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        self.size[a] += self.size[b];
    }
}

#[cfg(test)]
mod tests {
    use super::TypeSolution;

    #[test]
    fn equality_chain_and_independent_domain() {
        let result = TypeSolution::solve(
            &0,
            &[1, 3, 3, 5, 9],
            &[7, 4, 7],
            &[(3, 1), (3, 5), (1, 5)],
            &[(1, 4), (5, 4)],
        );
        assert!(result.is_satisfiable());
        assert!(result.has_type(&3, &4));
        assert!(!result.has_type(&3, &7));
        assert_eq!(result.candidates(&9), &[4, 7]);
        let rows: Vec<_> = result.pairs().map(|(&x, &y)| (x, y)).collect();
        assert_eq!(rows, [(1, 4), (3, 4), (5, 4), (9, 4), (9, 7)]);
    }

    #[test]
    fn deleting_a_bridge_restores_global_satisfiability() {
        let solve = |edges: &[(u32, u32)]| {
            TypeSolution::solve(&0, &[1, 2, 3, 4], &[6, 8], edges, &[(1, 6), (3, 8)])
        };
        let before = solve(&[(1, 2), (2, 3)]);
        assert!(!before.is_satisfiable());
        assert!(before.candidates(&4).is_empty());
        assert_eq!(before.pairs().count(), 0);
        let after = solve(&[(1, 2)]);
        assert_eq!(after.candidates(&2), &[6]);
        assert_eq!(after.candidates(&3), &[8]);
        assert_eq!(after.candidates(&4), &[6, 8]);
    }

    #[test]
    fn non_variables_are_zero_but_never_reported() {
        let result = TypeSolution::solve(&0, &[0, 1], &[0, 7], &[(1, 2)], &[(0, 7)]);
        assert_eq!(result.candidates(&0), &[7]);
        assert_eq!(result.candidates(&1), &[0]);
        assert!(!result.has_type(&2, &0));
        assert!(!TypeSolution::solve(&0, &[1], &[7], &[(1, 2)], &[]).is_satisfiable());
        assert!(!TypeSolution::solve(&0, &[1], &[7], &[], &[(2, 7)]).is_satisfiable());
        assert!(!TypeSolution::solve(&0, &[1], &[7], &[], &[(1, 8)]).is_satisfiable());
    }

    #[test]
    fn empty_domain_only_admits_the_padding_assignment() {
        assert!(TypeSolution::solve(&0, &[], &[], &[(1, 2)], &[(1, 0)]).is_satisfiable());
        assert!(!TypeSolution::solve(&0, &[], &[], &[], &[(1, 1)]).is_satisfiable());
        assert!(!TypeSolution::solve(&0, &[1, 1], &[], &[], &[]).is_satisfiable());
    }

    #[test]
    fn sparse_non_copy_ids_need_no_integer_conversion() {
        let id = vec![255u8; 256];
        let vars = [id.clone(), vec![1]];
        let result =
            TypeSolution::solve(&vec![0], &vars, &[vec![9]], &[(id.clone(), vec![1])], &[]);
        assert!(result.has_type(&id, &vec![9]));
    }

    #[test]
    fn matches_enumeration_on_small_domains() {
        // Two variables and one padding ID. Enumerate every subset of the
        // possible declarations, unordered equalities and fixed constraints.
        let subsets = |bits: usize| (0..6).filter(move |i| bits & (1 << i) != 0);
        for domain_mask in 0..4 {
            let types: Vec<_> = subsets(domain_mask).collect();
            for equality_mask in 0..8 {
                let same: Vec<_> = subsets(equality_mask)
                    .map(|i| [(0, 1), (1, 2), (2, 0)][i])
                    .collect();
                for fixed_mask in 0..64 {
                    let fixed: Vec<_> = subsets(fixed_mask).map(|i| (i / 2, i % 2)).collect();
                    let mut assignments = Vec::new();
                    for &x in &types {
                        for &y in &types {
                            let a = [x, y, 0];
                            if same.iter().all(|&(i, j)| a[i] == a[j])
                                && fixed.iter().all(|&(i, v)| a[i] == v)
                            {
                                assignments.push(a);
                            }
                        }
                    }
                    let result = TypeSolution::solve(&0, &[0, 1], &types, &same, &fixed);
                    assert_eq!(result.is_satisfiable(), !assignments.is_empty());
                    for i in 0..3 {
                        for v in 0..2 {
                            assert_eq!(
                                result.has_type(&i, &v),
                                i < 2 && assignments.iter().any(|a| a[i] == v)
                            );
                        }
                    }
                }
            }
        }
    }
}
