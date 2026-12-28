//! Detached semantic review of all effective compile actions. Review cannot
//! produce Fields, grants, certificates or mutations of the previous release.
pub mod installed;
use super::{
    Authority, Collected, Draft, Evidence, File, Group, Id, Kind, Pending, action_id,
    agent, flow, incremental, intake::{Batch, Missing}, verify,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct Materials<'a> {
    pub evidence: Evidence<'a>,
    pub focus: &'a [agent::Focus],
    pub previous: Option<&'a incremental::State>,
}

/// The host pins the generation, authenticated evidence and predecessor for
/// this exact action. Absence is distinct from an authorization failure.
pub trait Host: Authority {
    fn live(&self, input: Id) -> bool;
    fn permits(&self, unit: &Collected) -> bool;
    fn materials<'a>(&'a self, unit: &'a Collected) -> Option<Materials<'a>>;
}

#[derive(Debug)]
pub enum Error {
    Scope,
    Revoked,
    Analyze { order: u64, cause: super::Error },
}

#[derive(Debug)]
pub enum Gap {
    Intake(Missing),
    Evidence,
}

pub struct Review {
    action: Id,
    gap: Option<Gap>,
    recollect: BTreeSet<File>,
    pending: Option<Pending>,
    blocked: bool,
}

impl Review {
    pub fn action(&self) -> Id { self.action }
    pub fn gap(&self) -> Option<&Gap> { self.gap.as_ref() }
    pub fn recollect(&self) -> &BTreeSet<File> { &self.recollect }
    pub fn pending(&self) -> Option<&Pending> { self.pending.as_ref() }
    pub fn proposals(&self) -> &[agent::Plan] {
        self.pending().map_or(&[], |p| p.proposals.as_slice())
    }
    pub fn ready(&self) -> bool {
        self.gap.is_none() && self.recollect.is_empty() && !self.blocked
            && self.pending().is_some_and(|p| p.absent.is_empty())
    }

    fn missing(action: Id, reason: Gap, files: &[File]) -> Self {
        let recollect = match &reason {
            Gap::Intake(Missing::Incomplete(missing)) => missing.clone(),
            _ => files.iter().cloned().collect(),
        };
        Self { action, gap: Some(reason), recollect, pending: None, blocked: true }
    }
}

pub struct Report {
    input: Id,
    groups: BTreeMap<Group, BTreeMap<u64, Review>>,
    withdraw: BTreeSet<Group>,
}

impl Report {
    pub fn input(&self) -> Id { self.input }
    pub fn groups(&self) -> &BTreeMap<Group, BTreeMap<u64, Review>> { &self.groups }
    /// Invalidation requests only. The publisher must authorize the parent
    /// and atomically remove the old supports with any replacements.
    pub fn withdraw(&self) -> &BTreeSet<Group> { &self.withdraw }
    pub fn ready(&self) -> bool {
        !self.groups.is_empty() && self.groups.values().all(|units|
            !units.is_empty() && units.values().all(Review::ready))
    }
}

// An open set or a genuinely ambiguous overload does not contradict an
// independent fact. Preserve the diagnostic without claiming a unique edge.
fn blocks(pending: &Pending, frontend: &verify::Frontend<'_>) -> bool {
    pending.diagnostics.iter().any(|finding| match finding.reason {
        verify::Reason::OpenScope => false,
        verify::Reason::Selection => {
            let Some(reference) = finding.reference.as_ref() else { return true };
            let Some(proof) = frontend.lookups.get(reference) else { return true };
            let Some(candidate) = pending.candidates.get(reference) else { return true };
            proof.selected.as_ref().is_some_and(|choice|
                !proof.viable.contains(choice)
                    || candidate.binding.as_ref().is_some_and(|binding| binding != choice))
        }
        _ => true,
    })
}

fn authorized(host: &dyn Host, unit: &Collected) -> Result<(), Error> {
    let input = unit.scope().upstream;
    if host.live(input) && host.permits(unit) && host.live(input) {
        Ok(())
    } else {
        Err(Error::Revoked)
    }
}

