//! Replay only the observed extension path. References are sequence numbers
//! in the enclosing authenticated run. Handles alone are never identities.
use super::{Action, Discovery, Error, EventKey, Id, Nat, Policy, Report, Result};
use crate::production::s04::abi::{self, Cell};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Construction {
    Returned { handle: u64, object: u64 },
    Failed,
    Exception,
    ShortCircuit,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exit { Returned, Exception }

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub caller: Id,
    pub global: String,
    pub byte_offset: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Step {
    Construct {
        load: Nat, registration: Nat, factory: Id, registry: Id, key: String,
        outcome: Construction,
    },
    Release { constructed: Nat },
    Bind {
        constructed: Nat, load: Nat, handle: u64, object: u64,
        slot: Slot, module: Id, definition: usize,
    },
    /// The recorder saw the extension body enter, not merely a slot read.
    Begin {
        attempt: u64, binding: Nat, constructed: Nat, load: Nat,
        handle: u64, object: u64, offset: usize,
    },
    Skip { attempt: u64, binding: Nat, constructed: Nat },
    End { begin: Nat, outcome: Exit },
}

#[derive(Debug)]
pub struct Attempt {
    pub load: EventKey,
    pub registration: EventKey,
    pub factory: Id,
    pub registry: Id,
    pub key: String,
    pub image: Id,
    pub package: Id,
    pub occurrence: Nat,
    pub outcome: Construction,
}

#[derive(Debug)]
pub struct Invocation {
    pub constructed: EventKey,
    pub binding: EventKey,
    pub slot: Slot,
    pub offset: usize,
    pub module: Id,
    pub definition: usize,
    /// None means no exit has been observed. It does not imply success.
    pub exit: Option<(EventKey, Exit)>,
}

#[derive(Default, Debug)]
pub struct History {
    pub attempts: BTreeMap<EventKey, Attempt>,
    pub skipped: BTreeMap<EventKey, EventKey>,
    pub invocations: BTreeMap<EventKey, Invocation>,
}

type Stream<'a> = BTreeMap<Nat, (EventKey, Action, &'a Report)>;

fn extension<'a>(stream: &'a Stream<'_>, seq: &Nat) -> Result<&'a Step> {
    match stream.get(seq) {
        Some((_, Action::Extension(step), _)) => Ok(step),
        _ => Err(Error::Order),
    }
}

#[derive(Default)]
struct State {
    live: BTreeSet<Nat>,
    handles: BTreeMap<(Nat, u64), Nat>,
    slots: BTreeMap<(Nat, Slot), Nat>,
    in_flight: BTreeMap<Nat, usize>,
    busy: BTreeMap<Nat, usize>,
    sites: BTreeMap<Id, BTreeMap<usize, Cell>>,
}

impl State {
    fn object(&self, stream: &Stream<'_>, constructed: &Nat) -> Result<(Nat, u64, u64)> {
        let Step::Construct { load, outcome: Construction::Returned { handle, object }, .. } =
            extension(stream, constructed)? else { return Err(Error::Order) };
        if !self.live.contains(load) || self.handles.get(&(load.clone(), *handle)) != Some(constructed) {
            return Err(Error::Order);
        }
        Ok((load.clone(), *handle, *object))
    }

    fn check_site(&mut self, discovery: &Discovery, objects: &BTreeMap<Id, Vec<u8>>,
        slot: &Slot, offset: usize) -> Result<()> {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.sites.entry(slot.caller) {
            let analysis = discovery.inventory.abi(slot.caller, objects).map_err(|_| Error::Image)?;
            let mut sites = BTreeMap::new();
            for step in &analysis.steps {
                let abi::Action::Indirect { read } = &step.action else { continue };
                let input = analysis.steps.get(*read).ok_or(Error::Operation)?;
                let abi::Action::Read { cell } = &input.action else { return Err(Error::Operation) };
                if input.function.is_none() || input.function != step.function
                    || sites.insert(step.span.start, cell.clone()).is_some() {
                    return Err(Error::Operation);
                }
            }
            entry.insert(sites);
        }
        let cell = self.sites[&slot.caller].get(&offset).ok_or(Error::Operation)?;
        if cell.global != slot.global || cell.byte_offset != slot.byte_offset {
            return Err(Error::Operation);
        }
        Ok(())
    }
}

