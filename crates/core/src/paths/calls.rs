//! Target-local signatures, dispatch and nonempty calling paths.
use super::{EvalError, Evaluator, Index, Nat, Paths, scope::ScopeIndex};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct Calls {
    /// R18, caller-site to possible implementations.
    pub implementations: BTreeMap<Nat, BTreeSet<Nat>>,
    /// Witness sites retained on deduplicated (caller, callee) edges.
    pub sites: BTreeMap<(Nat, Nat), BTreeSet<Nat>>,
    pub forward: Paths<Nat>,
    pub reverse: Paths<Nat>,
    /// R26 (site, argument, implementation, formal).
    pub parameters: BTreeSet<(Nat, Nat, Nat, Nat)>,
    /// R57 (fragment, implementation).
    pub examples: BTreeSet<(Nat, Nat)>,
}

impl Evaluator<'_> {
    /// R16 per access. An unbound type parameter contributes no result.
    pub fn member_types(&self, target: &Nat, access: &Nat) -> Result<BTreeSet<Nat>, EvalError> {
        let scope = self.scope_index(target)?;
        let mut types = BTreeSet::new();
        for usage in self.facts_for("memberUse", access)? {
            let receiver = &usage[1];
            let Some(decl) = scope.binding(&usage[2]) else {
                continue;
            };
            for owner in self.scan_rows("typeDecl") {
                if !self.call("R17", &[target.clone(), receiver.clone(), owner[0].clone()])?
                    || !self.call("R12", &[target.clone(), owner[0].clone(), decl.clone()])?
                {
                    continue;
                }
                for child in self.facts_for("syntaxChild", decl)? {
                    if child[1] != Nat::from(2)
                        || !self.call("R13", &[target.clone(), decl.clone(), child[2].clone()])?
                    {
                        continue;
                    }
                    for raw in self.facts_for("renderedType", &child[2])? {
                        let slots: BTreeSet<_> = self
                            .facts_for("typeParameter", &owner[0])?
                            .iter()
                            .filter(|r| r[1] == raw[1])
                            .map(|r| &r[2])
                            .collect();
                        if slots.is_empty() {
                            types.insert(raw[1].clone());
                        } else {
                            for arg in self.facts_for("instanceArg", receiver)? {
                                if slots.contains(&arg[1]) {
                                    types.insert(arg[2].clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(types)
    }
}

struct Dispatch {
    parents: Paths<Nat>,
    // slot -> owner -> concrete methods
    slots: BTreeMap<Nat, Index<Nat>>,
    resolved: BTreeMap<(Nat, Nat), BTreeSet<Nat>>,
}

impl Dispatch {
    fn build(ev: &Evaluator<'_>, scope: &ScopeIndex) -> Result<Self, EvalError> {
        let mut edges = Vec::new();
        for clause in ev.scan_rows("baseClause") {
            ev.tick()?;
            for (parent, _) in scope.bases(&clause[0]) {
                ev.tick()?;
                edges.push((clause[0].clone(), parent.clone()));
            }
        }
        let mut slots = BTreeMap::<Nat, Index<Nat>>::new();
        let mut owners = Index::new();
        for body in ev.scan_rows("bodyScope") {
            ev.tick()?;
            owners.entry(&body[1]).or_default().insert(&body[0]);
        }
        for method in ev.scan_rows("slotKey") {
            if !ev.has_fact("concrete", &[&method[0]])? {
                continue;
            }
            for lexical in ev.facts_for("lexical", &method[0])? {
                if lexical[2] != Nat::from(0) {
                    continue;
                }
                for &owner in owners.get(&lexical[1]).into_iter().flatten() {
                    if ev.call(
                        "R12",
                        &[scope.target.clone(), owner.clone(), method[0].clone()],
                    )? {
                        slots
                            .entry(method[1].clone())
                            .or_default()
                            .entry(owner.clone())
                            .or_default()
                            .insert(method[0].clone());
                    }
                }
            }
        }
        Ok(Self {
            parents: edges.into_iter().collect(),
            slots,
            resolved: BTreeMap::new(),
        })
    }

    fn resolve(
        &mut self,
        ev: &Evaluator<'_>,
        receiver: &Nat,
        slot: &Nat,
    ) -> Result<&BTreeSet<Nat>, EvalError> {
        let entry = self.resolved.entry((receiver.clone(), slot.clone()));
        if let std::collections::btree_map::Entry::Occupied(found) = entry {
            return Ok(found.into_mut());
        }
        let mut result = BTreeSet::new();
        if let Some(owners) = self.slots.get(slot) {
            let mut visible = self.parents.reachable(receiver);
            visible.insert(receiver.clone());
            visible.retain(|owner| owners.contains_key(owner));
            // A candidate shadows only its own ancestors. Incomparable
            // branches in a multiple-inheritance graph remain independent.
            let mut hidden = BTreeSet::new();
            for mid in &visible {
                ev.tick()?;
                hidden.extend(self.parents.reachable(mid));
            }
            for owner in visible.difference(&hidden) {
                result.extend(owners[owner].iter().cloned());
            }
        }
        Ok(entry.or_insert(result))
    }
}

impl Evaluator<'_> {
    pub fn call_index(&self, target: &Nat) -> Result<Calls, EvalError> {
        let scope = self.scope_index(target)?;
        let mut dispatch = Dispatch::build(self, &scope)?;
        let mut implementations = Index::new();
        let mut sites = BTreeMap::<_, BTreeSet<_>>::new();
        for enclosing in self.scan_rows("enclosing") {
            let (caller, site) = (&enclosing[1], &enclosing[0]);
            if !self.call("R14", &[target.clone(), caller.clone(), site.clone()])? {
                continue;
            }
            for name in self.facts_for("calleeName", site)? {
                let Some(slot) = scope.binding(&name[1]) else {
                    continue;
                };
                let methods = implementations.entry(site.clone()).or_default();
                if self.has_fact("staticMethod", &[slot])? {
                    methods.insert(slot.clone());
                }
                for recv in self.facts_for("receiverAt", site)? {
                    for ty in self.scan_rows("typeDecl") {
                        if !self.call("R17", &[target.clone(), recv[1].clone(), ty[0].clone()])? {
                            continue;
                        }
                        for key in self.facts_for("slotKey", slot)? {
                            methods
                                .extend(dispatch.resolve(self, &ty[0], &key[1])?.iter().cloned());
                        }
                    }
                }
            }
            for method in implementations.get(site).into_iter().flatten() {
                self.tick()?;
                sites
                    .entry((caller.clone(), method.clone()))
                    .or_default()
                    .insert(site.clone());
            }
        }
        implementations.retain(|_, methods| !methods.is_empty());
        let forward: Paths<_> = sites.keys().cloned().collect();
        let reverse = forward.reversed();
        let mut parameters = BTreeSet::new();
        for (site, methods) in &implementations {
            for child in self.facts_for("childAt", site)? {
                if !self.has_fact("syntaxChild", &[site, &Nat::from(4), &child[2]])? {
                    continue;
                }
                for method in methods {
                    for formal in self.facts_for("formalAt", method)? {
                        if formal[1] == child[1] {
                            parameters.insert((
                                site.clone(),
                                child[2].clone(),
                                method.clone(),
                                formal[2].clone(),
                            ));
                        }
                    }
                }
            }
        }
        let mut examples = BTreeSet::new();
        for frag in self.scan_rows("rangeAtDoc") {
            if !self.call("R55", &[frag[1].clone(), target.clone(), Nat::from(1)])? {
                continue;
            }
            for site in self.facts_for("exampleSite", &frag[0])? {
                for method in implementations.get(&site[1]).into_iter().flatten() {
                    self.tick()?;
                    examples.insert((frag[0].clone(), method.clone()));
                }
            }
        }
        Ok(Calls {
            implementations,
            sites,
            forward,
            reverse,
            parameters,
            examples,
        })
    }
}
