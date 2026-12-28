//! Resolve manifest-local coordinates in the sealed runtime release. An R33
//! membership alone could come from shared memory or a different operation.
use super::*;
use crate::runtime::{Binding, Report, events::Events, release::{Adapter, Manifest}, rpc};
use std::sync::Arc;
use triai_core::{interpreter::Evaluator, package::{ObjectId,identity_key}, plan::Plan};

pub(super) struct Index<'a> {
    pub(super) digest: Id,
    pub(super) coordinates: Vec<u8>,
    pub(super) package: Id,
    pub(super) bytes: Vec<u8>,
    release: &'a Package,
    deployment: Nat,
    ids: BTreeMap<Nat,Nat>,
    evaluator: Evaluator<'a>,
    bindings: Vec<(Id,Binding)>,
    events: Events,
    correlations: BTreeMap<Id,Report>,
}

impl<'a> Index<'a> {
    pub(super) fn open(r: &Runtime<'a>, snapshot: &[u8], plan: &'a Plan) -> Result<Self> {
        let p = r.package;
        p.verify_evidence(r.seal).map_err(|_|Error::Invalid)?;
        let mut targets = p.sources.iter().filter(|s|s.0.0=="validTarget");
        let target = targets.next().ok_or(Error::Invalid)?;
        if targets.next().is_some() || target.4 != identity_key(&["inventory","1"])
            || !p.objects.iter().any(|(k,b)|k==&target.1 && b.as_slice()==snapshot)
        { return Err(Error::Invalid); }
        let mut inputs = p.objects.iter().filter(|(k,_)|matches!(k,ObjectId::Name(n)
            if n.starts_with("triai-runtime/1/manifest/")));
        let (_,raw) = inputs.next().ok_or(Error::Invalid)?;
        if inputs.next().is_some() || r.sends.len()>128 { return Err(Error::Invalid); }
        let manifest: Manifest = serde_json::from_slice(raw).map_err(|_|Error::Invalid)?;
        if manifest.release != p.release { return Err(Error::Invalid); }
        let dictionary: BTreeMap<_,_> = p.dictionary.iter().map(|(n,k,v)|((k,v),n)).collect();
        let mut ids = BTreeMap::new();
        for (local,k,v) in manifest.dictionary {
            let global = *dictionary.get(&(&k,&v)).ok_or(Error::Invalid)?;
            if ids.insert(local,global.clone()).is_some() { return Err(Error::Invalid); }
        }
        let mut objects = BTreeMap::new();
        for (key,bytes) in &p.objects {
            if matches!(key,ObjectId::Name(n) if n.starts_with("triai-runtime/1/object/")) {
                objects.insert(hash(bytes),Arc::<[u8]>::from(bytes.as_slice()));
            }
        }
        let mut events = Events::default();
        let mut correlations = BTreeMap::new();
        let mut bindings = vec![];
        for item in manifest.reports {
            if !matches!(item.adapter,Adapter::Event|Adapter::Causality|Adapter::Rpc) { continue; }
            let bytes = objects.get(&item.report.object).ok_or(Error::Invalid)?;
            let report = Report::decode(&item.report.header,bytes.clone()).map_err(|_|Error::Invalid)?;
            match item.adapter {
                Adapter::Event => {
                    events.insert(item.event.ok_or(Error::Invalid)?,report).map_err(|_|Error::Invalid)?;
                }
                Adapter::Rpc => {
                    #[derive(Deserialize)]
                    struct Origin { source: Id }
                    let origin: Origin = report.declaration().map_err(|_|Error::Invalid)?;
                    bindings.push((origin.source,rpc::project(&report).map_err(|_|Error::Invalid)?));
                }
                Adapter::Causality => {
                    if correlations.insert(hash(report.excerpt()),report).is_some() { return Err(Error::Invalid); }
                }
                _ => return Err(Error::Invalid),
            }
        }
        let mut coordinates = vec![];
        for (send,c) in &r.sends {
            if c.fields.len()>64 { return Err(Error::Limit); }
            if let Some((expected,raw)) = c.receipt {
                if raw.len()>1024*1024 || hash(raw)!=expected { return Err(Error::Digest); }
            }
            coordinates.push((send,&c.selection,&c.context,&c.fields,c.receipt.map(|r|r.0)));
        }
        let bytes = encode(p)?;
        if bytes.len()>128*1024*1024 { return Err(Error::Limit); }
        let package = hash(&bytes);
        let coordinates = encode(&(package,coordinates))?;
        let digest = hash(&coordinates);
        let evaluator = Evaluator::new(plan,&p.ids,&p.rows,8_000_000).map_err(|_|Error::Limit)?;
        Ok(Self {digest,coordinates,package,bytes,release:p,deployment:manifest.deployment,ids,
            evaluator,bindings,events,correlations})
    }

    fn id(&self, local: &Nat) -> Result<Nat> {
        self.ids.get(local).cloned().ok_or(Error::Invalid)
    }

    fn row(&self, name: &str, args: &[&Nat]) -> bool {
        self.release.rows.binary_search(&(name.to_owned(),args.iter().map(|n|(**n).clone()).collect())).is_ok()
    }

