use super::*;
use triai_core::package::EvidenceVerifier;

fn local<'a>(obs: &Observation, draft: &'a Draft) -> Materials<'a> {
    obs.record().reads.iter().filter_map(|read| match read {
        Read::Point { object } => Some((*object, draft.materials.get(object)?.as_slice())),
        Read::Range { .. } => None,
    }).collect()
}

struct Router<'a> {
    draft: &'a Draft,
    gate: &'a Admission<'a>,
}

impl dispatch::Host for Router<'_> {
    fn routes(&self, claim: &Claim, _: &[Condition]) -> BTreeSet<(Id, String)> {
        if INPUTS.contains(&claim.predicate.as_str()) && claim.input == self.draft.input() {
            BTreeSet::from([(self.draft.input(), INDEX.into())])
        } else {
            BTreeSet::new()
        }
    }

    fn derive(&self, task: &dispatch::Task, ordered: &[&Support]) -> dispatch::Decision {
        if task.unit != self.draft.input() || task.plugin != ID || task.rule != "join"
            || !ordered.iter().map(|s| s.observation().id()).eq(self.draft.seeds.iter().map(Observation::id)) {
            return dispatch::Decision::NoMatch;
        }
        dispatch::Decision::Proposed(Box::new(self.draft.joint.clone()))
    }

    fn verify(&self, unit: Id, plugin: &Plugin, record: &Record, joint: &[Support]) -> bool {
        let node = &self.draft.joint;
        unit == self.draft.input() && plugin.id == ID && node.record() == record
            && self.gate.verify(record, joint, &local(node, self.draft))
    }
}

impl Draft {
    fn join(&self, registry: &Registry, gate: &Admission<'_>) -> Result<dispatch::Frozen, Error> {
        let input = self.input();
        if input != gate.input || registry.resolve(ID, &self.environment).map_err(Error::Registry)? != &plugin() {
            return Err(Error::Scope);
        }
        let scope = self.joint.claim();
        let units = BTreeMap::from([(input, dispatch::Unit {
            target: scope.target.clone(), context: scope.context.clone(),
            environment: self.environment.clone(),
        })]);
        let plan = dispatch::Plan {
            plugin: ID, rule: "join".into(), phase: 0, output: JOIN.into(),
            kind: Proposition::Observation,
            inputs: INPUTS.iter().map(|name| dispatch::Port {
                trigger: trigger(name), kind: Proposition::Observation,
                arguments: vec![dispatch::Argument::Variable(0)],
            }).collect(),
        };
        let mut seeds = Vec::new();
        for node in &self.seeds {
            let materials = local(node, self);
            seeds.push(node.verify(&[], |record, premises| gate.verify(record, premises, &materials))
                .map_err(Error::Observation)?);
        }
        let mut budget = 100_000usize;
        dispatch::run(registry, input, &units, &[plan], seeds, &Router { draft: self, gate },
            || { budget = budget.checked_sub(1).ok_or(())?; Ok(()) }).map_err(Error::Dispatch)
    }

    /// Detached contribution only. The release coordinator composes it with
    /// other producers. No internal listener/dispatch summary becomes a row.
    pub fn admit(
        &self, registry: &Registry, history: &History, gate: &Admission<'_>, implementation: Id,
        original: &dyn EvidenceVerifier,
    ) -> Result<(Package, lifecycle::Run), Error> {
        // The original sources include raw language records. The S06 gate
        // only authenticates the new joint reports, never the base package.
        let mut package = history.preview(&encode(&self.base)?, Some(original))
            .map_err(Error::Package)?;
        if package != self.base { return Err(Error::Scope); }
        let input = self.input();
        let joined = self.join(registry, gate)?;
        if !joined.pending.is_empty() || !joined.supports.contains_key(&self.joint.id()) {
            return Err(Error::Scope);
        }
        let mut coverage = coverage::Coverage::new(ID, input, input, coverage::Scope::Open);
        coverage.scan(input, coverage::Scan::Success).map_err(Error::Coverage)?;
        for reason in self.missing.iter().cloned() {
            coverage.scan(digest(reason.as_bytes()), coverage::Scan::Failed(reason)).map_err(Error::Coverage)?;
        }
        for support in joined.supports.values() {
            coverage.accept(input, support).map_err(Error::Coverage)?;
        }
        let mut reports = BTreeMap::new();
        let mut left = 128 * 1024 * 1024usize;
        let mut nodes = self.seeds.clone();
        nodes.push(self.joint.clone());
        let mut shared = Materials::new();
        for node in &nodes { shared.extend(local(node, self)); }
        for (row, root) in &self.roots {
            let mut bytes = shared.clone();
            bytes.extend(local(root, self));
            let size = bytes.values().try_fold(0usize, |n, b| n.checked_add(b.len())).ok_or(Error::Limit)?;
            if size > left { return Err(Error::Limit); }
            nodes.push(root.clone());
            let proof = archive::Report::build(row.clone(), root.id(), &nodes, &bytes, gate)
                .map_err(Error::Archive)?;
            nodes.pop();
            left = left.checked_sub(proof.bytes().len()).ok_or(Error::Limit)?;
            let support = archive::replay(proof.source(), proof.bytes(), gate).map_err(Error::Archive)?;
            coverage.accept(input, &support).map_err(Error::Coverage)?;
            reports.insert(proof.source().clone(), proof.bytes().to_vec());
            proof.attach(&mut package).map_err(Error::Archive)?;
        }
        // attach() only adds a report object and a source for an existing
        // row. Recheck all new mappings against the final dictionary.
        for (source, bytes) in &reports {
            if !gate.source(&package, source, bytes) { return Err(Error::Scope); }
        }
        let approved = history.preview(&encode(&package)?, None).map_err(Error::Package)?;
        let contract = plugin();
        let rules = contract.rules.iter().map(|r| (r.clone(), "1".into())).collect();
        let pin = lifecycle::Pin { contract, rules, implementation };
        Ok((approved, lifecycle::Run { pin, coverage, conflicts: vec![], reports }))
    }
}
