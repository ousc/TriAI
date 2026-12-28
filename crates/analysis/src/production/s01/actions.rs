//! S01 build receipts. Consume a host-authenticated, completion-ordered
//! capture of observed process inputs and outputs. Declarations are consulted
//! for export scope only. A compile database alone is not an execution log.
//! Each report covers one fixed snapshot and one configured CMake directory.
use super::{safe, targets::{self, Link, Visibility}};
use crate::workspace::{capture::{Capture, File}, frozen::Frozen};
use crate::production::observation::Id;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Untrusted,
    Syntax,
    Snapshot,
    Declaration(targets::Error),
    InvalidAction(u64),
    Source(u64),
    Material(Id),
    WrongProducer(u64),
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind { Generate, Compile, Link }

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    /// Opaque archive-relative name, never opened on the host.
    pub path: String,
    pub digest: Id,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "origin", rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    Source { slot: Option<String>, path: String, digest: Id },
    Generated { order: u64, artifact: Artifact },
    External { artifact: Artifact },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub order: u64,
    pub kind: Kind,
    pub target: String,
    /// Target triple, not the architecture running the tool.
    pub platform: String,
    pub tool: Id,
    pub argv: Vec<String>,
    pub exit: i32,
    /// Actual reads in order, including repeated linker inputs.
    pub inputs: Vec<Input>,
    pub outputs: Vec<Artifact>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub snapshot: String,
    pub cmake: String,
    pub flags: BTreeMap<String, bool>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    pub platform: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Group {
    pub target: Target,
    pub tool: Id,
}

impl Action {
    fn key(&self) -> Target {
        Target { platform: self.platform.clone(), name: self.target.clone() }
    }
}

#[derive(Debug)]
pub struct Unit {
    pub order: u64,
    pub files: Vec<File>,
    pub generated: Vec<Artifact>,
    pub external: Vec<Artifact>,
}

#[derive(Debug)]
pub struct Build {
    pub report: Id,
    pub snapshot: String,
    /// Original capture order -> action, including failed attempts.
    pub actions: BTreeMap<u64, Action>,
    pub groups: BTreeMap<Group, Vec<u64>>,
    pub units: BTreeMap<Group, Vec<Unit>>,
    /// Exactly the successful linked outputs. Repeated builds retain all orders.
    pub products: BTreeMap<(Target, Artifact), Vec<u64>>,
    pub revisions: BTreeMap<File, String>,
    /// Direct public edges with declaration evidence. Physical reads remain
    /// in actions, including the private ones needed to reproduce a link.
    pub exports: BTreeMap<Target, BTreeMap<Target, Vec<Link>>>,
    pub unresolved: Vec<(Target, Link)>,
}

impl Build {
    /// A cycle does not add the root to its own export set.
    pub fn public_dependencies(&self, root: &Target) -> BTreeSet<Target> {
        let mut result = BTreeSet::new();
        let mut pending = vec![root.clone()];
        while let Some(key) = pending.pop() {
            if let Some(edges) = self.exports.get(&key) {
                for child in edges.keys() {
                    if child != root && result.insert(child.clone()) {
                        pending.push(child.clone());
                    }
                }
            }
        }
        result
    }

    /// Include intermediate generation steps and their cross-mount reads.
    pub fn provenance(&self, order: u64) -> Option<BTreeSet<u64>> {
        let mut result = BTreeSet::new();
        let mut pending = vec![order];
        while let Some(key) = pending.pop() {
            if !result.insert(key) { continue; }
            for input in &self.actions.get(&key)?.inputs {
                if let Input::Generated { order, .. } = input { pending.push(*order); }
            }
        }
        Some(result)
    }

    /// Physical provenance only. This includes private inputs and is not the
    /// public dependency closure. Keep slot identities even for equal commits.
    pub fn product_revisions(&self, order: u64) -> Option<BTreeMap<Option<String>, String>> {
        let link = self.actions.get(&order)?;
        if link.kind != Kind::Link || link.exit != 0 { return None; }
        let mut result = BTreeMap::new();
        for step in self.provenance(order)? {
            for input in &self.actions.get(&step)?.inputs {
                if let Input::Source { slot, path, .. } = input {
                    let file = File { slot: slot.clone(), path: path.as_bytes().to_vec() };
                    result.insert(slot.clone(), self.revisions.get(&file)?.clone());
                }
            }
        }
        Some(result)
    }
}

fn hash(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

fn label(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

struct Materials<'a> {
    bytes: &'a BTreeMap<Id, Vec<u8>>,
    checked: BTreeSet<Id>,
}

impl Materials<'_> {
    fn check(&mut self, id: Id) -> Result<(), Error> {
        if self.checked.insert(id) {
            let bytes = self.bytes.get(&id).ok_or(Error::Material(id))?;
            if hash(bytes) != id { return Err(Error::Material(id)); }
        }
        Ok(())
    }
}

