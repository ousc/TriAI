//! Cross-plugin records, not public relation rows. One record is one joint
//! support. Alternatives for a claim keep distinct IDs and provenance.
//! Deserializing even an ostensibly verified record never grants authority.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub type Id = [u8; 32];
const FORMAT: &str = "triai-observation/1";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Producer {
    pub scene: String,
    pub version: String,
    pub rule: String,
    pub rule_version: String,
}

/// The proposition kind participates in identity. The same predicate and
/// arguments may occur in both a satisfiability proof and a runtime trace.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Proposition {
    Observation,
    UpperBound { domain: Id },
    Feasible,
    Occurred { run: String, event: String },
    Exact { domain: Id, exits: Id },
}

/// A conjunction of bindings to canonical condition keys. Nontrivial
/// expressions use frozen predicate IDs; satisfiability is checked by the host.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub input: Id,
    pub proposition: Proposition,
    pub predicate: String,
    pub target: String,
    pub context: String,
    /// Positional values, including repeated arguments, are never sorted.
    pub arguments: Vec<String>,
    pub conditions: Vec<Condition>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Honey {
    Source { revision: String, object: Id, start: u64, end: u64 },
    Generated { archive: Id, scope: String },
    Runtime { archive: Id, scope: String, run: String, event: String },
    Report { archive: Id, scope: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Read {
    Point { object: Id },
    // The scope keys retain their own search order and guard even on a miss.
    Range {
        namespace: String,
        receiver: String,
        pattern: String,
        search: Vec<String>,
        conditions: Vec<Condition>,
        hits: u64,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Status {
    Observed,
    Candidate,
    UpperBound { report: Id },
    Feasible { report: Id },
    Occurred { report: Id },
    Exact { report: Id },
    Conflict,
    Unknown { reason: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub producer: Producer,
    pub claim: Claim,
    pub status: Status,
    /// Every referenced support is necessary. A second sufficient group
    /// is encoded as another Record with the same claim.
    pub premises: Vec<Id>,
    pub missing: Vec<String>,
    pub reads: Vec<Read>,
    pub positive: Vec<Honey>,
    pub negative: Vec<Honey>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Encoding,
    Identity,
    Condition,
    Evidence,
    Status,
    Unresolved,
    Premise,
    Rejected,
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

fn normalize<T: Ord>(items: &mut Vec<T>) {
    items.sort_unstable();
    items.dedup();
}

fn conditions(items: &mut Vec<Condition>) -> Result<(), Error> {
    normalize(items);
    if items.iter().any(|c| !valid(&c.key) || !valid(&c.value))
        || items.windows(2).any(|p| p[0].key == p[1].key)
    {
        return Err(Error::Condition);
    }
    Ok(())
}

impl Honey {
    fn valid(&self) -> bool {
        match self {
            Self::Source { revision, start, end, .. } => valid(revision) && start < end,
            Self::Generated { scope, .. } | Self::Report { scope, .. } => valid(scope),
            Self::Runtime { scope, run, event, .. } => valid(scope) && valid(run) && valid(event),
        }
    }
}

impl Record {
    fn validate(&mut self) -> Result<(), Error> {
        let producer = &self.producer;
        let claim = &mut self.claim;
        if [&producer.scene, &producer.version, &producer.rule, &producer.rule_version,
            &claim.predicate, &claim.target, &claim.context].iter().any(|s| !valid(s))
            || claim.arguments.iter().any(|s| !valid(s))
            || self.missing.iter().any(|s| !valid(s))
        {
            return Err(Error::Identity);
        }
        if let Proposition::Occurred { run, event } = &claim.proposition {
            if !valid(run) || !valid(event) { return Err(Error::Identity); }
        }
        conditions(&mut claim.conditions)?;
        for read in &mut self.reads {
            if let Read::Range { namespace, receiver, pattern, search, conditions: guard, .. } = read {
                if !valid(namespace) || !valid(receiver) || !valid(pattern)
                    || search.iter().any(|s| !valid(s))
                {
                    return Err(Error::Identity);
                }
                conditions(guard)?;
            }
        }
        normalize(&mut self.reads);
        normalize(&mut self.premises);
        normalize(&mut self.missing);
        normalize(&mut self.positive);
        normalize(&mut self.negative);
        if self.positive.iter().chain(&self.negative).any(|h| !h.valid())
            || self.positive.iter().any(|h| self.negative.binary_search(h).is_ok())
        {
            return Err(Error::Evidence);
        }
        match &self.status {
            Status::Candidate => return Ok(()),
            Status::Unknown { reason } if valid(reason) => return Ok(()),
            Status::Conflict if !self.positive.is_empty() && !self.negative.is_empty() => return Ok(()),
            _ => {}
        }
        if self.positive.is_empty() || self.reads.is_empty() || !self.missing.is_empty()
            || !self.negative.is_empty()
        {
            return Err(Error::Evidence);
        }
        let report = match (&self.status, &claim.proposition) {
            (Status::Observed, Proposition::Observation) => return Ok(()),
            (Status::UpperBound { report }, Proposition::UpperBound { .. })
            | (Status::Feasible { report }, Proposition::Feasible)
            | (Status::Exact { report }, Proposition::Exact { .. }) => report,
            (Status::Occurred { report }, Proposition::Occurred { run, event }) => {
                if !self.positive.iter().any(|h| matches!(h,
                    Honey::Runtime { run: r, event: e, .. } if r == run && e == event))
                {
                    return Err(Error::Evidence);
                }
                report
            }
            _ => return Err(Error::Status),
        };
        if !self.positive.iter().any(|h| matches!(h, Honey::Report { archive, .. } if archive == report)) {
            return Err(Error::Evidence);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation {
    record: Record,
    id: Id,
}

/// Host-checked support for internal use. Never deserializable as trusted.
#[derive(Clone, Debug)]
pub struct Support {
    observation: Observation,
    conditions: Vec<Condition>,
}

impl Support {
    pub fn observation(&self) -> &Observation { &self.observation }
    /// Includes guards inherited through indirect prerequisites.
    pub fn conditions(&self) -> &[Condition] { &self.conditions }
}

impl Observation {
    pub fn new(mut record: Record) -> Result<Self, Error> {
        record.validate()?;
        let bytes = serde_json::to_vec(&(FORMAT, &record)).map_err(|_| Error::Encoding)?;
        Ok(Self { record, id: Sha256::digest(bytes).into() })
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (format, record): (String, Record) =
            serde_json::from_slice(bytes).map_err(|_| Error::Encoding)?;
        if format != FORMAT { return Err(Error::Encoding); }
        Self::new(record)
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        serde_json::to_vec(&(FORMAT, &self.record)).map_err(|_| Error::Encoding)
    }

    pub fn id(&self) -> Id { self.id }
    pub fn record(&self) -> &Record { &self.record }
    pub fn claim(&self) -> &Claim { &self.record.claim }

    /// The trusted host must check active producer versions, archived bytes,
    /// report scope and the entire joint entailment, including path guards.
    /// No status provided by a plugin is by itself an assertion of truth.
    pub fn verify(
        &self,
        premises: &[Support],
        host: impl FnOnce(&Record, &[Support]) -> bool,
    ) -> Result<Support, Error> {
        if matches!(self.record.status, Status::Candidate | Status::Conflict | Status::Unknown { .. }) {
            return Err(Error::Unresolved);
        }
        let mut ids: Vec<_> = premises.iter().map(|s| s.observation.id).collect();
        ids.sort_unstable();
        if ids != self.record.premises { return Err(Error::Premise); }
        let mut guards = self.claim().conditions.clone();
        for premise in premises {
            if premise.observation.claim().input != self.claim().input {
                return Err(Error::Premise);
            }
            guards.extend_from_slice(premise.conditions());
        }
        conditions(&mut guards)?;
        if !host(&self.record, premises) { return Err(Error::Rejected); }
        Ok(Support { observation: self.clone(), conditions: guards })
    }
}
