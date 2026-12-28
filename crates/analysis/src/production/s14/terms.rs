//! Deterministic S14 link lookups and explicit modal clauses. These are
//! observations, not authority to emit normative, completeRanges or R60.
use super::{Block, Honey, Id, Markdown, Reference};
use sha2::Digest;
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{Nat, ObjectId, Package, Source, identity_key},
    plan::Plan,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies { Yes, Excluded, Unknown }

#[derive(Debug, PartialEq, Eq, Clone, Ord, PartialOrd)]
pub enum Target { Declaration(Nat), Section(Nat), Field { protocol: Nat, field: Nat } }

/// Keep the actual search keys even on a miss. A missing anchor token is
/// recoverable from the raw destination and document identity.
#[derive(Debug, PartialEq, Eq, Clone, Ord, PartialOrd)]
pub enum Domain {
    Document { document: Nat, section: Option<Id> },
    Anchor { document: Nat, token: Nat },
    Code { reference: Nat },
    Field { protocol: Nat, number: Nat },
}

#[derive(Debug)]
pub struct Lookup {
    pub owner: Id,
    pub section: Option<Id>,
    pub fragment: Nat,
    pub destination: String,
    pub honey: Honey,
    pub domains: BTreeSet<Domain>,
    pub candidates: BTreeSet<Target>,
    pub resolved: Option<Target>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Modal { Require, Prohibit, Deprecated }

#[derive(Debug)]
pub struct Clause {
    /// Index into the same report's lookups. Resolution may be unknown.
    pub subject: usize,
    pub condition: Option<Range<usize>>,
    pub modal: Modal,
    pub obligation: Range<usize>,
    pub exception: Option<Range<usize>>,
    pub honey: Honey,
}

#[derive(Debug, Default)]
pub struct Conflict {
    pub requirements: Vec<usize>,
    pub prohibitions: Vec<usize>,
}

#[derive(Debug)]
pub struct Report {
    pub release: String,
    pub snapshot: Nat,
    pub document: Nat,
    pub workspace_fingerprint: String,
    pub slot: Option<String>,
    pub path: String,
    pub target: String,
    pub applies: Applies,
    /// Confirmed R63 replacement edges in either direction, with their
    /// original records. A later revision alone never implies supersession.
    pub replacements: Vec<Source>,
    pub lookups: Vec<Lookup>,
    pub clauses: Vec<Clause>,
    /// Opposite explicit modals for one resolved subject and identical
    /// condition, obligation and exception. Indices preserve both quotes.
    pub conflicts: Vec<Conflict>,
}

#[derive(Debug)]
pub enum Failure { Source, Evaluation(EvalError) }

impl From<EvalError> for Failure {
    fn from(value: EvalError) -> Self { Self::Evaluation(value) }
}

fn status(eval: &Evaluator<'_>, doc: &Nat, snap: &Nat) -> Result<Applies, Failure> {
    for (n, state) in [(1, Applies::Yes), (0, Applies::Excluded), (2, Applies::Unknown)] {
        if eval.member("R55", &[doc.clone(), snap.clone(), Nat::from(n)])? { return Ok(state); }
    }
    Err(Failure::Source)
}

pub(super) fn source(md: &Markdown<'_>, span: &Range<usize>) -> Honey {
    Honey::Source { revision: md.source.revision.to_owned(), object: md.source.object,
        start: span.start as u64, end: span.end as u64 }
}

pub(super) fn range(text: &str, piece: &str) -> Range<usize> {
    // Both strings borrow the very same original revision. No rendered or
    // Unicode-normalized copy participates in locating a quotation.
    let start = piece.as_ptr() as usize - text.as_ptr() as usize;
    start..start + piece.len()
}

/// A supported statement has one link in subject position, an optional
/// leading condition and an optional trailing exception. Never carry a
/// subject across a sentence, paragraph, list item or table boundary.
fn parse(md: &Markdown<'_>, link: &Reference, subject: usize) -> Option<Clause> {
    let owner = md.anchors.get(&link.owner)?;
    if !matches!(owner.block, Block::Paragraph | Block::Item | Block::Cell) { return None; }
    let text = md.source.text;
    let before = text.get(owner.bytes.start..link.bytes.start)?.rsplit(['\r','\n']).next()?.trim();
    let before = before.strip_prefix("- ").or_else(|| before.strip_prefix("* ")).unwrap_or(before).trim();
    let condition = if matches!(before, "" | "-" | "*" | "+") {
        None
    } else {
        let when = before.strip_prefix("If ").or_else(|| before.strip_prefix("When "))
            .and_then(|s| s.strip_suffix(','))
            .or_else(|| before.strip_prefix('当')?.strip_suffix("时，"))
            .or_else(|| before.strip_prefix("如果")?.strip_suffix('，'))?.trim();
        if when.is_empty() { return None; }
        Some(range(text, when))
    };
    let tail = text.get(link.bytes.end..owner.bytes.end)?.split(['\r','\n']).next()?.trim();
    let phrase = tail.trim_end_matches(['。', '.', '；', ';']).trim_end();
    if phrase.contains(['。', '；', ';']) || phrase.contains(". ") { return None; }
    let (modal, body) = if matches!(phrase, "已废弃" | "已弃用" | "is deprecated") {
        (Modal::Deprecated, phrase)
    } else {
        [
            ("MUST NOT ", Modal::Prohibit), ("must not ", Modal::Prohibit),
            ("SHALL NOT ", Modal::Prohibit), ("shall not ", Modal::Prohibit),
            ("不得", Modal::Prohibit), ("禁止", Modal::Prohibit),
            ("MUST ", Modal::Require), ("must ", Modal::Require),
            ("SHALL ", Modal::Require), ("shall ", Modal::Require), ("必须", Modal::Require),
        ].into_iter().find_map(|(prefix, op)| phrase.strip_prefix(prefix).map(|rest| (op, rest)))?
    };
    let (action, exception) = match [" unless ", " UNLESS ", "，除非", "，但以下情况除外："]
        .into_iter().find_map(|sep| body.split_once(sep)) {
        Some((action, exception)) => {
            let exception = exception.trim();
            if exception.is_empty() { return None; }
            (action.trim_end_matches(',').trim(), Some(range(text, exception)))
        }
        None => (body.trim(), None),
    };
    if action.is_empty() || action.starts_with("not ") || action.starts_with("NOT ") { return None; }
    let start = if before.is_empty() { link.bytes.start } else { range(text, before).start };
    Some(Clause { subject, condition, modal, obligation: range(text, action), exception,
        honey: source(md, &(start..range(text, tail).end)) })
}

fn resolve(
    base: &Package, eval: &Evaluator<'_>, snap: &Nat, lookup: &mut Lookup,
) -> Result<(), Failure> {
    let mut proven = BTreeSet::new();
    for domain in &lookup.domains {
        match domain {
            Domain::Document { .. } => {}
            Domain::Anchor { document, token } => {
                let mut matches = BTreeSet::new();
                for (name, row) in &base.rows {
                    if let [doc, key, target] = row.as_slice()
                        && name == "sectionAnchor" && doc == document && key == token
                    {
                        matches.insert(Target::Section(target.clone()));
                    }
                }
                if matches.len() == 1 {
                    // A qualified token can point to another revision. Its
                    // fragment must still have a single applicable owner.
                    if let Some(Target::Section(fragment)) = matches.first() {
                        let owners = base.rows.iter().filter_map(|(table, args)| match args.as_slice() {
                            [f, doc] if table == "rangeAtDoc" && f == fragment => Some(doc),
                            _ => None,
                        }).collect::<BTreeSet<_>>();
                        if owners.len() == 1 && let Some(&owner) = owners.first()
                            && status(eval, owner, snap)? == Applies::Yes
                        {
                            let mut replaced = false;
                            for (table, args) in &base.rows {
                                if let [_, new, old] = args.as_slice()
                                    && table == "replacement" && old == owner
                                    && eval.member("R63", &[snap.clone(), new.clone(), old.clone()])?
                                {
                                    replaced = true;
                                    break;
                                }
                            }
                            if !replaced { proven.extend(matches.iter().cloned()); }
                        }
                    }
                }
                lookup.candidates.extend(matches);
            }
            Domain::Code { reference } => {
                if !base.rows.iter().any(|(name, row)| name == "lexical"
                    && matches!(row.as_slice(), [r, _, role] if r == reference && role == &Nat::from(1)))
                { continue; }
                for (name, row) in &base.rows {
                    let [decl, _, role] = row.as_slice() else { continue };
                    if name != "lexical" || role != &Nat::from(0) { continue; }
                    let args = [snap.clone(), reference.clone(), decl.clone()];
                    let target = Target::Declaration(decl.clone());
                    if !eval.member("R09", &args)? { continue; }
                    lookup.candidates.insert(target.clone());
                    if eval.member("R10", &args)? {
                        proven.insert(target);
                    }
                }
            }
            Domain::Field { protocol, number } => {
                for (name, row) in &base.rows {
                    let [_, no, field] = row.as_slice() else { continue };
                    if name == "fieldSlot" && no == number
                        && eval.member("R30", &[protocol.clone(), field.clone(), number.clone()])?
                    {
                        let target = Target::Field { protocol: protocol.clone(), field: field.clone() };
                        lookup.candidates.insert(target.clone());
                        proven.insert(target);
                    }
                }
            }
        }
    }
    if proven.len() == 1 && lookup.candidates.len() == 1 {
        lookup.resolved = proven.pop_first();
    }
    Ok(())
}

pub(super) fn visible(base: &Package, snap: &Nat, evidence: &Nat) -> bool {
    base.rows.iter().any(|(table, row)| {
        let [id, valid, known] = row.as_slice() else { return false };
        table == "asOf" && id == snap && base.rows.iter().any(|(name, span)| {
            let [ev, lo, hi, arrived, withdrawn] = span.as_slice() else { return false };
            name == "envelope" && ev == evidence && lo <= valid && valid < hi
                && arrived <= known && known < withdrawn
        })
    })
}

fn conflicts(md: &Markdown<'_>, report: &Report) -> Vec<Conflict> {
    let mut groups = BTreeMap::new();
    let quote = |span: &Range<usize>| &md.source.text[span.clone()];
    for (i, clause) in report.clauses.iter().enumerate() {
        let Some(target) = &report.lookups[clause.subject].resolved else { continue };
        let key = (target, clause.condition.as_ref().map(quote), quote(&clause.obligation),
            clause.exception.as_ref().map(quote));
        let group = groups.entry(key).or_insert_with(Conflict::default);
        match clause.modal {
            Modal::Require => group.requirements.push(i),
            Modal::Prohibit => group.prohibitions.push(i),
            Modal::Deprecated => continue,
        }
    }
    groups.into_values().filter(|g| !g.requirements.is_empty() && !g.prohibitions.is_empty()).collect()
}

/// The host supplies a verified package and the snapshot corresponding to
/// this S14 extraction. Protocol-field selectors come from its authorized
/// descriptor index, never from interpreting a link as an executable URL.
pub fn extract(
    md: &Markdown<'_>, base: &Package, snap: &Nat, budget: usize,
    fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>,
) -> Result<Report, Failure> {
    let plan = Plan::embedded().map_err(|_| Failure::Source)?;
    let eval = Evaluator::new(&plan, &base.ids, &base.rows, budget)?;
    with_evaluator(md, base, snap, &eval, fields)
}

pub(super) fn with_evaluator(
    md: &Markdown<'_>, base: &Package, snap: &Nat, eval: &Evaluator<'_>,
    mut fields: impl FnMut(&Reference) -> Vec<(Nat, Nat)>,
) -> Result<Report, Failure> {
    if base.schema != "triai/1" || base.ids.binary_search(snap).is_err() {
        return Err(Failure::Source);
    }
    let digest = format!("{:x}", sha2::Sha256::digest(md.source.text.as_bytes()));
    let object = ObjectId::Name(digest.clone());
    if !base.objects.iter().any(|(id, bytes)| id == &object && bytes.as_slice() == md.source.text.as_bytes()) {
        return Err(Failure::Source);
    }
    let identity = |kind: &str, key: &str| base.dictionary.iter()
        .find(|(_, k, value)| k == kind && value == key).map(|(id, _, _)| id.clone());
    let key = identity_key(&[md.source.key.as_str(), md.source.revision, &digest]);
    let document = identity("document", &key).ok_or(Failure::Source)?;
    let applies = status(eval, &document, snap)?;
    let mut report = Report { release: base.release.clone(), snapshot: snap.clone(),
        workspace_fingerprint: md.source.workspace.fingerprint(), slot: md.source.slot.map(str::to_owned),
        path: md.source.path.to_owned(), target: md.source.target.to_owned(),
        document: document.clone(), applies, replacements: Vec::new(), lookups: Vec::new(),
        clauses: Vec::new(), conflicts: Vec::new() };
    let mut superseded = false;
    for record in &base.sources {
        let (name, row) = &record.0;
        let [ev, new, old] = row.as_slice() else { continue };
        if name == "replacement" && (old == &document || new == &document)
            && visible(base, snap, ev)
            && eval.member("R63", &[snap.clone(), new.clone(), old.clone()])?
        {
            superseded |= old == &document;
            report.replacements.push(record.clone());
        }
    }
    if applies != Applies::Yes || superseded { return Ok(report); }

    for link in md.references() {
        let owner = md.anchors.get(&link.owner).ok_or(Failure::Source)?;
        let start = Nat::from(owner.bytes.start as u64);
        let end = Nat::from(owner.bytes.end as u64);
        let frag_key = identity_key(&[key.as_str(), owner.title.as_deref().unwrap_or(""),
            &start.to_string(), &end.to_string()]);
        let frag = identity("fragment", &frag_key).ok_or(Failure::Source)?;
        if !base.sources.iter().any(|((name, row), id, lo, hi, _)| {
            name == "rangeAtDoc" && matches!(row.as_slice(), [f, d] if f == &frag && d == &document)
                && id == &object && lo == &start && hi == &end
        }) { return Err(Failure::Source); }
        let mut domains = BTreeSet::from([Domain::Document {
            document: document.clone(), section: link.section,
        }]);
        if let Some(title) = link.destination.strip_prefix('#')
            && let Some(token) = identity("anchor", &identity_key(&[title]))
        {
            domains.insert(Domain::Anchor { document: document.clone(), token });
        }
        let lo = Nat::from(link.bytes.start as u64);
        let hi = Nat::from(link.bytes.end as u64);
        for ((name, args), id, start, end, _) in &base.sources {
            let [fragment, reference] = args.as_slice() else { continue };
            if name != "textRef" || fragment != &frag || id != &object || *start != lo || *end != hi {
                continue;
            }
            domains.insert(Domain::Code { reference: reference.clone() });
            for (name, row) in &base.rows {
                if let [r, token] = row.as_slice() && name == "linkToken" && r == reference {
                    domains.insert(Domain::Anchor { document: document.clone(), token: token.clone() });
                }
            }
        }
        for (protocol, number) in fields(link) {
            domains.insert(Domain::Field { protocol, number });
        }
        let mut lookup = Lookup {
            owner: link.owner, section: link.section, fragment: frag,
            destination: link.destination.clone(), honey: source(md, &link.bytes),
            domains, candidates: BTreeSet::new(), resolved: None,
        };
        resolve(base, eval, snap, &mut lookup)?;
        if let Some(clause) = parse(md, link, report.lookups.len()) { report.clauses.push(clause); }
        report.lookups.push(lookup);
    }
    report.conflicts = conflicts(md, &report);
    Ok(report)
}
