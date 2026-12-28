//! S14 proposal boundary. The host chooses anchors before dispatch. Neither
//! the model nor its answer receives a package, a resolver or a write handle.
use super::{
    Block, Id, Markdown, Reference,
    decisions::{self, Role},
    terms::{self, Failure, Target},
};
use super::super::{
    proposal::{self, Answer, Condition, Proposal, Slice, Span},
    queue::SliceKey,
};
use std::{collections::BTreeSet, ops::Range};
use triai_core::package::{Nat, ObjectId, Package};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose { ImplicitSubject, Antecedent, Alias, Rationale }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part { Focus, Previous, Reference, Change }

pub struct Selection {
    pub focus: Id,
    pub purpose: Purpose,
    pub previous: bool,
    /// At most one explicitly linked section heading and one related note.
    pub reference: Option<Id>,
    pub change: Option<Id>,
}

pub struct Window<'a> {
    report: terms::Report,
    purpose: Purpose,
    pieces: Vec<(Part, Id, SliceKey)>,
    visible: Vec<Slice<'a>>,
    links: Vec<(Range<usize>, usize)>,
    reasons: Vec<(Range<usize>, usize, Role)>,
}

fn covers(outer: &Range<usize>, inner: &Span) -> bool {
    outer.start as u64 <= inner.start && inner.end <= outer.end as u64
}

/// Restrict auxiliary text to this exact frozen revision. A reference to an
/// external object carries its lookup identity, never permission to read it.
pub fn prepare<'a>(
    md: &'a Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>, select: Selection,
) -> Result<Window<'a>, Failure> {
    let report = terms::extract(md, base, snap, budget, fields)?;
    if report.applies != terms::Applies::Yes
        || report.replacements.iter().any(|s| s.0.1.last() == Some(&report.document))
        || report.lookups.len() != md.references().len()
    { return Err(Failure::Source); }
    let focus = md.anchors.get(&select.focus).ok_or(Failure::Source)?;
    if !matches!(focus.block, Block::Paragraph | Block::Item | Block::Cell)
        || (select.purpose == Purpose::Antecedent && !select.previous)
    { return Err(Failure::Source); }
    let mut selected = vec![(Part::Focus, focus)];
    if select.previous {
        let previous = md.anchors().take_while(|a| a.id != focus.id)
            .filter(|a| a.parent == focus.parent).last().ok_or(Failure::Source)?;
        if focus.block != Block::Paragraph || previous.block != Block::Paragraph
            || previous.section != focus.section || previous.bytes.end > focus.bytes.start
        { return Err(Failure::Source); }
        selected.push((Part::Previous, previous));
    }
    let subjects: BTreeSet<_> = report.lookups.iter()
        .filter(|l| selected.iter().any(|(_, a)| l.owner == a.id))
        .filter_map(|l| l.resolved.as_ref()).collect();
    let object = ObjectId::Name(format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(
        md.source.text.as_bytes()
    )));
    if let Some(id) = select.reference {
        let heading = md.anchors.get(&id).ok_or(Failure::Source)?;
        if !matches!(heading.block, Block::Heading(_)) || !subjects.iter().any(|subject| {
            let Target::Section(section) = subject else { return false };
            base.sources.iter().any(|((name, row), obj, lo, hi, _)| {
                name == "rangeAtDoc" && obj == &object
                    && matches!(row.as_slice(), [f,d] if f == section && d == &report.document)
                    && lo == &Nat::from(heading.bytes.start as u64)
                    && hi == &Nat::from(heading.bytes.end as u64)
            })
        }) { return Err(Failure::Source); }
        selected.push((Part::Reference, heading));
    }
    if let Some(id) = select.change {
        let note = md.anchors.get(&id).ok_or(Failure::Source)?;
        let heading = note.section.and_then(|s| md.anchors.get(&s))
            .and_then(|a| a.title.as_deref()).unwrap_or("").trim().to_ascii_lowercase();
        if note.block != Block::Paragraph
            || !matches!(heading.as_str(), "变更说明" | "变更记录" | "changelog" | "changes")
            || !report.lookups.iter().any(|l| l.owner == id
                && l.resolved.as_ref().is_some_and(|t| subjects.contains(t)))
        { return Err(Failure::Source); }
        selected.push((Part::Change, note));
    }
    selected.sort_by_key(|(_, a)| a.bytes.start);
    let mut pieces = Vec::new();
    let mut visible = Vec::new();
    let mut end = 0;
    for (part, anchor) in selected {
        if anchor.bytes.start < end || anchor.bytes.len() > 4096
            || md.anchors().any(|a| a.parent == Some(anchor.id))
            || !base.sources.iter().any(|((name, row), obj, lo, hi, _)| {
                name == "rangeAtDoc" && obj == &object
                    && matches!(row.as_slice(), [_,d] if d == &report.document)
                    && lo == &Nat::from(anchor.bytes.start as u64)
                    && hi == &Nat::from(anchor.bytes.end as u64)
            })
        { return Err(Failure::Source); }
        end = anchor.bytes.end;
        let start = anchor.bytes.start as u64;
        let bytes = md.quote(anchor.id).ok_or(Failure::Source)?;
        let key = SliceKey::from_bytes(md.source.object, start, bytes).map_err(|_| Failure::Source)?;
        pieces.push((part, anchor.id, key));
        visible.push(Slice { start, bytes });
    }
    let links = md.references().iter().enumerate()
        .filter(|(_, link)| pieces.iter().any(|(_, id, _)| *id == link.owner))
        .map(|(i, link)| (link.bytes.clone(), i)).collect();
    let reasons = decisions::excerpts(md, &report).into_iter()
        .filter(|e| e.owner == focus.id && matches!(e.role, Role::Reason | Role::Objection))
        .filter_map(|e| {
            let line = &md.source.text[e.span.clone()];
            let body = line.split_once([':', '：'])
                .filter(|(label, _)| decisions::role(label) == Some(e.role))
                .map_or(line, |(_, value)| value.trim_start_matches('*').trim_start());
            (!body.is_empty()).then(|| (e.span, terms::range(md.source.text, body).start, e.role))
        }).collect();
    Ok(Window { report, purpose: select.purpose, pieces, visible, links, reasons })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarity { Positive, Negative, Unknown }

