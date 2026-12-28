//! Frozen producer reads for one comparison. Keys and step identities are
//! interned by the workspace, never inferred from array positions or hashes.
use super::{Index, Inputs, Probe, Refresh, Target};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{Nat, ObjectId, Row, Source},
    plan::Plan,
};

/// Only proven, jointly required literals may prune a subscription. An
/// unmodelled condition is represented by no literals, never by false.
pub type Conditions = BTreeSet<(Nat, bool)>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Address {
    pub domain: Nat,
    pub scope: Nat,
    pub namespace: Nat,
    pub receiver: Option<Nat>,
    pub name: Vec<u8>,
    pub conditions: Conditions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Pattern {
    Exact(Vec<u8>),
    Affixes { prefix: Vec<u8>, suffix: Vec<u8> },
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Search {
    pub domain: Nat,
    pub namespace: Nat,
    /// None means an unresolved receiver. Do not exclude any receiver.
    pub receiver: Option<Nat>,
    pub pattern: Pattern,
    /// Full lookup order, including earlier misses, not just the winning scope.
    /// For mutable search paths also record a Rule read of the ordered path
    /// identity. An unknown order subscribes to the entire domain.
    pub order: Vec<Nat>,
    pub conditions: Conditions,
}

impl Search {
    pub(super) fn matches(&self, key: &Address) -> bool {
        self.domain == key.domain
            && self.namespace == key.namespace
            && (self.order.is_empty() || self.order.contains(&key.scope))
            && (self.receiver.is_none() || key.receiver.is_none() || self.receiver == key.receiver)
            && !self.conditions.iter().any(|(id, sign)| {
                key.conditions.contains(&(id.clone(), !*sign))
            })
            && match &self.pattern {
                Pattern::Any => true,
                Pattern::Exact(name) => name == &key.name,
                Pattern::Affixes { prefix, suffix } => {
                    key.name.starts_with(prefix) && key.name.ends_with(suffix)
                }
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Read {
    Point(Nat),
    Rule(Nat),
    Range { key: Nat, search: Search },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lookup {
    pub query: Nat,
    /// Ordered reads, even when every lookup returned the empty set.
    pub steps: Vec<(Nat, Read)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Attribute {
    pub address: Address,
    /// An absent key is omitted. Presence without a payload must have a
    /// distinct interned value, so insertion is observable in attributeAt.
    pub values: BTreeSet<Nat>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub snapshot: Nat,
    pub manifest: Nat,
    /// Complete projection, including concrete keys for rule versions.
    /// A rename receives a new key even if its value set is unchanged.
    pub attributes: BTreeMap<Nat, Attribute>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    InvalidIdentity,
    Incomplete,
    Encoding,
    Evaluation(EvalError),
}

impl From<EvalError> for ReadError {
    fn from(error: EvalError) -> Self {
        Self::Evaluation(error)
    }
}

/// Only base facts are emitted. The object retains the order, conditions,
/// and both candidate collections even if no rangeKey was materialized.
pub struct Comparison {
    pub object: (ObjectId, Vec<u8>),
    pub sources: Vec<Source>,
    pub affected: BTreeSet<Nat>,
}

pub struct Observation<'a> {
    pub change: &'a Nat,
    pub old: &'a Manifest,
    pub new: &'a Manifest,
    /// Complete traces of the previous producer executions. An absent
    /// producer is unknown. An explicit empty vector means no reads.
    pub reads: &'a BTreeMap<String, Vec<Lookup>>,
}

fn consistent(conditions: &Conditions) -> bool {
    conditions.iter().all(|(id, value)| !conditions.contains(&(id.clone(), !*value)))
}

fn charge(budget: &mut usize) -> Result<(), ReadError> {
    *budget = budget.checked_sub(1).ok_or(EvalError::Budget)?;
    Ok(())
}

impl Observation<'_> {
    fn facts(&self, budget: &mut usize) -> Result<BTreeSet<Row>, ReadError> {
        if self.old.snapshot == self.new.snapshot && self.old != self.new {
            return Err(ReadError::InvalidIdentity);
        }
        let mut rows = BTreeSet::new();
        let mut addresses = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (side, manifest) in [("baseline", self.old), ("proposed", self.new)] {
            rows.insert((side.into(), vec![self.change.clone(), manifest.snapshot.clone()]));
            rows.insert(("manifestAt".into(), vec![manifest.snapshot.clone(), manifest.manifest.clone()]));
            for (key, attribute) in &manifest.attributes {
                let address = &attribute.address;
                if attribute.values.is_empty() || !consistent(&address.conditions) {
                    return Err(ReadError::Incomplete);
                }
                if addresses.insert(key, address).is_some_and(|old| old != address)
                    || names.insert(address, key).is_some_and(|old| old != key)
                {
                    return Err(ReadError::InvalidIdentity);
                }
                for value in &attribute.values {
                    charge(budget)?;
                    rows.insert(("attributeAt".into(), vec![
                        manifest.snapshot.clone(), key.clone(), value.clone(),
                    ]));
                }
            }
        }

        let mut steps = BTreeMap::new();
        let mut ranges = BTreeMap::new();
        let mut concrete: BTreeSet<_> = addresses.keys().copied().collect();
        for (owner, log) in self.reads {
            if owner.trim().is_empty() {
                return Err(ReadError::InvalidIdentity);
            }
            for lookup in log {
                if lookup.steps.is_empty() {
                    return Err(ReadError::Incomplete);
                }
                for (step, read) in &lookup.steps {
                    charge(budget)?;
                    let identity = (&lookup.query, read);
                    if steps.insert(step, identity).is_some_and(|old| old != identity) {
                        return Err(ReadError::InvalidIdentity);
                    }
                    let (kind, key) = match read {
                        Read::Point(key) => (0u64, key),
                        Read::Rule(key) => (2, key),
                        Read::Range { key, search } => {
                            if !consistent(&search.conditions)
                                || ranges.insert(key, search).is_some_and(|old| old != search)
                            {
                                return Err(ReadError::InvalidIdentity);
                            }
                            (1, key)
                        }
                    };
                    if kind != 1 {
                        concrete.insert(key);
                    }
                    rows.insert(("queryStep".into(), vec![lookup.query.clone(), step.clone()]));
                    rows.insert(("probe".into(), vec![step.clone(), kind.into(), key.clone()]));
                }
            }
        }
        // addresses is the union of both manifests, including deleted keys.
        // Never use old hits or stop at the original winner.
        let mut domains = BTreeMap::new();
        for (key, address) in addresses {
            domains.entry((&address.domain, &address.namespace))
                .or_insert_with(Vec::new)
                .push((key, address));
        }
        for (range, search) in ranges {
            if concrete.contains(range) {
                return Err(ReadError::InvalidIdentity);
            }
            let Some(keys) = domains.get(&(&search.domain, &search.namespace)) else {
                continue;
            };
            for &(key, address) in keys {
                charge(budget)?;
                if search.matches(address) {
                    rows.insert(("rangeKey".into(), vec![range.clone(), key.clone()]));
                }
            }
        }
        Ok(rows)
    }

    /// Evaluates the attribute side of R52 with the shipped relation plan.
    /// Claim/polarity changes still belong to the full snapshot evaluator.
    pub fn compare(&self, producer: &str, mut budget: usize) -> Result<Comparison, ReadError> {
        if producer.trim().is_empty() {
            return Err(ReadError::InvalidIdentity);
        }
        let rows: Vec<_> = self.facts(&mut budget)?.into_iter().collect();
        let mut domain = BTreeSet::from([Nat::from(0), Nat::from(1)]);
        for (_, args) in &rows {
            domain.extend(args.iter().cloned());
        }
        let ids: Vec<_> = domain.into_iter().collect();
        let plan = Plan::embedded().map_err(|_| EvalError::InvalidRule)?;
        let ev = Evaluator::new(&plan, &ids, &rows, budget)?;
        if !ev.member("R48", &[
            self.change.clone(), self.old.snapshot.clone(), self.new.snapshot.clone(),
        ])? {
            return Err(ReadError::Incomplete);
        }
        let mut affected = BTreeSet::new();
        for query in self.reads.values().flatten().map(|l| &l.query).collect::<BTreeSet<_>>() {
            if ev.member("R52", &[self.change.clone(), query.clone()])? {
                affected.insert(query.clone());
            }
        }
        // Encode arbitrary-size numeric keys as values, not JSON object names.
        let bytes = serde_json::to_vec(&(
            self.change,
            self.reads,
            self.old.attributes.iter().collect::<Vec<_>>(),
            self.new.attributes.iter().collect::<Vec<_>>(),
            &rows,
        )).map_err(|_| ReadError::Encoding)?;
        let id = ObjectId::Name(format!("{:x}", Sha256::digest(&bytes)));
        let sources = rows.into_iter().map(|row| {
            (row, id.clone(), 0.into(), Nat::from(bytes.len() as u64), producer.into())
        }).collect();
        Ok(Comparison { object: (id, bytes), sources, affected })
    }
}

impl Index {
    /// Keep explicit legacy invalidations as well as range and point reads.
    /// Missing traces are not equivalent to a successful empty lookup.
    pub fn plan_observed(
        &self,
        target: &Target,
        requested: BTreeMap<String, Inputs>,
        changed: &BTreeSet<Probe>,
        observation: &Observation<'_>,
        producer: &str,
        budget: usize,
    ) -> Result<(Refresh<'_>, Comparison), ReadError> {
        let comparison = observation.compare(producer, budget)?;
        let mut refresh = self.plan(target, requested, changed);
        for name in refresh.requested.keys() {
            if observation.reads.get(name).is_none_or(|lookups| {
                lookups.iter().any(|l| comparison.affected.contains(&l.query))
            }) {
                refresh.dirty.insert(name.clone());
            }
        }
        Ok((refresh, comparison))
    }
}
