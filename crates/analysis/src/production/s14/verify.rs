//! Recheck the current authenticated release. A link hit authenticates an
//! address, a review authenticates a classification, and only a particular
//! R80 witness can explain a decision. None can stand in for the other two.
use super::{Honey, Id, Markdown, Reference, agent, decisions, terms::{Applies, Failure, Target}};
use crate::documents::{ReviewInput, verifier::Reviewed};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    interpreter::Evaluator,
    package::{EvidenceVerifier, Nat, ObjectId, Package, Source, identity_key},
    plan::Plan,
};

#[derive(Debug)]
pub struct Binding {
    pub owner: Id,
    pub fragment: Nat,
    pub quote: Honey,
    pub target: Target,
}

#[derive(Debug)]
pub struct Classification {
    pub owner: Id,
    pub review: ReviewInput,
    pub label: Nat,
    pub quote: Honey,
    pub ruling: Source,
    pub rejected: bool,
    /// R46 is independent of the review. Published classification does
    /// not establish the truth of the classified assertion.
    pub contradicted: bool,
}

pub struct Audit {
    pub index: decisions::Index,
    pub bindings: Vec<Binding>,
    pub classifications: Vec<Classification>,
}

#[derive(Debug)]
pub struct Pending {
    pub quote: Honey,
    pub binding: Option<Binding>,
    pub polarity: agent::Polarity,
}

/// Reconstruct the permitted slice table from the host's current snapshot.
/// Even a byte-identical quote can acquire a different target or a new rival.
/// Returning Pending never carries a classification or a decision witness.
pub fn reread<V: EvidenceVerifier>(
    md: &Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>, trusted: &Reviewed<V>,
    original: &agent::Review<'_>,
) -> Result<Pending, Failure> {
    use agent::Part;
    let prior = original.report();
    if prior.release != base.release || &prior.snapshot != snap
        || prior.workspace_fingerprint != md.source.workspace.fingerprint()
        || prior.target != md.source.target || prior.path != md.source.path
        || prior.slot.as_deref() != md.source.slot
    { return Err(Failure::Source); }
    base.verify_evidence(trusted).map_err(|_| Failure::Source)?;
    let pieces = original.window.pieces();
    let find = |part| pieces.iter().find(|p| p.0 == part).map(|p| p.1);
    let selection = agent::Selection {
        focus: find(Part::Focus).ok_or(Failure::Source)?,
        purpose: original.window.purpose(),
        previous: find(Part::Previous).is_some(),
        reference: find(Part::Reference),
        change: find(Part::Change),
    };
    let window = agent::prepare(md, base, snap, budget, fields, selection)?;
    if pieces != window.pieces() { return Err(Failure::Source); }
    let review = window.review(&original.response).map_err(|_| Failure::Source)?;
    let now = review.report();
    if prior.document != now.document || prior.lookups.len() != now.lookups.len()
        || prior.lookups.iter().zip(&now.lookups).any(|(a, b)| {
            a.owner != b.owner || a.fragment != b.fragment || a.domains != b.domains
                || a.candidates != b.candidates || a.resolved != b.resolved || a.honey != b.honey
        })
    { return Err(Failure::Source); }
    let owners = anchors(md, base, &now.document)?;
    if pieces.iter().any(|(_, id, _)| !owners.values().any(|a| a == id)) {
        return Err(Failure::Source);
    }
    let claim = review.claim().ok_or(Failure::Source)?;
    let quote = Honey::Source { revision: md.source.revision.to_owned(), object: md.source.object,
        start: claim.quotation.start, end: claim.quotation.end };
    let binding = if let Some(target) = claim.target {
        let owner = pieces[claim.subject.slice].1;
        let honey = Honey::Source { revision: md.source.revision.to_owned(), object: md.source.object,
            start: claim.subject.start, end: claim.subject.end };
        let hit = now.lookups.iter().find(|l| l.owner == owner && l.honey == honey
            && l.resolved.as_ref() == Some(target) && l.candidates.len() == 1)
            .ok_or(Failure::Source)?;
        if owners.get(&hit.fragment) != Some(&owner) { return Err(Failure::Source); }
        Some(Binding { owner, fragment: hit.fragment.clone(), quote: honey, target: target.clone() })
    } else { None };
    Ok(Pending { quote, binding, polarity: claim.polarity })
}

