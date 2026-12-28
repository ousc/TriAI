//! S01/S02 adapter for the scheduled branch writer. A trusted installation
//! owns the optional read-only report route. Branch settings cannot inject a tool.
pub mod installed;
use triai_analysis::{
    git::repository,
    production::{
        observation::Id, registry::{Plugin, Registry, Target, Version},
        release::{self, Build, LanguageBatch},
        s01::{pipeline::{self, Request, Stage}, validation::Domain},
        s02::pipeline::{authority, intake, project, recipe, review},
    },
    workspace::{boot, frozen::Entry, sync::{Failure, Plan}},
};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{package::{History, Package}, workspace::{Inputs, Mount, snapshot::Publication}};

/// Owned per invocation. The driver supplies the publication identity; the
/// collector cannot redirect its target, release or repository selection.
pub struct Materials {
    pub entry: Entry,
    pub runs: BTreeSet<String>,
    pub review_manifest: String,
    pub domain: Domain,
    pub trace: Vec<u8>,
    pub objects: BTreeMap<Id, Vec<u8>>,
    pub environment: Target,
    pub root_module: String,
    pub module_targets: BTreeMap<String, String>,
    pub script_tool: Option<Id>,
    pub limits: BTreeMap<String, BTreeSet<String>>,
    pub records: intake::Records,
    pub lock: Vec<u8>,
}

/// Bind the approved producer and coverage digest to the recipe, including
/// solver versions and tool hashes. live also runs inside the final commit:
/// it must never acquire scheduler/catalog locks or perform blocking I/O.
pub trait Grants: Send + Sync {
    fn live(&self, plan: &Plan) -> bool;
    fn approved_lock(&self, plan: &Plan, input: Id) -> Option<Id>;
    fn materials(&self, plan: &Plan, live: &dyn Fn() -> bool)
        -> Result<std::sync::Arc<Materials>, Failure>;
    fn missing(&self, plan: &Plan, gaps: &[intake::Gap]);
    fn analysis(&self) -> &dyn review::installed::Factory;
    /// Record missing evidence and route restricted proposals separately.
    /// A proposal can never be attached to the base package by this method.
    fn diagnostics(&self, plan: &Plan, report: &review::Report) -> Result<(), Failure>;
}

/// This object is constructed by the trusted launcher, never deserialized
/// from a repository. Replay receives neither candidate rows nor its producer.
pub struct Installation {
    plugins: Registry,
    tools: Vec<intake::Tool>,
    implementations: (Id, Id),
    budget: usize,
    coverage: Id,
    grants: Box<dyn Grants>,
    projection: Box<dyn project::installed::Host>,
    review: Box<dyn authority::Policy>,
}

impl Installation {
    #[allow(clippy::too_many_arguments)]
    pub fn open(contracts: &[Plugin], tools: Vec<intake::Tool>, implementations: (Id, Id),
        budget: usize, coverage: Id, grants: Box<dyn Grants>,
        projection: Box<dyn project::installed::Host>, review: Box<dyn authority::Policy>,
    ) -> Result<Self, Failure> {
        if tools.is_empty() || budget == 0 || coverage == [0; 32]
            || implementations.0 == [0; 32] || implementations.1 == [0; 32]
            || !contracts.contains(&pipeline::plugin())
            || !contracts.contains(&triai_analysis::production::s02::pipeline::plugin())
        { return Err(Failure::Invalid); }
        let plugins = Registry::builtins(Version::new(1, 0, 0), contracts)
            .map_err(|_| Failure::Invalid)?;
        Ok(Self { plugins, tools, implementations, budget, coverage, grants, projection, review })
    }

    /// Create a new, explicitly selected report route from the installation.
    /// The caller resolves its mounts before requesting approval of any run.
    pub fn inputs(&self, workspace: String, root: Mount, dependencies: BTreeMap<String, Mount>)
        -> Result<Inputs, Failure> {
        recipe::inputs(workspace, root, dependencies, &self.tools, self.implementations, self.coverage)
            .map_err(|_| Failure::Invalid)
    }

    pub(crate) fn accepts(&self, inputs: &Inputs) -> bool {
        recipe::matches(inputs, &self.tools, self.implementations, self.coverage)
    }

    pub(super) fn live(&self, plan: &Plan) -> bool {
        // The immutable generation is checked at registration and at intake.
        // Keep the final catalog guard independent of manifest serialization.
        let inputs = plan.snapshot.inputs();
        inputs.producer == recipe::PRODUCER && inputs.coverage.as_slice() == self.coverage
            && self.grants.live(plan)
    }
}

pub(super) struct Permit {
    host: std::sync::Arc<Installation>,
    input: Id,
    lock: Id,
    projection: Id,
}

impl Permit {
    pub(super) fn current(&self, plan: &Plan) -> bool {
        self.host.live(plan) && self.host.review.live(self.input)
            && self.host.projection.live(self.input, self.projection)
            && self.host.grants.approved_lock(plan, self.input) == Some(self.lock)
    }
}

