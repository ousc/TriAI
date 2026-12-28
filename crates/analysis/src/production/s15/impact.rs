//! Reverse proof slices for a directed comparison. The two closures are
//! walked independently: an old edge cannot complete a new-version path.
use super::{Comparison, DigestId as Id};
use crate::production::{archive, observation::{Proposition, Status}};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use triai_core::{
    incremental::{join::{Fact, Proof}, strata::Solution},
    package::{EvidenceVerifier, Package, Source},
};

/// Stable host identities include the context and canonical dictionary values.
/// Raw Nat values, especially query and release IDs, are local to one package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Point {
    Query(Id),
    User(Id),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reader {
    Derived(Id),
    Point(Point),
}

pub struct Side<'a> {
    pub package: &'a Package,
    pub solution: &'a Solution,
    pub keys: BTreeMap<Fact, Id>,
    /// Materialized scope reads, including failed lookups and guard reads.
    /// The host checks each receipt against the frozen point/range read set.
    pub reads: BTreeMap<Id, BTreeMap<Reader, Id>>,
    pub verifier: &'a dyn EvidenceVerifier,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Archive,
    Identity,
    Proof,
    Evidence,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delta {
    Added,
    Removed,
    Refreshed,
}

#[derive(Debug)]
pub struct Node<'a> {
    pub fact: &'a Fact,
    /// Rank zero carries package sources. Other nodes carry a finite proof
    /// with strictly lower-ranked inputs, even for recursive predicates.
    pub honey: BTreeMap<&'a Source, Id>,
    pub witness: Option<&'a Proof>,
}

#[derive(Debug, Clone, Copy)]
pub enum Reason<'a> {
    Premise { proof: &'a Proof, position: usize },
    Read(Id),
}

#[derive(Debug)]
pub struct Step<'a> {
    pub input: Id,
    pub reason: Reason<'a>,
}

/// For any affected point, follow its step's input through parents to the
/// changed key. Each retained proof also names all of its joint premises.
#[derive(Debug, Default)]
pub struct Paths<'a> {
    pub parents: BTreeMap<Id, Step<'a>>,
    pub points: BTreeMap<Point, Step<'a>>,
}

#[derive(Debug)]
pub struct Impact<'a> {
    pub change: Delta,
    pub before: Paths<'a>,
    pub after: Paths<'a>,
    /// Withdrawn positive premises, not necessarily withdrawn conclusions:
    /// another independent proof may still hold.
    pub invalidated: BTreeSet<Id>,
}

#[derive(Debug, Default)]
pub struct Evidence {
    /// Independently verified contract counterexamples, by archive digest.
    pub incompatible: BTreeSet<Id>,
    /// Source records of specific observed failing events in the new run.
    pub failures: BTreeSet<Source>,
}

#[derive(Debug)]
pub struct Report<'a> {
    pub before: BTreeMap<Id, Node<'a>>,
    pub after: BTreeMap<Id, Node<'a>>,
    pub impacts: BTreeMap<Id, Impact<'a>>,
    /// Every reached pair has potential impact. Either, both or neither
    /// additional classification may have independent positive evidence.
    pub points: BTreeMap<(Id, Point), Evidence>,
}

pub trait Host: archive::Verifier {
    /// Replay the pinned solutions, key projections and read receipts. Check
    /// that the packages and their rules belong to this exact ordered pair.
    fn authorize(&self, pair: &Comparison<'_>, old: &Side<'_>, new: &Side<'_>) -> bool;
    /// Authenticate each counterexample and each failure's attribution to
    /// this point and delta. An observed invocation alone is not a failure.
    fn attribute(&self, pair: &Comparison<'_>, input: Id, point: Point, evidence: &Evidence) -> bool;
}

type Edges<'a> = BTreeMap<Id, Vec<(Reader, Reason<'a>)>>;
struct Graph<'a> {
    nodes: BTreeMap<Id, Node<'a>>,
    edges: Edges<'a>,
}

fn graph<'a>(
    side: &'a Side<'_>, release: &str, charge: &mut impl FnMut() -> bool,
) -> Result<Graph<'a>, Error> {
    let package = side.package;
    if package.release != release { return Err(Error::Archive); }
    package.verify_evidence(side.verifier).map_err(|_| Error::Archive)?;
    let s = side.solution;
    if !s.ranks.keys().eq(side.keys.keys()) { return Err(Error::Identity); }
    let mut sources = BTreeMap::new();
    let objects: BTreeMap<_, _> = package.objects.iter().map(|(k, v)| (k, v)).collect();
    let mut digests = BTreeMap::new();
    for src in &package.sources {
        if !charge() { return Err(Error::Interrupted); }
        let lo = usize::try_from(&src.2.0).map_err(|_| Error::Evidence)?;
        let hi = usize::try_from(&src.3.0).map_err(|_| Error::Evidence)?;
        let bytes = objects.get(&src.1).and_then(|v| v.get(lo..hi)).ok_or(Error::Evidence)?;
        let digest: Id = *digests.entry((&src.1, lo, hi))
            .or_insert_with(|| Sha256::digest(bytes).into());
        sources.entry(&src.0).or_insert_with(BTreeMap::new).insert(src, digest);
    }
    let mut nodes = BTreeMap::new();
    for (fact, &rank) in &s.ranks {
        if !charge() { return Err(Error::Interrupted); }
        let witness = s.witnesses.get(fact);
        let honey = if rank == 0 {
            if witness.is_some() { return Err(Error::Proof); }
            sources.get(&fact.row).ok_or(Error::Evidence)?.clone()
        } else {
            let proof = witness.ok_or(Error::Proof)?;
            if !s.supports.get(fact).is_some_and(|set| set.contains(proof))
                || proof.premises.iter().any(|p| s.ranks.get(p).is_none_or(|r| *r >= rank)) {
                return Err(Error::Proof);
            }
            BTreeMap::new()
        };
        if nodes.insert(side.keys[fact], Node { fact, honey, witness }).is_some() {
            return Err(Error::Identity);
        }
    }
    let mut edges = Edges::new();
    for (head, proofs) in &s.supports {
        let key = *side.keys.get(head).ok_or(Error::Proof)?;
        for proof in proofs {
            if proof.premises.is_empty() { return Err(Error::Proof); }
            for (position, premise) in proof.premises.iter().enumerate() {
                if !charge() { return Err(Error::Interrupted); }
                let input = *side.keys.get(premise).ok_or(Error::Proof)?;
                edges.entry(input).or_default().push((
                    Reader::Derived(key), Reason::Premise { proof, position },
                ));
            }
        }
    }
    for (&input, reads) in &side.reads {
        for (&reader, &receipt) in reads {
            if !charge() { return Err(Error::Interrupted); }
            if matches!(reader, Reader::Derived(id) if !nodes.contains_key(&id)) {
                return Err(Error::Proof);
            }
            edges.entry(input).or_default().push((reader, Reason::Read(receipt)));
        }
    }
    Ok(Graph { nodes, edges })
}

