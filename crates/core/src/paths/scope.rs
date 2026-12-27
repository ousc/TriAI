//! Target-local bulk index for R09, R10, R11 and R15. Retain the point
//! interpreter as an independent oracle for the derived sets.
use super::{Index, Paths};
use crate::{
    interpreter::{EvalError, Evaluator},
    package::Nat,
};
use std::collections::{BTreeMap, BTreeSet};

/// Collapse cycles with iterative Kosaraju passes. A strict preference can
/// only follow a nonempty path between distinct components.
struct Scopes {
    component: BTreeMap<Nat, usize>,
    dag: Paths<usize>,
}

impl Scopes {
    fn new(graph: &Paths<Nat>) -> Self {
        let mut visited = BTreeSet::new();
        let mut order = Vec::new();
        for root in graph.edges.keys() {
            let mut stack = vec![(root.clone(), false)];
            while let Some((v, finished)) = stack.pop() {
                if finished {
                    order.push(v);
                } else if visited.insert(v.clone()) {
                    stack.push((v.clone(), true));
                    stack.extend(graph.successors(&v).map(|w| (w.clone(), false)));
                }
            }
        }
        let reverse = graph.reversed();
        let mut component = BTreeMap::new();
        for root in order.into_iter().rev() {
            let id = component.len();
            let mut stack = vec![root];
            while let Some(v) = stack.pop() {
                if let std::collections::btree_map::Entry::Vacant(slot) = component.entry(v.clone())
                {
                    slot.insert(id);
                    stack.extend(reverse.successors(&v).cloned());
                }
            }
        }
        let mut dag = Paths {
            edges: Index::new(),
        };
        for (from, targets) in &graph.edges {
            for to in targets {
                let (a, b) = (component[from], component[to]);
                if a != b {
                    dag.edges.entry(a).or_default().insert(b);
                }
            }
        }
        Self { component, dag }
    }

    fn visible(&self, from: &Nat, to: &Nat) -> bool {
        from == to
            || self
                .component
                .get(from)
                .zip(self.component.get(to))
                .is_some_and(|(a, b)| a == b || self.dag.reaches(a, b))
    }

    fn nearer(&self, near: &Nat, far: &Nat) -> bool {
        self.component
            .get(near)
            .zip(self.component.get(far))
            .is_some_and(|(a, b)| a != b && self.dag.reaches(a, b))
    }
}

/// Only return completed, target-specific results. The caller retains the
/// release handle along with this index.
pub struct ScopeIndex {
    pub target: Nat,
    candidates: Index<Nat>,
    bindings: BTreeMap<Nat, Nat>,
    references: Index<Nat>,
    bases: BTreeMap<Nat, BTreeSet<(Nat, Nat)>>,
}

impl ScopeIndex {
    pub fn candidates(&self, reference: &Nat) -> impl Iterator<Item = &Nat> {
        self.candidates.get(reference).into_iter().flatten()
    }

    pub fn binding(&self, reference: &Nat) -> Option<&Nat> {
        self.bindings.get(reference)
    }

    pub fn references(&self, declaration: &Nat) -> impl Iterator<Item = &Nat> {
        self.references.get(declaration).into_iter().flatten()
    }

    pub fn bases(&self, owner: &Nat) -> impl Iterator<Item = &(Nat, Nat)> {
        self.bases.get(owner).into_iter().flatten()
    }
}

