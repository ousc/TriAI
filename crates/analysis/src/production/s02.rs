//! Package observations, before lookup or dispatch. Only the host provides
//! compilation inputs, grammar and the independent native run verifier.
pub mod resolve;
pub mod flow;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;
use crate::{
    compiler::{Invocation, bridge::{self, Accepted}, delivery::{Observed, Pinned}},
    contract::{Language, Report},
    nodes::{Extraction, Span},
    symbols::{self, Key},
    syntax::{self, Syntax, Version},
    workspace::{capture::{Capture, File}, manifest::Manifest},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

/// Ordered inputs from the actual compile action. Neither the extension
/// inventory nor a package manager's dependency list defines this set.
pub struct Unit<'a> {
    pub workspace: &'a Capture,
    pub manifest: &'a Manifest,
    pub package: &'a str,
    pub files: &'a [File],
    pub language: Language,
    pub producer: &'a str,
    pub version: &'a str,
}

pub struct Input<'a> {
    pub file: &'a File,
    pub invocation: Invocation,
    pub source: &'a [u8],
}

/// The bytes actually consumed by the native frontend, not bytes copied
/// from Input by the collector. Missing output is represented by absence.
pub struct Output {
    pub source: Vec<u8>,
    pub native: Vec<u8>,
    pub export: Vec<u8>,
    pub generated: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unit,
    Input(bridge::Error),
    UnexpectedFile,
    Grammar(syntax::Error),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Gap {
    Missing,
    Rejected(bridge::Error),
    Syntax(syntax::Error),
}

pub struct Package {
    pub fingerprint: [u8; 32],
    pub inputs: Vec<(File, Invocation)>,
    /// Includes partial runs. archive().gaps and uncovered() remain attached
    /// even when the syntax pass was interrupted or produced no declarations.
    pub compiler: BTreeMap<File, Accepted>,
    pub syntax: BTreeMap<File, Source>,
    pub gaps: BTreeMap<File, Gap>,
    pub dictionary: BTreeMap<Key, Nat>,
}

pub struct Source {
    pub file: Nat,
    /// Structural observations only. lexical and scopeLink retain nesting,
    /// exported retains visibility. Equal names do not merge occurrences.
    pub lexical: Report,
    pub nodes: Extraction,
    pub imports: Vec<Span>,
    pub exports: Vec<Span>,
    /// Exact receiver range -> indices into this file's native symbol list.
    /// Multiple constraints are retained; no unique dispatch is inferred.
    pub receivers: BTreeMap<(usize, usize), Vec<usize>>,
}

fn identity(context: &[u8; 32], kind: &str, value: &str) -> Nat {
    let mut hash = Sha256::new();
    hash.update(context);
    hash.update(kind);
    hash.update([0]);
    hash.update(value);
    let mut id = Nat::from(1);
    for byte in hash.finalize() {
        id.0 <<= 8usize;
        id.0 += u32::from(byte);
    }
    id
}

fn syntax_source(
    parser: &mut Syntax,
    context: &[u8; 32],
    dictionary: &mut BTreeMap<Key, Nat>,
    input: &Input<'_>,
    accepted: &Accepted,
) -> Result<Source, syntax::Error> {
    let archive = accepted.archive();
    let file = identity(context, "file", &input.invocation.source_key);
    let parsed = parser.parse(Version {
        file: file.0.to_bytes_be(),
        revision: format!("{:x}", Sha256::digest(input.source)),
    }, input.source, None)?;
    let mut nodes = match archive.language {
        Language::ArkTs => crate::arkts::syntax::extract(&parsed)?,
        Language::Cangjie => crate::cangjie::syntax::extract(&parsed)?,
    };
    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut stack = vec![parsed.tree().root_node()];
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_extra() || node.is_missing() {
            continue;
        }
        match node.kind() {
            "import_statement" | "import_header" | "import_declaration" | "import_definition"
                if !node.has_error() => imports.push(node.byte_range()),
            "export_statement" if !node.has_error() => exports.push(node.byte_range()),
            _ => stack.extend(crate::nodes::children(node).rev()),
        }
    }

