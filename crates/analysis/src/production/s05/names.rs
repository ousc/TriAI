//! Reverse slices of ArkTS/JS string expressions in a pinned syntax tree.
//! Identifier binding comes from the host resolver, not spelling or proximity.
//! Search records retain both hits and misses in the loader's declared order.
use super::{Error, Report};
use crate::{nodes::children, syntax::{Parsed, Version}};
use serde::Deserialize;
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use tree_sitter::Node;

const MAX_CASES: usize = 128;
const MAX_TEXT: usize = 4096;
const MAX_NODES: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    Literal(String),
    Open { prefix: String, suffix: String },
    Unknown,
}

impl Pattern {
    fn ends(&self) -> (&str, &str) {
        match self {
            Self::Literal(s) => (s, s),
            Self::Open { prefix, suffix } => (prefix, suffix),
            Self::Unknown => ("", ""),
        }
    }

    fn concat(&self, other: &Self) -> Self {
        let (a, b) = self.ends();
        let (c, d) = other.ends();
        let left = matches!(self, Self::Literal(_));
        let right = matches!(other, Self::Literal(_));
        if left && right {
            return Self::Literal(format!("{a}{c}"));
        }
        let prefix = if left { format!("{a}{c}") } else { a.into() };
        let suffix = if right { format!("{b}{d}") } else { d.into() };
        if prefix.is_empty() && suffix.is_empty() {
            Self::Unknown
        } else {
            Self::Open { prefix, suffix }
        }
    }

    pub(super) fn accepts(&self, name: &str) -> bool {
        match self {
            Self::Literal(s) => name == s,
            Self::Open { prefix, suffix } => name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix) && name.ends_with(suffix),
            Self::Unknown => true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Case {
    pub pattern: Pattern,
    /// Condition expression ranges with their required truth values.
    pub guards: BTreeMap<(usize, usize), bool>,
}

fn one(pattern: Pattern) -> Vec<Case> {
    vec![Case { pattern, guards: BTreeMap::new() }]
}

#[derive(Debug)]
pub struct Slice {
    pub version: Version,
    pub expression: Range<usize>,
    pub reads: BTreeSet<(usize, usize)>,
    pub cases: Vec<Case>,
    pub limited: bool,
}

struct Folder<'a, F> {
    parsed: &'a Parsed,
    resolve: F,
    reads: BTreeSet<(usize, usize)>,
    fuel: usize,
    limited: bool,
}

fn exact<'a>(parsed: &'a Parsed, range: &Range<usize>) -> Option<Node<'a>> {
    if range.is_empty() || parsed.source().get(range.clone()).is_none() { return None; }
    let node = parsed.tree().root_node().named_descendant_for_byte_range(range.start, range.end)?;
    (node.byte_range() == *range && !node.has_error() && !node.is_missing()).then_some(node)
}

fn literal(text: &str) -> Option<String> {
    if text.len() < 2 || text.len() > MAX_TEXT + 2 { return None; }
    if text.starts_with('"') { return serde_json::from_str(text).ok(); }
    let value = text.strip_prefix('\'')?.strip_suffix('\'')?;
    (!value.contains('\\')).then(|| value.to_owned())
}

