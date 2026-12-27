//! Bulk projections for one explicit comparison. R49 supplies the signed,
//! time-scoped mappings. Never infer mappings from unconfirmed similarities.
use super::{EvalError, Evaluator, Index, Nat, scope::ScopeIndex};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct Evolution {
    /// R83, R84, R85. A declaration veto alone does not imply R84.
    pub suggested: BTreeMap<Nat, Nat>,
    pub conflicts: BTreeSet<Nat>,
    pub missing: BTreeSet<Nat>,
    /// R53, R70 and R71, retaining old declaration, new declaration and use.
    pub lost_bindings: BTreeSet<Nat>,
    pub removed: BTreeSet<Nat>,
    pub contract_impact: BTreeSet<(Nat, Nat, Nat)>,
    /// R75, (old fragment, old object).
    pub lost_references: BTreeSet<(Nat, Nat)>,
}

#[derive(Default)]
struct Signed {
    yes: Index<Nat>,
    no: Index<Nat>,
}

impl Signed {
    fn record(&mut self, from: &Nat, to: &Nat, positive: bool) {
        let table = if positive {
            &mut self.yes
        } else {
            &mut self.no
        };
        table.entry(from.clone()).or_default().insert(to.clone());
    }

    fn denied(&self, from: &Nat, to: &Nat) -> bool {
        self.no.get(from).is_some_and(|dest| dest.contains(to))
    }
}

impl Evaluator<'_> {
    /// R56. Code names and anchors are independent alternatives. Ambiguity
    /// of an anchor does not invalidate an independently resolved code name.
    pub fn document_references(&self, snapshot: &Nat) -> Result<BTreeSet<(Nat, Nat)>, EvalError> {
        self.references_for(&self.scope_index(snapshot)?)
    }

    fn references_for(&self, scope: &ScopeIndex) -> Result<BTreeSet<(Nat, Nat)>, EvalError> {
        let mut anchors = BTreeMap::<_, BTreeSet<_>>::new();
        for r in self.scan_rows("sectionAnchor") {
            self.tick()?;
            anchors.entry((&r[0], &r[1])).or_default().insert(&r[2]);
        }
        let mut results = BTreeSet::new();
        for row in self.scan_rows("rangeAtDoc") {
            let (frag, doc) = (&row[0], &row[1]);
            if !self.call("R55", &[doc.clone(), scope.target.clone(), Nat::from(1)])? {
                continue;
            }
            for token in self.facts_for("textRef", frag)? {
                if let Some(decl) = scope.binding(&token[1]) {
                    results.insert((frag.clone(), decl.clone()));
                }
                for link in self.facts_for("linkToken", &token[1])? {
                    if let Some(targets) = anchors.get(&(doc, &link[1])) {
                        if targets.len() == 1 {
                            results.insert((frag.clone(), (*targets.first().unwrap()).clone()));
                        }
                    }
                }
            }
        }
        Ok(results)
    }

    fn migration_votes(&self, change: &Nat) -> Result<Signed, EvalError> {
        let mut votes = Signed::default();
        for r in self.scan_rows("migrationAdvice") {
            self.tick()?;
            if &r[1] == change && r[4] <= Nat::from(1) && self.call("moveVote", &r[1..])? {
                votes.record(&r[2], &r[3], r[4] == Nat::from(1));
            }
        }
        Ok(votes)
    }

    pub fn evolution(&self, change: &Nat) -> Result<Evolution, EvalError> {
        self.project_evolution(change, true)
    }

    pub(crate) fn binding_losses(&self, change: &Nat) -> Result<BTreeSet<Nat>, EvalError> {
        Ok(self.project_evolution(change, false)?.lost_bindings)
    }

    fn project_evolution(&self, change: &Nat, full: bool) -> Result<Evolution, EvalError> {
        let mut out = Evolution::default();
        let (Some(base), Some(next)) = (
            self.facts_for("baseline", change)?.first(),
            self.facts_for("proposed", change)?.first(),
        ) else {
            return Ok(out);
        };
        let (old, new) = (&base[1], &next[1]);
        if !self.call("R48", &[change.clone(), old.clone(), new.clone()])? {
            return Ok(out);
        }
        let before = self.scope_projection(old, false)?;
        let after = self.scope_projection(new, false)?;
        let mut mapping = Signed::default();
        for r in self.scan_rows("judgement") {
            self.tick()?;
            if &r[1] == old
                && &r[3] == new
                && r[5] <= Nat::from(1)
                && self.call(
                    "R49",
                    &[change.clone(), r[2].clone(), r[4].clone(), r[5].clone()],
                )?
            {
                mapping.record(&r[2], &r[4], r[5] == Nat::from(1));
            }
        }
        let votes = self.migration_votes(change)?;
        let complete = full && self.has_fact("completeOccurrenceMap", &[change])?;
        let mut uses = BTreeSet::new();
        for r in self.facts_for("completeScope", old)? {
            let site = &r[1];
            let Some(decl) = before.binding(site) else {
                continue;
            };
            if !uses.insert(site) {
                continue;
            }
            let successors = mapping.yes.get(site);
            if complete && self.has_fact("occurrenceKey", &[old, site])? {
                let mut found = false;
                for next_site in successors.into_iter().flatten() {
                    if self.has_fact("occurrenceKey", &[new, next_site])? {
                        found = true;
                        break;
                    }
                }
                if !found {
                    out.removed.insert(site.clone());
                }
            }
            let Some(targets) = mapping.yes.get(decl) else {
                continue;
            };
            if full {
                for dest in targets {
                    if self.has_fact("completeDomain", &[decl, dest])?
                        && !self.call("R41", &[decl.clone(), dest.clone()])?
                    {
                        out.contract_impact
                            .insert((decl.clone(), dest.clone(), site.clone()));
                    }
                }
            }
            let chosen = if let Some(options) = votes.yes.get(site) {
                let dest = options.first().unwrap();
                if options.len() > 1 || votes.denied(site, dest) {
                    out.conflicts.insert(site.clone());
                    continue;
                }
                if mapping.denied(decl, dest) {
                    continue;
                }
                out.suggested.insert(site.clone(), dest.clone());
                dest
            } else {
                if targets.len() > 1 {
                    out.missing.insert(site.clone());
                    continue;
                }
                let dest = targets.first().unwrap();
                if votes.denied(site, dest) || mapping.denied(decl, dest) {
                    continue;
                }
                dest
            };
            if let Some(sites) = successors.filter(|s| s.len() == 1) {
                let to = sites.first().unwrap();
                if !mapping.denied(site, to)
                    && self.has_fact("completeScope", &[new, to])?
                    && after.binding(to) != Some(chosen)
                {
                    out.lost_bindings.insert(site.clone());
                }
            }
        }
        if complete {
            let retained = self.references_for(&after)?;
            for (frag, obj) in self.references_for(&before)? {
                for successor in mapping.yes.get(&frag).into_iter().flatten() {
                    if !self.has_fact("completeDocRefs", &[new, successor])? {
                        continue;
                    }
                    let mut found = false;
                    for dest in mapping.yes.get(&obj).into_iter().flatten() {
                        self.tick()?;
                        if retained.contains(&(successor.clone(), dest.clone())) {
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        out.lost_references.insert((frag, obj));
                        break;
                    }
                }
            }
        }
        Ok(out)
    }
}