fn walk<'a>(
    start: Id, edges: &Edges<'a>, charge: &mut impl FnMut() -> bool,
) -> Result<Paths<'a>, Error> {
    let mut frontier = VecDeque::from([start]);
    let mut paths = Paths::default();
    while let Some(input) = frontier.pop_front() {
        for &(reader, reason) in edges.get(&input).into_iter().flatten() {
            if !charge() { return Err(Error::Interrupted); }
            let step = Step { input, reason };
            match reader {
                Reader::Point(point) => { paths.points.entry(point).or_insert(step); }
                Reader::Derived(id) if id != start => {
                    paths.parents.entry(id).or_insert_with(|| {
                        frontier.push_back(id);
                        step
                    });
                }
                Reader::Derived(_) => {}
            }
        }
    }
    Ok(paths)
}

/// Missing events never establish a fault. Even a signed host attribution
/// needs an independently replayable joint support for the actual run.
fn failure(
    pair: &Comparison<'_>, package: &Package, source: &Source, host: &impl Host,
) -> Result<(), Error> {
    if !package.sources.contains(source) { return Err(Error::Evidence); }
    let (_, bytes) = package.objects.iter().find(|(id, _)| id == &source.1).ok_or(Error::Evidence)?;
    let support = archive::replay(source, bytes, host).map_err(|_| Error::Evidence)?;
    let record = support.observation().record();
    if !matches!(record.status, Status::Occurred { .. })
        || !matches!(&record.claim.proposition,
            Proposition::Occurred { run, .. } if pair.target.runs.contains(run)) {
        return Err(Error::Evidence);
    }
    Ok(())
}

/// No partial report escapes on budget exhaustion, stale proof or orphaned
/// finding. Evidence refreshes are tracked separately from fact membership.
pub fn trace<'a>(
    pair: &Comparison<'_>, old: &'a Side<'_>, new: &'a Side<'_>,
    findings: BTreeMap<(Id, Point), Evidence>, host: &impl Host,
    mut charge: impl FnMut() -> bool,
) -> Result<Report<'a>, Error> {
    if !charge() { return Err(Error::Interrupted); }
    if !host.authorize(pair, old, new) { return Err(Error::Unauthorized); }
    let before = graph(old, &pair.baseline.release, &mut charge)?;
    let after = graph(new, &pair.target.release, &mut charge)?;
    let keys: BTreeSet<_> = before.nodes.keys().chain(after.nodes.keys()).copied().collect();
    let mut impacts = BTreeMap::new();
    let mut points = BTreeMap::new();
    for key in keys {
        if !charge() { return Err(Error::Interrupted); }
        let change = match (before.nodes.get(&key), after.nodes.get(&key)) {
            (Some(_), None) => Delta::Removed,
            (None, Some(_)) => Delta::Added,
            (Some(a), Some(b)) if a.honey != b.honey => Delta::Refreshed,
            _ => continue,
        };
        let left = walk(key, &before.edges, &mut charge)?;
        let right = walk(key, &after.edges, &mut charge)?;
        for &point in left.points.keys().chain(right.points.keys()) {
            points.entry((key, point)).or_default();
        }
        let invalidated = std::iter::once(&key).chain(left.parents.keys())
            .filter(|k| before.nodes.contains_key(*k) && !after.nodes.contains_key(*k))
            .copied().collect();
        impacts.insert(key, Impact { change, before: left, after: right, invalidated });
    }
    for ((key, point), evidence) in findings {
        if !charge() { return Err(Error::Interrupted); }
        let slot = points.get_mut(&(key, point)).ok_or(Error::Evidence)?;
        if !host.attribute(pair, key, point, &evidence) { return Err(Error::Evidence); }
        for source in &evidence.failures {
            if !charge() { return Err(Error::Interrupted); }
            failure(pair, new.package, source, host)?;
        }
        *slot = evidence;
    }
    Ok(Report { before: before.nodes, after: after.nodes, impacts, points })
}
