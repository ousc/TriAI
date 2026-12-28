//! Build-only finite behavior equations. No wire format or query-time IR.
//! Front ends supply positive clauses and a complete inventory of observation
//! points. The state key names the *whole* future-visible store and stack.
use crate::{contract::{Checked, Origin}, workspace::capture::Capture};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::workspace::snapshot::Publication;
mod check;
pub use check::{Certificate, Invariant, Ranks, Strength};
pub mod binding;

pub type Id = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct State {
    pub store: Id,
    pub stack: Id,
    pub generation: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub procedure: Id,
    pub initial: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Exit { Normal, Exception(Id), Cancelled, Prefix(Id) }

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Event {
    Callback { site: Id, target: Id, context: Id, generation: Id },
    Effect { operation: Id, object: Id, generation: Id },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Trace {
    pub events: Vec<Event>,
    pub end: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// State tests cannot both mutate and branch. Evaluate a side effect
    /// first as an Update; an exceptional result takes a separate clause.
    Test { state: State, passes: bool },
    Update { from: State, to: State },
    Emit { state: State, event: Event },
    /// Enter and return are scoped to one site. An explicit None is a
    /// different continuation (e.g. another handler), not an unknown edge.
    Invoke {
        site: Id,
        caller: State,
        callee: Entry,
        exit: Exit,
        returns: BTreeMap<State, Option<State>>,
    },
}

/// Alternative clauses form a union. No alternatives is zero; one
/// alternative with no steps is identity. Entries include recursive calls.
pub type Port = (Entry, Exit);
pub type Bodies = BTreeMap<Port, Vec<Vec<Step>>>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    Syntax, Language, Reentry, ExternalWrite, Generation, Schedule, Memory,
    MissingPort(Port), MissingReturn(Id), Unmodeled(Id),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Execution {
    SingleThread,
    Concurrent { schedule: Option<Id>, memory: Option<Id> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Domain {
    pub question: Id,
    pub environment: Id,
    pub conditions: BTreeMap<String, String>,
    pub ports: BTreeSet<Port>,
    pub execution: Execution,
    /// Host inventory of semantics, generation, reentry and writer evidence,
    /// including explicit exclusions. Missing evidence never means identity.
    pub language: Option<Id>,
    pub generation: Option<Id>,
    pub reentry: Option<Id>,
    pub writers: Option<Id>,
    pub dependencies: BTreeMap<String, Id>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    WrongBuild, WrongDomain, Open(BTreeSet<Gap>), Coverage(Box<Port>), Rank,
    Budget, Unapproved,
}

pub struct Program {
    origin: Origin,
    publication: Publication,
    manifest: Id,
    domain: Domain,
    bodies: Bodies,
    gaps: BTreeSet<Gap>,
}

impl Program {
    pub fn bind(capture: &Capture, publication: &Publication, checked: &Checked,
        domain: Domain, bodies: Bodies, mut gaps: BTreeSet<Gap>) -> Result<Self, Error>
    {
        let source = checked.origin();
        let snapshot = capture.snapshot();
        let manifest = snapshot.archive(publication).map_err(|_| Error::WrongBuild)?;
        let slot = source.slot.as_deref();
        let revision = match slot {
            None => snapshot.root(),
            Some(name) => snapshot.dependency(name).ok_or(Error::WrongBuild)?,
        };
        let bytes = capture.source(slot, &source.path).ok_or(Error::WrongBuild)?;
        if source.workspace_fingerprint != snapshot.fingerprint() || revision.commit != source.revision
            || Id::from(Sha256::digest(bytes)) != source.digest
        { return Err(Error::WrongBuild); }
        if domain.ports.is_empty() || bodies.keys().any(|port| !domain.ports.contains(port))
            || domain.dependencies.keys().any(|k| k.trim().is_empty())
            || domain.conditions.iter().any(|(k,v)| k.trim().is_empty() || v.trim().is_empty())
        { return Err(Error::WrongDomain); }
        if !checked.report().diagnostics.is_empty() { gaps.insert(Gap::Syntax); }
        for (evidence, reason) in [
            (domain.language, Gap::Language), (domain.reentry, Gap::Reentry),
            (domain.generation, Gap::Generation), (domain.writers, Gap::ExternalWrite),
        ] {
            if evidence.is_none() { gaps.insert(reason); }
        }
        if let Execution::Concurrent { schedule, memory } = &domain.execution {
            if schedule.is_none() { gaps.insert(Gap::Schedule); }
            if memory.is_none() { gaps.insert(Gap::Memory); }
        }
        for &port in &domain.ports {
            let Some(alternatives) = bodies.get(&port) else {
                gaps.insert(Gap::MissingPort(port));
                continue;
            };
            for step in alternatives.iter().flatten() {
                if let Step::Invoke { callee, exit, .. } = step
                    && !domain.ports.contains(&(*callee, *exit))
                { gaps.insert(Gap::MissingPort((*callee, *exit))); }
            }
        }
        Ok(Self { origin: source.clone(), publication: publication.clone(),
            manifest: Sha256::digest(manifest).into(), domain, bodies, gaps })
    }

    pub fn origin(&self) -> &Origin { &self.origin }
    pub fn publication(&self) -> &Publication { &self.publication }
    pub fn manifest(&self) -> Id { self.manifest }
    pub fn domain(&self) -> &Domain { &self.domain }
    pub fn bodies(&self) -> &Bodies { &self.bodies }
    pub fn gaps(&self) -> &BTreeSet<Gap> { &self.gaps }
}
