//! Index ADR excerpts and already attested statements separately. Excerpts
//! are navigation aids; only a complete R80 witness is a published rationale.
use super::{Block, Honey, Id, Markdown, Reference, terms::{self, Failure, Target}};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, ObjectId, Package, Source},
    plan::Plan,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role { Problem, Choice, Considered, Rejected, Reason, Objection, Assumption }

#[derive(Debug)]
pub struct Excerpt {
    pub owner: Id,
    pub role: Role,
    pub span: Range<usize>,
    pub honey: Honey,
    /// Index into the same document's link report. Only an unambiguous
    /// explicit subject on this line can bind an excerpt without review.
    pub links: Vec<usize>,
    pub subject: Option<Target>,
}

#[derive(Debug)]
pub struct Reason {
    pub decision: Nat,
    pub object: Nat,
    pub choice: Nat,
    pub reason: Nat,
    pub evidence: Nat,
    pub fragment: Nat,
    pub positive: bool,
    pub quote: Source,
    /// Both polarities have applicable support under R79.
    pub disputed: bool,
    pub published: bool,
}

#[derive(Debug, Default)]
pub struct Decision {
    pub objects: BTreeSet<Nat>,
    pub adopted: BTreeSet<Nat>,
    pub considered: BTreeSet<Nat>,
    pub assumptions: BTreeSet<Nat>,
    pub objections: Vec<Source>,
}

#[derive(Debug)]
pub struct Observation {
    pub event: Nat,
    pub instance: Nat,
    pub build: Nat,
    pub object: Nat,
    pub effect: Nat,
    pub value: Nat,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison { Consistent, Conflict, Incomparable }

#[derive(Debug)]
pub struct Behavior {
    pub claim: Nat,
    pub evidence: Nat,
    pub positive: bool,
    pub quote: Source,
    pub object: Nat,
    pub effect: Nat,
    pub comparison: Comparison,
    /// Only witnesses in this index. An unrelated effect is not a refutation.
    pub witnesses: Vec<usize>,
}

#[derive(Debug)]
pub struct Index {
    pub document: terms::Report,
    pub excerpts: Vec<Excerpt>,
    pub decisions: BTreeMap<Nat, Decision>,
    pub reasons: Vec<Reason>,
    pub observations: Vec<Observation>,
    pub behavior: Vec<Behavior>,
}

pub(super) fn role(label: &str) -> Option<Role> {
    Some(match label.trim().trim_matches('*').trim().to_ascii_lowercase().as_str() {
        "problem" | "context" | "问题" | "背景" | "决策背景" => Role::Problem,
        "decision" | "chosen option" | "选择" | "决策" | "采用方案" => Role::Choice,
        "alternatives" | "considered options" | "备选方案" => Role::Considered,
        "rejected alternatives" | "rejected options" | "弃选项" | "弃选方案" => Role::Rejected,
        "rationale" | "reason" | "reasons" | "理由" | "决策理由" => Role::Reason,
        "objections" | "objection" | "反对理由" | "反对意见" => Role::Objection,
        "assumptions" | "assumption" | "假设" | "前提假设" => Role::Assumption,
        _ => return None,
    })
}

pub(super) fn excerpts(md: &Markdown<'_>, report: &terms::Report) -> Vec<Excerpt> {
    let mut out = Vec::new();
    let mut by_owner: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
    for (i, link) in md.references().iter().enumerate() {
        by_owner.entry(link.owner).or_default().push(i);
    }
    let nested: BTreeSet<_> = md.anchors().filter_map(|a| {
        matches!(a.block, Block::Paragraph).then_some(a.parent).flatten()
    }).collect();
    for anchor in md.anchors() {
        if !matches!(anchor.block, Block::Paragraph | Block::Item | Block::Cell)
            || nested.contains(&anchor.id) { continue; }
        let under = anchor.section.and_then(|h| md.anchors.get(&h))
            .and_then(|a| a.title.as_deref()).and_then(role);
        let text = md.source.text;
        // A tight list item can include nested blocks; never quote its
        // descendants a second time as claims by the parent item.
        for line in text[anchor.bytes.clone()].lines() {
            let line = line.trim();
            let line = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("+ ")).unwrap_or(line).trim();
            let labelled = line.split_once([':', '：'])
                .and_then(|(key, body)| role(key).map(|r| (r, body.trim_start_matches('*').trim_start())));
            let explicit = labelled.map(|(r, _)| r);
            if let Some(kind) = explicit.or(under).filter(|_| !line.is_empty()) {
                let span = terms::range(text, line);
                let links: Vec<_> = by_owner.get(&anchor.id).into_iter().flatten().copied()
                    .filter(|&i| {
                        let r = &md.references()[i].bytes;
                        span.start <= r.start && r.end <= span.end
                    }).collect();
                let start = labelled.map_or(span.start, |(_, body)| terms::range(text, body).start);
                let subject = match links.as_slice() {
                    [i] if md.references()[*i].bytes.start == start =>
                        report.lookups[*i].resolved.clone(),
                    _ => None,
                };
                out.push(Excerpt { owner: anchor.id, role: kind,
                    honey: terms::source(md, &span), span, links, subject });
            }
            if anchor.block == Block::Item { break; }
        }
    }
    out
}

