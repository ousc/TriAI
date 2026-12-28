//! The compiler's single-origin API deliberately rejects ambiguous spans.
//! S03 keeps every reported contribution instead. A call site or an argument
//! is never substituted for a missing source anchor.
use super::{Collection, Error, Id, Step, digest, inside, label, span};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mapping {
    pub index: usize,
    pub source: Id,
    pub input: Option<Range<usize>>,
    pub output: String,
    pub digest: Id,
    pub generated: Range<usize>,
    /// Empty when only a compiler mapping was recorded. Index order in
    /// the report cannot establish which expansion call produced it.
    pub actions: BTreeSet<u64>,
}

type Intervals = BTreeMap<(usize, usize), Vec<usize>>;

/// Frozen at intake, independent of the caller's editable report view.
#[derive(Debug)]
pub struct Origins {
    invocation: Id,
    report: Id,
    trace: Option<Id>,
    verified: BTreeSet<Id>,
    mappings: BTreeMap<usize, Mapping>,
    inputs: Intervals,
    outputs: BTreeMap<String, Intervals>,
}

impl Origins {
    pub(super) fn mapping(&self, index: usize) -> Option<&Mapping> {
        self.mappings.get(&index)
    }

    pub(super) fn empty() -> Self {
        Self {
            invocation: [0; 32],
            report: [0; 32],
            trace: None,
            verified: BTreeSet::new(),
            mappings: BTreeMap::new(),
            inputs: Intervals::new(),
            outputs: BTreeMap::new(),
        }
    }

    pub(super) fn build(
        collection: &Collection,
        outputs: &BTreeMap<Id, &str>,
    ) -> Result<Self, Error> {
        let mut origins = Self {
            invocation: collection.invocation,
            report: collection.report,
            trace: collection.trace,
            verified: outputs.keys().copied().collect(),
            ..Self::empty()
        };
        for (index, entry) in collection.expansions.iter().enumerate() {
            let Some(&digest) = collection.generated.get(&entry.generated) else { continue };
            let Some(text) = outputs.get(&digest) else { continue };
            // Intermediate outputs can arrive through the action archive
            // after the compiler report was checked.
            span(text, &entry.generated_span)?;
            let range = &entry.generated_span;
            origins.outputs.entry(entry.generated.clone()).or_default()
                .entry((range.start, range.end)).or_default().push(index);
            if let Some(input) = &entry.source {
                origins.inputs.entry((input.start, input.end)).or_default().push(index);
            }
            origins.mappings.insert(index, Mapping {
                index,
                source: collection.source,
                input: entry.source.clone(),
                output: entry.generated.clone(),
                digest,
                generated: range.clone(),
                actions: BTreeSet::new(),
            });
        }
        for step in collection.steps() {
            for i in &step.action.mappings {
                if let Some(mapping) = origins.mappings.get_mut(i) {
                    mapping.actions.insert(step.action.order);
                }
            }
        }
        Ok(origins)
    }

    /// Coordinates are absolute half-open byte ranges within this invocation.
    /// A match returns the entire reported pair; never interpolate subranges.
    pub fn input(&self, range: Range<usize>) -> impl Iterator<Item = &Mapping> {
        self.inputs.get(&(range.start, range.end)).into_iter().flatten()
            .map(|index| &self.mappings[index])
    }

    pub fn output(&self, name: &str, range: Range<usize>) -> impl Iterator<Item = &Mapping> {
        self.outputs.get(name).and_then(|spans| spans.get(&(range.start, range.end)))
            .into_iter().flatten().map(|index| &self.mappings[index])
    }
}

/// The call identity is the authenticated trace plus its unique order.
/// Local offsets apply to the action's emitted span, not the whole file.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct NodeKey {
    pub invocation: Id,
    pub report: Id,
    pub trace: Id,
    pub order: u64,
    pub depth: usize,
    pub start: usize,
    pub end: usize,
    pub role: String,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Precision {
    ActionOnly,
    Partial,
    /// All exact links for this action have anchors. This says nothing
    /// about completeness of the compiler's coverage outside these links.
    Mapped,
}

#[derive(Debug)]
pub struct GeneratedNode<'a> {
    pub key: NodeKey,
    pub action: &'a Step,
    pub precision: Precision,
    /// Includes missing anchors explicitly. Never choose the first of
    /// multiple origins as a unique declaration source.
    pub mappings: Vec<&'a Mapping>,
}

/// One verified output can serve all syntax nodes in the same parser pass.
pub struct Output<'a, 'text> {
    collection: &'a Collection,
    text: &'text str,
    digest: Id,
}

impl Collection {
    pub fn origins(&self) -> &Origins {
        &self.origins
    }

    pub fn checked_output<'text>(&self, text: &'text str) -> Result<Output<'_, 'text>, Error> {
        let digest = digest(text.as_bytes());
        if !self.origins.verified.contains(&digest) {
            return Err(Error::Content);
        }
        Ok(Output { collection: self, text, digest })
    }

    /// The parser supplies a role and an absolute range from this exact
    /// generated buffer. Trace-backed calls remain distinct even if they
    /// emit identical bytes at identical positions. Use ancestry(order)
    /// for the enclosing calls and their recorded arguments and reads.
    pub fn node(
        &self,
        order: u64,
        generated: &str,
        range: Range<usize>,
        role: &str,
    ) -> Result<GeneratedNode<'_>, Error> {
        self.checked_output(generated)?.node(order, range, role)
    }
}

impl<'a> Output<'a, '_> {
    pub fn node(
        &self,
        order: u64,
        range: Range<usize>,
        role: &str,
    ) -> Result<GeneratedNode<'a>, Error> {
        let step = self.collection.steps.get(&order).ok_or(Error::Order)?;
        let action = &step.action;
        let origins = self.collection.origins();
        let trace = origins.trace.ok_or(Error::Unauthorized)?;
        if !label(role) || role.trim() != role {
            return Err(Error::Malformed);
        }
        if self.digest != action.digest {
            return Err(Error::Content);
        }
        if !inside(&action.emitted, &range) {
            return Err(Error::Range);
        }
        span(self.text, &range)?;
        let key = NodeKey {
            invocation: origins.invocation,
            report: origins.report,
            trace,
            order,
            depth: step.depth,
            start: range.start - action.emitted.start,
            end: range.end - action.emitted.start,
            role: role.to_owned(),
        };
        let mappings: Vec<_> = origins.output(&action.output, range)
            .filter(|m| m.actions.contains(&order)).collect();
        let anchors = mappings.iter().filter(|m| m.input.is_some()).count();
        let precision = if anchors == 0 {
            Precision::ActionOnly
        } else if anchors < mappings.len() {
            Precision::Partial
        } else {
            Precision::Mapped
        };
        Ok(GeneratedNode { key, action: step, precision, mappings })
    }
}
