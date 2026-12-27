use crate::{
    compiler::{Archive, bridge::Accepted, delivery::{self, Delivery, Pinned, Sidecar}},
    contract::Language,
    imports::{Resolution, Trace},
    nodes::children,
    projection::Error,
    publish::Key,
    syntax::{Parsed, Syntax, Version},
    workspace::{capture::{Capture, File}, manifest::Manifest},
};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use sha2::{Digest, Sha256};
use tree_sitter::Node;
use triai_core::{package::{Nat, identity_key}, workspace::Snapshot};

pub fn project(
    workspace: &Snapshot,
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
) -> Result<Resolution, Error> {
    crate::imports::project(
        Language::ArkTs,
        workspace,
        archive,
        source,
        sidecar,
    )
}

/// For a declaration both ranges point at the declared identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub file: File,
    pub name: Range<usize>,
    pub exposed: Range<usize>,
}

pub struct NamedImports {
    pub delivery: Delivery,
    /// Import, forwarding clauses in order, and the terminal declaration.
    pub origins: BTreeMap<Nat, Vec<Origin>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verified {
    pub origins: BTreeMap<Nat, Vec<Origin>>,
    /// Only references that are direct call tokens in the same source tree.
    /// Neither a named import nor a spelling match alone is a call.
    pub calls: BTreeMap<Nat, NamedCall>,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct NamedCall {
    pub site: Key,
    pub reference: Key,
    pub declaration: Key,
    pub span: Range<usize>,
}

// Use the same slot, path, blob and local occurrence convention as the
// syntax publisher. A local ID by itself has no meaning across files.
struct Positions<'a> {
    tag: String,
    blob: String,
    locations: crate::contract::location::File<'a>,
}

impl<'a> Positions<'a> {
    fn new(workspace: &'a Capture, file: &File) -> Option<Self> {
        let bytes = workspace.source(file.slot.as_deref(), &file.path)?;
        Some(Self {
            tag: serde_json::to_string(&(&file.slot, &file.path)).ok()?,
            blob: identity_key(&[format!("{:x}", Sha256::digest(bytes))]),
            locations: crate::contract::location::File::new(
                1.into(), bytes, &(bytes.len() as u64).into(),
            ).ok()?,
        })
    }

