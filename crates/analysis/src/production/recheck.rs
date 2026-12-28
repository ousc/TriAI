//! A proposal can name a transformation and its operands, never its result.
//! Run after task budget reservation. Reuse of a proposal does not reuse a
//! verifier's answer: every call takes one independently supplied use site.
use super::{
    observation::{Honey, Id, Observation, Record, Status, Support},
    proposal::{Answer, Condition, Predicate, Proposal, Refusal, Slice, Span},
};
use serde::{Deserialize, Serialize};

/// Supplied by the host, never decoded from the proposal. The slice ordinals
/// refer to the original frozen input, in the order used to issue this task.
pub struct UseSite<'a> {
    pub candidate: &'a Observation,
    pub originals: &'a [Slice<'a>],
    pub premises: &'a [Support],
    /// Set by the host for semantic claims. Quotation existence and
    /// deterministic reference resolution may be independently observed.
    pub requires_decision: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultKind {
    Accepted,
    PendingDecision,
    Rejected,
    NoSolution,
    BudgetExhausted,
    Failed,
    NoMatch,
    Refused,
    Counterexample,
}

/// Archive metadata only. Decoding feedback cannot recreate a Support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    pub site: Id,
    pub result: ResultKind,
    pub detail: String,
    pub report: Option<Id>,
    pub observation: Option<Id>,
}

impl Feedback {
    pub fn counterexample(&self) -> Option<Id> {
        if self.result == ResultKind::Counterexample { self.report } else { None }
    }
}

#[derive(Debug)]
pub struct Outcome {
    feedback: Feedback,
    support: Option<Support>,
}

impl Outcome {
    pub fn feedback(&self) -> Feedback { self.feedback.clone() }
    pub fn support(&self) -> Option<&Support> { self.support.as_ref() }
}

/// These categories describe the independent verifier's method, not the
/// strength requested by the model. A trial can only establish a witness.
#[derive(Debug, Clone, Copy)]
pub enum Basis {
    Direct,
    Trial,
    Coverage,
    Bidirectional,
}

pub enum Finding {
    Recomputed { record: Box<Record>, basis: Basis },
    /// The host archives the minimal failing input and both independently
    /// computed values. The shared log receives only its digest.
    Mismatch { report: Id, expected: Vec<u8>, observed: Vec<u8> },
    Invariant { report: Id, name: &'static str },
    NoSolution { report: Id },
    ClosedNoMatch { report: Id },
    BudgetExhausted,
    CollectionFailed,
}

/// Registered host code only. Recompute from original inputs and pinned
/// rules, including applicability of the guards. Neither a proposed result
/// nor the model's expected/observed counterexample is passed to this method.
pub trait Verifier {
    fn recompute(
        &self,
        site: &UseSite<'_>,
        operator: &str,
        arguments: &[Span],
        guards: &[Condition],
    ) -> Finding;

    /// Check the actual archives, rule version, support group and coverage.
    fn verify(&self, record: &Record, premises: &[Support]) -> bool;

