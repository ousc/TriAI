//! S12 post-collection checks. The transport log, independent event projection,
//! parent inventory and coverage issuer are different inputs. In particular an
//! acknowledgement cannot substitute for a write, or timing for propagation.
use super::{Nat, Report, attempts::{Group, History, Parent, Position, Stage}};
use crate::runtime::{self, EventKey, Kind, causality, events::Events};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub enum Error {
    Unauthorized,
    Runtime(runtime::Error),
    Scope,
    Stage,
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    MissingEvent,
    MissingItem,
    WrongStage,
    MissingParent,
    AmbiguousParent,
    ConflictingParent,
    NoEventProjection,
    OpenGroup,
    MissingCorrelation,
    MissingWrite,
}

/// Directly captured operation and its individual position. The parent can
/// still be missing or incompatible, regardless of local operation success.
pub struct Observation<'a> {
    pub stage: Stage,
    pub parent: &'a Parent,
    pub sources: &'a [Report],
}

#[derive(Debug)]
pub struct Hop {
    pub child: Nat,
    pub group: Nat,
    /// Every role is necessary. Repeated parent events with distinct roles
    /// remain separate; a set of parent IDs alone would lose multiplicity.
    pub inputs: Vec<(Nat, Nat)>,
}

#[derive(Debug)]
pub struct Witness {
    pub submit: Position,
    pub enqueue: Position,
    pub start: Position,
    pub write: Position,
    pub object: Nat,
    /// Separate sufficient certificates are alternatives, never unioned.
    pub start_groups: BTreeMap<EventKey, Vec<Hop>>,
    pub write_groups: Vec<Hop>,
}

/// Only explicitly propagated descendants of one invocation. Empty sets are
/// observation gaps, never inferred failure, completion or non-delivery.
#[derive(Debug, Default)]
pub struct Outcomes {
    pub completed: Vec<Position>,
    pub failed: Vec<Position>,
    pub acknowledged: Vec<Position>,
    pub writes: Vec<Position>,
}

impl Outcomes {
    pub fn conflicting_exit(&self) -> bool {
        !self.completed.is_empty() && !self.failed.is_empty()
    }
}

pub struct Audit<'a> {
    history: &'a History,
    inventory: &'a Report,
    proof: Option<&'a Report>,
    events: Events,
    ids: BTreeMap<EventKey, Nat>,
    effects: BTreeSet<(Nat, Nat)>,
    closed: BTreeMap<Nat, BTreeSet<Nat>>,
    inputs: BTreeMap<(Nat, Nat), Vec<(Nat, Nat)>>,
    correlations: BTreeSet<(Nat, Nat, Nat, Nat)>,
}

/// Only send, consumer entry and actual writes use the public 0/1/2 stage
/// numbers. Enqueue, failure, completion and acknowledgement remain separate
/// transport observations. The host authenticates both report formats.
pub fn audit<'a>(
    history: &'a History,
    projections: &[(Nat, Report)],
    inventory: &'a Report,
    proof: Option<&'a Report>,
    mut authorize: impl FnMut(&Report) -> bool,
) -> Result<Audit<'a>, Error> {
    if !authorize(inventory) { return Err(Error::Unauthorized); }
    let mut events = Events::default();
    let mut ids = BTreeMap::new();
    let mut effects = BTreeSet::new();
    let mut left = 64usize * 1024 * 1024;
    for (id, source) in projections {
        if !authorize(source) { return Err(Error::Unauthorized); }
        left = left.checked_sub(source.excerpt().len()).ok_or(Error::Limit)?;
        let header = source.header();
        let Kind::Event(key) = &header.kind else { return Err(Error::Scope) };
        let original = history.sources(key).first().ok_or(Error::Scope)?.header();
        if original.deployment != header.deployment || original.build != header.build
            || header.deployment != inventory.header().deployment
        {
            return Err(Error::Scope);
        }
        let expected = match history.events().get(key).ok_or(Error::Scope)?.stage {
            Stage::Submit => Nat::from(0),
            Stage::Start => Nat::from(1),
            Stage::Write => Nat::from(2),
            _ => return Err(Error::Stage),
        };
        let rows = events.insert(id.clone(), source.clone()).map_err(Error::Runtime)?;
        for (name, args) in rows {
            match (name.as_str(), args.as_slice()) {
                ("eventRow", [_, _, _, _, stage]) if stage != &expected => return Err(Error::Stage),
                ("observation", [event, instance, object, effect, _])
                    if expected == Nat::from(2) && effect == &Nat::from(1)
                        && event == id && instance == &key.instance =>
                {
                    effects.insert((id.clone(), object.clone()));
                }
                _ => {}
            }
        }
        ids.insert(key.clone(), id.clone());
    }
    left = left.checked_sub(inventory.excerpt().len()).ok_or(Error::Limit)?;
    if proof.is_some_and(|p| p.excerpt().len() > left) { return Err(Error::Limit); }
    // Reuse the ordinary independent producer, revision, run, role and
    // complete inventory check. Never trust a closed bit from an agent.
    let checked = causality::project(&events, inventory, proof, authorize).map_err(Error::Runtime)?;
    let mut result = Audit {
        history, inventory, proof, events, ids, effects,
        closed: BTreeMap::new(), inputs: BTreeMap::new(), correlations: BTreeSet::new(),
    };
    for (name, args) in checked.runtime.into_iter().chain(checked.certificates) {
        match (name.as_str(), args.as_slice()) {
            ("parentInput", [child, group, role, parent]) => {
                result.inputs.entry((child.clone(), group.clone())).or_default()
                    .push((role.clone(), parent.clone()));
            }
            ("closedGroup", [child, group]) => {
                result.closed.entry(child.clone()).or_default().insert(group.clone());
            }
            ("correlation", [run, parent, child, role]) => {
                result.correlations.insert((run.clone(), parent.clone(), child.clone(), role.clone()));
            }
            _ => return Err(Error::Scope),
        }
    }
    Ok(result)
}