pub(super) fn build(
    host: &std::sync::Arc<Installation>, plan: &Plan, git: &repository::Registry,
    history: &History, release: &str, cancelled: &dyn Fn() -> bool,
) -> Result<(Package, Permit), Failure> {
    let live = || !cancelled() && host.live(plan);
    if !live() { return Err(Failure::Cancelled); }
    if !host.accepts(plan.snapshot.inputs()) { return Err(Failure::Invalid); }
    let raw = host.grants.materials(plan, &live)?;
    let fingerprint = plan.snapshot.fingerprint();
    if !live() { return Err(Failure::Cancelled); }
    if raw.domain.snapshot != fingerprint || raw.entry.mount != plan.snapshot.inputs().root
        || !raw.entry.scope.contains(b"".as_slice())
        || history.head() != plan.previous.as_ref().map(|p| p.release.as_str())
    { return Err(Failure::Invalid); }
    let workspace = pipeline::Workspace::open(git, plan.snapshot.inputs().clone(), &raw.entry)
        .map_err(|_| Failure::Build)?;
    if !live() || workspace.capture.snapshot() != &plan.snapshot { return Err(Failure::Cancelled); }
    let publication = Publication {
        release: release.into(), runs: raw.runs.clone(), review_manifest: raw.review_manifest.clone(),
        target: triai_core::workspace::Target { generation: plan.generation,
            fingerprint: fingerprint.clone() },
    };
    let request = Request {
        workspace: &workspace, publication: &publication, domain: &raw.domain,
        trace: Some(&raw.trace), objects: &raw.objects, environment: &raw.environment,
        root_module: &raw.root_module, module_targets: &raw.module_targets,
        script_tool: raw.script_tool, limits: &raw.limits,
    };
    let plugins = &host.plugins;
    let Stage::Ready(draft) = pipeline::produce(plugins, history, &request)
        .map_err(|_| Failure::Build)? else { return Err(Failure::Missing) };
    if !live() { return Err(Failure::Cancelled); }
    // A restored driver has no authenticated prior draft. Re-enumerate all
    // groups; on missing evidence leave the current publication untouched.
    let lock = host.grants.approved_lock(plan, draft.input()).ok_or(Failure::Unauthorized)?;
    let approved = |input, digest| live() && host.grants.approved_lock(plan, input) == Some(digest);
    let frontend = intake::Installed::open(&draft, &host.tools, &raw.records,
        &raw.lock, lock, &approved).map_err(|_| Failure::Unauthorized)?;
    let batch = intake::plan(plugins, &request.workspace.capture, None, &draft, &[],
        &host.tools, &frontend).and_then(|jobs| jobs.run())
        .map_err(|e| match e {
            intake::Error::Revoked => Failure::Unauthorized,
            _ => Failure::Invalid,
        })?;
    if !live() { return Err(Failure::Cancelled); }
    if !batch.gaps.is_empty() || batch.collected.is_empty() {
        host.grants.missing(plan, &batch.gaps);
        return Err(Failure::Missing);
    }
    let analyzer = host.grants.analysis().installed(batch.input, &workspace.capture, &host.tools)
        .map_err(|_| Failure::Build)?;
    let report = batch.review(&draft, &analyzer).map_err(|_| Failure::Build)?;
    if !live() { return Err(Failure::Cancelled); }
    host.grants.diagnostics(plan, &report)?;
    if !report.ready() { return Err(Failure::Missing); }
    drop(report);
    drop(analyzer);
    if !live() { return Err(Failure::Cancelled); }
    let policy = project::installed::Installed::open(&batch, &workspace.capture,
        &host.tools, host.projection.as_ref()).map_err(|_| Failure::Unauthorized)?;
    let projection = policy.digest();
    let fields = batch.project(&workspace.capture, &host.tools, &policy, &live)
        .map_err(|_| Failure::Build)?;
    if !live() || !policy.live(batch.input) { return Err(Failure::Cancelled); }
    drop(policy);
    let input = batch.input;
    drop(batch);
    let (build_implementation, language_implementation) = host.implementations;
    let replay = authority::Replay::rebuild(authority::Sources {
        registry: plugins, history, tools: &host.tools, frontend: &frontend,
        implementations: host.implementations, budget: host.budget,
    }, &request, host.review.as_ref()).map_err(|_| Failure::Build)?;
    let inputs = LanguageBatch { build_implementation, language_implementation,
        fields, budget: host.budget };
    let context = boot::Host { git, plugins, syntax: None, authorized: &live };
    let candidate = release::prepare_s02(&context, history, &request, inputs,
        super::RULES.into(), &replay).map_err(|_| Failure::Build)?;
    let Build::Admitted(result) = candidate else { return Err(Failure::Missing) };
    if !approved(input, lock) { return Err(Failure::Cancelled); }
    if !replay.matches(result.package()) || result.input() != input || result.target().generation != plan.generation
        || result.target().fingerprint != fingerprint || result.rules() != super::RULES
    { return Err(Failure::Invalid); }
    let permit = Permit { host: host.clone(), input, lock, projection };
    if !permit.current(plan) { return Err(Failure::Unauthorized); }
    Ok((result.package().clone(), permit))
}