    fn occurrence(&self, span: &Range<usize>, role: &str) -> Result<Key, delivery::Error> {
        let (local, _) = self.locations.occurrence(&1.into(), 0.into(), span.clone(), role, 0)
            .map_err(|_| delivery::Error::Stale)?;
        Ok(("occurrence".into(), identity_key(&[&self.tag, &self.blob, &local])))
    }
}

#[derive(Clone)]
struct Binding {
    // A separate export clause can expose either a local declaration or
    // a named import. Keep both tokens, even when the names agree.
    via: Option<Origin>,
    origin: Origin,
    from: Option<(String, String)>,
}

#[derive(Default)]
struct Surface {
    imports: BTreeMap<String, Binding>,
    exports: BTreeMap<String, Binding>,
    calls: BTreeMap<(usize, usize), Range<usize>>,
}

fn token<'a>(node: Node<'_>, text: &'a str) -> Option<&'a str> {
    let value = text.get(node.byte_range())?;
    (node.kind() == "identifier" && !value.contains('\\')).then_some(value)
}

fn has(node: Node<'_>, kind: &str) -> bool {
    (0..node.child_count()).filter_map(|i| node.child(i)).any(|n| n.kind() == kind)
}

fn surface(parsed: &Parsed, file: &File) -> Option<Surface> {
    let root = parsed.tree().root_node();
    if root.kind() != "program" || root.has_error() || !parsed.diagnostics().is_empty() {
        return None;
    }
    let text = parsed.source();
    let mut out = Surface::default();
    let mut functions = BTreeMap::new();
    let mut pending = Vec::new();
    for call in super::syntax::extract(parsed).ok()?.calls {
        if call.receiver.is_none()
            && out.calls.insert((call.reference.start, call.reference.end), call.full).is_some()
        { return None; }
    }
    for stmt in children(root) {
        if stmt.kind() == "function_declaration" || stmt.kind() == "export_statement"
            && stmt.child_by_field_name("declaration").is_some()
        {
            let exported = stmt.kind() == "export_statement";
            let decl = if exported {
                if has(stmt, "type") || has(stmt, "default") { return None; }
                stmt.child_by_field_name("declaration")?
            } else { stmt };
            if decl.kind() != "function_declaration" { return None; }
            let id = decl.child_by_field_name("name")?;
            let name = token(id, text)?.to_owned();
            let origin = Origin { file: file.clone(), name: id.byte_range(), exposed: id.byte_range() };
            let binding = Binding { via: None, origin, from: None };
            if functions.insert(name.clone(), binding.clone()).is_some() { return None; }
            if exported && out.exports.insert(name, binding).is_some() { return None; }
            continue;
        }
        let import = match stmt.kind() {
            "import_statement" => true,
            "export_statement" => false,
            _ => continue,
        };
        if has(stmt, "type") || has(stmt, "default") { return None; }
        let module = match stmt.child_by_field_name("source") {
            Some(literal) if literal.kind() == "string" => {
                let raw = text.get(literal.byte_range())?;
                let module = raw.get(1..raw.len().checked_sub(1)?)?;
                if module.is_empty() || module.contains('\\') { return None; }
                Some(module)
            }
            None if !import && !has(stmt, "from") => None,
            _ => return None,
        };
        let (list, kind, map) = if import {
            let clause = children(stmt).find(|n| n.kind() == "import_clause")?;
            if has(clause, "type") || children(clause).count() != 1 { return None; }
            let list = children(clause).find(|n| n.kind() == "named_imports")?;
            (list, "import_specifier", &mut out.imports)
        } else {
            let list = children(stmt).find(|n| n.kind() == "export_clause")?;
            (list, "export_specifier", &mut out.exports)
        };
        for spec in children(list) {
            if spec.kind() != kind || has(spec, "type") { return None; }
            let id = spec.child_by_field_name("name")?;
            let alias = spec.child_by_field_name("alias").unwrap_or(id);
            let origin = Origin { file: file.clone(), name: id.byte_range(), exposed: alias.byte_range() };
            let name = token(id, text)?.to_owned();
            let exposed = token(alias, text)?.to_owned();
            if let Some(module) = module {
                let binding = Binding { via: None, origin, from: Some((module.into(), name)) };
                if map.insert(exposed, binding).is_some() { return None; }
            } else {
                pending.push((name, exposed, origin));
            }
        }
    }
    if functions.keys().any(|name| out.imports.contains_key(name)) { return None; }
    // Export clauses do not create local bindings. Resolve only against
    // declarations and imports, independently of their textual order.
    for (name, exposed, origin) in pending {
        let mut binding = functions.get(&name).or_else(|| out.imports.get(&name))?.clone();
        binding.via = Some(origin);
        if out.exports.insert(exposed, binding).is_some() { return None; }
    }
    Some(out)
}

fn read_tree(parser: &mut Syntax, workspace: &Capture, file: &File) -> Option<Parsed> {
    let bytes = workspace.source(file.slot.as_deref(), &file.path)?;
    let version = Version {
        file: serde_json::to_vec(&(&file.slot, &file.path)).ok()?,
        revision: workspace.snapshot().fingerprint(),
    };
    parser.parse(version, bytes, None).ok()
}

/// Verify authenticated compiler traces against pinned ArkTS syntax.
/// Manifest option arkts.entries contains [slot,module,path] triples.
/// Preserve spelling diagnostics. No scope-completeness certificate is issued.
pub fn project_named(
    workspace: &Capture,
    file: &File,
    manifest: &Manifest,
    language: tree_sitter::Language,
    accepted: &Accepted,
    sidecar: Sidecar<'_>,
    authorize: impl FnOnce(&Archive, &Sidecar<'_>) -> bool,
) -> Result<NamedImports, delivery::Error> {
    let bad = delivery::Error::Stale;
    if sidecar.kind != delivery::Kind::Imports { return Err(bad); }
    let invocation = &accepted.archive().invocation;
    let pinned = Pinned::open(workspace, file, manifest, Language::ArkTs,
        &invocation.producer, &invocation.version).map_err(|_| delivery::Error::Stale)?;
    let delivery = pinned.with_arkts(language)?.project(accepted, sidecar, authorize)?;
    let origins = delivery.named.origins.clone();
    Ok(NamedImports { delivery, origins })
}

pub(crate) fn verify(
    workspace: &Capture,
    file: &File,
    manifest: &Manifest,
    language: tree_sitter::Language,
    imports: &[Trace],
    dictionary: &BTreeMap<Nat, Key>,
    report: &mut crate::contract::Report,
) -> Result<Verified, delivery::Error> {
    let bad = delivery::Error::Stale;
    let mut verified = Verified::default();
    let entries: Vec<(String, String, String)> = manifest.options.get("arkts.entries")
        .and_then(|s| serde_json::from_str(s).ok()).ok_or(delivery::Error::MissingInputs)?;
    let mut paths = BTreeMap::new();
    for (slot, module, path) in entries {
        if workspace.snapshot().dependency(&slot).is_none() || module.trim().is_empty()
            || !path.ends_with(".ets") || path.contains(['\\', '\0', ':'])
            || path.split('/').any(|p| matches!(p, "" | "." | "..") || p.eq_ignore_ascii_case(".git"))
            || paths.insert((slot, module), path.into_bytes()).is_some()
        { return Err(bad); }
    }
    let mut parser = super::syntax::load(language).map_err(|_| delivery::Error::Stale)?;
    let tree = read_tree(&mut parser, workspace, file).ok_or(delivery::Error::Stale)?;
    let root = surface(&tree, file).ok_or(delivery::Error::Stale)?;
    let caller = Positions::new(workspace, file).ok_or(delivery::Error::Stale)?;
    let mut positions = BTreeMap::new();
    let mut surfaces: BTreeMap<File, Surface> = BTreeMap::new();
    // Pinned::open checked the configuration against this manifest. With
    // directed mounts a valid slot alone does not authorize a cross-slot hop.
    type Directed = (String, Vec<u8>, BTreeMap<String, Option<String>>);
    let directed = serde_json::from_slice::<Directed>(&workspace.snapshot().inputs().configuration)
        .ok().filter(|(tag, _, _)| tag == "bindings/1").map(|(_, _, parents)| parents);
    let mut claimed = BTreeSet::new();
    let mut hidden_aliases = BTreeSet::new();
    for trace in imports {
        // Matching bytes inside comments, strings or a longer identifier
        // cannot identify an import usage, even in an authorized sidecar.
        let node = tree.tree().root_node().descendant_for_byte_range(trace.span.start, trace.span.end)
            .ok_or(delivery::Error::Stale)?;
        if node.byte_range() != trace.span || token(node, tree.source()) != Some(trace.local_name.as_str()) {
            return Err(bad);
        }
        let mut link = root.imports.get(&trace.local_name).ok_or(delivery::Error::Stale)?.clone();
        let mut route = vec![link.origin.clone()];
        let mut visited = BTreeSet::from([file.clone()]);
        for key in &trace.path {
            let Some((module, name)) = &link.from else { return Err(bad); };
            if module != &key.module || name != &key.name { return Err(bad); }
            let source = &link.origin.file.slot;
            if source.as_ref() != Some(&key.slot)
                && directed.as_ref().is_some_and(|parents| parents.get(&key.slot) != Some(source))
            { return Err(bad); }
            let path = paths.get(&(key.slot.clone(), key.module.clone()))
                .ok_or(delivery::Error::MissingInputs)?;
            let target = File { slot: Some(key.slot.clone()), path: path.clone() };
            if !visited.insert(target.clone()) { return Err(bad); }
            let entry = match surfaces.entry(target.clone()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let parsed = read_tree(&mut parser, workspace, &target).ok_or(delivery::Error::Stale)?;
                    e.insert(surface(&parsed, &target).ok_or(delivery::Error::Stale)?)
                }
            };
            link = entry.exports.get(name).ok_or(delivery::Error::Stale)?.clone();
            if let Some(via) = &link.via { route.push(via.clone()); }
            route.push(link.origin.clone());
        }
        if link.from.is_some() { return Err(bad); }
        let position = (trace.span.start, trace.span.end);
        if !claimed.insert(position) { return Err(bad); }
        // The sidecar indexes public names. A local export can hide an
        // extra rename even when all those public names are identical.
        // Never publish an ordinary name-lookup path for that case.
        if trace.path.iter().all(|key| key.name == trace.local_name) {
            for step in &route {
                if step.name == step.exposed { continue; }
                let bytes = workspace.source(step.file.slot.as_deref(), &step.file.path)
                    .ok_or(delivery::Error::Stale)?;
                if bytes.get(step.name.clone()).ok_or(delivery::Error::Stale)?
                    != bytes.get(step.exposed.clone()).ok_or(delivery::Error::Stale)?
                {
                    hidden_aliases.insert(position);
                    crate::projection::gap(report, &trace.span, "alias requires explicit spelling resolution");
                    break;
                }
            }
        }
        if let Some(span) = root.calls.get(&position) {
            let reference = caller.occurrence(&trace.span, "ref")?;
            let target = match positions.entry(link.origin.file.clone()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(Positions::new(workspace, &link.origin.file).ok_or(delivery::Error::Stale)?)
                }
            };
            let declaration = target.occurrence(&link.origin.name, "decl")?;
            // No fallback from a missing occurrence to nearest text or to
            // another reference with the same local alias.
            if dictionary.get(&trace.reference) == Some(&reference)
                && dictionary.get(&trace.declaration) == Some(&declaration)
            {
                let site = caller.occurrence(span, "call")?;
                verified.calls.insert(trace.reference.clone(), NamedCall {
                    site, reference, declaration, span: span.clone(),
                });
            }
        }
        if verified.origins.insert(trace.reference.clone(), route).is_some() { return Err(bad); }
    }
    report.facts.retain(|((predicate, _), span)| {
        predicate != "scopeLink" || !hidden_aliases.contains(&(span.start, span.end))
    });
    Ok(verified)
}