fn analyze(host: &dyn Host, unit: &Collected, files: &[File]) -> Result<Review, Error> {
    authorized(host, unit)?;
    let supplied = host.materials(unit);
    authorized(host, unit)?;
    let action = unit.scope().action;
    let Some(Materials { evidence, focus, previous }) = supplied else {
        return Ok(Review::missing(action, Gap::Evidence, files));
    };
    let frontend = evidence.frontend;
    let mut revoked = false;
    let result = unit.analyze(evidence, previous, focus, host, || {
        if revoked || authorized(host, unit).is_err() {
            revoked = true;
            return Err(flow::Error::Unauthorized);
        }
        Ok(())
    });
    if revoked { return Err(Error::Revoked); }
    authorized(host, unit)?;
    let pending = result.map_err(|cause| Error::Analyze { order: unit.order, cause })?;
    if pending.action != action || pending.package != unit.package().fingerprint {
        return Err(Error::Scope);
    }
    Ok(Review {
        action, gap: None, recollect: pending.recollect.clone(),
        blocked: blocks(&pending, frontend), pending: Some(pending),
    })
}

impl Batch {
    pub fn review(&self, current: &Draft, host: &dyn Host) -> Result<Report, Error> {
        let input = current.input();
        if self.input != input || !current.review().complete() { return Err(Error::Scope); }
        if !host.live(input) { return Err(Error::Revoked); }
        let build = current.review().build();
        let mut gaps = BTreeMap::new();
        for gap in &self.gaps {
            if gaps.insert(gap.order, gap).is_some() { return Err(Error::Scope); }
        }
        let mut remaining = BTreeMap::new();
        for (group, entries) in &self.collected {
            if entries.is_empty() { return Err(Error::Scope); }
            for (&order, entry) in entries {
                if &entry.scope().group != group || entry.order != order
                    || remaining.insert(order, entry).is_some()
                { return Err(Error::Scope); }
            }
        }
        // Validate the whole inventory before asking for any semantic input.
        // The public Batch maps alone cannot establish complete coverage.
        let mut seen = BTreeSet::new();
        let mut work = Vec::new();
        for (group, units) in &build.units {
            if units.is_empty() { return Err(Error::Scope); }
            for unit in units {
                if !host.live(input) { return Err(Error::Revoked); }
                let order = unit.order;
                let action = build.actions.get(&order).ok_or(Error::Scope)?;
                if !seen.insert(order) || action.order != order || action.kind != Kind::Compile
                    || action.exit != 0 || action.tool != group.tool
                    || action.target != group.target.name || action.platform != group.target.platform
                { return Err(Error::Scope); }
                let id = action_id(action).map_err(|_| Error::Scope)?;
                let gap = gaps.remove(&order);
                if gap.is_some_and(|g| g.action != id || &g.group != group) {
                    return Err(Error::Scope);
                }
                let collected = remaining.remove(&order);
                if let Some(entry) = collected {
                    let scope = entry.scope();
                    if &scope.group != group || scope.upstream != input || scope.action != id
                        || scope.snapshot != build.snapshot || !unit.generated.is_empty()
                        || scope.revisions.len() != unit.files.len()
                        || !entry.package().inputs.iter().map(|(f, _)| f).eq(unit.files.iter())
                        || unit.files.iter().any(|f| scope.revisions.get(f).is_none_or(|revision|
                            build.revisions.get(f) != Some(revision)))
                    { return Err(Error::Scope); }
                    match gap.map(|g| &g.reason) {
                        None if entry.recollect().is_empty() => {}
                        Some(Missing::Incomplete(files)) if !files.is_empty()
                            && files == entry.recollect() => {}
                        _ => return Err(Error::Scope),
                    }
                    authorized(host, entry)?;
                } else if gap.is_none_or(|g| matches!(&g.reason, Missing::Incomplete(_))) {
                    return Err(Error::Scope);
                }
                work.push((group, unit, id, gap, collected));
            }
        }
        if !remaining.is_empty() || !gaps.is_empty() || build.actions.values().any(|a|
            a.kind == Kind::Compile && a.exit == 0 && !seen.contains(&a.order))
        { return Err(Error::Scope); }
        let mut report = Report { input, groups: BTreeMap::new(), withdraw: self.withdraw.clone() };
        for (group, unit, action, gap, collected) in work {
            if !host.live(input) { return Err(Error::Revoked); }
            let result = if let Some(gap) = gap {
                Review::missing(action, Gap::Intake(gap.reason.clone()), &unit.files)
            } else {
                analyze(host, collected.ok_or(Error::Scope)?, &unit.files)?
            };
            if !result.ready() { report.withdraw.insert(group.clone()); }
            report.groups.entry(group.clone()).or_default().insert(unit.order, result);
        }
        // Recheck earlier actions too: another group's work may have raced
        // with revocation of a single tool or compilation.
        for unit in self.collected.values().flat_map(|units| units.values()) {
            authorized(host, unit)?;
        }
        if !host.live(input) { return Err(Error::Revoked); }
        Ok(report)
    }
}
