//! Runtime handling for S04. Reconstruct an object flow from the ordered
//! recorder stream. A loader instance and its image-relative debugger entry
//! are separate prerequisites. No invocation or R31 row is emitted here.
use super::{Error, Id, Inventory, Result, Target, abi, extract};
use crate::runtime::{EventKey, Kind, Report};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

/// Offset of the lowered call instruction and its handle input, excluding
/// compiler-injected return buffers. Never join across two uses of a wrapper.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub module: Id,
    pub offset: usize,
    pub input: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Invocation {
    site: Site,
    frame: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    target: Id,
    /// Names are scoped branch identities from the same recorder.
    conditions: Vec<(String, bool)>,
    action: Action,
}

/// All predecessor references use the recorder sequence within one process,
/// run and attempt. Handles and native object addresses can both be recycled.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Create { table: u64, handle: u64, object: u64 },
    Destroy { created: Nat },
    Encode { created: Nat, object: u64, value: u64 },
    Pass { previous: Nat, value: u64 },
    Lookup { previous: Nat, value: u64, table: u64, handle: u64, object: u64 },
    Decode { previous: Nat, object: u64, call: Invocation },
    Load { library: Id, bias: u64, instance: u64 },
    Unload { loaded: Nat },
    Executor { loaded: Nat, address: u64, call: Invocation },
    Bind { executor: Nat, decoded: Nat, call: Invocation },
}

/// Independent symbolizer observation. The host authenticates the source
/// and the association between this image and its compiler debug materials.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    target: Id,
    library: Id,
    address: u64,
    module: Id,
    subprogram: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticMatch {
    pub library: Id,
    pub symbol: usize,
    pub implementation: Id,
    pub definition: usize,
    pub address: u64,
    pub debug: Option<usize>,
}

#[derive(Debug)]
pub struct Binding {
    pub at: EventKey,
    pub object: u64,
    pub created: EventKey,
    pub loaded: EventKey,
    pub load_instance: u64,
    pub candidate: usize,
    pub conditions: BTreeMap<String, bool>,
    /// All referenced observations, including every forwarding operation.
    pub evidence: Vec<EventKey>,
    /// Index in the independently authorized debugger report slice.
    pub mapping: usize,
}

pub struct Recovery {
    pub site: Site,
    pub declaration: usize,
    pub candidates: Vec<StaticMatch>,
    pub bindings: Vec<Binding>,
    /// A missing event can hide a release or unload, invalidating all joins.
    pub stream_gap: bool,
    pub unresolved: Vec<EventKey>,
    pub events: BTreeMap<EventKey, Report>,
    pub mappings: Vec<Report>,
}

pub(super) fn candidates(inv:&Inventory, objects:&BTreeMap<Id,Vec<u8>>, site:&Site)
    -> Result<(usize, Vec<StaticMatch>)>
{
    if !inv.callers.contains(&site.module) { return Err(Error::Missing); }
    let analysis = inv.abi(site.module,objects)?;
    let index = analysis.steps.iter().position(|s| s.span.start == site.offset).ok_or(Error::Missing)?;
    let abi::Action::Forward { callee } = &analysis.steps[index].action else {
        return Err(Error::Unsupported);
    };
    let name = callee.strip_prefix('@').ok_or(Error::Missing)?;
    if !analysis.arguments(index)?.iter().any(|arg| arg.slot.input == Some(site.input)) {
        return Err(Error::Invalid);
    }
    let decl = inv.modules[&site.module].iter().position(|f| !f.definition && f.symbol == name)
        .ok_or(Error::Missing)?;
    let entries = inv.candidates(site.module,decl)?.into_iter().map(|item| StaticMatch {
        library:item.library, symbol:item.number, implementation:item.implementation.module,
        definition:item.implementation.span.start, address:item.symbol.address,
        debug:item.implementation.debug.as_ref().map(|span|span.start),
    }).collect();
    Ok((decl,entries))
}

type Stream = BTreeMap<Nat,(EventKey,Probe)>;

pub(super) fn loaded_library(report: &Report) -> Result<Option<Id>> {
    if report.excerpt().len() > 65536 { return Err(Error::Limit); }
    let probe: Probe = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Invalid)?;
    Ok(match probe.action {
        Action::Load { library, .. } => Some(library),
        _ => None,
    })
}

/// Replay all image lifetimes up to executor resolution, not the later bind.
/// A search order comes from a separate loader observation, never this map's order.
pub(super) fn loaded_images(target: Id, events: &[Report], at: &EventKey,
    authorize: &mut impl FnMut(&Report)->bool)
    -> Result<BTreeMap<Nat,Id>>
{
    let stream = collect(target, events, authorize)?;
    let (_,Probe { action:Action::Bind { executor,.. }, .. }) =
        stream.get(&at.sequence).ok_or(Error::Missing)? else { return Err(Error::Invalid) };
    let mut active = Active::default();
    for (seq,(_,probe)) in stream.range(..executor.clone()) {
        active.update(&stream,seq,&probe.action)?;
    }
    let mut result = BTreeMap::new();
    for seq in active.images.into_values() {
        let (_,Probe { action:Action::Load {library,..},.. }) =
            stream.get(&seq).ok_or(Error::Missing)? else { return Err(Error::Invalid) };
        result.insert(seq,*library);
    }
    Ok(result)
}

