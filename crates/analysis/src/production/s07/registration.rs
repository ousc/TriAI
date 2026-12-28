//! Replay authenticated loader observations. Initialization order comes from
//! PT_DYNAMIC, never from declaration order or sorting constructor names.
use super::{Discovery, Id, Selection};
use crate::{
    production::{registry::Scene, s03::rebind::{Bound, Role}},
    runtime::{EventKey, Kind, Report},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

pub mod dispatch;
use super::verify::Resolved;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Image,
    Unauthorized,
    Scope,
    Gap,
    Order,
    Operation,
    Limit,
}

type Result<T> = std::result::Result<T, Error>;

/// Image-relative function address for DT_INIT, or slot address for the
/// relocated array. The on-disk pointer need not be its runtime value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    Init(u64),
    ArraySlot(u64),
}

fn read<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    data.get(at..).and_then(|tail| tail.get(..N))
        .and_then(|b| b.try_into().ok()).ok_or(Error::Image)
}

fn word(data: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(read(data, at)?))
}

fn block(data: &[u8], offset: u64, size: u64) -> Result<&[u8]> {
    let start = usize::try_from(offset).map_err(|_| Error::Image)?;
    let len = usize::try_from(size).map_err(|_| Error::Image)?;
    data.get(start..).and_then(|s| s.get(..len)).ok_or(Error::Image)
}

fn table(image: Id, data: &[u8]) -> Result<Vec<Entry>> {
    if Id::from(Sha256::digest(data)) != image || !data.starts_with(b"\x7fELF\x02\x01\x01")
        || u16::from_le_bytes(read(data, 54)?) != 56 {
        return Err(Error::Image);
    }
    let count = u16::from_le_bytes(read(data, 56)?);
    if count > 512 { return Err(Error::Limit); }
    let mut loads = Vec::new();
    let mut dynamic = None;
    for ph in block(data, word(data, 32)?, u64::from(count) * 56)?.chunks_exact(56) {
        let kind = u32::from_le_bytes(read(ph, 0)?);
        let flags = u32::from_le_bytes(read(ph, 4)?);
        let offset = word(ph, 8)?;
        let start = word(ph, 16)?;
        let len = word(ph, 32)?;
        match kind {
            1 => {
                block(data, offset, len)?;
                loads.push((start, start.checked_add(len).ok_or(Error::Image)?, flags));
            }
            2 => {
                if dynamic.is_some() || len > 65536 || len % 16 != 0 { return Err(Error::Image); }
                dynamic = Some(block(data, offset, len)?);
            }
            _ => {}
        }
    }
    let mut tags = BTreeMap::new();
    let mut terminated = false;
    for item in dynamic.ok_or(Error::Image)?.chunks_exact(16) {
        let tag = word(item, 0)?;
        if tag == 0 { terminated = true; break; }
        if matches!(tag, 12 | 25 | 27) && tags.insert(tag, word(item, 8)?).is_some() {
            return Err(Error::Image);
        }
    }
    if !terminated { return Err(Error::Image); }
    let mut entries = Vec::new();
    if let Some(&address) = tags.get(&12) {
        if !loads.iter().any(|&(start, end, flags)| flags & 1 != 0 && (start..end).contains(&address)) {
            return Err(Error::Image);
        }
        entries.push(Entry::Init(address));
    }
    match (tags.get(&25), tags.get(&27)) {
        (Some(&base), Some(&size)) => {
            if size > 65536 * 8 { return Err(Error::Limit); }
            let stop = base.checked_add(size).ok_or(Error::Image)?;
            if size % 8 != 0 || base % 8 != 0
                || !loads.iter().any(|&(start, end, flags)| flags & 4 != 0 && start <= base && stop <= end) {
                return Err(Error::Image);
            }
            entries.extend((base..stop).step_by(8).map(Entry::ArraySlot));
        }
        (None, None) => {}
        _ => return Err(Error::Image),
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy { Replace, Append }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    target: Id,
    action: Action,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Load { module: Id, offset: usize, image: Id, instance: u64 },
    Enter { load: Nat, entry: Entry },
    Register {
        enter: Nat, package: Id, occurrence: Nat,
        registry: Id, key: String, policy: Policy, factory: Id,
    },
    Leave { enter: Nat, success: bool },
    Ready { load: Nat },
    Resolve(Resolved),
    Abort { load: Nat },
    Unload { load: Nat },
    Extension(dispatch::Step),
}

#[derive(Debug)]
pub struct Factory {
    pub image: Id,
    pub instance: u64,
    pub load: EventKey,
    pub entry: Entry,
    pub enter: EventKey,
    pub operation: EventKey,
    pub ready: EventKey,
    pub package: Id,
    pub occurrence: Nat,
    pub policy: Policy,
    pub factory: Id,
}

/// Registry IDs identify creation generations in this recorder, not raw
/// pointers. A shared registry can accept registrations from several loads.
#[derive(Debug, Default)]
pub struct Registrations {
    pub current: BTreeMap<(Id, String), Vec<Factory>>,
    pub reports: BTreeMap<EventKey, Report>,
    pub pending: BTreeSet<Nat>,
    pub extensions: dispatch::History,
    pub(super) resolutions: BTreeMap<EventKey, (EventKey, Resolved)>,
    pub(super) loads: BTreeMap<EventKey, LoadReads>,
}

#[derive(Debug)]
pub(super) struct LoadReads {
    pub caller: Id,
    pub offset: usize,
    pub image: Id,
    pub events: BTreeSet<EventKey>,
}

struct Load {
    image: Id,
    instance: u64,
    next: usize,
    active: Option<Nat>,
    failed: bool,
    ready: Option<Nat>,
    unloaded: bool,
}

fn collect<'a>(
    target: Id, reports: &'a [Report], mut authorize: impl FnMut(&Report) -> bool,
) -> Result<BTreeMap<Nat, (EventKey, Action, &'a Report)>> {
    if reports.len() > 65536 { return Err(Error::Limit); }
    let mut stream = BTreeMap::new();
    let mut budget = 16 * 1024 * 1024usize;
    for report in reports {
        if !authorize(report) { return Err(Error::Unauthorized); }
        let header = report.header();
        let first = reports[0].header();
        let (Kind::Event(key), Kind::Event(origin)) = (&header.kind, &first.kind) else {
            return Err(Error::Scope);
        };
        if header.build != first.build || header.deployment != first.deployment
            || header.producer != first.producer || header.version != first.version
            || key.run != origin.run || key.instance != origin.instance || key.attempt != origin.attempt {
            return Err(Error::Scope);
        }
        if report.excerpt().len() > 65536 || key.sequence.0.bits() > 256 { return Err(Error::Limit); }
        budget = budget.checked_sub(report.excerpt().len()).ok_or(Error::Limit)?;
        let event: Observation = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Operation)?;
        if event.target != target || stream.insert(key.sequence.clone(), (key.clone(), event.action, report)).is_some() {
            return Err(Error::Scope);
        }
    }
    if stream.keys().zip(stream.keys().skip(1)).any(|(a, b)| &a.0 + 1u32 != b.0) {
        return Err(Error::Gap);
    }
    Ok(stream)
}

