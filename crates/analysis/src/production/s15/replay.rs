//! S15 use-site replay. S02 occurrences are local to a compilation. The
//! compiler, not an evolution candidate, authorizes cross-version routes.
use super::{Comparison, DigestId, Entity};
use crate::{
    nodes::{Call, Span},
    production::s02::{Package, resolve::{self, Constraints, Index, Resolution, Use}},
};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

pub struct Environment<'a> {
    pub package: &'a Package,
    pub constraints: &'a Constraints,
    /// Hashes of canonical contracts, not hashes of the declaration text.
    pub contracts: BTreeMap<Nat, DigestId>,
}

#[derive(Debug, Default, Clone)]
pub struct Mapping {
    pub destinations: BTreeMap<Nat, DigestId>,
    /// A host certificate covering this exact occurrence or declaration,
    /// ordered release pair and the complete set above. Absence is unknown.
    pub complete: Option<DigestId>,
}

pub struct Plan<'a> {
    pub old: Environment<'a>,
    pub new: Environment<'a>,
    pub occurrences: BTreeMap<Nat, Mapping>,
    pub declarations: BTreeMap<Nat, Mapping>,
}

pub struct Input<'a> {
    pub site: Entity,
    pub span: Span,
    pub call: Option<&'a Call>,
    pub receiver_span: Option<&'a Span>,
    pub constraints: Option<&'a Use>,
    pub receiver: Option<String>,
}

/// Re-evaluate the old arguments and guards against the target declarations.
/// An edited call with a different arity needs a native replay observation;
/// the current call's selected overload is never substituted for that trial.
pub enum Trial<'a> {
    Missing,
    Rejected(DigestId),
    /// A separate native run of the old call in the new environment, with
    /// targets projected back into the pinned new declaration dictionary.
    Native { targets: BTreeSet<Nat>, closed: bool, proof: DigestId },
    Observed { constraints: &'a Constraints, proof: DigestId },
}

