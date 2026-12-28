//! S03 generation intake. Compiler mappings retain their original order,
//! which is not necessarily execution order. Only a separately authenticated
//! action stream supplies that order, resource reads and nested calls.
//! Names are opaque archive keys and never trigger filesystem access.
pub mod origins;
pub mod rebind;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;

use super::observation::Id;
use crate::compiler::{Expansion, bridge::Accepted};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Source,
    Unauthorized,
    Malformed,
    Order,
    Parent,
    Range,
    Content,
    Mapping,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gap {
    Compiler,
    Uncovered(String),
    MissingActions,
    MissingAnchor(usize),
    MissingOutput(String),
    UnlinkedMapping(usize),
    UnknownArguments(u64),
    UnknownReads(u64),
    MissingResource(u64, String),
}

/// One written source per compiler invocation. A nested site names the
/// earlier action whose emitted interval contains this absolute byte range.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub parent: Option<u64>,
    pub span: Range<usize>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub key: String,
    /// None records a failed or uncaptured read, not the empty file.
    pub digest: Option<Id>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub order: u64,
    pub phase: String,
    pub generator: String,
    pub version: String,
    pub call: Site,
    /// Ordered, including repeats. None means not recorded.
    pub arguments: Option<Vec<Site>>,
    pub reads: Option<Vec<Resource>>,
    pub output: String,
    pub digest: Id,
    pub emitted: Range<usize>,
    /// Explicit zero-based indices in Export.expansions. Empty is allowed
    /// for intermediate outputs and for whole-action provenance only.
    pub mappings: Vec<usize>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub invocation: Id,
    pub report: Id,
    pub actions: Vec<Action>,
}

#[derive(Debug)]
pub struct Step {
    pub action: Action,
    pub depth: usize,
}

#[derive(Debug)]
pub struct Collection {
    pub invocation: Id,
    pub report: Id,
    pub trace: Option<Id>,
    pub source: Id,
    pub target: String,
    /// Report indices remain stable even when their source is unknown.
    pub expansions: Vec<Expansion>,
    pub generated: BTreeMap<String, Id>,
    steps: BTreeMap<u64, Step>,
    origins: origins::Origins,
    compiler: crate::compiler::Invocation,
    language: crate::contract::Language,
    pub gaps: Vec<Gap>,
}

impl Collection {
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.steps.values()
    }

    /// From the innermost invocation through to its written call site.
    pub fn ancestry(&self, order: u64) -> impl Iterator<Item = &Step> {
        std::iter::successors(self.steps.get(&order), move |step| {
            self.steps.get(&step.action.call.parent?)
        })
    }
}

fn digest(bytes: &[u8]) -> Id {
    Sha256::digest(bytes).into()
}

fn label(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(char::is_control)
}

fn inside(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.start < inner.end && inner.end <= outer.end
}

// Same UTF-8 boundaries and CRLF rule as contract::location::File.
fn span(text: &str, range: &Range<usize>) -> Result<(), Error> {
    let split = |n: usize| n > 0 && text.as_bytes().get(n-1..=n) == Some(&b"\r\n"[..]);
    if range.is_empty() || text.get(range.clone()).is_none()
        || split(range.start) || split(range.end)
    {
        return Err(Error::Range);
    }
    Ok(())
}

fn check_site(
    site: &Site,
    source: &str,
    steps: &BTreeMap<u64, Step>,
    outputs: &BTreeMap<Id, &str>,
) -> Result<usize, Error> {
    let Some(order) = site.parent else {
        span(source, &site.span)?;
        return Ok(0);
    };
    let parent = steps.get(&order).ok_or(Error::Parent)?;
    if !inside(&parent.action.emitted, &site.span) {
        return Err(Error::Range);
    }
    // With absent bytes the range is reported only; MissingOutput is
    // retained on the parent. No projected occurrence can follow from it.
    if let Some(text) = outputs.get(&parent.action.digest) {
        span(text, &site.span)?;
    }
    Ok(parent.depth + 1)
}