impl Discovery {
    /// Static order for an archived image, independent of any runtime claim.
    pub fn initialization_order(
        &self, image: Id, objects: &BTreeMap<Id, Vec<u8>>,
    ) -> Result<Vec<Entry>> {
        if !self.inventory.libraries.contains_key(&image) { return Err(Error::Image); }
        table(image, objects.get(&image).ok_or(Error::Image)?)
    }

    /// The host authenticates the recorder's full ordered stream, including
    /// selected target, generated package, registry identities and policies.
    /// Aborted loads contribute no factories. Incomplete loads are explicit.
    pub fn registrations(
        &self, objects: &BTreeMap<Id, Vec<u8>>, generated: &Bound<'_>,
        reports: &[Report], authorize: impl FnMut(&Report) -> bool,
    ) -> Result<Registrations> {
        let stream = collect(self.inventory.target, reports, authorize)?;
        let mut result = Registrations::default();
        let mut openings = BTreeSet::new();
        for opening in &self.openings {
            if let (Selection::Selected, Some(image)) = (&opening.selection, opening.image) {
                openings.insert((opening.site.module, opening.site.bytes.start, image));
            }
        }
        let mut tables = BTreeMap::new();
        let mut loads = BTreeMap::<Nat, Load>::new();
        let mut live = BTreeSet::new();
        let mut enters = BTreeMap::new();
        let mut operations = Vec::new();
        for (seq, (key, action, report)) in &stream {
            result.reports.insert(key.clone(), (*report).clone());
            match action {
                Action::Load { module, offset, image, instance } => {
                    if !openings.contains(&(*module, *offset, *image)) || !live.insert(*instance) {
                        return Err(Error::Scope);
                    }
                    if let std::collections::btree_map::Entry::Vacant(slot) = tables.entry(*image) {
                        slot.insert(self.initialization_order(*image, objects)?);
                    }
                    loads.insert(seq.clone(), Load {
                        image: *image, instance: *instance, next: 0, active: None,
                        failed: false, ready: None, unloaded: false,
                    });
                    result.loads.insert(key.clone(), LoadReads {
                        caller: *module, offset: *offset, image: *image,
                        events: BTreeSet::from([key.clone()]),
                    });
                }
                Action::Enter { load, entry } => {
                    let state = loads.get_mut(load).ok_or(Error::Order)?;
                    if state.active.is_some() || state.failed || state.ready.is_some()
                        || tables[&state.image].get(state.next) != Some(entry) {
                        return Err(Error::Order);
                    }
                    state.active = Some(seq.clone());
                    enters.insert(seq.clone(), (load.clone(), *entry));
                }
                Action::Register { enter, package, occurrence, key, .. } => {
                    let (load, entry) = enters.get(enter).ok_or(Error::Order)?;
                    let state = &loads[load];
                    if state.active.as_ref() != Some(enter) || state.failed { return Err(Error::Order); }
                    if generated.package.fingerprint != *package
                        || !generated.handoffs.get(&Scene::S07).is_some_and(|roles| {
                            roles.contains(&(occurrence.clone(), Role::FactoryRegistration))
                        })
                        || !generated.generated.get(occurrence).is_some_and(|item| item.call)
                        || key.is_empty() || key.len() > 4096 || key.contains('\0') {
                        return Err(Error::Operation);
                    }
                    operations.push((load.clone(), *entry, seq));
                }
                Action::Leave { enter, success } => {
                    let (load, _) = enters.get(enter).ok_or(Error::Order)?;
                    let state = loads.get_mut(load).ok_or(Error::Order)?;
                    if state.active.take().as_ref() != Some(enter) { return Err(Error::Order); }
                    state.failed = !*success;
                    state.next += 1;
                }
                Action::Ready { load } => {
                    let state = loads.get_mut(load).ok_or(Error::Order)?;
                    if state.active.is_some() || state.failed || state.ready.is_some()
                        || state.next != tables[&state.image].len() {
                        return Err(Error::Order);
                    }
                    state.ready = Some(seq.clone());
                }
                Action::Resolve(binding) => {
                    let state = loads.get(&binding.load).ok_or(Error::Order)?;
                    let Action::Load { module, offset, .. } = &stream[&binding.load].1 else {
                        return Err(Error::Order);
                    };
                    if state.unloaded || state.ready.is_none() || state.image != binding.image
                        || state.instance != binding.instance || binding.caller != *module
                        || binding.opening != *offset {
                        return Err(Error::Order);
                    }
                    result.resolutions.insert(key.clone(), (stream[&binding.load].0.clone(), binding.clone()));
                }
                Action::Abort { load } | Action::Unload { load } => {
                    let state = loads.get_mut(load).ok_or(Error::Order)?;
                    if state.unloaded || state.ready.is_some() != matches!(action, Action::Unload { .. }) {
                        return Err(Error::Order);
                    }
                    state.failed = state.ready.is_none();
                    state.active = None;
                    state.unloaded = true;
                    live.remove(&state.instance);
                }
                Action::Extension(_) => {}
            }
            let owner = match action {
                Action::Enter { load, .. } | Action::Ready { load }
                | Action::Abort { load } | Action::Unload { load } => Some(load),
                Action::Leave { enter, .. } => Some(&enters[enter].0),
                _ => None,
            };
            if let Some(load) = owner {
                result.loads.get_mut(&stream[load].0).ok_or(Error::Order)?.events.insert(key.clone());
            }
        }
        for (id, state) in &loads {
            if !state.unloaded && state.ready.is_none() { result.pending.insert(id.clone()); }
        }
        // Replay committed operations by original registration sequence,
        // including interleaved loads. Unloading a replacement does not
        // resurrect the value it displaced.
        let mut committed = BTreeMap::new();
        for (load, entry, seq) in operations {
            let state = &loads[&load];
            let Some(ready) = &state.ready else { continue };
            let (operation, Action::Register {
                enter, package, occurrence, registry, key, policy, factory,
            }, _) = &stream[seq] else { return Err(Error::Operation) };
            let list = result.current.entry((*registry, key.clone())).or_default();
            committed.insert(seq.clone(), load.clone());
            if *policy == Policy::Replace { list.clear(); }
            if !state.unloaded {
                list.push(Factory {
                    image: state.image, instance: state.instance, load: stream[&load].0.clone(),
                    entry, enter: stream[enter].0.clone(), operation: operation.clone(),
                    ready: stream[ready].0.clone(), package: *package, occurrence: occurrence.clone(),
                    policy: *policy, factory: *factory,
                });
            }
        }
        result.current.retain(|_, factories| !factories.is_empty());
        result.extensions = dispatch::replay(self, objects, &stream, &committed)?;
        Ok(result)
    }
}
