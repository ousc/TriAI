//! Incremental verification over a fresh, complete S06 extraction. A frame
//! number is local to this collection. Even a structurally reused answer is
//! rebound to the successor file revision and never inherits exact status.
use super::{Collection, Gap, Span, Transition, verify::{self, Checkpoint, Error, Summary}};
use crate::production::observation::Id;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

/// The host resolves all reads against the new frozen input, including
/// negative lookups. A digest denotes the whole domain, not just matches.
/// Use a stable empty-domain digest where an operation has no such read.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct Reads {
    pub aliases: Id,
    pub read_keys: Id,
    pub write_keys: Id,
    pub comparator: Id,
    pub captures: Id,
    pub locks: Id,
    pub iteration: Id,
    pub cancellation: Id,
    pub requires: BTreeSet<Id>,
}

/// Current, independently authorized facts and alternative AND-groups.
/// No previous derived membership is ever admitted as a seed.
pub struct Supports {
    pub anchors: BTreeSet<Id>,
    pub groups: BTreeMap<Id, Vec<BTreeSet<Id>>>,
}

impl Supports {
    fn grounded(&self) -> BTreeSet<Id> {
        let mut waiting: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        let mut groups = Vec::new();
        for (&claim, alternatives) in &self.groups {
            for premises in alternatives {
                // Unconditional evidence must be supplied as an anchor.
                if premises.is_empty() { continue; }
                for premise in premises {
                    waiting.entry(*premise).or_default().push(groups.len());
                }
                groups.push((claim, premises.len()));
            }
        }
        let mut known = self.anchors.clone();
        let mut work: VecDeque<_> = known.iter().copied().collect();
        while let Some(id) = work.pop_front() {
            for &i in waiting.get(&id).into_iter().flatten() {
                let (claim, missing) = &mut groups[i];
                *missing -= 1;
                if *missing == 0 && known.insert(*claim) { work.push_back(*claim); }
            }
        }
        known
    }
}

#[derive(Default, Debug)]
pub struct Changes {
    /// Transition positions in the new collection, before propagation.
    pub dirty: BTreeSet<usize>,
    pub replayed: BTreeSet<usize>,
    /// Prior frame IDs whose summaries must be withdrawn or replaced.
    pub withdrawn: BTreeSet<usize>,
}

pub struct Index<'a> {
    source: &'a Collection,
    rule: Id,
    reads: Vec<Reads>,
    blocked: Vec<bool>,
    checkpoints: BTreeMap<usize, Arc<Checkpoint>>,
    frames: Vec<Result<Summary, Error>>,
}

impl<'a> Index<'a> {
    pub fn build(
        source: &'a Collection, rule: Id, supports: &Supports,
        resolve: impl FnMut(usize, &Transition) -> Reads,
    ) -> Result<Self, Error> {
        Self::evaluate(None, source, rule, supports, resolve).map(|(index, _)| index)
    }

    pub fn refresh<'b>(
        &self, source: &'b Collection, rule: Id, supports: &Supports,
        resolve: impl FnMut(usize, &Transition) -> Reads,
    ) -> Result<(Index<'b>, Changes), Error> {
        Index::evaluate(Some(self), source, rule, supports, resolve)
    }

    pub fn frames(&self) -> &[Result<Summary, Error>] { &self.frames }
    pub(super) fn extraction(&self) -> &Collection { self.source }
    pub fn dependencies(&self) -> (Id, &[Reads]) { (self.rule, &self.reads) }
    pub(super) fn blocked(&self, i: usize) -> bool { self.blocked[i] }
    pub fn unresolved(&self) -> &[(Span, Gap)] { &self.source.unresolved }

    fn evaluate(
        old: Option<&Index<'_>>, source: &'a Collection, rule: Id, supports: &Supports,
        mut resolve: impl FnMut(usize, &Transition) -> Reads,
    ) -> Result<(Self, Changes), Error> {
        let mut delta = Changes::default();
        let prior = old.filter(|o| o.rule == rule && o.source.version.file == source.version.file);
        let known = supports.grounded();
        let mut reads = Vec::new();
        let mut blocked = Vec::new();
        let mut valid = Vec::new();
        // The predecessor chain contains guards and object generations.
        // Never use numeric adjacency to propagate across sibling branches.
        for (i, entry) in source.transitions.iter().enumerate() {
            if entry.previous.is_some_and(|p| p >= i) { return Err(Error::InvalidJournal); }
            let deps = resolve(i, entry);
            let open = !deps.requires.is_subset(&known) || entry.previous.is_some_and(|p| blocked[p]);
            let same = prior.is_some_and(|p| p.source.transitions.get(i) == Some(entry)
                && p.reads[i] == deps && p.blocked[i] == open);
            if !same { delta.dirty.insert(i); }
            valid.push(same && entry.previous.is_none_or(|p| valid[p]));
            blocked.push(open);
            reads.push(deps);
        }
        let mut checkpoints = BTreeMap::new();
        if let Some(p) = prior {
            for (&i, seed) in &p.checkpoints {
                if valid.get(i) == Some(&true) { checkpoints.insert(i, Arc::clone(seed)); }
            }
        }
        let mut frames = Vec::new();
        // Bound the aggregate retained histories as well as each replay.
        // Never publish a partial snapshot if this limit is exceeded.
        let mut budget = 1_000_000usize;
        for (frame, seq) in source.sequences.iter().enumerate() {
            if let Some(i) = seq.last && i >= blocked.len() { return Err(Error::InvalidJournal); }
            let mut cursor = seq.last;
            while let Some(i) = cursor {
                budget = budget.checked_sub(1).ok_or(Error::Limit)?;
                cursor = source.transitions[i].previous;
            }
            let cached = prior.filter(|p| seq.last.is_some_and(|i| valid[i])
                && p.source.sequences.get(frame) == Some(seq)
                && seq.calls.iter().all(|c| p.source.links.get(c.link) == source.links.get(c.link)));
            if let Some(p) = cached {
                let mut answer = p.frames[frame].clone();
                if let Ok(summary) = &mut answer {
                    summary.revision.clone_from(&source.version.revision);
                }
                frames.push(answer);
                continue;
            }
            delta.replayed.insert(frame);
            if seq.last.is_some_and(|i| blocked[i]) {
                frames.push(Err(Error::Open));
                continue;
            }
            match verify::resume(source, frame, &checkpoints) {
                Ok((summary, state)) => {
                    let last = seq.last.ok_or(Error::InvalidJournal)?;
                    checkpoints.insert(last, Arc::new(state));
                    // Eviction may lengthen replay, never change its result.
                    if checkpoints.len() > 16 { checkpoints.pop_first(); }
                    frames.push(Ok(summary));
                }
                Err(e) => frames.push(Err(e)),
            }
        }
        if let Some(old) = old {
            delta.withdrawn.extend((0..old.frames.len()).filter(|i|
                *i >= frames.len() || delta.replayed.contains(i)));
        }
        Ok((Self { source, rule, reads, blocked, checkpoints, frames }, delta))
    }
}
