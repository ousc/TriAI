//! One sufficient proof per source. Honey exports the object named by the
//! source, so the report owns its frozen inputs, including indirect premises.
//! Format: u64 LE header length, canonical JSON header, then the exact bytes
//! of each material once, in digest order. No paths or external fetches.
use super::observation::{self, Honey, Id, Observation, Read, Record, Support};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Nat, ObjectId, Package, Row, Source, validate_base};

const FORMAT: &str = "triai-joint-support/1";
const MAX_HEADER: usize = 8 * 1024 * 1024;
const MAX_REPORT: usize = 128 * 1024 * 1024;
const MAX_NODES: usize = 4096;

pub type Materials<'a> = BTreeMap<Id, &'a [u8]>;

/// The host rechecks producer, rule, scope and entailment against archived
/// bytes, then checks the one authorized mapping into the base vocabulary.
/// A plugin status or a matching checksum alone cannot authorize a row.
pub trait Verifier {
    fn verify(&self, record: &Record, premises: &[Support], materials: &Materials<'_>) -> bool;
    fn projects(&self, support: &Support, row: &Row) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Limit,
    Encoding,
    Premise,
    Material,
    Binding,
    Observation(observation::Error),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    row: Row,
    root: Id,
    records: Vec<Record>,
    materials: Vec<(Id, u64)>,
}

fn source(row: &Row, bytes: &[u8]) -> Source {
    let name = format!("{FORMAT}/{:x}", Sha256::digest(bytes));
    (row.clone(), ObjectId::Name(name), Nat::from(0), Nat::from(bytes.len() as u64), FORMAT.into())
}

// Iterative post-order: a shared prerequisite is checked once. No extra
// independent observations may ride along inside this proof.
fn ordered(root: Id, observations: &[Observation]) -> Result<Vec<&Observation>, Error> {
    if observations.len() > MAX_NODES { return Err(Error::Limit); }
    let nodes: BTreeMap<_, _> = observations.iter().map(|o| (o.id(), o)).collect();
    if nodes.len() != observations.len() { return Err(Error::Premise); }
    let mut order = Vec::new();
    let mut visited = BTreeSet::new();
    let mut active = BTreeSet::new();
    let mut pending = vec![(root, false)];
    while let Some((id, finish)) = pending.pop() {
        if visited.contains(&id) { continue; }
        let node = *nodes.get(&id).ok_or(Error::Premise)?;
        if finish {
            active.remove(&id);
            visited.insert(id);
            order.push(node);
        } else {
            if !active.insert(id) { return Err(Error::Premise); }
            pending.push((id, true));
            pending.extend(node.record().premises.iter().rev().map(|&id| (id, false)));
        }
    }
    if order.len() != observations.len() { return Err(Error::Premise); }
    Ok(order)
}

fn material_ids(record: &Record) -> BTreeSet<Id> {
    let mut ids = BTreeSet::new();
    for honey in record.positive.iter().chain(&record.negative) {
        ids.insert(match honey {
            Honey::Source { object, .. } => *object,
            Honey::Generated { archive, .. } | Honey::Runtime { archive, .. }
            | Honey::Report { archive, .. } => *archive,
        });
    }
    for read in &record.reads {
        if let Read::Point { object } = read { ids.insert(*object); }
    }
    ids
}

fn check(
    row: &Row,
    order: &[&Observation],
    materials: &Materials<'_>,
    verifier: &dyn Verifier,
) -> Result<Support, Error> {
    let mut ids = vec![Nat::from(0), Nat::from(1)];
    ids.extend(row.1.iter().cloned());
    validate_base(&ids, std::slice::from_ref(row)).map_err(|_| Error::Binding)?;
    let mut verified: BTreeMap<Id, (Support, usize)> = BTreeMap::new();
    // Shared subtrees can fan out many times. Bound the accumulated cost of
    // cloning premises and carrying transitive conditions, not just wire size.
    let mut remaining = MAX_REPORT;
    let mut checked = BTreeSet::new();
    for node in order {
        let record = node.record();
        let mut local = Materials::new();
        for id in material_ids(record) {
            let bytes = *materials.get(&id).ok_or(Error::Material)?;
            if checked.insert(id) && Id::from(Sha256::digest(bytes)) != id {
                return Err(Error::Material);
            }
            local.insert(id, bytes);
        }
        for honey in &record.positive {
            if let Honey::Source { object, start, end, .. } = honey {
                let bytes = local.get(object).ok_or(Error::Material)?;
                if start >= end || *end > bytes.len() as u64 { return Err(Error::Material); }
            }
        }
        let mut premises = Vec::with_capacity(record.premises.len());
        for id in &record.premises {
            let (support, cost) = verified.get(id).ok_or(Error::Premise)?;
            remaining = remaining.checked_sub(*cost).ok_or(Error::Limit)?;
            premises.push(support.clone());
        }
        let support = node.verify(&premises, |r, p| verifier.verify(r, p, &local))
            .map_err(Error::Observation)?;
        let mut cost = node.encode().map_err(Error::Observation)?.len();
        for guard in support.conditions() {
            cost = cost.saturating_add(std::mem::size_of_val(guard))
                .saturating_add(guard.key.len()).saturating_add(guard.value.len());
        }
        remaining = remaining.checked_sub(cost).ok_or(Error::Limit)?;
        verified.insert(node.id(), (support, cost));
    }
    if checked.len() != materials.len() { return Err(Error::Material); }
    let root = order.last().ok_or(Error::Premise)?.id();
    let (support, _) = verified.remove(&root).ok_or(Error::Premise)?;
    if !verifier.projects(&support, row) { return Err(Error::Binding); }
    Ok(support)
}

/// Immutable output of a complete host check. Only the root emits a Source.
pub struct Report {
    source: Source,
    bytes: Vec<u8>,
}

impl Report {
    pub fn build(
        row: Row,
        root: Id,
        observations: &[Observation],
        materials: &Materials<'_>,
        verifier: &dyn Verifier,
    ) -> Result<Self, Error> {
        let order = ordered(root, observations)?;
        let header = Header {
            format: FORMAT.into(),
            row,
            root,
            records: order.iter().map(|o| o.record().clone()).collect(),
            materials: materials.iter().map(|(id, bytes)| (*id, bytes.len() as u64)).collect(),
        };
        let json = serde_json::to_vec(&header).map_err(|_| Error::Encoding)?;
        if json.len() > MAX_HEADER { return Err(Error::Limit); }
        let length = materials.values().try_fold(8 + json.len(), |n, data|
            n.checked_add(data.len()).filter(|&n| n <= MAX_REPORT).ok_or(Error::Limit))?;
        check(&header.row, &order, materials, verifier)?;
        let mut bytes = Vec::with_capacity(length);
        bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&json);
        for data in materials.values() { bytes.extend_from_slice(data); }
        Ok(Self { source: source(&header.row, &bytes), bytes })
    }

