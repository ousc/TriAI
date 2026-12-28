//! An S04 group is one host-assigned use and witness, including empty probes.
//! Build the successor's subscriptions from authorized inputs before any reuse.
use super::{
    Error, Id, Inventory, Result, Target, abi, extract, handles::{self, Site, StaticMatch}, verify,
};
use crate::{production::offline::Objects, runtime::{EventKey, Header, Kind, Report}};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, sync::Arc};
use triai_core::package::Nat;

pub enum Use {
    Direct {
        site: Site,
        events: Vec<Report>,
        mappings: Vec<Report>,
        lookup: Option<Report>,
    },
    Table { module: Id, call: usize, history: Option<Report> },
}

pub struct Group {
    pub usage: Use,
    /// Stable identities of summaries read by this wrapper, including misses.
    pub dependencies: BTreeSet<Id>,
}

pub struct Snapshot<'a> {
    pub rule: Id,
    pub target: &'a Target,
    pub objects: &'a Objects,
    pub groups: &'a BTreeMap<Id, Group>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Read {
    Caller(Id, bool),
    Artifact(Id, bool),
    Member(Id, Id),
    Layout(Id),
    Name(Vec<u8>),
    Export(Id, usize, u16, Option<Vec<u8>>),
    Slot(Id, usize),
    Event(EventKey),
    Lookup(Id),
    Search(EventKey,Vec<Nat>),
    Wrapper(Id),
}

