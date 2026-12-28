use super::*;

fn local<'a>(node:&Observation,draft:&'a Draft<'_>) -> Materials<'a> {
    node.record().reads.iter().filter_map(|r| match r {
        Read::Point { object } => Some((*object,draft.materials.get(object)?.as_slice())),
        Read::Range { .. } => None,
    }).collect()
}

struct Router<'a,'b> {
    draft:&'a Draft<'b>,
    gate:&'a Admission<'a>,
}

impl dispatch::Host for Router<'_,'_> {
    fn routes(&self,claim:&Claim,_:&[Condition]) -> BTreeSet<(Id,String)> {
        if claim.input == self.draft.input && TABLES.iter().any(|t| trigger(t).input == claim.predicate) {
            BTreeSet::from([(claim.input,"s04.target".into())])
        } else { BTreeSet::new() }
    }
    fn derive(&self,task:&dispatch::Task,ordered:&[&Support]) -> dispatch::Decision {
        if let [seed] = ordered
            && let Some((_,_,root)) = self.draft.proofs.get(&seed.observation().id())
            && task.plugin == ID && task.unit == self.draft.input && task.rule == root.claim().predicate
        { return dispatch::Decision::Proposed(Box::new(root.clone())); }
        dispatch::Decision::NoMatch
    }
    fn verify(&self,unit:Id,plugin:&Plugin,record:&Record,joint:&[Support]) -> bool {
        let [seed] = joint else { return false };
        let Some((_,_,root)) = self.draft.proofs.get(&seed.observation().id()) else { return false };
        unit == self.draft.input && plugin.id == ID && root.record() == record
            && self.gate.verify(record,joint,&local(root,self.draft))
    }
}

impl Draft<'_> {
    /// Seal a dedicated S04 release without changing the current head.
    pub fn seal(&self, registry:&Registry, history:&History, host:&impl Host, gate:&Admission<'_>,
        implementation:Id, rules:String) -> Result<(release::Candidate,lifecycle::Run),Error>
    {
        let (package,run,frozen) = self.admit(registry,history,host,gate,implementation)?;
        let pin = &self.request.publication.target;
        let target = triai_core::session::Target { generation: pin.generation, fingerprint: pin.fingerprint.clone() };
        let candidate = release::seal(history,gate,target,rules,package,&frozen).map_err(Error::Release)?;
        if !self.allowed(registry,host) { return Err(Error::Denied); }
        Ok((candidate,run))
    }

    /// A detached contribution. The coordinator can compose the returned
    /// supports with other authorized scenes before calling release::seal.
    pub fn admit(&self, registry:&Registry, history:&History, host:&impl Host, gate:&Admission<'_>,
        implementation:Id) -> Result<(Package,lifecycle::Run,dispatch::Frozen),Error>
    {
        if gate.input != self.input || !self.allowed(registry,host) { return Err(Error::Denied); }
        let req = self.request;
        let units = BTreeMap::from([(self.input,dispatch::Unit {
            target:req.snapshot.target.triple.clone(),context:req.workspace.capture.snapshot().fingerprint(),
            environment:req.environment.clone(),
        })]);
        let plans = TABLES.map(|table| {
            let arity = if matches!(table,"loaded"|"debugOrigin") { 3 } else { 5 };
            dispatch::Plan {
                plugin:ID, rule:table.into(), phase:0, output:table.into(),kind:Proposition::Observation,
                inputs:vec![dispatch::Port { trigger:trigger(table),kind:Proposition::Observation,
                    arguments:(0..=arity).map(dispatch::Argument::Variable).collect() }],
            }
        });
        let mut seeds = Vec::new();
        for (_,seed,_) in self.projections() {
            let bytes = local(seed,self);
            seeds.push(seed.verify(&[],|r,p| gate.verify(r,p,&bytes)).map_err(Error::Observation)?);
        }
        let mut limit = 200_000usize;
        let frozen = dispatch::run(registry,self.input,&units,&plans,seeds,&Router { draft:self,gate },
            || { limit = limit.checked_sub(1).ok_or(())?; Ok(()) }).map_err(Error::Dispatch)?;
        if !frozen.pending.is_empty() { return Err(Error::Denied); }
        let mut coverage = coverage::Coverage::new(ID,self.input,self.input,coverage::Scope::Open);
        for &id in req.snapshot.groups.keys() {
            let scan = if let Some(reason) = self.missing.get(&id) {
                coverage::Scan::Failed(reason.clone())
            } else if self.gaps.contains(&id) {
                coverage::Scan::Failed("unverified wrapper".into())
            } else { coverage::Scan::Success };
            coverage.scan(id,scan).map_err(Error::Coverage)?;
        }
        let mut package = self.package.clone();
        let mut reports = BTreeMap::new();
        let mut remaining = 128*1024*1024usize;
        for (row,seed,root) in self.projections() {
            if !frozen.supports.contains_key(&root.id()) { return Err(Error::Denied); }
            let mut bytes = local(seed,self);
            bytes.extend(local(root,self));
            let proof = archive::Report::build(row.clone(),root.id(),&[seed.clone(),root.clone()],
                &bytes,gate).map_err(Error::Archive)?;
            remaining = remaining.checked_sub(proof.bytes().len()).ok_or(Error::Limit)?;
            let replayed = archive::replay(proof.source(),proof.bytes(),gate).map_err(Error::Archive)?;
            coverage.accept(self.input,&replayed).map_err(Error::Coverage)?;
            reports.insert(proof.source().clone(),proof.bytes().to_vec());
            proof.attach(&mut package).map_err(Error::Archive)?;
        }
        let approved = gate.preview(history,&encode(&package)?).map_err(Error::Package)?;
        if approved != package || !self.allowed(registry,host) { return Err(Error::Denied); }
        let contract = plugin();
        let rules = contract.rules.iter().map(|r| (r.clone(),"1".into())).collect();
        let pin = lifecycle::Pin { contract, rules, implementation };
        Ok((approved,lifecycle::Run { pin,coverage,conflicts:Vec::new(),reports },frozen))
    }
}