    let mut receivers = BTreeMap::new();
    for span in nodes.calls.iter().filter_map(|c| c.receiver.as_ref())
        .chain(nodes.members.iter().map(|m| &m.receiver))
    {
        receivers.entry((span.start, span.end)).or_insert_with(Vec::new);
    }
    let mut located = BTreeSet::new();
    for (index, symbol) in archive.report.symbols.iter().enumerate() {
        let key = (symbol.span.start, symbol.span.end);
        located.insert(key);
        if symbol.resolved_type.as_ref().is_some_and(|ty| !ty.trim().is_empty())
            && let Some(indices) = receivers.get_mut(&key)
        {
            indices.push(index);
        }
    }
    let mut local = BTreeMap::new();
    let mut lexical = symbols::collect(&parsed, nodes.clone(), archive.language, file.clone(), |key| {
        if let Some(id) = dictionary.get(&key) {
            return id.clone();
        }
        let (kind, value) = match &key {
            Key::Name(s) => ("name", s.as_str()),
            Key::Scope(s) => ("scope", s.as_str()),
            Key::Namespace(s) => ("namespace", *s),
            Key::Occurrence(s) => ("occurrence", s.as_str()),
        };
        let id = identity(context, kind, value);
        local.entry(key).or_insert(id).clone()
    });
    if !archive.report.success {
        // Structural containment remains inspectable. Do not turn syntax-only
        // names into observations of a partially analysed compilation.
        let observed = |s: &Span| located.contains(&(s.start, s.end));
        lexical.facts.retain(|((relation, _), span)| {
            matches!(relation.as_str(), "scopeFile" | "scopeLink") ||
                (relation != "bodyScope" && observed(span))
        });
        nodes.declarations.retain(|d| observed(&d.name));
        nodes.calls.retain(|c| observed(&c.reference));
        nodes.members.retain(|m| observed(&m.property));
        nodes.decorators.retain(observed);
        imports.clear();
        exports.clear();
        receivers.retain(|key, indices| located.contains(key) && !indices.is_empty());
        let used: BTreeSet<_> = lexical.facts.iter()
            .flat_map(|((_, args), _)| args.iter().cloned()).collect();
        local.retain(|_, id| used.contains(id));
    }
    dictionary.extend(local);
    Ok(Source {file, lexical, nodes, imports, exports, receivers})
}

/// Run the frontend once with the complete ordered batch. The verifier must
/// authenticate each receipt against that same package run, not just a file
/// digest or the invocation echoed in the export.
pub fn collect(
    unit: Unit<'_>,
    grammar: tree_sitter::Language,
    frontend: impl FnOnce([u8; 32], &[Input<'_>]) -> BTreeMap<File, Output>,
    mut authorize: impl FnMut([u8; 32], &Invocation, &[u8]) -> bool,
) -> Result<Package, Error> {
    if unit.package.trim().is_empty() || unit.package.chars().any(char::is_control)
        || unit.files.is_empty()
    {
        return Err(Error::Unit);
    }
    let mut seen = BTreeSet::new();
    let mut inputs = Vec::new();
    let mut pins = Vec::new();
    let mut hash = Sha256::new();
    hash.update(b"triai-package-observations/1\0");
    hash.update((unit.package.len() as u64).to_be_bytes());
    hash.update(unit.package);
    for file in unit.files {
        if !seen.insert(file) {
            return Err(Error::Unit);
        }
        let pin = Pinned::open(unit.workspace, file, unit.manifest, unit.language,
            unit.producer, unit.version).map_err(Error::Input)?;
        let invocation = pin.request().map_err(Error::Input)?.invocation().clone();
        hash.update(invocation.fingerprint());
        let source = unit.workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Unit)?;
        inputs.push(Input {file, invocation, source});
        pins.push(pin);
    }
    let mut parser = match unit.language {
        Language::ArkTs => crate::arkts::syntax::load(grammar),
        Language::Cangjie => crate::cangjie::syntax::load(grammar),
    }.map_err(Error::Grammar)?;
    let fingerprint = hash.finalize().into();
    let mut outputs = frontend(fingerprint, &inputs);
    if outputs.keys().any(|file| !seen.contains(file)) {
        return Err(Error::UnexpectedFile);
    }
    let mut package = Package {
        fingerprint, inputs: Vec::new(), compiler: BTreeMap::new(), syntax: BTreeMap::new(),
        gaps: BTreeMap::new(), dictionary: BTreeMap::new(),
    };
    for (input, pin) in inputs.into_iter().zip(pins) {
        let file = input.file;
        package.inputs.push((file.clone(), input.invocation.clone()));
        let Some(output) = outputs.remove(file) else {
            package.gaps.insert(file.clone(), Gap::Missing);
            continue;
        };
        let observed = Observed {file, source: &output.source, native: &output.native,
            export: &output.export, generated: output.generated};
        let accepted = match pin.collect(observed, |call, receipt| authorize(fingerprint, call, receipt)) {
            Ok(value) => value,
            Err(error) => {
                package.gaps.insert(file.clone(), Gap::Rejected(error));
                continue;
            }
        };
        match syntax_source(&mut parser, &fingerprint, &mut package.dictionary, &input, &accepted) {
            Ok(source) => { package.syntax.insert(file.clone(), source); }
            Err(error) => { package.gaps.insert(file.clone(), Gap::Syntax(error)); }
        }
        package.compiler.insert(file.clone(), accepted);
    }
    Ok(package)
}