    /// Return only an existing applicable, non-revoked formal decision.
    /// A model refusal, model answer or a successful trial is never one.
    fn decision(&self, _site: &UseSite<'_>, _record: &Record) -> Option<Id> { None }
}

fn original<'a>(proposal: &Proposal<'_>, site: &UseSite<'a>, span: Span) -> Option<&'a [u8]> {
    let slice = site.originals.get(span.slice)?;
    let offset = |value: u64| usize::try_from(value.checked_sub(slice.start)?).ok();
    let bytes = slice.bytes.get(offset(span.start)?..offset(span.end)?)?;
    (bytes == proposal.resolve(span).ok()?).then_some(bytes)
}

fn status_report(status: &Status, basis: Basis) -> Option<Option<Id>> {
    match (status, basis) {
        (Status::Observed, Basis::Direct) => Some(None),
        (Status::UpperBound { report }, Basis::Coverage)
        | (Status::Exact { report }, Basis::Bidirectional)
        | (Status::Feasible { report } | Status::Occurred { report }, Basis::Trial) =>
            Some(Some(*report)),
        _ => None,
    }
}

pub fn check(proposal: &Proposal<'_>, site: UseSite<'_>, host: &impl Verifier) -> Outcome {
    use ResultKind::*;
    let candidate = site.candidate.record();
    let stop = |result, detail: &str, report| Outcome {
        feedback: Feedback {
            site: site.candidate.id(), result, detail: detail.into(), report, observation: None,
        },
        support: None,
    };
    let reject = |detail| stop(Rejected, detail, None);
    if candidate.producer.scene != proposal.scene() || candidate.status != Status::Candidate {
        return reject("scene or candidate mismatch");
    }
    let resolve = |span| original(proposal, &site, span);
    let (operator, arguments, guards, challenge) = match proposal.answer() {
        Answer::Refuse { reason } => {
            return match reason {
                Refusal::BudgetExhausted => stop(BudgetExhausted, "proposal budget", None),
                Refusal::MissingInput => stop(Refused, "missing input", None),
                Refusal::Ambiguous => stop(Refused, "ambiguous transformation", None),
                Refusal::Unsupported => stop(Refused, "unsupported transformation", None),
            };
        }
        Answer::Candidate { operator, arguments, conditions } => {
            for (index, guard) in conditions.iter().enumerate() {
                let (Some(left), Some(right)) = (resolve(guard.left), resolve(guard.right)) else {
                    return reject("guard outside original input");
                };
                // Predicates on slices compare the exact archived bytes. No
                // implicit casts, locale conversions or script evaluation.
                let holds = match guard.predicate {
                    Predicate::Equal => left == right,
                    Predicate::NotEqual => left != right,
                    Predicate::LessThan => left < right,
                    Predicate::LessOrEqual => left <= right,
                    Predicate::Contains => left.windows(right.len()).any(|part| part == right),
                };
                if !holds {
                    return stop(Rejected, &format!("guard {index} failed"), None);
                }
            }
            (operator, arguments, conditions.as_slice(), None)
        }
        Answer::Counterexample { operator, arguments, expected, observed } => {
            let (Some(before), Some(after)) = (resolve(*expected), resolve(*observed)) else {
                return reject("counterexample outside original input");
            };
            if before == after { return reject("identical counterexample values"); }
            (operator, arguments, &[][..], Some((before, after)))
        }
    };
    if arguments.iter().any(|span| resolve(*span).is_none()) {
        return reject("argument outside original input");
    }
    let (record, basis) = match host.recompute(&site, operator, arguments, guards) {
        Finding::BudgetExhausted => return stop(BudgetExhausted, "verification budget", None),
        Finding::CollectionFailed => return stop(Failed, "collection failed", None),
        Finding::NoSolution { report } => return stop(NoSolution, "unsatisfiable", Some(report)),
        Finding::ClosedNoMatch { report } => return stop(NoMatch, "closed search", Some(report)),
        Finding::Invariant { report, name } => return stop(Rejected, name, Some(report)),
        Finding::Mismatch { report, expected, observed } => {
            if expected == observed || challenge.is_some_and(|(a, b)|
                a != expected.as_slice() || b != observed.as_slice())
            {
                return reject("counterexample not reproduced");
            }
            return stop(Counterexample, "reproduced mismatch", Some(report));
        }
        Finding::Recomputed { record, basis } => (record, basis),
    };
    if challenge.is_some() { return reject("counterexample not reproduced"); }
    let Ok(fresh) = Observation::new(*record) else { return reject("invalid recomputation") };
    let actual = fresh.record();
    if fresh.claim() != site.candidate.claim() || actual.producer != candidate.producer {
        return reject("changed claim, use site or rule");
    }
    let Some(report) = status_report(&actual.status, basis) else {
        return reject("insufficient proof for requested conclusion");
    };
    if candidate.premises.iter().any(|id| actual.premises.binary_search(id).is_err()) {
        return reject("missing candidate premise");
    }
    if site.requires_decision
        || matches!(actual.claim.predicate.as_str(), "judgement" | "published" | "rejected")
    {
        let Some(decision) = host.decision(&site, actual) else {
            return stop(PendingDecision, "no applicable decision", report);
        };
        if !actual.positive.iter().any(|h| matches!(h, Honey::Report { archive, .. } if *archive == decision)) {
            return reject("decision absent from support");
        }
    }
    let Ok(support) = fresh.verify(site.premises, |record, premises| host.verify(record, premises)) else {
        return reject("unverified evidence or joint premises");
    };
    Outcome {
        feedback: Feedback {
            site: site.candidate.id(), result: Accepted, detail: "independently verified".into(),
            report, observation: Some(fresh.id()),
        },
        support: Some(support),
    }
}