impl Audit<'_> {
    /// Check every alternative actually being sealed. A valid group cannot
    /// vouch for another group on the same consumer or write.
    pub(super) fn check_groups(&self) -> Result<(), Gap> {
        for (child, groups) in &self.closed {
            let key = self.events.key(child).ok_or(Gap::NoEventProjection)?;
            let group = self.history.events().get(key).ok_or(Gap::MissingEvent)?;
            if !matches!(group.stage, Stage::Start | Stage::Write) { return Err(Gap::WrongStage); }
            let expected = self.required(key, group)?;
            for id in groups {
                let inputs = self.inputs.get(&(child.clone(), id.clone())).ok_or(Gap::OpenGroup)?;
                let mut parents: Vec<_> = inputs.iter().map(|(_, p)| p.clone()).collect();
                parents.sort_unstable();
                if parents.is_empty() || parents != expected { return Err(Gap::ConflictingParent); }
            }
        }
        Ok(())
    }

    pub fn evidence(&self) -> (&Report, Option<&Report>) { (self.inventory, self.proof) }

    pub fn projection(&self, event: &EventKey) -> &[Report] {
        self.ids.get(event).map_or(&[], |id| self.events.sources(id))
    }

    pub fn observation(&self, position: &Position) -> Result<Observation<'_>, Gap> {
        let group = self.history.events().get(&position.event).ok_or(Gap::MissingEvent)?;
        let member = group.members.get(position.item).ok_or(Gap::MissingItem)?;
        Ok(Observation {
            stage: group.stage, parent: &member.parent, sources: self.history.sources(&position.event),
        })
    }

    pub fn outcomes(&self, start: &Position) -> Result<Outcomes, Gap> {
        let group = self.history.events().get(&start.event).ok_or(Gap::MissingEvent)?;
        if group.stage != Stage::Start { return Err(Gap::WrongStage); }
        let member = group.members.get(start.item).ok_or(Gap::MissingItem)?;
        let siblings = self.history.attempts(&member.message)
            .and_then(|by_attempt| by_attempt.get(&start.event.attempt)).ok_or(Gap::MissingItem)?;
        let mut result = Outcomes::default();
        for item in siblings {
            let observed = self.observation(item)?;
            let Parent::Observed(parent) = observed.parent else { continue };
            match observed.stage {
                Stage::Complete if parent == start => result.completed.push(item.clone()),
                Stage::Fail if parent == start => result.failed.push(item.clone()),
                Stage::Write if parent == start => result.writes.push(item.clone()),
                Stage::Acknowledge => {
                    let prior = self.observation(parent)?;
                    if parent == start || (matches!(prior.stage, Stage::Complete | Stage::Write)
                        && matches!(prior.parent, Parent::Observed(p) if p == start))
                    {
                        result.acknowledged.push(item.clone());
                    }
                }
                _ => {}
            }
        }
        Ok(result)
    }

    fn prior(&self, item: &Position, expected: Stage) -> Result<Position, Gap> {
        let observed = self.observation(item)?;
        if observed.stage != expected { return Err(Gap::WrongStage); }
        match observed.parent {
            Parent::Observed(p) if p.event.run == item.event.run => Ok(p.clone()),
            Parent::Missing | Parent::Origin => Err(Gap::MissingParent),
            Parent::Ambiguous => Err(Gap::AmbiguousParent),
            _ => Err(Gap::ConflictingParent),
        }
    }

    /// Trace every necessary batch position, not just the one requested.
    /// R81 uses send -> start; the transport log must also show the intervening
    /// enqueue, with a carrier for each member of that accepted batch.
    fn required(&self, child: &EventKey, group: &Group) -> Result<Vec<Nat>, Gap> {
        let mut required = Vec::with_capacity(group.members.len());
        let mut scanned = BTreeSet::new();
        for item in 0..group.members.len() {
            let position = Position { event: child.clone(), item };
            let mut parent = self.prior(&position, group.stage)?;
            if group.stage == Stage::Start {
                if scanned.insert(parent.event.clone()) {
                    let batch = self.history.events().get(&parent.event).ok_or(Gap::MissingEvent)?;
                    for offset in 0..batch.members.len() {
                        self.prior(&Position { event: parent.event.clone(), item: offset }, Stage::Enqueue)?;
                    }
                }
                parent = self.prior(&parent, Stage::Enqueue)?;
            }
            required.push(self.ids.get(&parent.event).ok_or(Gap::NoEventProjection)?.clone());
        }
        required.sort_unstable();
        Ok(required)
    }

    fn groups(&self, child: &EventKey) -> Result<Vec<Hop>, Gap> {
        let group = self.history.events().get(child).ok_or(Gap::MissingEvent)?;
        if !matches!(group.stage, Stage::Start | Stage::Write) { return Err(Gap::WrongStage); }
        let expected = self.required(child, group)?;
        let id = self.ids.get(child).ok_or(Gap::NoEventProjection)?;
        let mut accepted = vec![];
        let mut reason = Gap::OpenGroup;
        for key in self.closed.get(id).into_iter().flatten() {
            let Some(inputs) = self.inputs.get(&(id.clone(), key.clone())) else { continue };
            if inputs.len() != expected.len() || inputs.is_empty() { continue; }
            let mut parents: Vec<_> = inputs.iter().map(|(_, p)| p.clone()).collect();
            parents.sort_unstable();
            if parents != expected { continue; }
            if !inputs.iter().all(|(role, parent)| self.correlations.contains(
                &(child.run.clone(), parent.clone(), id.clone(), role.clone())))
            {
                reason = Gap::MissingCorrelation;
                continue;
            }
            accepted.push(Hop { child: id.clone(), group: key.clone(), inputs: inputs.clone() });
        }
        if accepted.is_empty() { return Err(reason); }
        Ok(accepted)
    }

    /// Check a single write position and its object, not a Cartesian product
    /// of all sends and writes observed at the same consumer. A second batch
    /// input also needs its own closed consumer group.
    pub fn witness(&self, write: &Position, object: &Nat) -> Result<Witness, Gap> {
        let start = self.prior(write, Stage::Write)?;
        let enqueue = self.prior(&start, Stage::Start)?;
        let submit = self.prior(&enqueue, Stage::Enqueue)?;
        if self.observation(&submit)?.stage != Stage::Submit { return Err(Gap::WrongStage); }
        let id = self.ids.get(&write.event).ok_or(Gap::NoEventProjection)?;
        if !self.effects.contains(&(id.clone(), object.clone())) { return Err(Gap::MissingWrite); }
        let write_groups = self.groups(&write.event)?;
        let mut start_groups = BTreeMap::new();
        for member in &self.history.events()[&write.event].members {
            if let Parent::Observed(parent) = &member.parent
                && !start_groups.contains_key(&parent.event)
            {
                start_groups.insert(parent.event.clone(), self.groups(&parent.event)?);
            }
        }
        Ok(Witness { submit, enqueue, start, write: write.clone(),
            object: object.clone(), start_groups, write_groups })
    }
}
