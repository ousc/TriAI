//! Join actual S01 compile actions to one language package. This stage never
//! signs a relation, certifies coverage, or publishes internal flow summaries.
pub mod fields;
pub mod intake;
pub mod recipe;
pub mod imports;
pub mod cangjie;
pub mod llvm_flow;
pub mod authority;
pub mod arkts;
pub mod lexical;
mod source_types { pub(super) use crate::workspace::{capture::File, sync::Failure, sync_language::{Symbol, SymbolRole}}; }
pub mod source_semantics;
pub mod project;
pub mod review;
use super::{Input, Output, Package, Unit, agent, collect, flow, incremental, resolve, verify};
use crate::{
    compiler::Invocation,
    contract::Language,
    production::{
        observation::Id,
        registry::{self, Identity, Plugin, Registry, Scene, Target, Trigger, Version},
        s01::{actions::{Group, Kind}, incremental::Key, pipeline::Draft, validation::action_id},
    },
    workspace::capture::File,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

pub const ID: Identity = Identity { scene: Scene::S02, version: Version::new(1, 0, 0) };

pub fn plugin() -> Plugin {
    let names = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    let triggers = [
        ("s01.effective", "s01.scope"), ("s01.actions", "s01.scope"),
        ("file", "workspace.source"), ("s02.frontend", "s02.unit"),
        ("s02.constraint", "s02.lookup"), ("s02.body", "s02.procedure"),
    ];
    Plugin {
        id: ID, minimum_host_api: ID.version,
        languages: names(&["cangjie", "arkts"]),
        conditions: BTreeSet::new(), requires: BTreeSet::new(),
        reads: triggers.iter().map(|(input,_)| input.to_string())
            .chain((7..=28).map(|i| format!("R{i:02}"))).collect(),
        triggers: triggers.into_iter().map(|(input,index)| Trigger {
            input: input.into(), index: index.into(),
        }).collect(),
        writes: names(&["s02.frontend", "s02.constraint", "s02.body", "s02.lookup", "s02.flow"])
            .into_iter().chain(fields::tables()).collect(),
        rules: names(&["collect", "lookup", "bind", "flow", "transfer", "project"]),
        dependency_keys: names(&["action", "signature", "export", "parent", "slot", "miss", "summary"]),
        agent_templates: names(&["s02.conversion/1"]),
        validators: names(&["s02.frontend/1", "s02.call/1"]),
        acceptance: names(&["19.128"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> {
    registry.register(plugin())
}

#[derive(Debug)]
pub enum Error {
    Registry(registry::Error),
    Scope,
    Collect(super::Error),
    Lookup(resolve::Error),
    Verify(verify::Error),
    Flow(flow::Error),
    Agent(agent::Error),
}

/// A changed tool can remove an old group even while its target still exists.
#[derive(Default)]
pub struct Schedule {
    pub rebuild: BTreeSet<Group>,
    pub withdraw: BTreeSet<Group>,
}

pub fn schedule(previous: Option<&Draft>, current: &Draft, changes: &[Key]) -> Result<Schedule, Error> {
    let mut work = Schedule::default();
    let after = &current.review().build().units;
    let Some(parent) = previous else {
        work.rebuild.extend(after.keys().cloned());
        return Ok(work);
    };
    let build = parent.review().build();
    let (_, changes) = parent.index().advance(
        (&build.snapshot, build.report), current.review(), changes,
    ).ok_or(Error::Scope)?;
    let before = &build.units;
    work.withdraw.extend(before.keys().filter(|g| !after.contains_key(*g)).cloned());
    for group in after.keys() {
        if changes.compile.contains(&group.target) || !before.contains_key(group) {
            work.rebuild.insert(group.clone());
        }
    }
    Ok(work)
}

pub struct Selection<'a> {
    pub upstream: &'a Draft,
    pub environment: &'a Target,
    pub group: &'a Group,
    pub order: u64,
    pub unit: Unit<'a>,
}

/// A single package run. The action digest binds the ordered inputs, outputs,
/// tool and argv. The stable target excludes mutable revision identifiers.
pub struct Scope {
    pub target: Id,
    pub upstream: Id,
    pub action: Id,
    pub group: Group,
    pub language: Language,
    pub snapshot: String,
    pub conditions: BTreeSet<String>,
    pub revisions: BTreeMap<File, String>,
}

pub struct Collected {
    scope: Scope,
    environment: Target,
    conditions: Vec<crate::production::observation::Condition>,
    order: u64,
    action: Vec<u8>,
    package: Package,
    missing: BTreeSet<File>,
}

pub fn observe(
    registry: &Registry,
    selection: Selection<'_>,
    grammar: tree_sitter::Language,
    frontend: impl FnOnce(Id, &[Input<'_>]) -> BTreeMap<File, Output>,
    mut authorize: impl FnMut(&Scope, Id, &Invocation, &[u8]) -> bool,
) -> Result<Collected, Error> {
    let Selection {upstream, environment, group, order, unit} = selection;
    let language = match unit.language { Language::Cangjie => "cangjie", Language::ArkTs => "arkts" };
    if environment.language != language
        || registry.resolve(ID, environment).map_err(Error::Registry)? != &plugin()
        || !upstream.review().complete()
    { return Err(Error::Scope); }
    let build = upstream.review().build();
    let conditions = upstream.observations().map(|o| o.claim()).find(|claim|
        claim.predicate == "s01.effective" && claim.input == upstream.input()
            && claim.target == group.target.platform && claim.context == build.snapshot
    ).ok_or(Error::Scope)?.conditions.clone();
    let action = build.actions.get(&order).ok_or(Error::Scope)?;
    let compiled = build.units.get(group).and_then(|units| units.iter().find(|u| u.order == order))
        .ok_or(Error::Scope)?;
    let snapshot = unit.workspace.snapshot();
    if snapshot.fingerprint() != build.snapshot || action.kind != Kind::Compile || action.exit != 0
        || action.tool != group.tool || action.target != group.target.name
        || action.platform != group.target.platform || compiled.files.as_slice() != unit.files
    { return Err(Error::Scope); }
    let target = Sha256::digest(serde_json::to_vec(&(
        "s02-target/1", ID, &snapshot.inputs().workspace, &snapshot.inputs().root,
        &group.target.platform, &group.target.name, group.tool, language, unit.package,
        unit.manifest.options.get("target"), &environment.conditions,
    )).map_err(|_| Error::Scope)?).into();
    let scope = Scope {
        target, upstream: upstream.input(), action: action_id(action).map_err(|_| Error::Scope)?,
        group: group.clone(), language: unit.language, snapshot: build.snapshot.clone(),
        conditions: environment.conditions.clone(),
        revisions: unit.files.iter().map(|file| {
            let commit = build.revisions.get(file).ok_or(Error::Scope)?;
            Ok((file.clone(), commit.clone()))
        }).collect::<Result<_,Error>>()?,
    };
    let package = collect(unit, grammar, frontend, |id, call, raw|
        call.workspace_fingerprint == scope.snapshot && authorize(&scope, id, call, raw)
    ).map_err(Error::Collect)?;
    let missing = package.inputs.iter().filter_map(|(file, call)| {
        let complete = package.compiler.get(file).is_some_and(|accepted| {
            let archive = accepted.archive();
            archive.invocation == *call && archive.report.success && archive.gaps.is_empty()
                && accepted.uncovered().is_empty()
        }) && package.syntax.get(file).is_some_and(|s| s.lexical.diagnostics.is_empty());
        (!complete).then(|| file.clone())
    }).collect();
    let action = serde_json::to_vec(&("s01-action/1", action)).map_err(|_| Error::Scope)?;
    Ok(Collected {scope, package, missing, action, order, conditions, environment: environment.clone()})
}

/// These checks come from the trusted host over independent material, not
/// from the producer of the candidate or any model response.
pub trait Authority {
    /// Classify only a complete native sidecar whose bytes were independently
    /// authenticated for this action. An empty report is not a coverage proof.
    fn delivery(&self, scope: &Scope, package: &Package, projection: &verify::Projection<'_>)
        -> Option<Requirement>;
    fn constraints(&self, scope: &Scope, package: &Package, constraints: &resolve::Constraints) -> bool;
    fn frontend(&self, scope: &Scope, package: &Package, program: &flow::Program,
        frontend: &verify::Frontend<'_>) -> bool;
    fn program(&self, scope: &Scope, package: &Package, program: &flow::Program) -> bool;
    fn release(&self, scope: &Scope, checked: &verify::Checked<'_, '_>,
        release: &incremental::Release) -> bool;
}

pub struct Evidence<'a> {
    pub constraints: &'a resolve::Constraints,
    pub program: &'a flow::Program,
    pub frontend: &'a verify::Frontend<'a>,
    pub release: &'a incremental::Release,
}

pub struct Finding {
    pub file: File,
    pub span: crate::nodes::Span,
    pub reference: Option<Nat>,
    pub reason: verify::Reason,
}

/// The index alone cannot prove these compiler deliveries complete.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Requirement {
    NativeTypes,
    NativeControl,
    NativeFlow,
    NativeImports,
    NativeCalls,
}

pub struct Pending {
    pub package: Id,
    pub action: Id,
    pub diagnostics: Vec<Finding>,
    pub candidates: BTreeMap<Nat, resolve::Resolution>,
    pub confirmed_bindings: BTreeMap<Nat, Nat>,
    pub update: incremental::Update,
    pub analysis: Option<flow::Analysis>,
    pub recollect: BTreeSet<File>,
    pub absent: BTreeMap<File, BTreeSet<Requirement>>,
    pub proposals: Vec<agent::Plan>,
}

impl Collected {
    pub fn scope(&self) -> &Scope { &self.scope }
    pub fn package(&self) -> &Package { &self.package }
    pub fn recollect(&self) -> &BTreeSet<File> { &self.missing }

    /// Local binding and CFG checks cannot replace a complete, independently
    /// attested native delivery. No publication capability is issued here.
    pub fn required_projections(&self) -> &'static [Requirement] {
        use Requirement::*;
        &[NativeTypes, NativeControl, NativeFlow, NativeImports, NativeCalls]
    }

    pub fn analyze(
        &self,
        evidence: Evidence<'_>,
        previous: Option<&incremental::State>,
        focus: &[agent::Focus],
        authority: &(impl Authority + ?Sized),
        mut check: impl FnMut() -> Result<(), flow::Error>,
    ) -> Result<Pending, Error> {
        check().map_err(Error::Flow)?;
        let Evidence {constraints, program, frontend, release} = evidence;
        let scope = &self.scope;
        if release.target != scope.target || release.package != self.package.fingerprint
            || release.rules == [0; 32] || frontend.package != release.package
        { return Err(Error::Scope); }
        let mut recollect = self.missing.clone();
        let required: BTreeSet<_> = self.required_projections().iter().copied().collect();
        let mut absent: BTreeMap<_,_> = scope.revisions.keys()
            .map(|file| (file.clone(), required.clone())).collect();
        for projection in &frontend.projections {
            let origin = projection.checked.origin();
            let file = File {slot: origin.slot.clone(), path: origin.path.clone()};
            if scope.revisions.get(&file) != Some(&origin.revision)
                || origin.language != scope.language || origin.workspace_fingerprint != scope.snapshot
            { return Err(Error::Scope); }
            if let Some(kind) = authority.delivery(scope, &self.package, projection) {
                if !absent.get_mut(&file).ok_or(Error::Scope)?.remove(&kind) {
                    return Err(Error::Scope);
                }
            } else {
                recollect.insert(file);
            }
        }
        absent.retain(|_, missing| !missing.is_empty());
        recollect.extend(absent.keys().cloned());
        let index = resolve::Index::new(&self.package, constraints, |p,c|
            authority.constraints(scope, p, c)).map_err(Error::Lookup)?;
        let checked = verify::check(&index, program, frontend, |p,program,front|
            authority.frontend(scope, p, program, front)).map_err(Error::Verify)?;
        let mut candidates = BTreeMap::new();
        for reference in index.references() {
            check().map_err(Error::Flow)?;
            candidates.insert(reference.clone(), index.lookup(reference).map_err(Error::Lookup)?);
        }
        let diagnostics = checked.diagnostics().iter().map(|d| {
            if matches!(d.reason, verify::Reason::MissingInput | verify::Reason::MissingImport
                | verify::Reason::Compiler)
            {
                recollect.insert(d.file.clone());
            }
            Finding {file: d.file.clone(), span: d.span.clone(), reference: d.reference.clone(),
                reason: d.reason}
        }).collect();
        if !authority.program(scope, &self.package, program) {
            return Err(Error::Flow(flow::Error::Unauthorized));
        }
        let update = incremental::update(previous, &checked, release,
            |c,r| authority.release(scope,c,r), &mut check).map_err(Error::Flow)?;
        let mut proposals = Vec::new();
        // Retry missing native observations before spending any model budget.
        // A handoff carries a site only; the receiving scene authorizes it anew.
        // Local summaries above need no whole-program closure. Compute
        // the paired slices only when an actual unresolved site needs them.
        let analysis = if recollect.is_empty() && !focus.is_empty() {
            let solved = flow::solve(&checked, |p,bodies| authority.program(scope,p,bodies),
                &mut check).map_err(Error::Flow)?;
            let context = agent::Context {index: &index, program, flow: &solved};
            for item in focus {
                check().map_err(Error::Flow)?;
                proposals.push(context.route(item.clone()).map_err(Error::Agent)?);
            }
            Some(solved)
        } else { None };
        check().map_err(Error::Flow)?;
        Ok(Pending {
            package: release.package, action: scope.action, diagnostics, candidates,
            confirmed_bindings: checked.bindings().clone(), update, analysis, recollect, absent, proposals,
        })
    }
}
