//! A bounded migration question for one old use. Only the selected slices
//! cross the model boundary. A checked response remains a proposal.
use super::{Comparison, Entity, replay::Replay};
use crate::{
    nodes::Span as Range,
    production::{proposal::{self, Answer, Proposal, Slice, Span}, queue::SliceKey},
    workspace::capture::{Capture, File},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Purpose { Split, Merge, Transfer }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Version { Baseline, Target }

#[derive(Debug)]
pub enum Role {
    Implementation { declaration: Nat, name: Range },
    Use,
    Reference,
    ChangeNote,
    Contract,
}

pub struct Excerpt {
    pub version: Version,
    pub role: Role,
    pub file: File,
    pub range: Range,
}

pub struct Question {
    pub purpose: Purpose,
    pub old: Entity,
    pub excerpts: Vec<Excerpt>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Resolved,
    Scope,
    Budget,
    MissingAlternative,
    Condition,
    Challenge,
    Proposal(proposal::Error),
}

type Anchor = (usize, u64, u64);

fn anchor(span: Span) -> Anchor { (span.slice, span.start, span.end) }

pub struct Window<'a> {
    question: Question,
    site: Entity,
    releases: (&'a str, &'a str),
    old: Anchor,
    usage: Anchor,
    targets: BTreeMap<Anchor, Entity>,
    inputs: Vec<Range>,
    keys: Vec<SliceKey>,
    visible: Vec<Slice<'a>>,
    roles: Vec<Vec<usize>>,
}

/// Authenticate the structural gap, the S02 use-to-declaration binding,
/// direction, relevance, candidate coverage and each precise read grant
/// before reading any bytes. S02 and evolution ids need not be identical.
pub fn prepare<'a>(
    pair: &'a Comparison<'_>, baseline: &'a Capture, target: &'a Capture,
    usage: &Replay<'_>, question: Question,
    authorize: impl FnOnce(&Comparison<'_>, &Replay<'_>, &Question) -> bool,
) -> Result<Window<'a>, Error> {
    if !authorize(pair, usage, &question) { return Err(Error::Unauthorized); }
    if usage.occurrence_removed || usage.original.binding.is_none()
        || pair.continuous.keys().any(|(old, _)| old == &question.old) {
        return Err(Error::Resolved);
    }
    if baseline.snapshot().fingerprint() != pair.baseline.target.fingerprint
        || target.snapshot().fingerprint() != pair.target.target.fingerprint {
        return Err(Error::Scope);
    }
    if question.excerpts.len() > 32 { return Err(Error::Budget); }
    let mut budget = 32_768usize;
    let mut slices = BTreeMap::new();
    for (index, excerpt) in question.excerpts.iter().enumerate() {
        let capture = match excerpt.version {
            Version::Baseline => baseline,
            Version::Target => target,
        };
        let source = capture.source(excerpt.file.slot.as_deref(), &excerpt.file.path)
            .ok_or(Error::Scope)?;
        let bytes = source.get(excerpt.range.clone()).ok_or(Error::Scope)?;
        if bytes.len() > 4096 { return Err(Error::Budget); }
        budget = budget.checked_sub(bytes.len()).ok_or(Error::Budget)?;
        if std::str::from_utf8(bytes).map_err(|_| Error::Scope)?.trim().is_empty() {
            return Err(Error::Scope);
        }
        let start = excerpt.range.start as u64;
        let key = SliceKey::from_bytes(Sha256::digest(source).into(), start, bytes)
            .map_err(|_| Error::Scope)?;
        // Queue keys sort and deduplicate identical physical slices. Preserve
        // all their role assignments without changing response ordinals.
        slices.entry(key).or_insert_with(|| (Slice { start, bytes }, Vec::new())).1.push(index);
    }
    let mut keys = Vec::new();
    let mut visible = Vec::new();
    let mut roles = Vec::new();
    let mut old = None;
    let mut site = None;
    let mut targets = BTreeMap::new();
    let mut distinct = BTreeSet::new();
    for (ordinal, (key, (slice, indices))) in slices.into_iter().enumerate() {
        for &i in &indices {
            let e = &question.excerpts[i];
            let locate = |range: &Range| {
                if range.start < e.range.start || range.end > e.range.end || range.is_empty() {
                    return Err(Error::Scope);
                }
                Ok((ordinal, range.start as u64, range.end as u64))
            };
            match &e.role {
                Role::Implementation { declaration, name } => {
                    let entity = Entity { file: e.file.clone(), id: declaration.clone() };
                    let at = locate(name)?;
                    match e.version {
                        Version::Baseline => {
                            if entity != question.old || old.replace(at).is_some() {
                                return Err(Error::Scope);
                            }
                        }
                        Version::Target => {
                            if !distinct.insert(entity.clone()) || targets.insert(at, entity).is_some() {
                                return Err(Error::Scope);
                            }
                        }
                    }
                }
                Role::Use => {
                    if e.version != Version::Baseline || e.file != usage.input.site.file
                        || site.replace(locate(&usage.input.span)?).is_some() {
                        return Err(Error::Scope);
                    }
                }
                Role::Reference | Role::ChangeNote | Role::Contract => {}
            }
        }
        keys.push(key);
        visible.push(slice);
        roles.push(indices);
    }
    if targets.len() < 2 { return Err(Error::MissingAlternative); }
    let mut inputs: Vec<_> = usage.input.receiver_span.into_iter().cloned().collect();
    if let Some(call) = usage.input.call { inputs.extend(call.arguments.iter().cloned()); }
    Ok(Window {
        question, site: usage.input.site.clone(),
        releases: (&pair.baseline.release, &pair.target.release),
        old: old.ok_or(Error::Scope)?, usage: site.ok_or(Error::Scope)?,
        targets, inputs, keys, visible, roles,
    })
}

