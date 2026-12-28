//! S06 finite dispatch summaries. Rebuild state from the branch-local
//! transition log. Exactness additionally needs an independently enumerated
//! closed scope and a finite derivation for every claimed alternative.
use super::{Action, Collection, Event, Exit, Outcome, Read, Registration, Span, Transition};
use crate::production::{admission::{Expansion, Witness}, observation::Id};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Open, InvalidJournal, Registration, Callback, Cancellation, Exit, Remaining,
    Coverage, Rank, Mismatch, Limit,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Invocation {
    pub listener: Registration,
    pub outcome: Outcome,
    pub locks: BTreeMap<usize, Span>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Summary {
    pub file: Vec<u8>,
    pub revision: String,
    pub allocation: Span,
    pub event: Event,
    pub site: Span,
    pub guards: BTreeMap<usize, bool>,
    pub before: Vec<Registration>,
    pub calls: Vec<Invocation>,
    /// Chronological call entries, including reentrant dispatches.
    pub order: Vec<Span>,
    pub remaining: Vec<Registration>,
    pub exit: Exit,
    /// Includes pre-dispatch registration, cancellation and nested mutations.
    /// Equal outputs with different removal times are not interchangeable.
    pub journal: Vec<Transition>,
}

type Store = BTreeMap<(usize, Event), Vec<Registration>>;

fn change(store: &mut Store, entry: &Transition, ordinal: usize) -> Result<(), Error> {
    let id = entry.allocation.start;
    match &entry.action {
        Action::Clear | Action::Destroy if entry.event.is_none() => {
            store.retain(|(owner, _), _| *owner != id);
            return Ok(());
        }
        Action::Copy { from } => {
            let list = store.get(&(from.start, Event::List)).cloned().unwrap_or_default();
            if store.insert((id, Event::List), list).is_some() { return Err(Error::Registration); }
            return Ok(());
        }
        Action::Lock | Action::Unlock | Action::Share => return Ok(()),
        _ => {}
    }
    let event = entry.event.clone().ok_or(Error::InvalidJournal)?;
    let list = store.entry((id, event)).or_default();
    match &entry.action {
        Action::Append(registration) if registration.ticket == ordinal => list.push(registration.clone()),
        Action::Replace { index, with } if with.ticket == ordinal => {
            *list.get_mut(*index).ok_or(Error::Registration)? = with.clone();
        }
        Action::Duplicate { identity } if list.iter().any(|r| r.callback.identity == *identity) => {}
        Action::Remove { index: Some(i) } if *i < list.len() => { list.remove(*i); }
        Action::Remove { index: None } | Action::Begin(_) | Action::Fetch { .. } => {}
        Action::Clear => list.clear(),
        Action::Consume { ticket } => {
            let i = list.iter().position(|r| r.ticket == *ticket && r.once).ok_or(Error::Cancellation)?;
            list.remove(i);
        }
        _ => return Err(Error::Registration),
    }
    Ok(())
}

/// A reconstructed local frame is still a candidate. The host must check
/// callable identities, API behavior, entry coverage and legal interleavings.
pub fn replay(source: &Collection, frame: usize) -> Result<Summary, Error> {
    resume(source, frame, &BTreeMap::new()).map(|(answer, _)| answer)
}

/// State after a successful frame. The budget is part of state: a reused
/// prefix must never grant additional work to a later dispatch.
#[derive(Clone)]
pub(super) struct Checkpoint {
    store: Store,
    locks: BTreeMap<usize, Span>,
    spent: BTreeSet<usize>,
    budget: usize,
}

pub(super) fn resume(
    source: &Collection, frame: usize, valid: &BTreeMap<usize, std::sync::Arc<Checkpoint>>,
) -> Result<(Summary, Checkpoint), Error> {
    let seq = source.sequences.get(frame).ok_or(Error::InvalidJournal)?;
    let (Some(begin), Some(last), Some(event), Some(mode), Some(remaining)) =
        (seq.begin, seq.last, &seq.event, seq.mode, &seq.remaining)
    else { return Err(Error::Open) };
    if seq.exit == Exit::Open { return Err(Error::Open); }
    let mut chain = vec![];
    let mut cursor = Some(last);
    while let Some(i) = cursor {
        let t = source.transitions.get(i).ok_or(Error::InvalidJournal)?;
        if t.previous.is_some_and(|p| p >= i) || t.conditions.iter()
            .any(|(k, v)| seq.conditions.get(k) != Some(v)) { return Err(Error::InvalidJournal); }
        chain.push((i, t));
        cursor = t.previous;
    }
    chain.reverse();
    let mut offset = 0;
    let mut seed = None;
    for (pos, &(i, t)) in chain.iter().enumerate() {
        if i >= begin || t.frame == Some(frame) { break; }
        if let Some(state) = valid.get(&i) {
            offset = pos + 1;
            seed = Some(state);
        }
    }
    let Checkpoint { mut store, mut locks, mut spent, mut budget } =
        seed.map(|s| s.as_ref().clone()).unwrap_or_else(|| Checkpoint {
            store: Store::new(), locks: BTreeMap::new(), spent: BTreeSet::new(), budget: 1_000_000,
        });
    let key = (seq.allocation.start, event.clone());
    let mut before = None;
    let mut calls = Vec::new();
    let mut order = Vec::new();
    let mut next = 0;
    let mut consumed = None;
    let mut exit = Exit::Exhausted;
    for &(i, t) in &chain[offset..] {
        if i == begin {
            if t.action != Action::Begin(mode) || t.event.as_ref() != Some(event)
                || t.allocation != seq.allocation || t.site != seq.site || t.frame != seq.parent
            { return Err(Error::InvalidJournal); }
            before = Some(store.get(&key).cloned().unwrap_or_default());
        }
        match &t.action {
            Action::Lock => {
                if locks.insert(t.allocation.start, t.site.clone()).is_some() { return Err(Error::Open); }
            }
            Action::Unlock => {
                if locks.remove(&t.allocation.start).is_none() { return Err(Error::Open); }
            }
            Action::Consume { ticket } => {
                if !spent.insert(*ticket) { return Err(Error::Cancellation); }
                if t.frame == Some(frame) && (t.allocation != seq.allocation
                    || t.event.as_ref() != Some(event) || consumed.replace(*ticket).is_some())
                { return Err(Error::Cancellation); }
            }
            Action::Fetch { index, identity } if t.frame == Some(frame) => {
                if exit != Exit::Exhausted { return Err(Error::Exit); }
                let initial = before.as_ref().ok_or(Error::InvalidJournal)?;
                if *index < next || (*index > next && (mode != Read::Snapshot
                    || !initial.get(next..*index).is_some_and(|gap| gap.iter()
                        .all(|r| r.once && spent.contains(&r.ticket)))))
                { return Err(Error::Callback); }
                let list = if mode == Read::Snapshot { initial }
                    else { store.get(&key).ok_or(Error::Registration)? };
                if !matches!(mode, Read::Live | Read::Snapshot) && *index >= initial.len() {
                    return Err(Error::Registration);
                }
                let registration = list.get(*index).ok_or(Error::Registration)?;
                next = *index + 1;
                let call = seq.calls.get(calls.len()).ok_or(Error::Callback)?;
                let link = source.links.get(call.link).ok_or(Error::Callback)?;
                if registration != &link.write || registration.callback.identity != *identity
                    || registration.callback.parameter || call.held != locks
                    || t.allocation != seq.allocation || t.event.as_ref() != Some(event)
                    || link.dispatch != seq.site || link.allocation != seq.allocation
                    || link.event != *event || link.conditions != seq.conditions
                { return Err(Error::Callback); }
                if consumed.take() != registration.once.then_some(registration.ticket) {
                    return Err(Error::Cancellation);
                }
                exit = match &call.outcome {
                    Outcome::Unknown => return Err(Error::Open),
                    Outcome::Threw(at) => Exit::Threw(at.clone()),
                    Outcome::Returned(true) if mode == Read::Some => Exit::ShortCircuit(true),
                    Outcome::Returned(false) if mode == Read::Every => Exit::ShortCircuit(false),
                    _ => Exit::Exhausted,
                };
                calls.push(Invocation {
                    listener: registration.clone(), outcome: call.outcome.clone(), locks: locks.clone(),
                });
            }
            _ => {}
        }
        if i >= begin && let Action::Fetch { identity, .. } = &t.action {
            order.push(identity.clone());
        }
        let cost = match &t.action {
            Action::Copy { from } => store.get(&(from.start, Event::List)).map_or(0, Vec::len),
            Action::Consume { .. } | Action::Duplicate { .. } | Action::Remove { .. } =>
                t.event.as_ref().and_then(|e| store.get(&(t.allocation.start, e.clone()))).map_or(0, Vec::len),
            _ => 1,
        };
        budget = budget.checked_sub(cost).ok_or(Error::Limit)?;
        change(&mut store, t, i)?;
    }
    if exit != seq.exit || calls.len() != seq.calls.len() || consumed.is_some() {
        return Err(Error::Exit);
    }
    let after = store.get(&key).cloned().unwrap_or_default();
    let before = before.ok_or(Error::InvalidJournal)?;
    if exit == Exit::Exhausted {
        let unfinished = match mode {
            Read::Snapshot => before[next..].iter().any(|r| !r.once || !spent.contains(&r.ticket)),
            Read::Live => next < after.len(),
            _ => next < before.len().min(after.len()),
        };
        if unfinished { return Err(Error::Callback); }
    }
    if !after.iter().map(|r| r.ticket).eq(remaining.iter().copied()) { return Err(Error::Remaining); }
    let summary = Summary {
        file: source.version.file.clone(), revision: source.version.revision.clone(),
        allocation: seq.allocation.clone(), event: event.clone(), site: seq.site.clone(),
        guards: seq.conditions.clone(), before,
        calls, order, remaining: after, exit,
        journal: chain.into_iter().map(|(_, t)| t.clone()).collect(),
    };
    Ok((summary, Checkpoint { store, locks, spent, budget }))
}

/// Independent front-end or verified library contract, never an Agent
/// response. States include all branch/exit alternatives and nested frames.
/// Roots enumerate the legal orders for one dispatch observation.
pub struct Domain {
    pub domain: Id,
    pub exits: Id,
    pub expansion: Expansion,
    pub roots: BTreeSet<Id>,
    pub legal: BTreeMap<Id, Summary>,
}

pub struct Checked {
    order: Option<Vec<Span>>,
}

impl Checked {
    /// None means the scope admits more than one order. Some([]) is a
    /// verified empty trace, not a missing observation.
    pub fn order(&self) -> Option<&[Span]> { self.order.as_deref() }
}

/// Match the entire expansion, not just reachable examples selected by the
/// producer. Each non-leaf has a strictly lower rank at every necessary
/// successor. The host authenticates the domain and its callable bindings.
pub fn check(domain: &Domain, claimed: &BTreeMap<Id, Summary>, proof: &Witness,
    authorize: impl FnOnce(&Domain) -> bool) -> Result<Checked, Error>
{
    if !authorize(domain) { return Err(Error::Open); }
    let graph = &domain.expansion;
    if proof.domain != domain.domain || proof.exits != domain.exits || domain.roots.is_empty()
        || !domain.legal.keys().eq(graph.states.keys()) || !claimed.keys().eq(graph.states.keys())
        || !proof.steps.iter().map(|s| &s.0).eq(graph.states.keys())
        || !graph.states.iter().filter(|(_, edges)| edges.is_empty()).map(|(s, _)| s).eq(graph.exits.iter())
    { return Err(Error::Coverage); }
    let mut reached = BTreeSet::new();
    let mut stack: Vec<_> = domain.roots.iter().copied().collect();
    while let Some(key) = stack.pop() {
        if !reached.insert(key) { continue; }
        stack.extend(graph.states.get(&key).ok_or(Error::Coverage)?.iter().copied());
    }
    if reached.len() != graph.states.len() { return Err(Error::Coverage); }
    for (id, rank, dependencies) in &proof.steps {
        if !dependencies.iter().eq(graph.states[id].iter()) { return Err(Error::Coverage); }
        for child in dependencies {
            let at = proof.steps.binary_search_by_key(child, |s| s.0).map_err(|_| Error::Coverage)?;
            if proof.steps[at].1 >= *rank { return Err(Error::Rank); }
        }
        let actual = &claimed[id];
        if actual.exit == Exit::Open || actual.calls.iter().any(|call|
            call.listener.callback.parameter || call.outcome == Outcome::Unknown)
        { return Err(Error::Open); }
        if actual != &domain.legal[id] { return Err(Error::Mismatch); }
    }
    let mut roots = domain.roots.iter().map(|id| &claimed[id]);
    let first = roots.next().ok_or(Error::Coverage)?;
    let mut same = true;
    for other in roots {
        if first.file != other.file || first.revision != other.revision || first.site != other.site
            || first.allocation != other.allocation || first.event != other.event
        { return Err(Error::Coverage); }
        if first.order != other.order || !other.calls.iter().map(|c| &c.listener.callback.identity)
            .eq(first.calls.iter().map(|c| &c.listener.callback.identity)) { same = false; }
    }
    Ok(Checked { order: same.then(|| first.order.clone()) })
}