fn has(base: &Package, name: &str, args: &[&Nat]) -> bool {
    base.rows.binary_search(&(name.into(), args.iter().map(|&x| x.clone()).collect())).is_ok()
}

fn enabled(base: &Package, snap: &Nat, ev: &Nat) -> bool {
    terms::visible(base, snap, ev) && base.rows.iter().any(|(name, row)| {
        matches!(row.as_slice(), [id, scope] if name == "scopeOf" && id == ev
            && has(base, "enabledIn", &[snap, scope]))
    })
}

fn same_quote(a: &Source, b: &Source) -> bool {
    a.1 == b.1 && a.2 == b.2 && a.3 == b.3
}

/// Use only the exact original source, not the separate signed JSON record.
/// All three attestations must point to the same slice within this fragment.
fn direct(base: &Package, quote: &Source, fragment: &Nat, reason: &Nat) -> bool {
    base.sources.iter().any(|s| {
        s.0.0 == "directQuote" && same_quote(s, quote)
            && matches!(s.0.1.as_slice(), [f, r] if f == fragment && r == reason)
    })
}

fn observations(base: &Package, snap: &Nat, eval: &Evaluator<'_>) -> Result<Vec<Observation>, Failure> {
    let mut out = Vec::new();
    for source in &base.sources {
        let [event, instance, object, effect, value] = source.0.1.as_slice() else { continue };
        if source.0.0 != "observation"
            || !eval.member("R34", &[event.clone(), 0.into(), instance.clone()])?
            || !eval.member("R40", &[event.clone(), object.clone(), effect.clone()])?
        { continue; }
        for (table, row) in &base.rows {
            let [i, build] = row.as_slice() else { continue };
            if table == "instanceBuild" && i == instance && has(base, "snapshotBuild", &[snap, build]) {
                out.push(Observation { event: event.clone(), instance: instance.clone(),
                    build: build.clone(), object: object.clone(), effect: effect.clone(),
                    value: value.clone(), source: source.clone() });
            }
        }
    }
    Ok(out)
}

fn choices(base: &Package, snap: &Nat, eval: &Evaluator<'_>, decision: &Nat) -> Result<Decision, Failure> {
    let mut index = Decision::default();
    for (table, row) in &base.rows {
        let [id, value] = row.as_slice() else { continue };
        if id != decision { continue; }
        let set = match table.as_str() {
            "decisionObject" => &mut index.objects,
            "adopted" => &mut index.adopted,
            "considered" => &mut index.considered,
            "dependsOn" => &mut index.assumptions,
            _ => continue,
        };
        set.insert(value.clone());
    }
    for s in &base.sources {
        let [ev, reason, d, alternative] = s.0.1.as_slice() else { continue };
        if s.0.0 == "arguesAgainst" && d == decision && terms::visible(base, snap, ev)
            && eval.member("R67", &[snap.clone(), d.clone(), alternative.clone(), reason.clone()])?
        {
            index.objections.push(s.clone());
        }
    }
    Ok(index)
}

fn polarity(sign: &Nat) -> Option<bool> {
    if sign == &Nat::from(1) { Some(true) }
    else if sign == &Nat::from(0) { Some(false) }
    else { None }
}