pub trait Host {
    fn authorize(&self, comparison: &Comparison<'_>, plan: &Plan<'_>) -> bool;
    fn bind(&self, input: &Input<'_>, destination: &Entity) -> Trial<'_>;
    /// Bind the trial receipt to both package identities, the old input,
    /// target occurrence, and every target-specific expansion and substitution.
    fn verify(&self, plan: &Plan<'_>, input: &Input<'_>, destination: &Entity, trial: &Trial<'_>) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    WrongBuild,
    Mapping,
    Constraints,
    Lookup(resolve::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Failed,
    Multiple,
    Resolved,
}

#[derive(Debug)]
pub struct Outcome {
    pub status: Status,
    pub receipt: Option<DigestId>,
    pub native_targets: Option<BTreeSet<Nat>>,
    pub resolution: Option<Resolution>,
    /// Only explicitly mapped declarations with both contracts available.
    /// A change is not by itself an incompatibility.
    pub changed_contracts: BTreeMap<Nat, (DigestId, DigestId)>,
}

pub struct Replay<'a> {
    pub input: Input<'a>,
    pub original: Resolution,
    pub occurrences: Mapping,
    pub declaration: Option<Mapping>,
    pub occurrence_removed: bool,
    pub object_removed: bool,
    pub outcomes: BTreeMap<Entity, Outcome>,
}

struct Inventory<'a> {
    sites: BTreeMap<Nat, Input<'a>>,
    declarations: BTreeSet<Nat>,
    complete: bool,
}

fn inventory<'a>(env: &'a Environment<'_>, fingerprint: &str) -> Result<Inventory<'a>, Error> {
    let p = env.package;
    if p.inputs.is_empty() || p.inputs.iter().any(|(_, i)| i.workspace_fingerprint != fingerprint) {
        return Err(Error::WrongBuild);
    }
    let mut complete = p.gaps.is_empty() && p.inputs.len() == p.syntax.len();
    let mut sites = BTreeMap::new();
    let mut declarations = BTreeSet::new();
    for (file, source) in &p.syntax {
        let accepted = p.compiler.get(file).ok_or(Error::WrongBuild)?;
        let archive = accepted.archive();
        if archive.invocation.workspace_fingerprint != fingerprint
            || !p.inputs.iter().any(|(f, i)| f == file && i == &archive.invocation) {
            return Err(Error::WrongBuild);
        }
        complete &= archive.report.success && archive.gaps.is_empty()
            && accepted.uncovered().is_empty() && source.lexical.diagnostics.is_empty()
            && source.nodes.diagnostics.is_empty();
        for ((relation, args), span) in &source.lexical.facts {
            if relation != "lexical" { continue; }
            let [id, _, role] = args.as_slice() else { return Err(Error::Mapping) };
            if *role == Nat::from(0) {
                declarations.insert(id.clone());
                continue;
            }
            let call = source.nodes.calls.iter().find(|call| &call.reference == span);
            let receiver = call.and_then(|c| c.receiver.as_ref()).or_else(|| {
                source.nodes.members.iter().find(|m| &m.property == span).map(|m| &m.receiver)
            });
            let constraints = env.constraints.uses.get(id);
            let mut ty = constraints.and_then(|u| u.receiver.clone());
            if let Some(r) = receiver.filter(|_| ty.is_none()) {
                let mut observed = BTreeSet::new();
                for &index in source.receivers.get(&(r.start, r.end)).into_iter().flatten() {
                    let symbol = archive.report.symbols.get(index).ok_or(Error::Constraints)?;
                    if &symbol.span != r { return Err(Error::Constraints); }
                    observed.insert(symbol.resolved_type.clone());
                }
                if observed.len() == 1 { ty = observed.pop_first().flatten(); }
            }
            sites.insert(id.clone(), Input {
                site: Entity { file: file.clone(), id: id.clone() },
                span: span.clone(), call, receiver_span: receiver, constraints, receiver: ty,
            });
        }
    }
    if !env.contracts.keys().all(|key| declarations.contains(key)) {
        return Err(Error::Mapping);
    }
    Ok(Inventory { sites, declarations, complete })
}

fn status(result: &Resolution, closed: bool) -> Status {
    if result.applicable.len() > 1
        || result.dispatch.iter().map(|(_, _, id)| id).collect::<BTreeSet<_>>().len() > 1 {
        Status::Multiple
    } else if !closed || !result.undecided.is_empty() {
        Status::Unknown
    } else if result.applicable.is_empty() {
        Status::Failed
    } else if result.binding.is_none() || result.additional_targets_possible {
        Status::Unknown
    } else {
        Status::Resolved
    }
}

fn bind(
    host: &impl Host, plan: &Plan<'_>, input: &Input<'_>, target: &Input<'_>, new: &Inventory<'_>,
) -> Result<Outcome, Error> {
    let mut out = Outcome {
        status: Status::Unknown, receipt: None, native_targets: None,
        resolution: None, changed_contracts: BTreeMap::new(),
    };
    let trial = host.bind(input, &target.site);
    if matches!(trial, Trial::Missing) { return Ok(out); }
    if !host.verify(plan, input, &target.site, &trial) { return Err(Error::Unauthorized); }
    match trial {
        Trial::Missing => {}
        Trial::Rejected(proof) => {
            out.receipt = Some(proof);
            out.status = Status::Failed;
        }
        Trial::Native { targets, closed, proof } => {
            if !targets.is_subset(&new.declarations) { return Err(Error::Mapping); }
            out.receipt = Some(proof);
            out.status = match targets.len() {
                2.. => Status::Multiple,
                _ if !closed || !new.complete => Status::Unknown,
                0 => Status::Failed,
                _ => Status::Resolved,
            };
            out.native_targets = Some(targets);
        }
        Trial::Observed { constraints, proof } => {
            out.receipt = Some(proof);
            let Some(old) = input.constraints else { return Ok(out) };
            let usage = constraints.uses.get(&target.site.id).ok_or(Error::Constraints)?;
            if usage.arguments != old.arguments || usage.receiver != input.receiver
                || usage.feasible != old.feasible || usage.hierarchy_closed && !old.hierarchy_closed {
                return Err(Error::Constraints);
            }
            let arity = |call: Option<&Call>| call.map(|c| c.arguments.len());
            if arity(input.call) != arity(target.call)
                || input.call.is_some_and(|c| c.arguments.len() != old.arguments.len())
                || old.arguments.iter().any(Option::is_none)
                || (input.receiver_span.is_some() || target.receiver_span.is_some())
                    && input.receiver.is_none() {
                return Ok(out);
            }
            let index = Index::new(plan.new.package, constraints, |_, _| true).map_err(Error::Lookup)?;
            let result = index.lookup(&target.site.id).map_err(Error::Lookup)?;
            out.status = status(&result, new.complete && usage.scope_closed);
            out.resolution = Some(result);
        }
    }
    Ok(out)
}

fn removed(mapping: &Mapping, complete: bool) -> bool {
    complete && mapping.complete.is_some() && mapping.destinations.is_empty()
}

/// Enumerate actual old lexical uses, even when the migration manifest omits
/// them. Multiple incoming edges remain independent trials with old inputs.
pub fn replay<'a>(
    comparison: &Comparison<'_>, plan: &'a Plan<'_>, host: &impl Host,
) -> Result<BTreeMap<Nat, Replay<'a>>, Error> {
    if !host.authorize(comparison, plan) { return Err(Error::Unauthorized); }
    let old = inventory(&plan.old, &comparison.baseline.target.fingerprint)?;
    let new = inventory(&plan.new, &comparison.target.target.fingerprint)?;
    let index = Index::new(plan.old.package, plan.old.constraints, |_, _| true).map_err(Error::Lookup)?;
    Index::new(plan.new.package, plan.new.constraints, |_, _| true).map_err(Error::Lookup)?;
    if plan.occurrences.iter().any(|(id, m)| !old.sites.contains_key(id)
        || !m.destinations.keys().all(|k| new.sites.contains_key(k)))
        || plan.declarations.iter().any(|(id, m)| !old.declarations.contains(id)
            || !m.destinations.keys().all(|k| new.declarations.contains(k))) {
        return Err(Error::Mapping);
    }
    let mut report = BTreeMap::new();
    let complete = old.complete && new.complete;
    for (id, input) in old.sites {
        let original = index.lookup(&id).map_err(Error::Lookup)?;
        let occurrences = plan.occurrences.get(&id).cloned().unwrap_or_default();
        let declaration = original.binding.as_ref().and_then(|k| plan.declarations.get(k)).cloned();
        let mut outcomes = BTreeMap::new();
        for target_id in occurrences.destinations.keys() {
            let destination = &new.sites[target_id];
            let mut outcome = bind(host, plan, &input, destination, &new)?;
            if let (Some(base), Some(mapped)) = (
                original.binding.as_ref().and_then(|key| plan.old.contracts.get(key)), &declaration,
            ) {
                for key in mapped.destinations.keys() {
                    if let Some(current) = plan.new.contracts.get(key).filter(|d| *d != base) {
                        outcome.changed_contracts.insert(key.clone(), (*base, *current));
                    }
                }
            }
            outcomes.insert(destination.site.clone(), outcome);
        }
        report.insert(id, Replay {
            input, original,
            occurrence_removed: removed(&occurrences, complete),
            object_removed: declaration.as_ref().is_some_and(|m| removed(m, complete)),
            declaration, occurrences, outcomes,
        });
    }
    Ok(report)
}