    fn declared(&self, endpoint: &verify::Endpoint, source: Id, protocol: &verify::Protocol,
        role: &Nat) -> Result<bool> {
        let Some(local) = &endpoint.endpoint else { return Ok(false) };
        for (origin,b) in &self.bindings {
            if *origin != source || b.deployment != self.deployment || b.instance != endpoint.instance || b.build != endpoint.build
                || b.annotation.1.first()!=Some(local) { continue; }
            let [_,attr] = b.annotation.1.as_slice() else { return Err(Error::Invalid) };
            let tag = ("protocolTag".to_string(),vec![attr.clone(),protocol.operation.clone(),role.clone()]);
            if !b.protocol.contains(&tag) || ![("descriptor",&protocol.operation),("endpointSpec",local)]
                .into_iter().all(|(name,key)|b.protocol.iter().any(|(n,args)| n==name
                && args.first()==Some(key) && args.get(1..)==Some(protocol.descriptor.as_slice())))
            { continue; }
            // The seal checked this exact report's annotation span and blob.
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn check(&self, c: &Coordinates<'_>, replay: &verify::Replay,
        missing: &mut BTreeSet<String>) -> Result<BTreeSet<Row>> {
        let d = replay.decision();
        let s = &c.selection;
        if s.deployment!=self.deployment { return Err(Error::Invalid); }
        let mut rows = BTreeSet::new();
        let start = d.path.send.start;
        let mut ask = |name:&str, args:Vec<Nat>, missing:&mut BTreeSet<String>| -> Result<bool> {
            let found = self.evaluator.member(name,&args).map_err(|_|Error::Limit)?;
            if found { rows.insert((name.to_owned(),args)); }
            else { missing.insert(format!("{name}/{start}")); }
            Ok(found)
        };
        if let Some((approved,raw)) = c.receipt {
            let r: verify::Receipt = serde_json::from_slice(raw).map_err(|_|Error::Invalid)?;
            let report = self.correlations.get(&r.correlations).ok_or(Error::Invalid)?;
            let observed = replay.observe(approved,raw,&self.events,report)?;
            let receipt = observed.receipt();
            ask("R34",vec![self.id(&receipt.receive.id)?,Nat::from(1),self.id(&receipt.send.id)?],missing)?;
        } else { missing.insert(format!("receipt/{start}")); }
        let (Some(op),Some(sender),Some(receiver),verify::Exit::Handler(..)) =
            (&s.protocol,&s.caller.endpoint,&s.receiver.endpoint,&d.exit)
        else { missing.insert(format!("binding/{start}")); return Ok(rows) };
        let operation = self.id(&op.operation)?;
        let sender = self.id(sender)?;
        let receiver = self.id(receiver)?;
        let mut matched = true;
        for (endpoint,source,global,role) in [
            (&s.caller,d.path.client,&sender,Nat::from(0)),
            (&s.receiver,d.path.server,&receiver,Nat::from(1)),
        ] {
            if !self.declared(endpoint,source,op,&role)? {
                missing.insert(format!("declaration/{start}/{role}"));
                matched = false;
                continue;
            }
            let args = vec![global.clone(),operation.clone(),role];
            matched &= ask("R29",args.clone(),missing)? && ask("R32",args,missing)?;
        }
        if !matched { return Ok(rows); }
        let Some(ctx) = &c.context else { missing.insert(format!("context/{start}")); return Ok(rows) };
        let ctx = self.id(ctx)?;
        let deploy = self.id(&s.deployment)?;
        let directed = self.row("inDeployment",&[&ctx,&deploy]) && self.row("emits",&[&sender,&ctx])
            && self.row("accepts",&[&receiver,&ctx]) && self.release.rows.iter().any(|(n,a)|n=="route"
                && matches!(a.as_slice(),[dep,op,from,to,gate] if dep==&deploy && op==&operation
                    && from==&sender && to==&receiver && self.row("gateValue",&[gate,&ctx,&Nat::from(1)])));
        if !directed { missing.insert(format!("route-context/{start}")); return Ok(rows) }
        if !ask("R33",vec![sender.clone(),receiver.clone(),ctx],missing)? { return Ok(rows); }
        let slots: BTreeSet<_> = self.release.rows.iter().filter_map(|(table,args)| {
            match args.as_slice() {
                [group,_,field] if table=="fieldSlot" => Some((group,field)),
                _ => None,
            }
        }).collect();
        for field in &c.fields {
            let field = self.id(field)?;
            let mapped = self.release.rows.iter().any(|(n,a)|n=="fieldMapping" &&
                matches!(a.as_slice(),[from,to,f,target] if from==&sender && to==&receiver && f==&field
                    && self.row("readsField",&[to,target])));
            let sent = self.release.rows.iter().any(|(n,a)|n=="recordBody" &&
                matches!(a.as_slice(),[proto,group] if self.row("sendsField",&[&sender,proto,&field])
                    && slots.contains(&(group,&field))));
            if mapped && sent { ask("R35",vec![field,receiver.clone()],missing)?; }
            else { missing.insert(format!("field/{start}/{field}")); }
        }
        Ok(rows)
    }
}