fn collect(
    build: &mut Build,
    reads: &mut BTreeMap<Target, BTreeSet<Target>>,
    workspace: &Capture,
    materials: &mut Materials<'_>,
    action: Action,
) -> Result<(), Error> {
    let order = action.order;
    if build.actions.last_key_value().is_some_and(|(last, _)| *last >= order)
        || !label(&action.target) || !label(&action.platform)
        || action.argv.first().is_none_or(|s| !label(s))
        || action.argv.iter().any(|s| s.contains('\0'))
        || (action.exit == 0 && (action.outputs.is_empty()
            || (action.inputs.is_empty() && action.kind != Kind::Generate)))
    {
        return Err(Error::InvalidAction(order));
    }
    materials.check(action.tool)?;
    let group = Group { target: action.key(), tool: action.tool };
    let mut unit = Unit { order, files: Vec::new(), generated: Vec::new(), external: Vec::new() };
    let mut linked = BTreeSet::new();
    for input in &action.inputs {
        match input {
            Input::Source { slot, path, digest } => {
                let file = File { slot: slot.clone(), path: path.as_bytes().to_vec() };
                let snapshot = workspace.snapshot();
                let revision = match slot {
                    None => snapshot.root(),
                    Some(slot) => snapshot.dependency(slot).ok_or(Error::Source(order))?,
                };
                if !safe(path) || workspace.source(slot.as_deref(), &file.path).map(hash) != Some(*digest) {
                    return Err(Error::Source(order));
                }
                build.revisions.insert(file.clone(), revision.commit.clone());
                unit.files.push(file);
            }
            Input::External { artifact } => {
                if !safe(&artifact.path) { return Err(Error::InvalidAction(order)); }
                materials.check(artifact.digest)?;
                unit.external.push(artifact.clone());
            }
            Input::Generated { order: producer, artifact } => {
                let step = build.actions.get(producer).ok_or(Error::WrongProducer(order))?;
                if step.exit != 0 || step.platform != action.platform || !step.outputs.contains(artifact) {
                    return Err(Error::WrongProducer(order));
                }
                if action.kind == Kind::Link && step.kind == Kind::Link {
                    linked.insert(step.key());
                }
                unit.generated.push(artifact.clone());
            }
        }
    }
    let mut paths = BTreeSet::new();
    for output in &action.outputs {
        if !safe(&output.path) || !paths.insert(&output.path) {
            return Err(Error::InvalidAction(order));
        }
        materials.check(output.digest)?;
        if action.exit == 0 && action.kind == Kind::Link {
            build.products.entry((group.target.clone(), output.clone())).or_default().push(order);
        }
    }
    if action.exit == 0 {
        match action.kind {
            Kind::Compile => build.units.entry(group.clone()).or_default().push(unit),
            Kind::Link => {
                // Do not splice witnesses from different invocations. Only
                // common edges can be advertised for this target and platform.
                reads.entry(group.target.clone())
                    .and_modify(|previous| previous.retain(|t| linked.contains(t)))
                    .or_insert(linked);
            }
            Kind::Generate => {}
        }
        build.groups.entry(group).or_default().push(order);
    }
    build.actions.insert(order, action);
    Ok(())
}

fn visibility(
    build: &mut Build,
    declarations: &targets::Targets,
    reads: &BTreeMap<Target, BTreeSet<Target>>,
) -> Result<(), Error> {
    let mut remaining = 65_536usize;
    for (owner, selected) in reads {
        let Some(links) = declarations.links.get(&owner.name) else { continue };
        for link in links {
            remaining = remaining.checked_sub(1 + link.guards.len()).ok_or(Error::Limit)?;
            if link.visibility == Visibility::Private { continue; }
            let child = Target { name: link.name.clone(), platform: owner.platform.clone() };
            // INTERFACE advertises a selected target to consumers without
            // requiring that its bytes were read by the exporting linker.
            let bound = match link.visibility {
                Visibility::Public => selected.contains(&child),
                Visibility::Interface => reads.contains_key(&child),
                Visibility::Private => false,
            };
            if !bound || !declarations.inputs.contains_key(&link.name)
                || link.guards.iter().any(|g| declarations.flags.get(&g.option) != Some(&g.required))
            {
                build.unresolved.push((owner.clone(), link.clone()));
                continue;
            }
            build.exports.entry(owner.clone()).or_default()
                .entry(child).or_default().push(link.clone());
        }
    }
    Ok(())
}

/// expected must come from the authenticated build coordinator, not from the
/// report. Only the exact frozen build file for the selected root is accepted.
/// Materials are archived tools, external inputs and outputs keyed by SHA-256.
pub fn ingest(
    workspace: &Capture,
    frozen: &Frozen,
    raw: &[u8],
    expected: Id,
    objects: &BTreeMap<Id, Vec<u8>>,
) -> Result<Build, Error> {
    inspect(workspace, frozen, raw, expected, objects).map(|(build, _)| build)
}

pub(super) fn inspect(
    workspace: &Capture,
    frozen: &Frozen,
    raw: &[u8],
    expected: Id,
    objects: &BTreeMap<Id, Vec<u8>>,
) -> Result<(Build, targets::Targets), Error> {
    if raw.len() > 64 * 1024 * 1024 { return Err(Error::Limit); }
    if hash(raw) != expected { return Err(Error::Untrusted); }
    let trace: Trace = serde_json::from_slice(raw).map_err(|_| Error::Syntax)?;
    let snapshot = workspace.snapshot();
    if snapshot.fingerprint() != trace.snapshot
        || frozen.entry.mount != snapshot.inputs().root
        || frozen.revision.as_ref() != Some(snapshot.root())
        || !safe(&trace.cmake) || trace.actions.is_empty()
    {
        return Err(Error::Snapshot);
    }
    let declarations = targets::expand(frozen, &trace.cmake, &trace.flags).map_err(Error::Declaration)?;
    if workspace.source(None, declarations.declaration.as_bytes()).map(hash) != Some(declarations.digest) {
        return Err(Error::Snapshot);
    }
    let mut build = Build {
        report: expected, snapshot: trace.snapshot, actions: BTreeMap::new(),
        groups: BTreeMap::new(), products: BTreeMap::new(), revisions: BTreeMap::new(),
        units: BTreeMap::new(), exports: BTreeMap::new(), unresolved: Vec::new(),
    };
    let mut materials = Materials { bytes: objects, checked: BTreeSet::new() };
    let mut reads = BTreeMap::new();
    for action in trace.actions {
        collect(&mut build, &mut reads, workspace, &mut materials, action)?;
    }
    visibility(&mut build, &declarations, &reads)?;
    Ok((build, declarations))
}