    pub fn source(&self) -> &Source { &self.source }
    pub fn bytes(&self) -> &[u8] { &self.bytes }

    /// Attach to an existing row of an unpublished package. Never displace a
    /// different report or overwrite different bytes under the same identity.
    pub fn attach(self, package: &mut Package) -> Result<(), Error> {
        if package.rows.binary_search(&self.source.0).is_err() { return Err(Error::Binding); }
        let mut found = false;
        for (id, data) in &package.objects {
            if id == &self.source.1 {
                if found || data != &self.bytes { return Err(Error::Material); }
                found = true;
            }
        }
        if !found {
            package.objects.push((self.source.1.clone(), self.bytes));
            package.objects.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
        if !package.sources.contains(&self.source) {
            package.sources.push(self.source);
            package.sources.sort_unstable();
        }
        Ok(())
    }
}

/// For EvidenceVerifier::source: pass the exact excerpt supplied by the
/// package validator. Replay independently; no trusted Support is decoded.
pub fn replay(src: &Source, bytes: &[u8], verifier: &dyn Verifier) -> Result<Support, Error> {
    if bytes.len() > MAX_REPORT { return Err(Error::Limit); }
    if *src != source(&src.0, bytes) { return Err(Error::Binding); }
    let (size, body) = bytes.split_first_chunk::<8>().ok_or(Error::Encoding)?;
    let length = usize::try_from(u64::from_le_bytes(*size)).map_err(|_| Error::Limit)?;
    if length > MAX_HEADER { return Err(Error::Limit); }
    let (json, mut raw) = body.split_at_checked(length).ok_or(Error::Encoding)?;
    let header: Header = serde_json::from_slice(json).map_err(|_| Error::Encoding)?;
    if header.format != FORMAT || header.row != src.0 { return Err(Error::Binding); }
    if header.records.len() > MAX_NODES { return Err(Error::Limit); }
    if serde_json::to_vec(&header).map_err(|_| Error::Encoding)? != json
        || !header.materials.windows(2).all(|w| w[0].0 < w[1].0)
    { return Err(Error::Encoding); }
    let mut materials = Materials::new();
    for (id, size) in header.materials {
        let n = usize::try_from(size).map_err(|_| Error::Limit)?;
        let (bytes, tail) = raw.split_at_checked(n).ok_or(Error::Material)?;
        materials.insert(id, bytes);
        raw = tail;
    }
    if !raw.is_empty() { return Err(Error::Material); }
    let mut observations = Vec::with_capacity(header.records.len());
    for record in header.records {
        let node = Observation::new(record.clone()).map_err(Error::Observation)?;
        if node.record() != &record { return Err(Error::Encoding); }
        observations.push(node);
    }
    let order = ordered(header.root, &observations)?;
    if !order.iter().map(|o| o.id()).eq(observations.iter().map(Observation::id)) {
        return Err(Error::Encoding);
    }
    check(&header.row, &order, &materials, verifier)
}