/// The independent verifier receives both envelopes and the original ordered
/// slice table. Neither a score, vote, nor a proposed challenge is a judgement.
pub struct Pending<'a> {
    pub releases: (&'a str, &'a str),
    pub purpose: Purpose,
    pub old: &'a Entity,
    pub usage: &'a Entity,
    pub proposed: &'a Entity,
    pub alternatives: Vec<&'a Entity>,
    pub correspondence: Proposal<'a>,
    pub challenge: Proposal<'a>,
}

impl Window<'_> {
    pub fn keys(&self) -> &[SliceKey] { &self.keys }
    pub fn visible(&self) -> &[Slice<'_>] { &self.visible }
    pub fn purpose(&self) -> Purpose { self.question.purpose }
    pub fn use_site(&self) -> Span {
        Span { slice: self.usage.0, start: self.usage.1, end: self.usage.2 }
    }
    pub fn roles(&self, ordinal: usize) -> impl Iterator<Item = (Version, &Role)> {
        self.roles.get(ordinal).into_iter().flatten().map(move |&i| {
            let excerpt = &self.question.excerpts[i];
            (excerpt.version, &excerpt.role)
        })
    }

    fn parse(&self, bytes: &[u8]) -> Result<Proposal<'_>, Error> {
        let proposal = proposal::parse("S15", &self.visible, bytes).map_err(Error::Proposal)?;
        let text = |span: Span| {
            let bytes = proposal.resolve(span).map_err(Error::Proposal)?;
            if std::str::from_utf8(bytes).map_err(|_| Error::Scope)?.trim().is_empty() {
                return Err(Error::Scope);
            }
            Ok(())
        };
        match proposal.answer() {
            Answer::Candidate { arguments, conditions, .. } => {
                for &span in arguments { text(span)?; }
                if conditions.is_empty() { return Err(Error::Condition); }
                for c in conditions {
                    text(c.left)?;
                    text(c.right)?;
                    if anchor(c.left) == anchor(c.right) { return Err(Error::Condition); }
                }
            }
            Answer::Counterexample { arguments, expected, observed, .. } => {
                for &span in arguments { text(span)?; }
                text(*expected)?;
                text(*observed)?;
            }
            Answer::Refuse { .. } => {}
        }
        Ok(proposal)
    }

    /// One correspondence and one possible falsifier, both addressed to
    /// precisely the same use. A refusal never opens a second read window.
    pub fn review(&self, answer: &[u8], falsifier: &[u8]) -> Result<Option<Pending<'_>>, Error> {
        let correspondence = self.parse(answer)?;
        let choice = match correspondence.answer() {
            Answer::Refuse { .. } => return Ok(None),
            Answer::Candidate { operator, arguments, .. } if operator == "correspondence"
                && anchor(arguments[0]) == self.old && anchor(arguments[2]) == self.usage =>
                anchor(arguments[1]),
            _ => return Err(Error::Scope),
        };
        let proposed = self.targets.get(&choice).ok_or(Error::Scope)?;
        let challenge = self.parse(falsifier)?;
        let Answer::Counterexample { operator, arguments, expected, observed } = challenge.answer()
            else { return Err(Error::Challenge) };
        if operator != "alternative" || anchor(arguments[0]) != self.old
            || anchor(arguments[1]) != self.usage || anchor(arguments[2]) != choice {
            return Err(Error::Challenge);
        }
        let input = arguments[3];
        let actual = input.slice == self.usage.0 && self.inputs.iter()
            .any(|v| input.start == v.start as u64 && input.end == v.end as u64);
        let contract = self.roles(input.slice)
            .any(|(v, role)| v == Version::Baseline && matches!(role, Role::Contract));
        let result = |span: Span, version, owner: Anchor| self.roles(span.slice).any(|(v, role)|
            v == version && (matches!(role, Role::Contract)
                || span.slice == owner.0 && matches!(role, Role::Implementation { .. })));
        if !(actual || contract) || !result(*expected, Version::Baseline, self.old)
            || !result(*observed, Version::Target, choice)
            || challenge.resolve(*expected).map_err(Error::Proposal)?
                == challenge.resolve(*observed).map_err(Error::Proposal)? {
            return Err(Error::Challenge);
        }
        Ok(Some(Pending {
            releases: self.releases, purpose: self.question.purpose, old: &self.question.old,
            usage: &self.site, proposed,
            alternatives: self.targets.values().filter(|other| *other != proposed).collect(),
            correspondence, challenge,
        }))
    }
}