fn collect(target:Id, reports:&[Report], authorize:&mut impl FnMut(&Report)->bool)
    -> Result<Stream>
{
    let mut stream = Stream::new();
    let mut remaining = 16 * 1024 * 1024usize;
    for report in reports {
        if !authorize(report) { return Err(Error::Unauthorized); }
        let header = report.header();
        let first = reports[0].header();
        let (Kind::Event(key),Kind::Event(origin)) = (&header.kind,&first.kind) else {
            return Err(Error::Invalid);
        };
        if header.build!=first.build || header.deployment!=first.deployment
            || header.producer!=first.producer || header.version!=first.version
            || key.run!=origin.run || key.instance!=origin.instance || key.attempt!=origin.attempt {
            return Err(Error::Invalid);
        }
        if report.excerpt().len()>65536 ||
            [&key.instance,&key.run,&key.attempt,&key.sequence].iter().any(|n|n.0.bits()>256) {
            return Err(Error::Limit);
        }
        remaining = remaining.checked_sub(report.excerpt().len()).ok_or(Error::Limit)?;
        let event:Probe = serde_json::from_slice(report.excerpt()).map_err(|_|Error::Invalid)?;
        if event.target!=target || event.conditions.len()>64 ||
            event.conditions.iter().any(|(k,_)| k.is_empty() || k.len()>256 || k.trim()!=k || k.chars().any(char::is_control))
            || stream.insert(key.sequence.clone(),(key.clone(),event)).is_some() {
            return Err(Error::Invalid);
        }
    }
    Ok(stream)
}

#[derive(Default)]
struct Active {
    objects:BTreeMap<(u64,u64),Nat>,
    images:BTreeMap<u64,Nat>,
    invocations:BTreeSet<u64>,
}

struct Proof<'a> {
    stream:&'a Stream,
    evidence:Vec<EventKey>,
    guard:BTreeMap<String,bool>,
}

impl<'a> Proof<'a> {
    fn before(&mut self, seq:&Nat, limit:&Nat) -> Option<&'a Action> {
        if seq>=limit || self.evidence.len()>=128 {return None;}
        let (key,event) = self.stream.get(seq)?;
        for (name,value) in &event.conditions {
            if self.guard.insert(name.clone(),*value).is_some_and(|v|v!=*value) { return None; }
            if self.guard.len()>128 {return None;}
        }
        self.evidence.push(key.clone());
        Some(&event.action)
    }

    fn handle(&mut self, live:&Active, call:&Invocation, decoded:&Nat, at:&Nat)
        -> Option<(u64,EventKey)>
    {
        let Action::Decode {previous:lookup,object,call:site} = self.before(decoded,at)? else {return None};
        if site!=call {return None;}
        let Action::Lookup {previous,value,table,handle,object:found} = self.before(lookup,decoded)? else {return None};
        if found!=object {return None;}
        let mut last = lookup;
        let mut cursor = previous;
        let mut passed = false;
        loop {
            match self.before(cursor,last)? {
                Action::Pass {previous,value:wire} if wire==value => {
                    passed = true;
                    last=cursor;
                    cursor=previous;
                }
                Action::Encode {created,object:origin,value:wire}
                    if passed && wire==value && origin==object => {
                    if live.objects.get(&(*table,*handle))!=Some(created) {return None;}
                    let Action::Create {table:t,handle:h,object:o} = self.before(created,cursor)? else {return None};
                    if (t,h,o)!=(table,handle,object) {return None;}
                    return Some((*object,self.stream.get(created)?.0.clone()));
                }
                _ => return None,
            }
        }
    }
}

type DebugMap = BTreeMap<(Id,u64),Option<(usize,usize)>>;