/// Static alternatives never become support for a loaded binding on their own.
pub enum Answer {
    Direct { candidates: Vec<StaticMatch>, verified: Result<verify::Verified> },
    Table(verify::Selection),
    Pending(Error),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BindingKey {
    pub target: Id,
    pub build: Nat,
    pub deployment: Nat,
    pub library: Id,
    pub instance: EventKey,
    pub declaration: (Id, usize),
    pub implementation: (Id, usize),
}

#[derive(PartialEq, Eq)]
enum Location { Direct(Site), Table(Id,usize) }

#[derive(PartialEq, Eq)]
struct Stamp {
    location: Location,
    reads: BTreeSet<Read>,
    // Preserve source roles, order, the complete archive and its range.
    sources: Vec<(u8,Header,Id)>,
}

pub struct Index {
    scope: (Id,Id,String),
    stamps: BTreeMap<Id, Stamp>,
    subscribers: BTreeMap<Read, BTreeSet<Id>>,
    answers: BTreeMap<Id, Arc<Answer>>,
    supports: BTreeMap<BindingKey,BTreeSet<Id>>,
}

pub struct Update {
    pub next: Index,
    /// Withdraw these groups before installing any replacements.
    pub withdraw: BTreeSet<Id>,
    pub recompute: BTreeSet<Id>,
    pub removed: BTreeSet<BindingKey>,
}

type Exports = BTreeMap<Vec<u8>,Vec<(Id,usize)>>;

fn subscribe(snapshot: &Snapshot<'_>, inv: &Inventory, names: &Exports, group: &Group,
    archives: &mut BTreeMap<(*const u8,usize),Id>, calls: &mut BTreeMap<Id,BTreeMap<usize,String>>,
    authorize: &mut impl FnMut(&Report)->bool)
    -> Result<Stamp>
{
    let mut reads: BTreeSet<_> = group.dependencies.iter().copied().map(Read::Wrapper).collect();
    let mut sources = Vec::new();
    let mut record = |role, report: &Report| -> Result<Id> {
        if !authorize(report) { return Err(Error::Unauthorized); }
        let raw = report.raw();
        let id = *archives.entry((raw.as_ptr(),raw.len()))
            .or_insert_with(|| Sha256::digest(raw).into());
        sources.push((role,report.header().clone(),id));
        Ok(id)
    };
    let location = match &group.usage {
        Use::Direct { site, events, mappings, lookup } => {
            if events.len() > 65536 || mappings.len() > 16384 { return Err(Error::Limit); }
            reads.insert(Read::Caller(site.module, inv.callers.contains(&site.module)));
            reads.insert(Read::Layout(site.module));
            if inv.callers.contains(&site.module) {
                if let std::collections::btree_map::Entry::Vacant(entry) = calls.entry(site.module) {
                    let analysis = inv.abi(site.module,snapshot.objects)?;
                    entry.insert(analysis.steps.into_iter().filter_map(|s| match s.action {
                        abi::Action::Forward { callee } => Some((s.span.start,callee)),
                        _ => None,
                    }).collect());
                }
                if let Some(callee) = calls[&site.module].get(&site.offset) {
                    let name = callee.strip_prefix('@').ok_or(Error::Unsupported)?.as_bytes();
                    // Keep the name even when no image currently exports it.
                    reads.insert(Read::Name(name.to_vec()));
                    for &(image,n) in names.get(name).into_iter().flatten() {
                        let lib = &inv.libraries[&image];
                        let symbol = &lib.symbols[n];
                        reads.insert(Read::Artifact(image,true));
                        reads.insert(Read::Export(image,n,symbol.version_index,symbol.version.clone()));
                        reads.extend(lib.modules.iter().copied().map(Read::Layout));
                        reads.extend(lib.modules.iter().map(|&module| Read::Member(image,module)));
                    }
                }
            }
            for report in events {
                record(0,report)?;
                let Kind::Event(at) = &report.header().kind else { return Err(Error::Invalid) };
                reads.insert(Read::Event(at.clone()));
                if let Some(image) = handles::loaded_library(report)? {
                    reads.insert(Read::Artifact(image,inv.libraries.contains_key(&image)));
                }
            }
            for report in mappings { record(1,report)?; }
            if let Some(report) = lookup {
                reads.insert(Read::Lookup(record(2,report)?));
                let (at, order) = verify::search_order(report,site)?;
                reads.insert(Read::Search(at,order));
            }
            Location::Direct(site.clone())
        }
        Use::Table { module,call,history } => {
            reads.insert(Read::Caller(*module,inv.modules.contains_key(module)));
            reads.insert(Read::Layout(*module));
            reads.insert(Read::Slot(*module,*call));
            if let Some(report) = history {
                record(3,report)?;
                if verify::slot_site(report)? != (*module,*call) { return Err(Error::Invalid); }
            }
            Location::Table(*module,*call)
        }
    };
    Ok(Stamp { location, reads, sources })
}

fn evaluate(snapshot: &Snapshot<'_>, inv: &Inventory, group: &Group,
    authorize: &mut impl FnMut(&Report)->bool) -> Result<Answer>
{
    match &group.usage {
        Use::Direct { site, events, mappings, lookup } => {
            let (_,candidates) = handles::candidates(inv,snapshot.objects,site)?;
            let verified = match lookup {
                None => Err(Error::Missing),
                Some(report) => verify::binding(snapshot.target,snapshot.objects,events,mappings,
                    report,authorize),
            };
            match &verified {
                Err(Error::Unauthorized) => return Err(Error::Unauthorized),
                Err(Error::Limit) => return Err(Error::Limit),
                Ok(value) if &value.recovery().site != site => return Err(Error::Invalid),
                _ => {}
            }
            Ok(Answer::Direct { candidates, verified })
        }
        Use::Table { history,.. } => {
            let report = history.as_ref().ok_or(Error::Missing)?;
            verify::slot(snapshot.target,snapshot.objects,report,authorize).map(Answer::Table)
        }
    }
}

impl Index {
    pub fn answer(&self, group: &Id) -> Option<&Answer> {
        self.answers.get(group).map(Arc::as_ref)
    }
    pub fn supports(&self) -> &BTreeMap<BindingKey,BTreeSet<Id>> { &self.supports }
    pub fn subscribers(&self, key: &Read) -> Option<&BTreeSet<Id>> { self.subscribers.get(key) }
    pub fn reads(&self, group: &Id) -> Option<&BTreeSet<Read>> {
        self.stamps.get(group).map(|s| &s.reads)
    }
    pub fn build(snapshot: &Snapshot<'_>, authorize: impl FnMut(&Report)->bool) -> Result<Self> {
        Ok(Self::refresh(None,snapshot,authorize)?.next)
    }
    pub fn advance(&self, snapshot: &Snapshot<'_>, authorize: impl FnMut(&Report)->bool)
        -> Result<Update>
    {
        Self::refresh(Some(self),snapshot,authorize)
    }

    fn refresh(previous: Option<&Self>, snapshot: &Snapshot<'_>,
        mut authorize: impl FnMut(&Report)->bool) -> Result<Update>
    {
        let inv = extract(snapshot.target,snapshot.objects)?;
        let mut names = Exports::new();
        for (&image,library) in &inv.libraries {
            for (number,symbol) in library.symbols.iter().enumerate() {
                if symbol.defined && !symbol.name.is_empty() {
                    names.entry(symbol.name.clone()).or_default().push((image,number));
                }
            }
        }
        let mut next = Self {
            scope:(snapshot.rule,inv.target,inv.triple.clone()),
            stamps:BTreeMap::new(), subscribers:BTreeMap::new(),
            answers:BTreeMap::new(), supports:BTreeMap::new(),
        };
        let mut archives = BTreeMap::new();
        let mut calls = BTreeMap::new();
        for (&id,group) in snapshot.groups {
            let stamp = subscribe(snapshot,&inv,&names,group,&mut archives,&mut calls,&mut authorize)?;
            for key in &stamp.reads {
                next.subscribers.entry(key.clone()).or_default().insert(id);
            }
            next.stamps.insert(id,stamp);
        }
        let mut dirty: BTreeSet<Id> = next.stamps.iter().filter_map(|(&id,stamp)| {
            previous.is_none_or(|old| old.scope != next.scope || old.stamps.get(&id) != Some(stamp))
                .then_some(id)
        }).collect();
        if let Some(old) = previous {
            dirty.extend(old.stamps.keys().filter(|id| !next.stamps.contains_key(*id)).copied());
        }
        // Traverse both sides: a removed dependency and a formerly empty
        // wrapper summary must both invalidate their transitive callers.
        let mut queue = VecDeque::from_iter(dirty.iter().copied());
        while let Some(changed) = queue.pop_front() {
            for index in previous.into_iter().chain(std::iter::once(&next)) {
                if let Some(users) = index.subscribers(&Read::Wrapper(changed)) {
                    for &id in users {
                        if dirty.insert(id) { queue.push_back(id); }
                    }
                }
            }
        }
        let mut recompute = BTreeSet::new();
        for (&id,group) in snapshot.groups {
            let answer = if let Some(old) = previous.filter(|_| !dirty.contains(&id)) {
                Arc::clone(&old.answers[&id])
            } else {
                recompute.insert(id);
                Arc::new(match evaluate(snapshot,&inv,group,&mut authorize) {
                    Ok(answer) => answer,
                    Err(Error::Unauthorized) => return Err(Error::Unauthorized),
                    Err(Error::Limit) => return Err(Error::Limit),
                    Err(reason) => Answer::Pending(reason),
                })
            };
            if let Answer::Direct { verified: Ok(verified), .. } = answer.as_ref() {
                let recovery = verified.recovery();
                let binding = verified.binding();
                let selected = &recovery.candidates[binding.candidate];
                let caller = recovery.site.module;
                let header = verified.lookup().header();
                let key = BindingKey {
                    target: inv.target,
                    build: header.build.clone(),
                    deployment: header.deployment.clone(),
                    library: selected.library,
                    instance:binding.loaded.clone(),
                    declaration:(caller,inv.modules[&caller][recovery.declaration].span.start),
                    implementation:(selected.implementation,selected.definition),
                };
                next.supports.entry(key).or_default().insert(id);
            }
            next.answers.insert(id,answer);
        }
        let mut withdraw = BTreeSet::new();
        let mut removed = BTreeSet::new();
        if let Some(old) = previous {
            withdraw.extend(dirty.iter().filter(|id| old.stamps.contains_key(*id)).copied());
            removed.extend(old.supports.keys().filter(|k| !next.supports.contains_key(*k)).cloned());
        }
        Ok(Update { next, withdraw, recompute, removed })
    }
}