/// A claim needs its own quote and active scope. A different effect or no
/// event at all says nothing about whether an expected effect was forbidden.
fn compare(index: &mut Index, base: &Package, eval: &Evaluator<'_>, quote: &Source,
    ev: &Nat, claim: &Nat, sign: &Nat) -> Result<(), Failure>
{
    let Some(positive) = polarity(sign) else { return Ok(()) };
    let snap = &index.document.snapshot;
    if !eval.member("R42", &[snap.clone(), ev.clone(), claim.clone(), sign.clone()])? {
        return Ok(());
    }
    for (table, row) in &base.rows {
        let [id, object, effect] = row.as_slice() else { continue };
        if table != "expectsEffect" || id != claim { continue; }
        let mut witnesses = Vec::new();
        for (i, observation) in index.observations.iter().enumerate() {
            if &observation.object == object && &observation.effect == effect
                && eval.member("R59", &[snap.clone(), claim.clone(), observation.event.clone()])?
            {
                witnesses.push(i);
            }
        }
        let comparison = if witnesses.is_empty() { Comparison::Incomparable }
            else if positive { Comparison::Consistent } else { Comparison::Conflict };
        index.behavior.push(Behavior {
            claim: claim.clone(), evidence: ev.clone(), positive, quote: quote.clone(),
            object: object.clone(), effect: effect.clone(), comparison, witnesses,
        });
    }
    Ok(())
}

/// Both the ledger and the original revision must already be admitted by
/// the host. This pass does not turn unreviewed ADR headings into evidence.
pub fn extract(
    md: &Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>,
) -> Result<Index, Failure> {
    let plan = Plan::embedded().map_err(|_| Failure::Source)?;
    let eval = Evaluator::new(&plan, &base.ids, &base.rows, budget)?;
    let document = terms::with_evaluator(md, base, snap, &eval, fields)?;
    let mut index = Index {
        document, excerpts: Vec::new(), decisions: BTreeMap::new(), reasons: Vec::new(),
        behavior: Vec::new(), observations: Vec::new(),
    };
    if index.document.applies != terms::Applies::Yes
        || index.document.replacements.iter().any(|s| s.0.1.last() == Some(&index.document.document))
    { return Ok(index); }
    index.excerpts = excerpts(md, &index.document);
    index.observations = observations(base, snap, &eval)?;
    let object = ObjectId::Name(format!("{:x}", Sha256::digest(md.source.text.as_bytes())));
    for quote in &base.sources {
        let [ev, frag] = quote.0.1.as_slice() else { continue };
        if quote.0.0 != "quotedAt" || quote.1 != object || !enabled(base, snap, ev) { continue; }
        let lo = usize::try_from(&quote.2.0).map_err(|_| Failure::Source)?;
        let hi = usize::try_from(&quote.3.0).map_err(|_| Failure::Source)?;
        if md.source.text.get(lo..hi).is_none_or(|s| s.trim().is_empty()) {
            return Err(Failure::Source);
        }
        if !base.sources.iter().any(|((name, row), id, start, end, _)| {
            name == "rangeAtDoc" && id == &object && start <= &quote.2 && &quote.3 <= end
                && matches!(row.as_slice(), [f, d] if f == frag && d == &index.document.document)
        }) { continue; }
        // A ledger statement is usually sourced from the signed ledger, not
        // the Markdown object. Require a matching direct claim quote in that
        // case, then process each statement row only once.
        for (table, row) in &base.rows {
            let [e, claim, sign] = row.as_slice() else { continue };
            if table == "statement" && e == ev
                && (direct(base, quote, frag, claim) || base.sources.iter().any(|s| {
                    s.0.0 == "statement" && &s.0.1 == row && same_quote(s, quote)
                }))
            {
                compare(&mut index, base, &eval, quote, ev, claim, sign)?;
            }
        }
        for attestation in &base.sources {
            if !same_quote(attestation, quote) { continue; }
            let (name, args) = &attestation.0;
            match args.as_slice() {
                [e, decision, choice, reason, sign] if name == "reasonStatement"
                    && e == ev && direct(base, quote, frag, reason) =>
                {
                    let Some(positive) = polarity(sign) else { continue };
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        index.decisions.entry(decision.clone())
                    {
                        entry.insert(choices(base, snap, &eval, decision)?);
                    }
                    let disputed = eval.member("R79", &[snap.clone(), decision.clone(),
                        choice.clone(), reason.clone(), 3.into()])?;
                    for obj in &index.decisions[decision].objects {
                        let published = positive && !disputed
                            && eval.member("R80", &[snap.clone(), obj.clone(), decision.clone(),
                                choice.clone(), reason.clone(), frag.clone(), ev.clone()])?
                            && eval.member("R62", &[snap.clone(), obj.clone(), decision.clone(),
                                choice.clone(), reason.clone(), frag.clone()])?;
                        index.reasons.push(Reason { decision: decision.clone(), object: obj.clone(),
                            choice: choice.clone(), reason: reason.clone(), evidence: ev.clone(),
                            fragment: frag.clone(), positive, quote: quote.clone(), disputed, published });
                    }
                }
                _ => {}
            }
        }
    }
    Ok(index)
}
