//! Feed generated files back through the normal authenticated S02 batch.
//! The output name in an action is never interpreted as a path. The build
//! host binds explicit file coordinates to action IDs in the stage receipt.
use super::{Collection, Id, inside, origins::GeneratedNode};
use crate::{
    compiler::Invocation,
    production::{registry::Scene, s02::{self, resolve}},
    workspace::capture::File,
};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{package::Nat, workspace::{Change, Snapshot}};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Stage,
    Input,
    Incomplete,
    Operation,
    Origin(super::Error),
    Compiler(s02::Error),
    Scope(resolve::Error),
}

/// The host includes these exact action identities, phase, ordered files
/// and target in its authorization of the compiler run and supplement.
pub struct Stage<'a> {
    pub phase: String,
    pub files: BTreeMap<File, Vec<GeneratedNode<'a>>>,
}

/// A compiler role on an existing occurrence, never a new event or a
/// function name guessed to be a registration API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Initializer,
    ListenerRegistration,
    FactoryRegistration,
    Export,
}

impl Role {
    pub fn scene(self) -> Scene {
        match self {
            Self::Initializer | Self::FactoryRegistration => Scene::S07,
            Self::ListenerRegistration => Scene::S06,
            Self::Export => Scene::S02,
        }
    }
}

#[derive(Default)]
pub struct Supplement {
    pub constraints: resolve::Constraints,
    /// Declaration or callee occurrence IDs in this S02 package.
    pub roles: BTreeSet<(Nat, Role)>,
}

pub trait Host {
    fn frontend(
        &self, stage: &Stage<'_>, package: Id, inputs: &[s02::Input<'_>],
    ) -> BTreeMap<File, s02::Output>;
    fn authorize(
        &self, stage: &Stage<'_>, package: Id, call: &Invocation, receipt: &[u8],
    ) -> bool;
    fn supplement(&self, stage: &Stage<'_>, package: &s02::Package) -> Supplement;
    fn verify(&self, stage: &Stage<'_>, package: &s02::Package, supplement: &Supplement) -> bool;
}

pub struct Occurrence<'a> {
    pub file: File,
    pub scope: Nat,
    pub declaration: bool,
    pub call: bool,
    /// Exact identifier provenance. The surrounding call or declaration may
    /// have a different mapping; do not transfer it to the identifier.
    pub origins: Vec<GeneratedNode<'a>>,
    pub enclosing: Vec<GeneratedNode<'a>>,
}

pub struct Bound<'a> {
    pub package: s02::Package,
    pub stage: Stage<'a>,
    pub generated: BTreeMap<Nat, Occurrence<'a>>,
    /// Includes references from written sources into generated declarations.
    pub lookups: BTreeMap<Nat, resolve::Resolution>,
    /// Static work for subscribers. Nothing here reports an execution.
    pub handoffs: BTreeMap<Scene, BTreeSet<(Nat, Role)>>,
    pub unresolved: BTreeSet<(Nat, Role)>,
}

// The stage may already be in the original snapshot, or extend it solely
// with the authenticated generated files. Never accept an unrelated edit,
// a moved dependency, an altered toolchain or a changed selection.
fn same_base(snapshot: &Snapshot, stage: &Stage<'_>, original: &str) -> bool {
    if snapshot.fingerprint() == original {
        return true;
    }
    let inputs = snapshot.inputs();
    let mut revisions = BTreeMap::from([(inputs.root.clone(), snapshot.root().clone())]);
    for (slot, mount) in &inputs.dependencies {
        let Some(revision) = snapshot.dependency(slot) else { return false };
        revisions.entry(mount.clone()).or_insert_with(|| revision.clone());
    }
    for file in stage.files.keys() {
        let mount = match &file.slot {
            Some(slot) => match inputs.dependencies.get(slot) {
                Some(mount) => mount,
                None => return false,
            },
            None => &inputs.root,
        };
        let Some(revision) = revisions.get_mut(mount) else { return false };
        if !matches!(revision.changes.remove(&file.path), Some(Change::File { executable: false, .. })) {
            return false;
        }
    }
    inputs.clone().resolve(|mount| revisions.remove(mount))
        .is_ok_and(|base| base.fingerprint() == original)
}

