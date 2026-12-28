//! Admission of joint reports for one frozen production input. The host,
//! not the submitted report, defines projection semantics and closed scopes.
use super::{
    archive::{self, Materials, Verifier},
    observation::{Claim, Condition, Id, Observation, Proposition, Record, Status, Support},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{
    self, Approval, EvidenceVerifier, History, Package, Row, Source,
};

/// These are different claims, not successively stronger confidence levels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Purpose {
    Observation,
    Possible,
    Feasible,
    Occurred,
    Exact,
    Unique,
    Absent,
    Count,
    Optimum,
    Complete,
}

impl Purpose {
    fn allows(self, kind: &Proposition) -> bool {
        match self {
            Self::Observation => matches!(kind, Proposition::Observation),
            Self::Possible => matches!(kind, Proposition::UpperBound { .. }),
            Self::Feasible => matches!(kind, Proposition::Feasible),
            Self::Occurred => matches!(kind, Proposition::Occurred { .. }),
            Self::Exact => matches!(kind, Proposition::Exact { .. }),
            Self::Unique | Self::Absent | Self::Count | Self::Optimum | Self::Complete => {
                matches!(kind, Proposition::Observation | Proposition::Exact { .. })
            }
        }
    }

    fn needs_closure(self) -> bool {
        matches!(self, Self::Exact | Self::Unique | Self::Absent | Self::Count
            | Self::Optimum | Self::Complete)
    }
}

/// Host inventory for a single decision scope, including competing answers,
/// counterevidence and unresolved candidates. Never filter it by the result
/// of the decision being checked. For single-valued decisions, include only
/// competing results and their alternative supports; each premise has its
/// own scope. Withdrawn proofs are not active entries.
pub struct Scope {
    pub closed: bool,
    pub observations: Vec<Observation>,
}

/// Independently enumerated successor relation and exits of the declared
/// finite expansion. An exit has an empty successor set, not a missing row.
pub struct Expansion {
    pub states: BTreeMap<Id, BTreeSet<Id>>,
    pub exits: BTreeSet<Id>,
}

/// Frozen bytes referenced by Status::Exact.report. State and successor IDs
/// are in strictly increasing order so duplicate and conflicting ranks fail.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub domain: Id,
    pub exits: Id,
    pub steps: Vec<(Id, u64, Vec<Id>)>,
}

impl Witness {
    fn covers(&self, expected: &Expansion) -> bool {
        if self.steps.is_empty() || self.steps.len() != expected.states.len()
            || !self.steps.iter().map(|step| &step.0).eq(expected.states.keys())
            || !self.steps.iter().filter(|step| step.2.is_empty())
                .map(|step| &step.0).eq(expected.exits.iter())
        {
            return false;
        }
        for ((_, rank, edges), required) in self.steps.iter().zip(expected.states.values()) {
            if !edges.iter().eq(required.iter()) { return false; }
            for child in edges {
                let Ok(i) = self.steps.binary_search_by_key(child, |step| step.0) else {
                    return false;
                };
                if self.steps[i].1 >= *rank { return false; }
            }
        }
        true
    }
}

/// Independent, release-specific policy. Resolve the complete claim from
/// typed dictionary keys and the trusted producer contract, never by guessing
/// a matching predicate name. An internal summary without a map returns None.
/// The inherited Verifier checks the actual rule and material semantics.
pub trait Authority: Verifier + Send + Sync {
    fn mapping(&self, package: &Package, row: &Row) -> Option<(Claim, Purpose)>;
    fn purpose(&self, claim: &Claim) -> Option<Purpose>;
    fn scope(&self, claim: &Claim) -> Option<&Scope>;
    fn expansion(&self, claim: &Claim) -> Option<&Expansion>;

    /// A joint proof cannot stand in for the authorized human decision.
    fn approval(&self, _package: &Package, _entry: &Approval, _input: &[u8],
        _response: &[u8], _decision: &[u8]) -> bool { false }
}

/// Canonical conditions are conjunctions. Only a known contradictory binding
/// establishes disjointness; absent information cannot remove a conflict.
fn disjoint(a: &[Condition], b: &[Condition]) -> bool {
    a.iter().any(|term| b.binary_search_by(|other| other.key.cmp(&term.key))
        .is_ok_and(|index| b[index].value != term.value))
}

pub struct Admission<'a> {
    pub input: Id,
    pub authority: &'a dyn Authority,
}

impl Admission<'_> {
    /// The ordinary package gate checks allocation history, source ranges,
    /// content identity, approvals and System.valid without advancing Head.
    pub fn preview(&self, history: &History, bytes: &[u8]) -> Result<Package, package::Error> {
        history.preview(bytes, Some(self))
    }

    fn exact(&self, record: &Record, materials: &Materials<'_>) -> bool {
        let (Proposition::Exact { domain, exits }, Status::Exact { report }) =
            (&record.claim.proposition, &record.status) else { return false };
        let Some(bytes) = materials.get(report) else { return false };
        let Some(expected) = self.authority.expansion(&record.claim) else { return false };
        let Ok(witness) = serde_json::from_slice::<Witness>(bytes) else { return false };
        witness.domain == *domain && witness.exits == *exits && witness.covers(expected)
    }
}

impl Verifier for Admission<'_> {
    fn verify(&self, record: &Record, premises: &[Support], materials: &Materials<'_>) -> bool {
        let claim = &record.claim;
        if claim.input != self.input { return false; }
        let Some(purpose) = self.authority.purpose(claim) else { return false };
        let Some(scope) = self.authority.scope(claim) else { return false };
        if !purpose.allows(&claim.proposition)
            || !scope.observations.iter().any(|obs| obs.record() == record)
        { return false; }
        if purpose.needs_closure() || matches!(claim.proposition, Proposition::Exact { .. }) {
            if !scope.closed { return false; }
            for other in &scope.observations {
                let r = other.record();
                if r.claim.input != self.input { return false; }
                if disjoint(&claim.conditions, &r.claim.conditions)
                    || premises.iter().any(|s| disjoint(s.conditions(), &r.claim.conditions))
                { continue; }
                if matches!(purpose, Purpose::Unique | Purpose::Absent | Purpose::Count | Purpose::Optimum)
                    && &r.claim != claim
                { return false; }
                if matches!(r.status, Status::Conflict | Status::Unknown { .. } | Status::Candidate)
                    || !r.missing.is_empty() || !r.negative.is_empty()
                { return false; }
            }
        }
        if matches!(claim.proposition, Proposition::Exact { .. }) && !self.exact(record, materials) {
            return false;
        }
        self.authority.verify(record, premises, materials)
    }

    fn projects(&self, support: &Support, row: &Row) -> bool {
        self.authority.projects(support, row)
    }
}

impl EvidenceVerifier for Admission<'_> {
    fn source(&self, package: &Package, src: &Source, excerpt: &[u8]) -> bool {
        let Some((expected, required)) = self.authority.mapping(package, &src.0) else {
            return false;
        };
        if expected.input != self.input || self.authority.purpose(&expected) != Some(required)
            || !required.allows(&expected.proposition)
        { return false; }
        // Bind to the whole archived object, not a valid prefix of a different
        // object. Every alternative goes through a separate full proof replay.
        if !package.objects.iter().any(|(id, data)| id == &src.1 && data.as_slice() == excerpt) {
            return false;
        }
        archive::replay(src, excerpt, self)
            .is_ok_and(|root| root.observation().claim() == &expected)
    }

    fn approval(&self, package: &Package, entry: &Approval, input: &[u8],
        response: &[u8], decision: &[u8]) -> bool {
        self.authority.approval(package, entry, input, response, decision)
    }
}