impl<F: Fn(Range<usize>) -> Option<Range<usize>>> Folder<'_, F> {
    fn limit(&mut self) -> Vec<Case> {
        self.limited = true;
        one(Pattern::Unknown)
    }

    fn product(&mut self, left: Vec<Case>, right: Vec<Case>) -> Vec<Case> {
        if left.len() * right.len() > MAX_CASES { return self.limit(); }
        let mut result = Vec::new();
        for a in left {
            for b in &right {
                if b.guards.iter().any(|(k, v)| a.guards.get(k).is_some_and(|w| v != w)) {
                    continue;
                }
                let pattern = a.pattern.concat(&b.pattern);
                let (prefix, suffix) = pattern.ends();
                if prefix.len().max(suffix.len()) > MAX_TEXT { return self.limit(); }
                let mut guards = a.guards.clone();
                guards.extend(b.guards.iter().map(|(&k, &v)| (k, v)));
                result.push(Case { pattern, guards });
            }
        }
        result
    }

    fn eval(&mut self, node: Node<'_>, depth: usize) -> Vec<Case> {
        if depth > 64 || self.fuel == 0 { return self.limit(); }
        self.fuel -= 1;
        self.reads.insert((node.start_byte(), node.end_byte()));
        let source = self.parsed.source();
        let field = |key: &str| node.child_by_field_name(key);
        let unknown = || one(Pattern::Unknown);
        match node.kind() {
            "string" => one(literal(&source[node.byte_range()])
                .map_or(Pattern::Unknown, Pattern::Literal)),
            "identifier" => {
                let Some(binding) = (self.resolve)(node.byte_range()) else { return unknown() };
                let Some(declaration) = exact(self.parsed, &binding) else { return unknown() };
                let Some(var) = declaration.parent() else { return unknown() };
                let Some(statement) = var.parent() else { return unknown() };
                let Some(value) = var.child_by_field_name("value") else { return unknown() };
                if var.kind() != "variable_declarator" || statement.kind() != "lexical_declaration"
                    || statement.child(0).is_none_or(|n| n.kind() != "const")
                    || var.child_by_field_name("name") != Some(declaration)
                    || source[binding.clone()] != source[node.byte_range()]
                    || value.end_byte() > node.start_byte() || statement.has_error()
                {
                    return unknown();
                }
                self.reads.insert((binding.start, binding.end));
                self.eval(value, depth + 1)
            }
            "parenthesized_expression" | "template_substitution" => {
                let mut parts = children(node);
                match (parts.next(), parts.next()) {
                    (Some(part), None) => self.eval(part, depth + 1),
                    _ => unknown(),
                }
            }
            "template_string" => {
                let mut out = one(Pattern::Literal(String::new()));
                let mut offset = node.start_byte() + 1;
                for part in children(node) {
                    if part.start_byte() != offset || self.fuel == 0 { return self.limit(); }
                    self.fuel -= 1;
                    offset = part.end_byte();
                    let next = match part.kind() {
                        "string_fragment" if part.byte_range().len() <= MAX_TEXT => {
                            one(Pattern::Literal(source[part.byte_range()].into()))
                        }
                        "template_substitution" => self.eval(part, depth + 1),
                        _ => unknown(),
                    };
                    out = self.product(out, next);
                }
                if offset + 1 != node.end_byte() { return unknown(); }
                out
            }
            "binary_expression" if field("operator").is_some_and(|op| op.kind() == "+") => {
                let (Some(left), Some(right)) = (field("left"), field("right")) else {
                    return unknown();
                };
                let a = self.eval(left, depth + 1);
                let b = self.eval(right, depth + 1);
                self.product(a, b)
            }
            "ternary_expression" => {
                let (Some(test), Some(yes), Some(no)) =
                    (field("condition"), field("consequence"), field("alternative"))
                else { return unknown() };
                let guard = (test.start_byte(), test.end_byte());
                self.reads.insert(guard);
                let mut cases = Vec::new();
                for (branch, polarity) in [(yes, true), (no, false)] {
                    if matches!((test.kind(), polarity), ("true", false) | ("false", true)) {
                        continue;
                    }
                    for mut case in self.eval(branch, depth + 1) {
                        case.guards.insert(guard, polarity);
                        cases.push(case);
                    }
                }
                if cases.len() > MAX_CASES { return self.limit(); }
                cases
            }
            _ => unknown(),
        }
    }
}

/// The resolver supplies the unique immutable declaration identifier for a
/// use in this same revision. Missing bindings remain open expressions.
pub fn fold(parsed: &Parsed, expression: Range<usize>,
    resolve: impl Fn(Range<usize>) -> Option<Range<usize>>) -> Result<Slice, Error>
{
    let root = exact(parsed, &expression).ok_or(Error::Decode)?;
    let mut folder = Folder {
        parsed, resolve, reads: BTreeSet::new(), fuel: MAX_NODES, limited: false,
    };
    let cases = folder.eval(root, 0);
    Ok(Slice { version: parsed.version().clone(), expression, reads: folder.reads,
        cases, limited: folder.limited })
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Root,
    Alias,
    Export,
    Own,
    Prototype,
}