fn debug_map(target:Id, stream:&[Report], mappings:&[Report], selected:&[StaticMatch],
    authorize:&mut impl FnMut(&Report)->bool) -> Result<DebugMap>
{
    let mut definitions = BTreeMap::new();
    for (index,item) in selected.iter().enumerate() {
        if let Some(start) = item.debug {
            definitions.entry((item.library,item.address,item.implementation,start))
                .and_modify(|value| *value=None).or_insert(Some(index));
        }
    }
    let mut map = DebugMap::new();
    for (index,report) in mappings.iter().enumerate() {
        if !authorize(report) {return Err(Error::Unauthorized);}
        if report.excerpt().len()>8192 {return Err(Error::Limit);}
        let info:Mapping = report.declaration().map_err(|_|Error::Invalid)?;
        if info.target!=target || stream.first().is_some_and(|event|
            report.header().build!=event.header().build
            || report.header().deployment!=event.header().deployment
        ) {return Err(Error::Invalid);}
        let candidate = definitions.get(&(info.library,info.address,info.module,info.subprogram))
            .copied().flatten().map(|item|(item,index));
        // A second mapping for the same address requires independent
        // disambiguation, even if only one refers to a selected module.
        map.entry((info.library,info.address)).and_modify(|v|*v=None).or_insert(candidate);
    }
    Ok(map)
}

impl Active {
    fn update(&mut self, stream:&Stream, seq:&Nat, action:&Action) -> Result<()> {
        match action {
            Action::Create{table,handle,..} => {
                if self.objects.insert((*table,*handle),seq.clone()).is_some() {return Err(Error::Invalid);}
            }
            Action::Destroy{created} => {
                let Some((_,Probe{action:Action::Create{table,handle,..},..})) = stream.get(created)
                    else {return Err(Error::Invalid)};
                if self.objects.remove(&(*table,*handle)).as_ref()!=Some(created) {return Err(Error::Invalid);}
            }
            Action::Load{instance,..} => {
                if self.images.insert(*instance,seq.clone()).is_some() {return Err(Error::Invalid);}
            }
            Action::Unload{loaded} => {
                let Some((_,Probe{action:Action::Load{instance,..},..})) = stream.get(loaded)
                    else {return Err(Error::Invalid)};
                if self.images.remove(instance).as_ref()!=Some(loaded) {return Err(Error::Invalid);}
            }
            _ => {}
        }
        Ok(())
    }

    fn join(&self, stream:&Stream, map:&DebugMap, at:&EventKey) -> Option<Binding> {
        let mut proof = Proof { stream, evidence:Vec::new(),guard:BTreeMap::new() };
        let next = Nat(&at.sequence.0+1u32);
        let Action::Bind{executor,decoded,call} = proof.before(&at.sequence,&next)? else {return None};
        let (object,created) = proof.handle(self,call,decoded,&at.sequence)?;
        let Action::Executor{loaded,address,call:bound} = proof.before(executor,&at.sequence)? else {return None};
        if bound!=call {return None;}
        let Action::Load{library,bias,instance} = proof.before(loaded,executor)? else {return None};
        if self.images.get(instance)!=Some(loaded) {return None;}
        let relative = address.checked_sub(*bias)?;
        let (candidate,mapping) = (*map.get(&(*library,relative))?)?;
        proof.evidence.sort();
        Some(Binding {
            at:at.clone(),object,created,loaded:stream.get(loaded)?.0.clone(),
            load_instance:*instance,candidate,mapping,
            conditions:proof.guard,evidence:proof.evidence,
        })
    }
}

/// Reports must be authenticated by the host for this target and recorder
/// scope (runtime stream vs debugger declaration). The stream is contiguous
/// within a single run/instance/attempt. Partial flows remain static matches.
/// Neither a candidate nor a joint binding is an execution witness.
pub fn recover(target:&Target,objects:&BTreeMap<Id,Vec<u8>>,site:Site,
    events:&[Report], mappings:&[Report], mut authorize:impl FnMut(&Report)->bool)
    -> Result<Recovery>
{
    if events.len()>65536 || mappings.len()>16384 {return Err(Error::Limit);}
    let inv = extract(target,objects)?;
    let (declaration,candidates) = candidates(&inv,objects,&site)?;
    let stream = collect(target.id,events,&mut authorize)?;
    let map = debug_map(target.id,events,mappings,&candidates,&mut authorize)?;
    let stream_gap = stream.keys().zip(stream.keys().skip(1)).any(|(a,b)| &a.0 + 1u32 != b.0);
    let mut result = Recovery {
        site,declaration,candidates,bindings:Vec::new(),unresolved:Vec::new(),
        stream_gap,events:BTreeMap::new(),mappings:mappings.to_vec(),
    };
    let mut live = Active::default();
    for (seq,(key,event)) in &stream {
        if !stream_gap { live.update(&stream,seq,&event.action)?; }
        if let Action::Bind{call,..} = &event.action {
            if call.site!=result.site {continue;}
            if stream_gap {result.unresolved.push(key.clone());continue;}
            if !live.invocations.insert(call.frame) {return Err(Error::Invalid);}
            match live.join(&stream,&map,key) {
                Some(binding) => result.bindings.push(binding),
                None => result.unresolved.push(key.clone()),
            }
        }
    }
    for report in events {
        if let Kind::Event(key) = &report.header().kind {
            result.events.insert(key.clone(),report.clone());
        }
    }
    Ok(result)
}