impl Collection {
    /// The ordered unit includes all original peers and the generated inputs
    /// selected by the actual compiler action. Use an in-memory tracked
    /// overlay for generated files absent from the original pinned tree.
    pub fn rebind(
        &self,
        unit: s02::Unit<'_>,
        phase: &str,
        outputs: &BTreeMap<File, BTreeSet<u64>>,
        grammar: tree_sitter::Language,
        host: &impl Host,
    ) -> Result<Bound<'_>, Error> {
        if outputs.is_empty() || unit.language != self.language
            || unit.producer != self.compiler.producer || unit.version != self.compiler.version
            || unit.manifest.options.get("target") != Some(&self.compiler.target)
        {
            return Err(Error::Stage);
        }
        let workspace = unit.workspace;
        let mut stage = Stage { phase: phase.to_owned(), files: BTreeMap::new() };
        let mut seen = BTreeSet::new();
        for (file, orders) in outputs {
            if orders.is_empty() || !unit.files.contains(file) {
                return Err(Error::Input);
            }
            let bytes = workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Input)?;
            let text = std::str::from_utf8(bytes).map_err(|_| Error::Input)?;
            let checked = self.checked_output(text).map_err(Error::Origin)?;
            let mut actions = Vec::new();
            for &order in orders {
                let step = self.steps.get(&order).ok_or(Error::Stage)?;
                if !seen.insert(order) || step.action.phase != phase {
                    return Err(Error::Stage);
                }
                actions.push(checked.node(order, step.action.emitted.clone(), "unit")
                    .map_err(Error::Origin)?);
            }
            stage.files.insert(file.clone(), actions);
        }
        if !same_base(workspace.snapshot(), &stage, &self.compiler.workspace_fingerprint) {
            return Err(Error::Stage);
        }
        let package = s02::collect(
            unit, grammar,
            |id, inputs| host.frontend(&stage, id, inputs),
            |id, call, receipt| host.authorize(&stage, id, call, receipt),
        ).map_err(Error::Compiler)?;
        if !package.gaps.is_empty() || package.inputs.iter().any(|(file, call)| {
            call.target != self.compiler.target
                || call.module_roots != self.compiler.module_roots
                || call.options != self.compiler.options
                || call.sdk != self.compiler.sdk
                || call.declarations != self.compiler.declarations
                || package.compiler.get(file).is_none_or(|a| {
                    !a.archive().report.success || !a.archive().gaps.is_empty()
                })
                || package.syntax.get(file).is_none_or(|s| !s.lexical.diagnostics.is_empty())
        }) {
            return Err(Error::Incomplete);
        }
        let supplement = host.supplement(&stage, &package);
        let index = resolve::Index::new(&package, &supplement.constraints, |p, _| {
            host.verify(&stage, p, &supplement)
        }).map_err(Error::Scope)?;
        let mut generated = BTreeMap::new();
        let mut lookups = BTreeMap::new();
        let mut exports = BTreeSet::new();
        for (file, source) in &package.syntax {
            let output = if stage.files.contains_key(file) {
                let bytes = workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Input)?;
                Some(self.checked_output(std::str::from_utf8(bytes).map_err(|_| Error::Input)?)
                    .map_err(Error::Origin)?)
            } else {
                None
            };
            let mut calls = BTreeMap::<_, Vec<_>>::new();
            for call in &source.nodes.calls {
                calls.entry((call.reference.start, call.reference.end))
                    .or_default().push(&call.full);
            }
            let mut declarations = BTreeMap::<_, Vec<_>>::new();
            for declaration in &source.nodes.declarations {
                declarations.entry((declaration.name.start, declaration.name.end))
                    .or_default().push(&declaration.full);
            }
            for ((relation, args), span) in &source.lexical.facts {
                if let ("exported", [id]) = (relation.as_str(), args.as_slice()) {
                    exports.insert(id.clone());
                }
                if relation != "lexical" { continue; }
                let [id, scope, kind] = args.as_slice() else { return Err(Error::Input) };
                let declaration = *kind == Nat::default();
                if !declaration {
                    lookups.insert(id.clone(), index.lookup(id).map_err(Error::Scope)?);
                }
                let Some(output) = &output else { continue };
                let location = (span.start, span.end);
                let call = !declaration && calls.contains_key(&location);
                let role = if declaration { "declaration" } else if call { "callee" } else { "reference" };
                let mut origins = Vec::new();
                let mut enclosing = Vec::new();
                for unit_node in &stage.files[file] {
                    let emitted = &unit_node.action.action.emitted;
                    if inside(emitted, span) {
                        origins.push(output.node(unit_node.key.order, span.clone(), role)
                            .map_err(Error::Origin)?);
                        let (ranges, kind) = if declaration {
                            (declarations.get(&location), "declaration-body")
                        } else {
                            (calls.get(&location), "call")
                        };
                        for &full in ranges.into_iter().flatten() {
                            if inside(emitted, full) {
                                enclosing.push(output.node(unit_node.key.order, full.clone(), kind)
                                    .map_err(Error::Origin)?);
                            }
                        }
                    }
                }
                if !origins.is_empty() {
                    generated.insert(id.clone(), Occurrence {
                        file: file.clone(), scope: scope.clone(), declaration, call, origins, enclosing,
                    });
                }
            }
        }
        let mut roles = supplement.roles;
        for id in &exports {
            if generated.contains_key(id) {
                roles.insert((id.clone(), Role::Export));
            }
        }
        let mut handoffs = BTreeMap::<Scene, BTreeSet<_>>::new();
        let mut unresolved = BTreeSet::new();
        for (id, role) in roles {
            let occurrence = generated.get(&id).ok_or(Error::Operation)?;
            match role {
                Role::Export if !occurrence.declaration || !exports.contains(&id) => {
                    return Err(Error::Operation);
                }
                Role::Initializer if !occurrence.declaration && !occurrence.call => {
                    return Err(Error::Operation);
                }
                Role::ListenerRegistration | Role::FactoryRegistration if !occurrence.call => {
                    return Err(Error::Operation);
                }
                _ => {}
            }
            if occurrence.call && lookups.get(&id).is_none_or(|r| r.binding.is_none()) {
                unresolved.insert((id, role));
            } else {
                handoffs.entry(role.scene()).or_default().insert((id, role));
            }
        }
        Ok(Bound { package, stage, generated, lookups, handoffs, unresolved })
    }
}