/// Authorized loader records bind an alias to its resolved module identity,
/// not to a spelling to be looked up blindly in a different environment.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub layer: Layer,
    pub identity: String,
    /// False for unenumerated entries, proxies or unobserved loader hooks.
    pub complete: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    file: Vec<u8>,
    revision: String,
    expression: Range<usize>,
    // A frozen resolver context or receiver identity including generation.
    owner: String,
    scopes: Vec<Scope>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rank {
    First,
    Possible,
    Shadowed,
}

#[derive(Debug)]
pub struct Hit {
    pub entry: usize,
    pub rank: Rank,
}

#[derive(Debug)]
pub struct Visit {
    pub scope: usize,
    /// Empty identifies a negative probe in this exact inventory. It says
    /// nothing about the absence of names outside its coverage.
    pub hits: Vec<Hit>,
}

#[derive(Debug)]
pub struct Search {
    pub report: Report,
    pub owner: String,
    pub slice: Slice,
    pub scopes: Vec<Scope>,
    /// One ordered path per slice case, including shadowed entries.
    pub paths: Vec<Vec<Visit>>,
}

/// Host authorization covers both the exact receiver/loader incarnation
/// and its ordered, version-bound inventory. A root/alias chain resolves
/// module names; export/own/prototype chains resolve separate property
/// expressions. Results are candidates, never a unique dispatch proof.
pub fn search(
    slice: Slice,
    owner: &str,
    report: &Report,
    authorize: impl FnOnce(&Report, &str, &Version) -> bool,
) -> Result<Search, Error> {
    if !authorize(report, owner, &slice.version) { return Err(Error::Unauthorized); }
    let inventory: Inventory = report.declaration().map_err(|_| Error::Decode)?;
    if owner.trim().is_empty() || inventory.owner != owner || inventory.file != slice.version.file
        || inventory.revision != slice.version.revision || inventory.expression != slice.expression
        || inventory.scopes.is_empty()
    {
        return Err(Error::Stream);
    }
    let scopes = inventory.scopes;
    let module = matches!(scopes[0].layer, Layer::Root | Layer::Alias);
    let mut inherited = false;
    let mut budget = 1_000_000usize;
    for scope in &scopes {
        if scope.identity.trim().is_empty()
            || matches!(scope.layer, Layer::Root | Layer::Alias) != module
            || (inherited && scope.layer != Layer::Prototype)
            || scope.entries.iter().any(|e| e.target.trim().is_empty())
        {
            return Err(Error::Stream);
        }
        inherited |= scope.layer == Layer::Prototype;
        budget = budget.checked_sub((scope.entries.len() + 1).saturating_mul(slice.cases.len()))
            .ok_or(Error::Limit)?;
    }
    let mut paths = Vec::new();
    for case in &slice.cases {
        let mut prior: BTreeSet<&str> = BTreeSet::new();
        let mut open = false;
        let mut visits = Vec::new();
        for (index, scope) in scopes.iter().enumerate() {
            let mut counts = BTreeMap::new();
            for entry in &scope.entries {
                *counts.entry(entry.name.as_str()).or_insert(0usize) += 1;
            }
            let mut hits = Vec::new();
            for (entry, item) in scope.entries.iter().enumerate() {
                if !case.pattern.accepts(&item.name) { continue; }
                let rank = if prior.contains(item.name.as_str()) {
                    Rank::Shadowed
                } else if open || !scope.complete || counts[item.name.as_str()] > 1
                    || !matches!(case.pattern, Pattern::Literal(_))
                {
                    Rank::Possible
                } else {
                    Rank::First
                };
                hits.push(Hit { entry, rank });
            }
            // Peers at a single priority never shadow each other. Uncertain
            // or intercepted scopes cannot suppress subsequent candidates.
            if scope.complete {
                prior.extend(counts.into_keys());
            }
            open |= !scope.complete;
            visits.push(Visit { scope: index, hits });
        }
        paths.push(visits);
    }
    Ok(Search { report: report.clone(), owner: inventory.owner, slice, scopes, paths })
}