impl Evaluator<'_> {
    fn scope_has(&self, table: &str, keys: &[&Nat]) -> bool {
        self.scan_rows(table)
            .binary_search_by(|row| row.iter().cmp(keys.iter().copied()))
            .is_ok()
    }

    fn signature_matches(&self, reference: &Nat, decl: &Nat) -> Result<bool, EvalError> {
        // Leading keys form contiguous ranges in the sorted fact sets.
        for (table, partner) in [("expects", "parameterType"), ("callArity", "formalArity")] {
            let rows = self.scan_rows(table);
            let start = rows.partition_point(|r| &r[0] < reference);
            for req in rows[start..].iter().take_while(|r| &r[0] == reference) {
                self.tick()?;
                let mut fields = vec![decl];
                fields.extend(&req[1..]);
                if !self.scope_has(partner, &fields) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub fn scope_index(&self, target: &Nat) -> Result<ScopeIndex, EvalError> {
        self.scope_projection(target, true)
    }

    pub(super) fn scope_projection(&self, target: &Nat, bases: bool) -> Result<ScopeIndex, EvalError> {
        let mut edges = Vec::new();
        for link in self.scan_rows("scopeLink") {
            if self.call("R08", &[target.clone(), link[0].clone(), link[2].clone()])? {
                edges.push((link[0].clone(), link[2].clone()));
            }
        }
        let scopes = Scopes::new(&edges.into_iter().collect());
        let mut origins = Index::new();
        let mut declarations = Index::new();
        for row in self.scan_rows("lexical") {
            self.tick()?;
            if row[2] == Nat::from(1) {
                origins
                    .entry(row[0].clone())
                    .or_default()
                    .insert(row[1].clone());
            } else if row[2] == Nat::from(0) {
                declarations
                    .entry(row[0].clone())
                    .or_default()
                    .insert(row[1].clone());
            }
        }
        let mut symbols = BTreeMap::<_, BTreeSet<_>>::new();
        for row in self.scan_rows("spelling") {
            self.tick()?;
            if declarations.contains_key(&row[0]) {
                symbols.entry(&row[1..]).or_default().insert(&row[0]);
            }
        }
        let mut raw = Index::new();
        for row in self.scan_rows("spelling") {
            self.tick()?;
            if !origins.contains_key(&row[0]) {
                continue;
            }
            for &decl in symbols.get(&row[1..]).into_iter().flatten() {
                // The raw rule checks same-scope access, exports and build eligibility.
                if self.call("rawName", &[target.clone(), row[0].clone(), decl.clone()])? {
                    raw.entry(row[0].clone()).or_default().insert(decl.clone());
                }
            }
        }
        let mut out = ScopeIndex {
            target: target.clone(),
            candidates: Index::new(),
            bindings: BTreeMap::new(),
            references: Index::new(),
            bases: BTreeMap::new(),
        };
        for (reference, names) in raw {
            let mut viable = Vec::new();
            'candidate: for decl in &names {
                for other in &names {
                    self.tick()?;
                    for near in &declarations[other] {
                        if origins[&reference]
                            .iter()
                            .any(|origin| scopes.visible(origin, near))
                            && declarations[decl]
                                .iter()
                                .any(|far| scopes.nearer(near, far))
                        {
                            continue 'candidate;
                        }
                    }
                }
                out.candidates
                    .entry(reference.clone())
                    .or_default()
                    .insert(decl.clone());
                if self.signature_matches(&reference, decl)? {
                    viable.push(decl);
                }
            }
            if viable.len() == 1 && self.scope_has("completeScope", &[target, &reference]) {
                let decl = viable[0].clone();
                out.bindings.insert(reference.clone(), decl.clone());
                out.references.entry(decl).or_default().insert(reference);
            }
        }
        if !bases {
            return Ok(out);
        }
        let mut owners = Index::new();
        let mut substitutions = Index::new();
        for clause in self.scan_rows("baseClause") {
            self.tick()?;
            owners
                .entry(clause[1].clone())
                .or_default()
                .insert(clause[0].clone());
        }
        for args in self.scan_rows("typeArgs") {
            self.tick()?;
            substitutions
                .entry(args[0].clone())
                .or_default()
                .insert(args[1].clone());
        }
        for row in self.scan_rows("headToken") {
            self.tick()?;
            let Some(parent) = out.binding(&row[1]).cloned() else {
                continue;
            };
            if !self.scope_has("typeDecl", &[&parent]) || self.scope_has("sealedType", &[&parent]) {
                continue;
            }
            for owner in owners.get(&row[0]).into_iter().flatten() {
                for subst in substitutions.get(&row[0]).into_iter().flatten() {
                    self.tick()?;
                    out.bases
                        .entry(owner.clone())
                        .or_default()
                        .insert((parent.clone(), subst.clone()));
                }
            }
        }
        Ok(out)
    }
}
