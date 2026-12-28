//! Dependency index for one authorized loader environment and recorder.
//! An invocation in a retired VM remains historical evidence only. Neither
//! an old index nor a cache hit is authority to reuse a runtime observation.
use super::{
    Error, EventKey, Report, dispatch::{self, Member},
    lifecycle::{Action, History, Reference}, names::{Layer, Pattern, Rank, Search},
    verify::Checked,
};
use crate::production::observation::Id;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

/// Site IDs are stable across revisions. The parent is the lookup producing
/// the receiver, never a guessed edge between equal property names.
pub struct Lookup<'a> {
    pub search: &'a Search,
    pub receiver: Option<&'a Reference>,
    pub initializers: BTreeSet<EventKey>,
    pub parent: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub layer: Layer,
    pub scope: String,
    pub complete: bool,
    /// Preserve peers, shadowed entries and negative probes.
    pub hits: Vec<(String,String,Rank)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub pattern: Pattern,
    pub guards: BTreeMap<(usize,usize),bool>,
    pub probes: Vec<Probe>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub owner: String,
    pub file: Vec<u8>,
    pub revision: String,
    pub expression: Range<usize>,
    pub reads: BTreeSet<(usize,usize)>,
    pub branches: Vec<Branch>,
    pub limited: bool,
    pub receiver: Option<Reference>,
    pub parent: Option<Id>,
    pub events: BTreeMap<EventKey,Id>,
    pub inventory: Id,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Witness {
    pub receiver: Reference,
    pub property: String,
    pub site: String,
    pub targets: BTreeSet<String>,
    pub open: bool,
    pub events: BTreeMap<EventKey,Id>,
    // An already bound function cannot be retargeted by a later write.
    // A subsequent inventory edit still reopens its static cross-check.
    pub lookups: BTreeSet<Id>,
    receipt: Option<Id>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Index {
    groups: BTreeMap<Id,Group>,
    witnesses: BTreeMap<EventKey,Witness>,
    owners: BTreeMap<String,BTreeSet<Id>>,
    scopes: BTreeMap<String,BTreeSet<Id>>,
    files: BTreeMap<Vec<u8>,BTreeSet<Id>>,
    children: BTreeMap<Id,BTreeSet<Id>>,
    by_event: BTreeMap<EventKey,BTreeSet<Id>>,
    runtimes: BTreeMap<String,BTreeSet<Id>>,
    witness_events: BTreeMap<EventKey,BTreeSet<EventKey>>,
}

pub struct Refresh {
    pub current: Index,
    pub reopened: BTreeSet<Id>,
    pub withdrawn: BTreeSet<Id>,
    pub retired: BTreeSet<EventKey>,
    pub rechecked: BTreeSet<EventKey>,
}

fn charge(left: &mut usize, cost: usize) -> Result<(),Error> {
    *left = left.checked_sub(cost).ok_or(Error::Limit)?;
    Ok(())
}

fn event(k: &EventKey) -> [&super::Nat;4] {
    [&k.run,&k.instance,&k.attempt,&k.sequence]
}

fn digest(v: &impl serde::Serialize) -> Result<Id,Error> {
    let bytes = serde_json::to_vec(v).map_err(|_|Error::Decode)?;
    Ok(Sha256::digest(bytes).into())
}

fn source(r: &Report, raw: Id) -> Result<Id,Error> {
    let h = r.header();
    digest(&(raw,&h.producer,&h.version,&h.build,&h.deployment,h.lo,h.hi))
}

fn generation(r: &Reference) -> [&EventKey;4] {
    [&r.created,&r.entered,&r.loaded,&r.acquired]
}

type Evidence = BTreeMap<EventKey,Id>;

fn attach(out: &mut Evidence, stamps: &Evidence, k: &EventKey) -> Result<(),Error> {
    out.insert(k.clone(),*stamps.get(k).ok_or(Error::Stream)?);
    Ok(())
}

fn group(q: &Lookup<'_>, stamps: &Evidence, left: &mut usize) -> Result<Group,Error> {
    let s = q.search;
    if s.slice.cases.len()!=s.paths.len() || s.paths.is_empty() || s.scopes.is_empty() {
        return Err(Error::Stream);
    }
    let mut events = Evidence::new();
    if let Some(r) = q.receiver {
        let h = s.report.header();
        if r.build!=h.build || r.deployment!=h.deployment { return Err(Error::Stream); }
        for k in generation(r) { attach(&mut events,stamps,k)?; }
    }
    for k in &q.initializers { attach(&mut events,stamps,k)?; }
    let mut branches = Vec::new();
    for (case,path) in s.slice.cases.iter().zip(&s.paths) {
        if path.len()!=s.scopes.len() { return Err(Error::Stream); }
        charge(left,path.len()+case.guards.len())?;
        let mut probes = Vec::new();
        for (i,visit) in path.iter().enumerate() {
            if visit.scope!=i { return Err(Error::Stream); }
            let scope = &s.scopes[i];
            charge(left,visit.hits.len())?;
            let mut hits = Vec::new();
            for hit in &visit.hits {
                let e = scope.entries.get(hit.entry).ok_or(Error::Stream)?;
                if !case.pattern.accepts(&e.name) { return Err(Error::Stream); }
                hits.push((e.name.clone(),e.target.clone(),hit.rank));
            }
            probes.push(Probe { layer:scope.layer, scope:scope.identity.clone(), complete:scope.complete, hits });
        }
        branches.push(Branch {pattern:case.pattern.clone(),guards:case.guards.clone(),probes});
    }
    let mut reads = s.slice.reads.clone();
    reads.insert((s.slice.expression.start,s.slice.expression.end));
    Ok(Group {
        owner:s.owner.clone(),file:s.slice.version.file.clone(),revision:s.slice.version.revision.clone(),
        expression:s.slice.expression.clone(),reads,branches,limited:s.slice.limited,
        receiver:q.receiver.cloned(),parent:q.parent,events,
        inventory:source(&s.report,Sha256::digest(s.report.raw()).into())?,
    })
}

impl Index {
    pub fn groups(&self) -> &BTreeMap<Id,Group> { &self.groups }
    pub fn witnesses(&self) -> &BTreeMap<EventKey,Witness> { &self.witnesses }

    fn expand(&self, mut set:BTreeSet<Id>) -> BTreeSet<Id> {
        let mut work: Vec<_> = set.iter().copied().collect();
        while let Some(id) = work.pop() {
            for &child in self.children.get(&id).into_iter().flatten() {
                if set.insert(child) { work.push(child); }
            }
        }
        set
    }

    /// A new root/alias/prototype may not be among the old scopes. Consult
    /// the receiver's full demand, not just subscribers of the prior winner.
    /// None denotes a reordering, coverage change or an unknown hook.
    pub fn subscribers(&self, owner:&str, name:Option<&str>) -> BTreeSet<Id> {
        self.expand(self.owners.get(owner).into_iter().flatten().copied().filter(|id|{
            let g=&self.groups[id];
            g.limited || name.is_none_or(|n|g.branches.iter().any(|b|b.pattern.accepts(n)))
        }).collect())
    }

    /// Edits within an existing export table, alias or prototype. A newly
    /// inserted scope must also wake the owning search via subscribers().
    pub fn changed_scope(&self, scope:&str, name:Option<&str>) -> BTreeSet<Id> {
        self.expand(self.scopes.get(scope).into_iter().flatten().copied().filter(|id|{
            let g=&self.groups[id];
            g.limited || name.is_none_or(|n|g.branches.iter().any(|b|b.pattern.accepts(n)))
        }).collect())
    }

    pub fn changed_source(&self, file:&[u8], edit:Range<usize>) -> BTreeSet<Id> {
        self.expand(self.files.get(file).into_iter().flatten().copied().filter(|id|{
            let g=&self.groups[id];
            g.limited || g.reads.iter().any(|&(a,b)|a<=edit.end && edit.start<=b)
        }).collect())
    }

    pub fn changed_event(&self, key:&EventKey) -> BTreeSet<Id> {
        self.expand(self.by_event.get(key).cloned().unwrap_or_default())
    }

    pub fn affected_invocations(&self, key:&EventKey) -> BTreeSet<EventKey> {
        let changed=self.changed_event(key);
        let mut calls=self.witness_events.get(key).cloned().unwrap_or_default();
        for (call,w) in &self.witnesses {
            if !w.lookups.is_disjoint(&changed) { calls.insert(call.clone()); }
        }
        calls
    }

    /// New context or module initialization has no previous event key.
    /// A VM teardown is modelled by omitting both filters.
    pub fn initialized(&self, runtime:&str, context:Option<&str>, module:Option<&str>) -> BTreeSet<Id> {
        self.expand(self.runtimes.get(runtime).into_iter().flatten().copied().filter(|id|{
            self.groups[id].receiver.as_ref().is_some_and(|r|
                context.is_none_or(|c|c==r.context) && module.is_none_or(|m|m==r.module))
        }).collect())
    }

    pub fn changed_property(&self, acquired:&EventKey, name:Option<&str>) -> BTreeSet<Id> {
        self.expand(self.by_event.get(acquired).into_iter().flatten().copied().filter(|id|{
            let g=&self.groups[id];
            g.receiver.as_ref().is_some_and(|r| &r.acquired==acquired)
                && (g.limited || name.is_none_or(|n|g.branches.iter().any(|b|b.pattern.accepts(n))))
        }).collect())
    }

    /// Reconcile the complete next set of authenticated searches. Absence
    /// removes a site; a search containing only misses remains subscribed.
    /// The old state is untouched if replay or accounting fails.
    pub fn refresh(&self, history:&History, lookups:&BTreeMap<Id,Lookup<'_>>) -> Result<Refresh,Error> {
        let next = Self::snapshot(history,lookups)?;
        Ok(self.delta(next))
    }

    /// One independently checked invocation. Always use the same stable
    /// site for its loader/member pair, including across runtime restarts.
    pub fn checked(&self, checked:&Checked, site:Id) -> Result<Refresh,Error> {
        let receipt = checked.receipt();
        let receiver = &receipt.receiver;
        let loader = digest(&("s05/loader",site))?;
        let member = digest(&("s05/member",site))?;
        let lookups = BTreeMap::from([
            (loader,Lookup {search:checked.loader(),receiver:Some(receiver),
                initializers:BTreeSet::new(),parent:None}),
            (member,Lookup {search:checked.members(),receiver:Some(receiver),
                initializers:BTreeSet::new(),parent:Some(loader)}),
        ]);
        let mut next = Self::snapshot(checked.history(),&lookups)?;
        next.witnesses.retain(|key,_|key==checked.invocation());
        next.witness_events.retain(|_,keys| {
            keys.retain(|key|key==checked.invocation());
            !keys.is_empty()
        });
        if let Some(w)=next.witnesses.get_mut(checked.invocation()) {
            let list = |keys:&Option<Vec<EventKey>>|keys.as_ref().map(|v|v.iter()
                .map(|k|event(k).map(|n|(*n).clone())).collect::<Vec<_>>());
            w.receipt=Some(digest(&(list(&receipt.writes),list(&receipt.hooks),
                checked.candidates(),checked.unique_in_context()))?);
        }
        Ok(self.delta(next))
    }

    fn snapshot(history:&History,lookups:&BTreeMap<Id,Lookup<'_>>) -> Result<Self,Error> {
        let mut left=1_000_000usize;
        charge(&mut left,history.events().len())?;
        charge(&mut left,lookups.len())?;
        let mut next=Self::default();
        let mut stamps=Evidence::new();
        // Multiple recorder excerpts may share the same immutable Arc.
        // Its address is only a per-scan memo key and never enters identity.
        let mut blobs=BTreeMap::new();
        for k in history.events().keys() {
            let sources=history.sources(k);
            if sources.is_empty() { return Err(Error::Stream); }
            charge(&mut left,sources.len())?;
            let hashes=sources.iter().map(|r|{
                let raw=r.raw();
                let blob=blobs.entry((raw.as_ptr(),raw.len()))
                    .or_insert_with(||Id::from(Sha256::digest(raw)));
                source(r,*blob)
            }).collect::<Result<BTreeSet<_>,_>>()?;
            stamps.insert(k.clone(),digest(&hashes)?);
        }
        // Resolve parents before children. A missing parent or a retired
        // acquisition removes the entire dependent subtree from this cut.
        let mut ready=Vec::new();
        let mut edges:BTreeMap<Id,Vec<Id>>=BTreeMap::new();
        for (&id,q) in lookups {
            match q.parent {
                Some(p) if lookups.contains_key(&p) => edges.entry(p).or_default().push(id),
                _ => ready.push(id),
            }
        }
        let mut visited=0;
        while let Some(id)=ready.pop() {
            visited+=1;
            let q=&lookups[&id];
            if let Some(sites)=edges.remove(&id) { ready.extend(sites); }
            if q.parent.is_some_and(|p|!next.groups.contains_key(&p))
                || q.receiver.is_some_and(|r|!history.current(r)) { continue; }
            let g=group(q,&stamps,&mut left)?;
            if let Some(r)=&g.receiver {
                next.runtimes.entry(r.runtime.clone()).or_default().insert(id);
            }
            if let Some(p)=g.parent { next.children.entry(p).or_default().insert(id); }
            next.owners.entry(g.owner.clone()).or_default().insert(id);
            for scope in &q.search.scopes {
                next.scopes.entry(scope.identity.clone()).or_default().insert(id);
            }
            next.files.entry(g.file.clone()).or_default().insert(id);
            for key in g.events.keys() { next.by_event.entry(key.clone()).or_default().insert(id); }
            next.groups.insert(id,g);
        }
        if visited!=lookups.len() { return Err(Error::Lifecycle); }
        for (key,r) in history.uses() {
            let Some(receiver)=r else { continue };
            let Action::Member {operation,..}=&history.events()[key].action else { continue };
            let name=match operation {
                Member::Write {property,..}=>Some(property.as_str()),
                Member::Intervene {property,..}=>property.as_deref(),
                _=>continue,
            };
            let cost=next.by_event.get(&receiver.acquired).map_or(0,BTreeSet::len);
            charge(&mut left,cost)?;
            let affected=next.changed_property(&receiver.acquired,name);
            charge(&mut left,affected.len())?;
            for id in affected {
                attach(&mut next.groups.get_mut(&id).ok_or(Error::Stream)?.events,&stamps,key)?;
                next.by_event.entry(key.clone()).or_default().insert(id);
            }
        }
        for call in dispatch::trace(history)?.calls {
            let r=call.receiver;
            if !history.current(r) { continue; }
            let mut events=Evidence::new();
            for k in generation(r).into_iter().chain(call.write)
                .chain([call.binding,call.checked,call.invoked])
                .chain(call.arguments.iter().map(|(k,_)|*k))
                .chain(call.result.map(|(k,_)|k))
                .chain(call.interference.iter().map(|x|x.event)) {
                attach(&mut events,&stamps,k)?;
            }
            let mut deps=BTreeSet::new();
            for &id in next.by_event.get(&r.acquired).into_iter().flatten() {
                charge(&mut left,1)?;
                let g=&next.groups[&id];
                if g.receiver.as_ref()==Some(r) { deps.insert(id); }
            }
            let w=Witness {
                receiver:r.clone(),property:call.property.to_owned(),site:call.site.to_owned(),
                targets:call.targets.into_iter().map(str::to_owned).collect(),
                open:call.open,events,lookups:deps,receipt:None,
            };
            for key in w.events.keys() {
                next.witness_events.entry(key.clone()).or_default().insert(call.invoked.clone());
            }
            if next.witnesses.insert(call.invoked.clone(),w).is_some() { return Err(Error::Ambiguous); }
        }
        Ok(next)
    }

    fn delta(&self,next:Self)->Refresh {
        let withdrawn=self.groups.keys().filter(|id|!next.groups.contains_key(*id)).copied().collect();
        let reopened=next.expand(next.groups.iter().filter_map(|(&id,g)|
            (self.groups.get(&id)!=Some(g)).then_some(id)).collect());
        let retired=self.witnesses.iter().filter_map(|(k,w)|
            (next.witnesses.get(k)!=Some(w)||!w.lookups.is_disjoint(&reopened)).then_some(k.clone())).collect();
        let rechecked=next.witnesses.iter().filter_map(|(k,w)|
            (self.witnesses.get(k)!=Some(w)||!w.lookups.is_disjoint(&reopened)).then_some(k.clone())).collect();
        Refresh {current:next,reopened,withdrawn,retired,rechecked}
    }
}