/// The host must authorize the exact trace bytes for this invocation and
/// compiler report. Additional frozen objects include binary resources and
/// intermediate generated units not present in the compiler's final map.
/// The accepted compiler input alone remains useful without an action log.
pub fn collect(
    accepted: &Accepted,
    source: &str,
    trace: Option<&[u8]>,
    objects: &BTreeMap<Id, &[u8]>,
    authorize: impl FnOnce(Id, Id, Id) -> bool,
) -> Result<Collection, Error> {
    let archive = accepted.archive();
    let invocation = archive.invocation.fingerprint();
    let report = digest(&archive.raw);
    if digest(source.as_bytes()) != archive.invocation.source_digest {
        return Err(Error::Source);
    }
    let mut gaps: Vec<_> = accepted.uncovered().iter().cloned().map(Gap::Uncovered).collect();
    if !archive.report.success || !archive.gaps.is_empty() {
        gaps.push(Gap::Compiler);
    }
    let mut generated = BTreeMap::new();
    let mut outputs = BTreeMap::new();
    for (name, text) in accepted.generated() {
        let id = digest(text.as_bytes());
        generated.insert(name.clone(), id);
        outputs.insert(id, text.as_str());
    }
    let expansions = &archive.report.expansions;
    for (index, row) in expansions.iter().enumerate() {
        if let Some(anchor) = &row.source {
            span(source, anchor)?;
        } else {
            gaps.push(Gap::MissingAnchor(index));
        }
        if let Some(text) = accepted.generated().get(&row.generated) {
            span(text, &row.generated_span)?;
        } else {
            gaps.push(Gap::MissingOutput(row.generated.clone()));
        }
    }
    let mut result = Collection {
        invocation, report, trace: None, source: archive.invocation.source_digest,
        target: archive.invocation.target.clone(), expansions: expansions.clone(),
        generated, steps: BTreeMap::new(), origins: origins::Origins::empty(), gaps,
        compiler: archive.invocation.clone(), language: archive.language,
    };
    let Some(raw) = trace else {
        result.gaps.push(Gap::MissingActions);
        result.origins = origins::Origins::build(&result, &outputs)?;
        return Ok(result);
    };
    let trace_id = digest(raw);
    if !authorize(invocation, report, trace_id) {
        return Err(Error::Unauthorized);
    }
    result.trace = Some(trace_id);
    let stream: Trace = serde_json::from_slice(raw).map_err(|_| Error::Malformed)?;
    if stream.invocation != invocation || stream.report != report {
        return Err(Error::Source);
    }
    let mut linked = vec![false; expansions.len()];
    let mut checked = std::collections::BTreeSet::new();
    for action in stream.actions {
        let order = action.order;
        if result.steps.last_key_value().is_some_and(|(&last, _)| last >= order) {
            return Err(Error::Order);
        }
        if !label(&action.phase) || !label(&action.generator) || !label(&action.version)
            || !label(&action.output) || action.emitted.is_empty()
        {
            return Err(Error::Malformed);
        }
        let depth = check_site(&action.call, source, &result.steps, &outputs)?;
        if let Some(arguments) = &action.arguments {
            for argument in arguments {
                check_site(argument, source, &result.steps, &outputs)?;
            }
        } else {
            result.gaps.push(Gap::UnknownArguments(order));
        }
        if let Some(reads) = &action.reads {
            for read in reads {
                if !label(&read.key) { return Err(Error::Malformed); }
                let Some((id, bytes)) = read.digest.and_then(|id| objects.get(&id).map(|b| (id, *b))) else {
                    result.gaps.push(Gap::MissingResource(order, read.key.clone()));
                    continue;
                };
                if checked.insert(id) && digest(bytes) != id {
                    return Err(Error::Content);
                }
            }
        } else {
            result.gaps.push(Gap::UnknownReads(order));
        }
        if let Some(bytes) = objects.get(&action.digest) {
            if checked.insert(action.digest) && digest(bytes) != action.digest {
                return Err(Error::Content);
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = outputs.entry(action.digest) {
                entry.insert(std::str::from_utf8(bytes).map_err(|_| Error::Content)?);
            }
        }
        if result.generated.insert(action.output.clone(), action.digest)
            .is_some_and(|previous| previous != action.digest)
        {
            return Err(Error::Content);
        }
        if let Some(text) = outputs.get(&action.digest) {
            span(text, &action.emitted)?;
        } else {
            result.gaps.push(Gap::MissingOutput(action.output.clone()));
        }
        for &index in &action.mappings {
            let mapping = expansions.get(index).ok_or(Error::Mapping)?;
            if mapping.generated != action.output || !inside(&action.emitted, &mapping.generated_span) {
                return Err(Error::Mapping);
            }
            if let Some(text) = outputs.get(&action.digest) {
                span(text, &mapping.generated_span)?;
            }
            linked[index] = true;
        }
        result.steps.insert(order, Step { action, depth });
    }
    for (index, found) in linked.into_iter().enumerate() {
        if !found { result.gaps.push(Gap::UnlinkedMapping(index)); }
    }
    result.origins = origins::Origins::build(&result, &outputs)?;
    Ok(result)
}
