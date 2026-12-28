use super::*;

struct Router<'a> {
    draft: &'a Draft,
    gate: &'a Admission<'a>,
}

fn local<'a>(draft: &'a Draft, obs: &Observation) -> Materials<'a> {
    obs.record().reads.iter().filter_map(|read| match read {
        Read::Point { object } => Some((*object, draft.materials.get(object)?.as_slice())),
        Read::Range { .. } => None,
    }).collect()
}

impl dispatch::Host for Router<'_> {
    fn routes(&self, claim: &Claim, conditions: &[Condition]) -> BTreeSet<(Id, String)> {
        let scope = &self.draft.scope;
        if claim.input == scope.input && conditions == scope.conditions.as_slice()
            && PARTS.contains(&claim.predicate.as_str()) {
            BTreeSet::from([(scope.input, "s11.resource".into())])
        } else { BTreeSet::new() }
    }

    fn derive(&self, task: &dispatch::Task, ordered: &[&Support]) -> dispatch::Decision {
        if task.plugin != ID || task.unit != self.draft.scope.input || task.rule != "join"
            || !ordered.iter().map(|s| s.observation().id()).eq(self.draft.seeds.iter().map(Observation::id)) {
            return dispatch::Decision::NoMatch;
        }
        dispatch::Decision::Proposed(Box::new(self.draft.joint.clone()))
    }

    fn verify(&self, unit: Id, plugin: &Plugin, record: &Record, joint: &[Support]) -> bool {
        let expected = &self.draft.joint;
        unit == self.draft.scope.input && plugin.id == ID && record == expected.record()
            && self.gate.verify(record, joint, &local(self.draft, expected))
    }
}

impl Draft {
    fn join(&self, registry: &Registry, gate: &Admission<'_>) -> Result<dispatch::Frozen, Error> {
        let input = self.scope.input;
        if gate.input != input || !self.gaps.is_empty()
            || registry.resolve(ID, &self.scope.environment).map_err(Error::Registry)? != &plugin() {
            return Err(Error::Scope);
        }
        let units = BTreeMap::from([(input, dispatch::Unit {
            target: self.scope.target.clone(), context: self.scope.context.to_string(),
            environment: self.scope.environment.clone(),
        })]);
        let plan = dispatch::Plan {
            plugin: ID, rule: "join".into(), phase: 11, output: JOINT.into(),
            kind: Proposition::Observation,
            inputs: PARTS.iter().map(|name| dispatch::Port {
                trigger: trigger(name), kind: Proposition::Observation,
                arguments: vec![dispatch::Argument::Variable(0)],
            }).collect(),
        };
        let mut seeds = Vec::new();
        for obs in &self.seeds {
            let materials = local(self, obs);
            seeds.push(obs.verify(&[], |r, p| gate.verify(r, p, &materials)).map_err(|_| Error::Scope)?);
        }
        let mut budget = 100_000usize;
        let result = dispatch::run(registry, input, &units, &[plan], seeds, &Router { draft: self, gate },
            || { budget = budget.checked_sub(1).ok_or(())?; Ok(()) }).map_err(Error::Dispatch)?;
        if !result.pending.is_empty() || !result.supports.contains_key(&self.joint.id()) {
            return Err(Error::Scope);
        }
        Ok(result)
    }

    /// A fresh dictionary and id allocation are owned by the coordinator.
    /// Never copy old rows when rebuilding or disabling a resource group.
    pub fn admit(
        &self, registry: &Registry, history: &History, gate: &Admission<'_>,
        implementation: Id, mut package: Package,
    ) -> Result<(Package, lifecycle::Run), Error> {
        if !package.rows.is_empty() || !package.objects.is_empty() || !package.sources.is_empty()
            || !package.approvals.is_empty() { return Err(Error::Scope); }
        let joined = self.join(registry, gate)?;
        let domain = self.joint.id();
        let mut coverage = coverage::Coverage::new(ID, self.scope.input, domain, coverage::Scope::Open);
        coverage.scan(domain, coverage::Scan::Success).map_err(Error::Coverage)?;
        for support in joined.supports.values() {
            coverage.accept(domain, support).map_err(Error::Coverage)?;
        }
        let mut nodes = self.seeds.clone();
        nodes.push(self.joint.clone());
        let mut shared = Materials::new();
        for obs in &nodes { shared.extend(local(self, obs)); }
        let mut reports = BTreeMap::new();
        let mut remaining = 128 * 1024 * 1024usize;
        package.rows = self.roots.iter().map(|(row, _)| row.clone()).collect();
        package.rows.sort_unstable();
        package.rows.dedup();
        for (row, root) in &self.roots {
            let mut materials = shared.clone();
            materials.extend(local(self, root));
            let size = materials.values().try_fold(0usize, |n, b| n.checked_add(b.len()))
                .ok_or(Error::Limit)?;
            if size > remaining { return Err(Error::Limit); }
            nodes.push(root.clone());
            let proof = archive::Report::build(row.clone(), root.id(), &nodes, &materials, gate)
                .map_err(Error::Archive)?;
            nodes.pop();
            remaining = remaining.checked_sub(proof.bytes().len()).ok_or(Error::Limit)?;
            let support = archive::replay(proof.source(), proof.bytes(), gate).map_err(Error::Archive)?;
            coverage.accept(domain, &support).map_err(Error::Coverage)?;
            reports.insert(proof.source().clone(), proof.bytes().to_vec());
            proof.attach(&mut package).map_err(Error::Archive)?;
        }
        let bytes = serde_json::to_vec(&package).map_err(|_| Error::Scope)?;
        let checked = gate.preview(history, &bytes).map_err(|_| Error::Scope)?;
        let contract = plugin();
        let rules = contract.rules.iter().map(|r| (r.clone(), "1".into())).collect();
        let pin = lifecycle::Pin { contract, rules, implementation };
        Ok((checked, lifecycle::Run { pin, coverage, conflicts: vec![], reports }))
    }
}