/// Borrowed review material only. A missing target or reason stays unknown.
pub struct Claim<'a> {
    pub quotation: Span,
    pub subject: Span,
    pub target: Option<&'a Target>,
    pub alternatives: Vec<&'a Target>,
    pub polarity: Polarity,
    pub alternative: Option<Span>,
    pub assumption: Option<Span>,
    pub conditions: &'a [Condition],
}

pub struct Review<'a> {
    pub(super) window: &'a Window<'a>,
    pub(super) response: Vec<u8>,
    proposal: Proposal<'a>,
}

impl Window<'_> {
    pub fn pieces(&self) -> &[(Part, Id, SliceKey)] { &self.pieces }
    pub fn visible(&self) -> &[Slice<'_>] { &self.visible }
    pub fn purpose(&self) -> Purpose { self.purpose }

    pub fn review(&self, bytes: &[u8]) -> Result<Review<'_>, proposal::Error> {
        use proposal::Error;
        let proposal = proposal::parse("S14", &self.visible, bytes)?;
        let check = |span: Span| -> Result<(), Error> {
            let text = std::str::from_utf8(proposal.resolve(span)?).map_err(|_| Error::Malformed)?;
            if text.trim().is_empty() { return Err(Error::Malformed); }
            Ok(())
        };
        let arguments = match proposal.answer() {
            Answer::Candidate { operator, arguments, conditions } => {
                for c in conditions { check(c.left)?; check(c.right)?; }
                Some((operator.as_str(), arguments))
            }
            Answer::Counterexample { operator, arguments, expected, observed } => {
                check(*expected)?;
                check(*observed)?;
                Some((operator.as_str(), arguments))
            }
            Answer::Refuse { .. } => None,
        };
        if let Some((operator, args)) = arguments {
            for &span in args { check(span)?; }
            let quote = args[0];
            if self.pieces[quote.slice].0 != Part::Focus
                || self.pieces[args[1].slice].0 == Part::Change
            { return Err(Error::OutOfBounds); }
            match (self.purpose, operator, args.as_slice()) {
                (Purpose::Alias, "alias", [_, _]) | (Purpose::Rationale, "rationale", [_, _, _, _]) => {}
                (Purpose::ImplicitSubject | Purpose::Antecedent, "supports" | "opposes", [_, subject, claim])
                    if quote.slice == claim.slice && quote.start <= claim.start && claim.end <= quote.end
                        && (self.purpose != Purpose::Antecedent
                            || self.pieces[subject.slice].0 == Part::Previous) => {}
                _ => return Err(Error::UnknownOperator),
            }
        }
        Ok(Review { window: self, response: bytes.to_vec(), proposal })
    }
}

impl Review<'_> {
    pub fn proposal(&self) -> &Proposal<'_> { &self.proposal }
    pub fn report(&self) -> &terms::Report { &self.window.report }

    pub fn claim(&self) -> Option<Claim<'_>> {
        let Answer::Candidate { operator, arguments, conditions } = self.proposal.answer()
            else { return None };
        let quotation = arguments[0];
        let subject = arguments[1];
        let mut links = self.window.links.iter().filter(|(span, _)|
            span.start as u64 == subject.start && span.end as u64 == subject.end)
            .map(|(_, i)| &self.window.report.lookups[*i]);
        let link = links.next().filter(|_| links.next().is_none());
        let target = link.and_then(|l| l.resolved.as_ref());
        let alternatives = link.into_iter().flat_map(|l| l.candidates.iter())
            .filter(|t| Some(*t) != target).collect();
        let polarity = match operator.as_str() {
            "supports" | "alias" => Polarity::Positive,
            "opposes" => Polarity::Negative,
            "rationale" => match self.window.reasons.iter()
                .find(|(span, start, _)| covers(span, &quotation) && quotation.end > *start as u64)
                .map(|(_, _, role)| *role)
            {
                Some(Role::Reason) => Polarity::Positive,
                Some(Role::Objection) => Polarity::Negative,
                _ => Polarity::Unknown,
            },
            _ => return None,
        };
        Some(Claim { quotation, subject, target, alternatives, polarity, conditions,
            alternative: arguments.get(2).copied().filter(|_| operator == "rationale"),
            assumption: arguments.get(3).copied() })
    }
}