pub(super) fn anchors(md: &Markdown<'_>, base: &Package, document: &Nat)
    -> Result<BTreeMap<Nat, Id>, Failure>
{
    let digest = format!("{:x}", Sha256::digest(md.source.text.as_bytes()));
    let key = identity_key(&[md.source.key.as_str(), md.source.revision, &digest]);
    let object = ObjectId::Name(digest);
    let mut result = BTreeMap::new();
    for ((name, row), obj, lo, hi, _) in &base.sources {
        let [fragment, doc] = row.as_slice() else { continue };
        if name != "rangeAtDoc" || doc != document { continue; }
        if obj != &object || base.rows.iter().any(|(table, args)| {
            table == "rangeAtDoc" && matches!(args.as_slice(), [f,d] if f == fragment && d != doc)
        }) { return Err(Failure::Source); }
        let start = usize::try_from(&lo.0).map_err(|_| Failure::Source)?;
        let end = usize::try_from(&hi.0).map_err(|_| Failure::Source)?;
        let mut matches = md.anchors().filter(|a| {
            if a.bytes != (start..end) { return false; }
            let expected = identity_key(&[key.as_str(), a.title.as_deref().unwrap_or(""),
                &lo.to_string(), &hi.to_string()]);
            base.dictionary.iter().any(|(id, kind, value)| {
                id == fragment && kind == "fragment" && value == &expected
            })
        });
        let anchor = matches.next().ok_or(Failure::Source)?;
        if matches.next().is_some() || result.insert(fragment.clone(), anchor.id)
            .is_some_and(|previous| previous != anchor.id)
        { return Err(Failure::Source); }
    }
    Ok(result)
}

/// Accept only the existing authenticated review chain. Do not reissue
/// decisions from a proposed answer or use another candidate's R61 witness.
pub fn audit<V: EvidenceVerifier>(
    md: &Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>, trusted: &Reviewed<V>,
) -> Result<Audit, Failure> {
    base.verify_evidence(trusted).map_err(|_| Failure::Source)?;
    let index = decisions::extract(md, base, snap, budget, fields)?;
    let mut result = Audit { index, bindings: Vec::new(), classifications: Vec::new() };
    let report = &result.index.document;
    if report.applies != Applies::Yes
        || report.replacements.iter().any(|s| s.0.1.last() == Some(&report.document))
    { return Ok(result); }
    let owners = anchors(md, base, &report.document)?;
    for lookup in &report.lookups {
        if owners.get(&lookup.fragment) != Some(&lookup.owner) { return Err(Failure::Source); }
        if let Some(target) = &lookup.resolved {
            if lookup.candidates.len() != 1 || !lookup.candidates.contains(target) {
                return Err(Failure::Source);
            }
            result.bindings.push(Binding { owner: lookup.owner, fragment: lookup.fragment.clone(),
                quote: lookup.honey.clone(), target: target.clone() });
        }
    }
    let plan = Plan::embedded().map_err(|_| Failure::Source)?;
    let eval = Evaluator::new(&plan, &base.ids, &base.rows, budget)?;
    // ReviewInput ties the task, attempt and item to the same source
    // decision. A sibling item tagged with the same label is insufficient.
    for ruling in &base.sources {
        let [s, item] = ruling.0.1.as_slice() else { continue };
        if s != snap || !matches!(ruling.0.0.as_str(), "published" | "rejected") { continue; }
        let rejected = ruling.0.0 == "rejected";
        let mut approvals = base.approvals.iter().filter(|a| a.3 == ruling.1);
        let approval = approvals.next().ok_or(Failure::Source)?;
        if approvals.next().is_some() { return Err(Failure::Source); }
        let (task, input, response, _) = approval;
        let values = |table: &str, obj: &ObjectId, prefix: &[Nat]| -> BTreeSet<Nat> {
            base.sources.iter().filter_map(|((name, args), id, _, _, _)| {
                if name == table && id == obj && args.len() == prefix.len() + 1
                    && args.starts_with(prefix) { args.last().cloned() } else { None }
            }).collect()
        };
        let fragments = values("taskInput", input, std::slice::from_ref(task));
        if !fragments.iter().any(|f| owners.contains_key(f)) { continue; }
        let claims = values("candidateItem", response, &[task.clone(), item.clone()]);
        let labels = values("tagAt", response, std::slice::from_ref(item));
        if fragments.len() != 1 || claims.len() != 1 || labels.len() != 1 {
            return Err(Failure::Source);
        }
        let fragment = fragments.first().ok_or(Failure::Source)?;
        let claim = claims.first().ok_or(Failure::Source)?;
        let label = labels.first().ok_or(Failure::Source)?;
        if !values("category", input, std::slice::from_ref(snap)).contains(label) {
            return Err(Failure::Source);
        }
        let review = ReviewInput { snapshot: snap.clone(), fragment: fragment.clone(),
            claim: claim.clone(), item: item.clone(), approval: approval.clone() };
        review.validate(base).map_err(|_| Failure::Source)?;
        let valid = if rejected {
            eval.member("R68", &[snap.clone(), item.clone(), claim.clone()])?
        } else {
            !base.rows.contains(&("rejected".into(), vec![snap.clone(), item.clone()]))
                && eval.member("R61", &[snap.clone(), fragment.clone(), label.clone(), claim.clone()])?
        };
        if !valid { return Err(Failure::Source); }
        let contradicted = eval.member("R46", &[snap.clone(), claim.clone(), 2.into()])?
            || eval.member("R46", &[snap.clone(), claim.clone(), 3.into()])?;
        let owner = owners[fragment];
        result.classifications.push(Classification { owner, review, label: label.clone(),
            quote: md.anchors[&owner].honey.clone(), ruling: ruling.clone(), rejected, contradicted });
    }
    Ok(result)
}
