//! Maintain a document's review queue across authenticated releases. Refresh
//! the deterministic index before diffing it: an old miss cannot enumerate a
//! newly introduced declaration. Only affected anchors need a new reading.
use super::{
    Block, Honey, Id, Markdown, Reference, decisions::Comparison,
    terms::{Applies, Domain, Failure, Target}, verify::{self, Audit},
};
use crate::documents::verifier::Reviewed;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    interpreter::Evaluator,
    package::{EvidenceVerifier, Nat, Package},
    plan::Plan,
};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Dependency {
    Anchor(Id),
    Original(Block, Id),
    Document(Nat),
    Destination(String),
    Lookup(Domain),
    Target(Target),
    Decision(Nat),
    Assumption(Nat),
    Claim(Nat),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Conflict {
    OppositeClauses,
    DisputedReason(Nat, Nat, Nat),
    ContraryObservation(Nat),
    ContraryStatement(Nat),
    InvalidAssumption(Nat, Nat),
    DisputedAssumption(Nat, Nat),
}

#[derive(Default, PartialEq, Eq)]
struct Meaning {
    context: Vec<(Block, Id)>,
    links: Vec<(String, BTreeSet<Domain>, BTreeSet<Target>, Option<Target>)>,
    spellings: BTreeSet<Vec<Nat>>,
    assumptions: BTreeMap<(Nat, Nat), u64>,
    reasons: BTreeSet<(Nat, Nat, Nat, Nat, Nat, bool, bool)>,
    reviews: BTreeSet<(Nat, Nat, Nat, bool)>,
    observations: BTreeSet<(Nat, Nat, Nat, bool, Option<bool>)>,
    conflicts: BTreeSet<Conflict>,
}

pub struct State {
    key: String,
    audit: Audit,
    sources: BTreeMap<Id, Honey>,
    originals: BTreeMap<(Block, Id), Vec<Id>>,
    subscriptions: BTreeMap<Dependency, BTreeSet<Id>>,
    meanings: BTreeMap<Id, Meaning>,
}

impl State {
    pub fn audit(&self) -> &Audit { &self.audit }
    pub fn subscriptions(&self) -> &BTreeMap<Dependency, BTreeSet<Id>> { &self.subscriptions }
    pub fn conflicts(&self) -> impl Iterator<Item = (Id, &BTreeSet<Conflict>)> {
        self.meanings.iter().filter(|(_, m)| !m.conflicts.is_empty())
            .map(|(id, m)| (*id, &m.conflicts))
    }
}

pub struct Refresh {
    pub current: State,
    /// Source correspondence only. Never copy a verdict along this mapping.
    pub relocated: BTreeMap<Id, (Id, Honey)>,
    pub retired: BTreeSet<Id>,
    pub affected: BTreeSet<Id>,
    pub pending: BTreeSet<Id>,
}

pub fn capture<V: EvidenceVerifier>(
    md: &Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>, trusted: &Reviewed<V>,
) -> Result<State, Failure> {
    let audit = verify::audit(md, base, snap, budget, fields, trusted)?;
    let index = &audit.index;
    let report = &index.document;
    let owners = verify::anchors(md, base, &report.document)?;
    let mut subscriptions = BTreeMap::<Dependency, BTreeSet<Id>>::new();
    let mut watch = |key, owner| { subscriptions.entry(key).or_default().insert(owner); };
    let mut originals = BTreeMap::<_, Vec<Id>>::new();
    let mut sources = BTreeMap::new();
    let mut meanings = BTreeMap::new();
    let mut fingerprints = BTreeMap::new();
    let mut preceding = BTreeMap::new();
    let mut changes = BTreeMap::<Target, BTreeSet<Id>>::new();
    for anchor in md.anchors() {
        let owner = anchor.id;
        let digest: Id = Sha256::digest(md.quote(owner).ok_or(Failure::Source)?).into();
        let fingerprint = (anchor.block, digest);
        fingerprints.insert(owner, fingerprint);
        originals.entry(fingerprint).or_default().push(owner);
        sources.insert(owner, anchor.honey.clone());
        watch(Dependency::Anchor(owner), owner);
        watch(Dependency::Original(anchor.block, digest), owner);
        watch(Dependency::Document(report.document.clone()), owner);
        let mut meaning = Meaning::default();
        // Relative semantic context survives pure offset shifts. Different
        // heading ancestry or antecedents invalidate even identical text.
        let mut section = anchor.section;
        while let Some(id) = section {
            meaning.context.push(*fingerprints.get(&id).ok_or(Failure::Source)?);
            watch(Dependency::Anchor(id), owner);
            section = md.anchors[&id].section;
        }
        if let Some(id) = anchor.parent {
            meaning.context.push(*fingerprints.get(&id).ok_or(Failure::Source)?);
            watch(Dependency::Anchor(id), owner);
        }
        if let Some(previous) = preceding.insert((anchor.parent, anchor.section), owner)
            && anchor.block == Block::Paragraph && md.anchors[&previous].block == Block::Paragraph
        {
            meaning.context.push(fingerprints[&previous]);
            watch(Dependency::Anchor(previous), owner);
        }
        meanings.insert(owner, meaning);
    }
    for lookup in &report.lookups {
        let owner = lookup.owner;
        let m = meanings.get_mut(&owner).ok_or(Failure::Source)?;
        watch(Dependency::Destination(lookup.destination.clone()), owner);
        let mut domains = BTreeSet::new();
        for domain in &lookup.domains {
            watch(Dependency::Lookup(domain.clone()), owner);
            // The current document and section have content-based keys above.
            if !matches!(domain, Domain::Document { .. }) { domains.insert(domain.clone()); }
        }
        for target in &lookup.candidates {
            watch(Dependency::Target(target.clone()), owner);
            if let Target::Section(fragment) = target
                && let Some(&heading) = owners.get(fragment)
            {
                watch(Dependency::Anchor(heading), owner);
            }
            if lookup.resolved.as_ref() == Some(target)
                && let Some(title) = lookup.section.and_then(|id| md.anchors[&id].title.as_deref())
                && matches!(title.trim().to_ascii_lowercase().as_str(),
                    "变更说明" | "变更记录" | "changelog" | "changes")
            {
                changes.entry(target.clone()).or_default().insert(owner);
            }
            if let Target::Declaration(decl) = target {
                for (table, row) in &base.rows {
                    if table == "spelling" && row.first() == Some(decl) {
                        m.spellings.insert(row.clone());
                    }
                }
            }
        }
        m.links.push((lookup.destination.clone(), domains, lookup.candidates.clone(),
            lookup.resolved.clone()));
    }
    for lookup in &report.lookups {
        if let Some(notes) = lookup.resolved.as_ref().and_then(|target| changes.get(target)) {
            for &id in notes {
                if id != lookup.owner {
                    watch(Dependency::Anchor(id), lookup.owner);
                    meanings.get_mut(&lookup.owner).ok_or(Failure::Source)?
                        .context.push(fingerprints[&id]);
                }
            }
        }
    }
    for group in &report.conflicts {
        for &i in group.requirements.iter().chain(&group.prohibitions) {
            let owner = report.lookups[report.clauses[i].subject].owner;
            meanings.get_mut(&owner).ok_or(Failure::Source)?.conflicts.insert(Conflict::OppositeClauses);
        }
    }
    for c in &audit.classifications {
        let m = meanings.get_mut(&c.owner).ok_or(Failure::Source)?;
        let claim = &c.review.claim;
        watch(Dependency::Claim(claim.clone()), c.owner);
        m.reviews.insert((c.review.item.clone(), c.label.clone(), claim.clone(), c.rejected));
        if !c.rejected && c.contradicted {
            m.conflicts.insert(Conflict::ContraryStatement(claim.clone()));
        }
    }
    for b in &index.behavior {
        let fragment = b.quote.0.1.get(1).ok_or(Failure::Source)?;
        let owner = *owners.get(fragment).ok_or(Failure::Source)?;
        watch(Dependency::Claim(b.claim.clone()), owner);
        let m = meanings.get_mut(&owner).ok_or(Failure::Source)?;
        let consistent = match b.comparison {
            Comparison::Incomparable => None,
            Comparison::Consistent => Some(true),
            Comparison::Conflict => {
                m.conflicts.insert(Conflict::ContraryObservation(b.claim.clone()));
                Some(false)
            }
        };
        m.observations.insert((b.claim.clone(), b.object.clone(), b.effect.clone(), b.positive, consistent));
    }
    let plan = Plan::embedded().map_err(|_| Failure::Source)?;
    let eval = Evaluator::new(&plan, &base.ids, &base.rows, budget)?;
    for r in &index.reasons {
        let owner = *owners.get(&r.fragment).ok_or(Failure::Source)?;
        let m = meanings.get_mut(&owner).ok_or(Failure::Source)?;
        watch(Dependency::Decision(r.decision.clone()), owner);
        m.reasons.insert((r.decision.clone(), r.object.clone(), r.choice.clone(), r.reason.clone(),
            r.evidence.clone(), r.positive, r.published));
        if r.disputed {
            m.conflicts.insert(Conflict::DisputedReason(
                r.decision.clone(), r.choice.clone(), r.reason.clone()));
        }
        for assumption in &index.decisions[&r.decision].assumptions {
            watch(Dependency::Assumption(assumption.clone()), owner);
            let mut state = None;
            for n in 0..=3u64 {
                if eval.member("R46", &[snap.clone(), assumption.clone(), n.into()])? {
                    state = Some(n);
                    break;
                }
            }
            let state = state.ok_or(Failure::Source)?;
            m.assumptions.insert((r.decision.clone(), assumption.clone()), state);
            if r.published && state == 2 && eval.member("R74", &[snap.clone(), r.fragment.clone(),
                r.decision.clone(), r.object.clone()])?
            {
                m.conflicts.insert(Conflict::InvalidAssumption(r.decision.clone(), assumption.clone()));
            } else if r.published && state == 3 {
                m.conflicts.insert(Conflict::DisputedAssumption(r.decision.clone(), assumption.clone()));
            }
        }
    }
    Ok(State { key: md.source.key.clone(), audit, sources, originals, subscriptions, meanings })
}

/// Stage all recalculated results before handing the new state to the host.
/// Missing links and duplicate snippets require review, not a conflict label.
pub fn refresh<V: EvidenceVerifier>(
    old: &State, md: &Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>, trusted: &Reviewed<V>,
) -> Result<Refresh, Failure> {
    let prior = &old.audit.index.document;
    if old.key != md.source.key || prior.target != md.source.target
        || base.parent.as_ref() != Some(&prior.release)
    { return Err(Failure::Source); }
    let current = capture(md, base, snap, budget, fields, trusted)?;
    let now = &current.audit.index.document;
    let replaced = |r: &super::terms::Report| r.replacements.iter()
        .any(|s| s.0.1.last() == Some(&r.document));
    let applicability = prior.applies != now.applies || replaced(prior) != replaced(now)
        || prior.replacements != now.replacements;
    let mut retired: BTreeSet<_> = old.sources.keys().copied().collect();
    let mut affected: BTreeSet<_> = current.sources.keys().copied().collect();
    let mut relocated = BTreeMap::new();
    for (key, ids) in &current.originals {
        let Some(previous) = old.originals.get(key) else { continue };
        // Never break ties by nearest line number or current traversal order.
        let ([before], [after]) = (previous.as_slice(), ids.as_slice()) else { continue };
        retired.remove(before);
        relocated.insert(*before, (*after, current.sources[after].clone()));
        if !applicability && old.meanings[before] == current.meanings[after] {
            affected.remove(after);
        }
    }
    // The preceding paragraph can keep its bytes while acquiring a different
    // referent. Follow the context subscriptions even through cycles.
    let mut queue: Vec<_> = affected.iter().copied().collect();
    while let Some(id) = queue.pop() {
        if let Some(readers) = current.subscriptions.get(&Dependency::Anchor(id)) {
            for &reader in readers {
                if affected.insert(reader) { queue.push(reader); }
            }
        }
    }
    let pending = affected.iter().copied().filter(|id| {
        now.applies != Applies::Excluded && !replaced(now)
            && current.meanings[id].conflicts.is_empty()
    }).collect();
    Ok(Refresh { current, relocated, retired, affected, pending })
}
