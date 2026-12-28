//! S12 runs within one pinned target and path condition. Broker possibilities,
//! transport testimony and public runtime projections have separate owners.
use super::{Collection, Id, Nat, Report, agent, attempts, incremental, routing, verify};
use crate::{
    production::{offline, queue, registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version}},
    publish::Policy,
    runtime::{Kind, release::{self, Adapter}},
    syntax::{Syntax, Version as FileVersion},
    workspace::{boot, frozen::{Entry, Item}},
};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
use triai_core::package::{self, EvidenceVerifier, History, ObjectId, Package};

pub const ID: Identity = Identity { scene: Scene::S12, version: Version::new(1, 0, 0) };
const PREFIX: &str = "triai-s12/1/";

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let reads = set(&["file", "s12.schedule", "s12.transport", "s12.projection", "s12.inventory"]);
    Plugin {
        id: ID, minimum_host_api: ID.version, languages: set(&["arkts"]),
        requires: BTreeSet::new(), conditions: BTreeSet::new(),
        triggers: reads.iter().map(|input| Trigger { input: input.clone(),
            index: if input == "file" { "workspace.source" } else { "s12.run" }.into() }).collect(),
        reads, writes: set(&["eventRow", "eventKey", "instanceBuild", "observation",
            "parentInput", "correlation", "closedGroup", "coveredInstance", "captured", "fullCapture"]),
        rules: set(&["submit", "route", "attempt", "key", "delivery", "verify"]),
        agent_templates: set(&["s12.wrapper/1"]), validators: set(&["s12.audit/1"]),
        dependency_keys: set(&["queue", "topic", "group", "subscription", "body", "attempt", "event"]),
        acceptance: set(&["21.228"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> { registry.register(plugin()) }

#[derive(Debug)]
pub enum Error {
    Denied, Scope, Limit, Incomplete,
    Intake(boot::Error<()>), Route(routing::Error), Attempts(attempts::Error),
    Verify(verify::Error), Group(verify::Gap), Agent(agent::Error), Package(package::Error),
}

#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct Scope {
    pub target: String,
    pub conditions: BTreeMap<String, String>,
    pub deployment: Nat,
    pub build: Nat,
    /// Host-pinned compiler configuration, grammar and rule revisions.
    pub implementation: Id,
}

pub enum Source<'a> {
    Topology(&'a FileVersion), Schedule, Transport, Projection(Adapter), Certificate(Adapter),
}

/// Providers must authenticate the exact scope, producer, header and object
/// and consult the current grant, including on subsequent publication.
pub trait Collector {
    fn authorized(&self, scope: &Scope, kind: Source<'_>, report: &Report) -> bool;
    fn topology(&self, scope: &Scope, version: &FileVersion) -> Option<Report>;
    fn schedule(&self, scope: &Scope) -> Option<Report>;
    fn transport(&self, scope: &Scope) -> Vec<Report>;
}

pub struct State {
    scope: Scope,
    inputs: Vec<Collection>,
    scheduler: Option<routing::Scheduler>,
    history: attempts::History,
    gaps: Vec<(Vec<u8>, String)>,
    files: BTreeMap<Id, Vec<u8>>,
}

fn enabled(registry: &Registry) -> Result<(), Error> {
    let environment = registry::Target { language: "arkts".into(),
        conditions: BTreeSet::new(), capabilities: BTreeSet::new() };
    if registry.resolve(ID, &environment) != Ok(&plugin()) { return Err(Error::Denied); }
    Ok(())
}

fn accepts(scope: &Scope, host: &impl Collector, kind: Source<'_>, report: &Report) -> bool {
    report.header().deployment == scope.deployment && report.header().build == scope.build
        && host.authorized(scope, kind, report)
}

pub fn start(
    host: &boot::Host<'_>, entries: &[Entry], scope: Scope, mut syntax: Option<&mut Syntax>,
    collector: &impl Collector,
) -> Result<State, Error> {
    enabled(host.plugins)?;
    if !super::valid(&scope.target) || scope.conditions.iter().any(|(k,v)|
        !super::valid(k) || !super::valid(v)) { return Err(Error::Scope); }
    let mut files = BTreeMap::new();
    let mut inputs = Vec::new();
    let mut gaps = Vec::new();
    let mut left = 128usize * 1024 * 1024;
    let round = boot::start(host, entries, |id, slot, tree, batch, ordinals| {
        if id != ID { return Ok(()); }
        let revision = tree.revision.as_ref().ok_or(Error::Scope)?;
        for &i in ordinals {
            if !(host.authorized)() { return Err(Error::Denied); }
            let item = &batch.added[i];
            let boot::KeyAt::Object(hash) = &item.key else { return Err(Error::Scope) };
            let Some(Item::File { bytes, .. }) = tree.files.get(&item.path) else { return Err(Error::Scope) };
            let file = serde_json::to_vec(&(&scope, slot, &tree.entry.mount, &item.path))
                .map_err(|_| Error::Scope)?;
            let version = FileVersion { file: file.clone(), revision: revision.commit.clone() };
            let Some(parser) = syntax.as_deref_mut() else {
                gaps.push((file, "grammar".to_owned())); continue;
            };
            let Some(topology) = collector.topology(&scope, &version) else {
                gaps.push((file, "topology".to_owned())); continue;
            };
            if !accepts(&scope, collector, Source::Topology(&version), &topology) {
                return Err(Error::Denied);
            }
            left = left.checked_sub(bytes.len()).ok_or(Error::Limit)?;
            let Ok(parsed) = parser.parse(version, bytes, None) else {
                gaps.push((file, "syntax".to_owned())); continue;
            };
            let input = match super::extract(&parsed, &topology,
                |r,v| accepts(&scope, collector, Source::Topology(v), r))
            {
                Ok(value) => value,
                Err(super::Error::Grammar) => { gaps.push((file, "grammar".to_owned())); continue; }
                Err(_) => return Err(Error::Scope),
            };
            for (span, gap) in &input.gaps {
                gaps.push((file.clone(), format!("{}..{} {gap:?}", span.start, span.end)));
            }
            files.entry(*hash).or_insert_with(|| bytes.clone());
            inputs.push(input);
        }
        Ok(())
    }).map_err(|e| match e {
        boot::Error::Empty => Error::Intake(boot::Error::Empty),
        boot::Error::Limit => Error::Limit,
        boot::Error::Delivery(e) => e,
        boot::Error::Revoked => Error::Denied,
    })?;
    for (slot, tree) in round.frozen.iter().enumerate() {
        for (part, failure) in &tree.failures {
            gaps.push((slot.to_string().into_bytes(), format!("{part:?} {failure:?}")));
        }
    }
    let scheduler = collector.schedule(&scope).map(|r| routing::Scheduler::decode(
        &r, |r| accepts(&scope, collector, Source::Schedule, r))).transpose().map_err(Error::Route)?;
    if scheduler.is_none() { gaps.push((Vec::new(), "schedule".into())); }
    let history = attempts::collect(&collector.transport(&scope),
        |r| accepts(&scope, collector, Source::Transport, r)).map_err(Error::Attempts)?;
    if history.events().is_empty() { gaps.push((Vec::new(), "transport".into())); }
    for (key, group) in history.events() {
        for (i, member) in group.members.iter().enumerate() {
            if !matches!(member.parent, attempts::Parent::Origin | attempts::Parent::Observed(_)) {
                gaps.push((Vec::new(), format!("{key:?} item {i} {:?}", member.parent)));
            }
        }
    }
    if !(host.authorized)() { return Err(Error::Denied); }
    Ok(State { scope, inputs, scheduler, history, gaps, files })
}

impl State {
    pub fn inputs(&self) -> &[Collection] { &self.inputs }
    pub fn history(&self) -> &attempts::History { &self.history }
    pub fn gaps(&self) -> &[(Vec<u8>, String)] { &self.gaps }

    /// Include only approved excerpts of auxiliary archives. The runtime
    /// manifest separately lists original projections and independent proofs.
    /// Build this object before requesting the authenticated base digest.
    pub fn stage_honey(
        &self, registry: &Registry, collector: &impl Collector, base: &Package,
    ) -> Result<Package, Error> {
        enabled(registry)?;
        if base.objects.iter().any(|(id,_)| matches!(id, ObjectId::Name(n) if n.starts_with(PREFIX))) {
            return Err(Error::Scope);
        }
        let mut objects = self.files.clone();
        let mut evidence = Vec::new();
        let mut remaining = 128usize * 1024 * 1024;
        let mut add = |kind: Source<'_>, report: &Report| -> Result<(), Error> {
            if !accepts(&self.scope, collector, kind, report) { return Err(Error::Denied); }
            remaining = remaining.checked_sub(report.raw().len()).ok_or(Error::Limit)?;
            let object = Id::from(Sha256::digest(report.raw()));
            let excerpt = Id::from(Sha256::digest(report.excerpt()));
            objects.entry(excerpt).or_insert_with(|| report.excerpt().to_vec());
            let h = report.header();
            let event = match &h.kind {
                Kind::Event(k) => Some((&k.run, &k.instance, &k.attempt, &k.sequence)),
                Kind::Declaration => None,
                Kind::Coverage => return Err(Error::Scope),
            };
            evidence.push(serde_json::to_value((&h.producer, &h.version, &h.build, &h.deployment,
                event, h.lo, h.hi, object, excerpt)).map_err(|_| Error::Scope)?);
            Ok(())
        };
        let mut declarations = Vec::new();
        for input in &self.inputs {
            add(Source::Topology(&input.version), &input.topology)?;
            declarations.push((&input.version.file, &input.version.revision,
                input.tasks.iter().map(|t| (t.id, t.queue_id)).collect::<Vec<_>>(),
                input.sends.iter().map(|s| s.id).collect::<Vec<_>>(),
                input.consumers.iter().map(|c| c.id).collect::<Vec<_>>()));
        }
        let mut routes = Vec::new();
        if let Some(scheduler) = &self.scheduler {
            add(Source::Schedule, scheduler.source())?;
            let index = self.index()?;
            for (send, choices) in index.routes() {
                let records = choices.as_ref().as_ref().map(|items| items.iter()
                    .map(|(key, choice)| (key.clone(), choice.eligible.map(|w| (w.start, w.end)),
                        format!("{:?}", choice.pending))).collect::<Vec<_>>());
                routes.push((*send, records));
            }
        }
        for key in self.history.events().keys() {
            for report in self.history.sources(key) { add(Source::Transport, report)?; }
        }
        let summary = serde_json::to_vec(&(PREFIX, ID, &base.release, &self.scope, declarations,
            routes, &self.gaps, evidence)).map_err(|_| Error::Scope)?;
        let mut result = base.clone();
        for (_, bytes) in objects {
            result.objects.push((ObjectId::Name(format!("{PREFIX}object/{:x}", Sha256::digest(&bytes))), bytes));
        }
        result.objects.push((ObjectId::Name(format!("{PREFIX}summary/{:x}", Sha256::digest(&summary))), summary));
        result.objects.sort_unstable_by(|a,b| a.0.cmp(&b.0));
        Ok(result)
    }

    pub fn index(&self) -> Result<incremental::Index<'_>, Error> {
        incremental::Index::build(self.scope.implementation, &self.inputs,
            self.scheduler.as_ref().ok_or(Error::Incomplete)?, &self.history).map_err(Error::Route)
    }

    pub fn refresh<'a>(&'a self, prior: &State)
        -> Result<(incremental::Index<'a>, incremental::Changes), Error>
    {
        if self.scope.target != prior.scope.target || self.scope.conditions != prior.scope.conditions
            || self.scope.deployment != prior.scope.deployment { return Err(Error::Scope); }
        prior.index()?.refresh(self.scope.implementation, &self.inputs,
            self.scheduler.as_ref().ok_or(Error::Incomplete)?, &self.history).map_err(Error::Route)
    }

    /// Prepare the ordinary 21.12 detached package. Recompute the exact
    /// pre-approved honey, then check the same manifest entries used by
    /// Batch::attach. No caller-supplied row or synthetic transport event.
    pub fn attach(
        &self, registry: &Registry, collector: &impl Collector, history: &History,
        base: &Package, verifier: &dyn EvidenceVerifier, policy: &Policy, grant: &release::Grant,
        raw: &[u8], objects: BTreeMap<Id, Arc<[u8]>>,
    ) -> Result<(Package, release::Verified), Error> {
        let staged = self.stage_honey(registry, collector, base)?;
        if grant.deployment != self.scope.deployment { return Err(Error::Scope); }
        let batch = release::Batch::open(grant, raw, objects.clone()).map_err(Error::Package)?;
        let manifest: release::Manifest = serde_json::from_slice(raw).map_err(|_| Error::Scope)?;
        if manifest.base != release::base_digest(&staged).map_err(Error::Package)? {
            return Err(Error::Scope);
        }
        let decode = |spec: &release::Original, kind: Source<'_>| -> Result<Report, Error> {
            let bytes = objects.get(&spec.object).ok_or(Error::Scope)?;
            let report = Report::decode(&spec.header, bytes.clone()).map_err(|_| Error::Scope)?;
            if !accepts(&self.scope, collector, kind, &report) { return Err(Error::Denied); }
            Ok(report)
        };
        let mut events = BTreeMap::<Nat, Vec<(Nat, Report)>>::new();
        let mut inventories = Vec::new();
        let mut left = 128usize * 1024 * 1024;
        for entry in &manifest.reports {
            let adapter = entry.adapter;
            let report = decode(&entry.report, Source::Projection(adapter))?;
            left = left.checked_sub(report.excerpt().len()).ok_or(Error::Limit)?;
            let proof = entry.proof.as_ref().map(|spec|
                decode(spec, Source::Certificate(adapter))).transpose()?;
            if let Some(p) = &proof {
                left = left.checked_sub(p.excerpt().len()).ok_or(Error::Limit)?;
            }
            match adapter {
                Adapter::Event => {
                    let Kind::Event(key) = &report.header().kind else { return Err(Error::Scope) };
                    let id = entry.event.clone().ok_or(Error::Scope)?;
                    // Missing carriers leave an independent observation.
                    // Such an event can never close an S12 group below.
                    if let Some(group) = self.history.events().get(key) {
                        #[derive(serde::Deserialize)]
                        struct Projected { stage: Nat }
                        let body: Projected = serde_json::from_slice(report.excerpt())
                            .map_err(|_| Error::Scope)?;
                        let stage = match group.stage {
                            attempts::Stage::Submit => 0u64,
                            attempts::Stage::Start => 1,
                            attempts::Stage::Write => 2,
                            _ => return Err(Error::Scope),
                        };
                        if body.stage != Nat::from(stage) { return Err(Error::Scope); }
                    }
                    events.entry(key.run.clone()).or_default().push((id, report));
                }
                Adapter::Causality => inventories.push((report, proof)),
                Adapter::Window => {} // ordinary coverage importer owns R65
                _ => return Err(Error::Scope),
            }
        }
        for (inventory, proof) in &inventories {
            // Open groups retain their observations for R34 and R82.
            // Only an independent certificate can enable R66/R81.
            if proof.is_none() { continue; }
            #[derive(serde::Deserialize)]
            struct Inventory { run: Nat }
            let run = inventory.declaration::<Inventory>().map_err(|_| Error::Scope)?.run;
            let projections = events.get(&run).ok_or(Error::Incomplete)?;
            let audit = verify::audit(&self.history, projections, inventory, proof.as_ref(), |r| {
                let kind = match &r.header().kind {
                    Kind::Declaration => Source::Projection(Adapter::Causality),
                    Kind::Event(_) => Source::Projection(Adapter::Event),
                    Kind::Coverage => Source::Certificate(Adapter::Causality),
                };
                accepts(&self.scope, collector, kind, r)
            }).map_err(Error::Verify)?;
            audit.check_groups().map_err(Error::Group)?;
        }
        let package = batch.attach(history, policy, &staged).map_err(Error::Package)?;
        // The static verifier can enforce a strict allowlist (for example
        // the initial syntax package). Authenticate its entire original
        // input, and compare the separately pinned extension byte for byte.
        let checked = release::replay_with(history, policy, grant, &package, |restored, runs| {
            if restored != staged || &runs != batch.runs() { return Err(package::Error::BadSource); }
            base.verify_evidence(verifier)
        }).map_err(Error::Package)?;
        enabled(registry)?;
        Ok((package, checked))
    }

    /// The host supplies only the approved wrapper excerpts and two replay
    /// inputs. Agreement is diagnostic; it cannot contribute a runtime row.
    pub fn investigate(
        &self, registry: &Registry, task: queue::TaskKey, gap: agent::Gap,
        sources: &BTreeMap<agent::Role, queue::SliceKey>, objects: &offline::Objects, model: &[u8],
        ask: impl FnOnce(&agent::Job<'_>) -> Result<Vec<u8>, Error>,
    ) -> Result<(agent::Replay, offline::Frozen), Error> {
        enabled(registry)?;
        let scheduler = self.scheduler.as_ref().ok_or(Error::Incomplete)?;
        if self.history.events().is_empty() { return Err(Error::Incomplete); }
        if task.plugin != ID || task.target != self.scope.target
            || task.rule != match gap { agent::Gap::Key => "key", agent::Gap::Delivery => "delivery" }
        { return Err(Error::Scope); }
        let job = agent::prepare(task, gap, sources, objects, model).map_err(Error::Agent)?;
        let answer = ask(&job)?;
        let proposal = job.parse(&answer).map_err(Error::Agent)?;
        let result = proposal.replay(&self.history, scheduler, &self.inputs);
        let archive = offline::freeze(job.task(), job.request(), job.visible(), &[
            offline::Attempt { response: Some(&answer), outcomes: &[] },
        ]).map_err(|_| Error::Scope)?;
        Ok((result, archive))
    }
}