pub(super) fn replay(
    discovery: &Discovery, objects: &BTreeMap<Id, Vec<u8>>, stream: &Stream<'_>,
    committed: &BTreeMap<Nat, Nat>,
) -> Result<History> {
    let mut state = State::default();
    let mut history = History::default();
    // Unique attempt IDs in this recorder scope, including skipped calls.
    let mut decisions = BTreeSet::new();
    let mut budget = 16 * 1024 * 1024usize;
    let mut replacements = BTreeMap::<(Id, &str), &Nat>::new();
    let mut by_load = BTreeMap::<&Nat, Vec<&Nat>>::new();
    for (operation, load) in committed {
        by_load.entry(load).or_default().push(operation);
    }
    for (seq, (event, action, _)) in stream {
        let step = match action {
            Action::Ready { load } => {
                state.live.insert(load.clone());
                // Publication can be interleaved. Registration order, not
                // completion order, determines which entries are shadowed.
                for &op in by_load.remove(load).iter().flatten() {
                    if let Action::Register { registry, key, policy: Policy::Replace, .. } = &stream[op].1 {
                        let last = replacements.entry((*registry, key.as_str())).or_insert(op);
                        *last = (*last).max(op);
                    }
                }
                continue;
            }
            Action::Unload { load } => {
                if state.busy.get(load).copied().unwrap_or(0) != 0 || !state.live.remove(load) {
                    return Err(Error::Order);
                }
                continue;
            }
            Action::Extension(step) => step,
            _ => continue,
        };
        match step {
            Step::Construct { load, registration, factory, registry, key, outcome } => {
                if !state.live.contains(load) || committed.get(registration) != Some(load)
                    || replacements.get(&(*registry, key.as_str())).is_some_and(|last| *last > registration) {
                    return Err(Error::Order);
                }
                let Action::Register { registry: table, key: name, factory: registered, package, occurrence, .. } =
                    &stream[registration].1 else { return Err(Error::Operation) };
                let Action::Load { image, .. } = &stream[load].1 else { return Err(Error::Scope) };
                if (table, name, registered) != (registry, key, factory) { return Err(Error::Operation); }
                if let Construction::Returned { handle, .. } = outcome {
                    if state.handles.insert((load.clone(), *handle), seq.clone()).is_some() {
                        return Err(Error::Order);
                    }
                }
                history.attempts.insert(event.clone(), Attempt {
                    load: stream[load].0.clone(), registration: stream[registration].0.clone(),
                    factory: *factory, outcome: *outcome,
                    registry: *registry, key: key.clone(), image: *image,
                    package: *package, occurrence: occurrence.clone(),
                });
            }
            Step::Release { constructed } => {
                let (load, handle, _) = state.object(stream, constructed)?;
                if state.in_flight.get(constructed).copied().unwrap_or(0) != 0 { return Err(Error::Order); }
                state.handles.remove(&(load, handle));
            }
            Step::Bind { constructed, load, handle, object, slot, module, definition } => {
                if state.object(stream, constructed)? != (load.clone(), *handle, *object) {
                    return Err(Error::Order);
                }
                let Action::Load { image, .. } = &stream[load].1 else { return Err(Error::Scope) };
                if !discovery.inventory.callers.contains(&slot.caller)
                    || !discovery.inventory.libraries[image].modules.contains(module)
                    || !discovery.inventory.modules.get(module).and_then(|m| m.get(*definition))
                        .is_some_and(|f| f.definition)
                    || slot.global.is_empty() || slot.global.len() > 4096 {
                    return Err(Error::Operation);
                }
                state.slots.insert((constructed.clone(), slot.clone()), seq.clone());
            }
            Step::Begin { attempt, binding, constructed, .. }
            | Step::Skip { attempt, binding, constructed } => {
                if !decisions.insert(*attempt) { return Err(Error::Order); }
                let Step::Bind { constructed: owner, slot, module, definition, .. } =
                    extension(stream, binding)? else { return Err(Error::Order) };
                budget = budget.checked_sub(slot.global.len()).ok_or(Error::Limit)?;
                let identity = state.object(stream, constructed)?;
                if owner != constructed || state.slots.get(&(constructed.clone(), slot.clone())) != Some(binding) {
                    return Err(Error::Order);
                }
                let Step::Begin { load, handle, object, offset, .. } = step else {
                    history.skipped.insert(event.clone(), stream[binding].0.clone());
                    continue;
                };
                if identity != (load.clone(), *handle, *object) { return Err(Error::Order); }
                state.check_site(discovery, objects, slot, *offset)?;
                *state.in_flight.entry(constructed.clone()).or_default() += 1;
                *state.busy.entry(load.clone()).or_default() += 1;
                history.invocations.insert(event.clone(), Invocation {
                    constructed: stream[constructed].0.clone(), binding: stream[binding].0.clone(),
                    slot: slot.clone(), offset: *offset, module: *module, definition: *definition, exit: None,
                });
            }
            Step::End { begin, outcome } => {
                let Step::Begin { constructed, load, .. } = extension(stream, begin)? else {
                    return Err(Error::Order);
                };
                let call = history.invocations.get_mut(&stream[begin].0).ok_or(Error::Order)?;
                if call.exit.replace((event.clone(), *outcome)).is_some() { return Err(Error::Order); }
                *state.in_flight.get_mut(constructed).ok_or(Error::Order)? -= 1;
                *state.busy.get_mut(load).ok_or(Error::Order)? -= 1;
            }
        }
    }
    Ok(history)
}
