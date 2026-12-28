//! S15 coordination. The host owns repository grants, compiler receipts,
//! human decisions, coverage and final publication. Nothing here moves Head.
use super::{
    Comparison, Continuity, Side, agent, compare, impact, incremental, replay,
    verify::{self, Mapping, Usage, Verdict},
};
use crate::{
    git::repository,
    production::{
        admission::Admission, archive, dispatch, observation::{Condition, Id, Observation, Proposition, Support},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version}, release,
    },
    workspace::{boot, capture::{Capture, File}, frozen::{Frozen, Item}},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};
use triai_core::{
    package::{History, Nat, Package},
    session::Target,
    workspace::{Inputs, Snapshot, snapshot::Publication},
};

pub const ID: Identity = Identity { scene: Scene::S15, version: Version::new(1, 0, 0) };
const PARTS: [&str; 3] = ["s15.alignment", "s15.replay", "s15.impact"];
const GROUP: &str = "s15.group";
const SOURCES: [&str; 5] = ["file", "occurrence", "declaration", "reference", "call_site"];
const BASE: &[&str] = &[
    "baseline", "proposed", "manifestAt", "attributeAt", "declKind", "feature",
    "occurrenceKey", "weights", "probe", "queryStep", "rangeKey", "tracks",
];

fn trigger(input: &str) -> Trigger {
    let index = if PARTS.contains(&input) { "s15.use" } else { "workspace.source" };
    Trigger { input: input.into(), index: index.into() }
}

pub fn plugin() -> Plugin {
    let set = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let reads: BTreeSet<_> = set(&SOURCES).into_iter().chain(set(&PARTS)).collect();
    Plugin {
        id: ID, minimum_host_api: ID.version,
        languages: set(&["cangjie", "arkts", "c", "cpp", "cmake", "npm", "unknown"]),
        conditions: BTreeSet::new(), requires: BTreeSet::new(),
        triggers: reads.iter().map(|s| trigger(s)).collect(), reads,
        writes: set(BASE).into_iter().chain(set(&PARTS)).chain([GROUP.into()]).collect(),
        rules: set(&["observe", "join", "project"]),
        agent_templates: set(&["s15.migration/1"]),
        validators: set(&["s15.replay/1", "s15.contract/1", "s15.impact/1"]),
        dependency_keys: set(&["pair", "mapping", "evidence", "occurrences", "contract", "use"]),
        acceptance: set(&["R48","R49","R50","R51","R52","R53","R54",
            "R70","R71","R72","R73","R74","R75","R83","R84","R85"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> {
    registry.register(plugin())
}

/// Cold source triggers schedule capture, never synthetic semantic premises.
/// The three semantic observations join on an identical directed-use key.
pub fn plan() -> dispatch::Plan {
    dispatch::Plan {
        plugin: ID, rule: "join".into(), phase: 15, output: GROUP.into(),
        kind: Proposition::Observation,
        inputs: PARTS.iter().map(|name| dispatch::Port {
            trigger: trigger(name), kind: Proposition::Observation,
            arguments: vec![dispatch::Argument::Variable(0)],
        }).collect(),
    }
}

#[derive(Debug)]
pub enum Error {
    Disabled(registry::Error),
    Source,
    Authorization,
    Comparison(super::Error),
    Replay(replay::Error),
    Impact(impact::Error),
    Verify(verify::Error),
    Window(agent::Error),
    Release(release::Error),
}

/// Resolve every root and dependency once. A moved selector cannot stand
/// in for a historical baseline: the archived publication must still match.
pub fn capture(
    git: &repository::Registry, inputs: Inputs, publication: &Publication,
) -> Result<Capture, Error> {
    let snapshot = inputs.resolve(|mount| git.resolve(mount).ok()).map_err(|_| Error::Source)?;
    snapshot.archive(publication).map_err(|_| Error::Source)?;
    Capture::from_snapshot(git, snapshot).map_err(|_| Error::Source)
}

pub fn historical(
    git: &repository::Registry, manifest: &[u8], publication: &Publication,
) -> Result<Capture, Error> {
    let snapshot = Snapshot::restore(manifest, publication).map_err(|_| Error::Source)?;
    Capture::from_snapshot(git, snapshot).map_err(|_| Error::Source)
}

pub struct Link {
    /// S02 occurrence key, not necessarily the joint archive's dictionary id.
    pub site: Nat,
    pub conditions: Vec<Condition>,
    pub dependencies: incremental::Binding,
    /// Missing deterministic evidence must be requested before inference.
    pub missing: BTreeSet<Id>,
}

pub struct Request<'a> {
    pub registry: &'a Registry,
    pub environment: &'a registry::Target,
    pub input: Id,
    pub old: &'a Side<'a>,
    pub new: &'a Side<'a>,
    pub continuity: &'a Continuity,
    pub plan: &'a replay::Plan<'a>,
    pub baseline: &'a impact::Side<'a>,
    pub target: &'a impact::Side<'a>,
    pub archive: &'a verify::Input<'a>,
    pub links: &'a BTreeMap<Usage, Link>,
}

pub trait Host: replay::Host + impact::Host + incremental::Host {
    /// Bind the production input, compiler ids, path guards, package ids,
    /// collection gaps, continuity and both repository grants together.
    fn pinned(&self, request: &Request<'_>) -> bool;
    /// Authenticate each exact alignment, use replay and impact observation,
    /// including the original source bytes and object-to-use correspondence.
    fn observations(&self, draft: &Draft<'_>, usage: &Usage) -> Option<[Support; 3]>;
    /// Required groups per independent projection proof. Empty is reserved
    /// for verified deterministic facts that do not depend on a migration.
    fn required(&self, draft: &Draft<'_>, proof: &Support) -> Option<BTreeSet<Usage>>;
    fn question(&self, pair: &Comparison<'_>, usage: &replay::Replay<'_>, q: &agent::Question) -> bool;
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Stage { Collect, Propose, Conflict, Ready }

pub struct Group {
    pub key: String,
    pub stage: Stage,
}

pub struct Draft<'a> {
    request: Request<'a>,
    pair: Comparison<'a>,
    uses: BTreeMap<Nat, replay::Replay<'a>>,
    facts: impact::Report<'a>,
    refresh: incremental::Refresh,
    groups: BTreeMap<Usage, Group>,
}

fn enabled(req: &Request<'_>) -> Result<(), Error> {
    if req.registry.resolve(ID, req.environment).map_err(Error::Disabled)? != &plugin() {
        return Err(Error::Authorization);
    }
    Ok(())
}

pub fn run<'a>(
    request: Request<'a>, prior: Option<&incremental::State>,
    findings: BTreeMap<(Id, impact::Point), impact::Evidence>,
    host: &impl Host, budget: usize, cancel: &AtomicBool,
) -> Result<Draft<'a>, Error> {
    enabled(&request)?;
    if !host.pinned(&request) || cancel.load(Ordering::Relaxed)
        || !request.links.keys().eq(request.archive.uses.keys()) {
        return Err(Error::Authorization);
    }
    let pair = compare(request.old, request.new, request.continuity, |_, _, _| host.pinned(&request))
        .map_err(Error::Comparison)?;
    let uses = replay::replay(&pair, request.plan, host).map_err(Error::Replay)?;
    let mut remaining = budget;
    let facts = impact::trace(&pair, request.baseline, request.target, findings, host, || {
        if cancel.load(Ordering::Relaxed) || remaining == 0 { return false; }
        remaining -= 1;
        true
    }).map_err(Error::Impact)?;
    let update = incremental::Update {
        pair: &pair, facts: &facts, input: request.archive,
        bindings: request.links.iter().map(|(u, link)| (u.clone(), link.dependencies.clone())).collect(),
    };
    let refresh = incremental::refresh(prior, &update, host, remaining, cancel).map_err(Error::Verify)?;
    let mut groups = BTreeMap::new();
    for (usage, link) in request.links {
        let replay = uses.get(&link.site).ok_or(Error::Source)?;
        let current = refresh.current.results().get(usage).ok_or(Error::Source)?;
        if link.conditions.windows(2).any(|p| p[0].key >= p[1].key) {
            return Err(Error::Source);
        }
        let stage = if !link.missing.is_empty() || replay.original.binding.is_none()
            || replay.outcomes.values().any(|o| o.status == replay::Status::Unknown)
            || replay.outcomes.is_empty() && !replay.occurrence_removed
            || matches!(current.contract.as_ref(), Some((Verdict::Open, _))) {
            Stage::Collect
        } else {
            match &current.review.mapping {
                Mapping::Conflict => Stage::Conflict,
                Mapping::Pending if !replay.occurrence_removed => Stage::Propose,
                _ => Stage::Ready,
            }
        };
        let identity = serde_json::to_vec(&(
            "s15.use/1", request.input, pair.baseline, pair.target, &request.archive.change,
            &usage.declaration, &usage.occurrence, &link.site, &link.conditions, link.dependencies.lookup,
        )).map_err(|_| Error::Source)?;
        groups.insert(usage.clone(), Group { stage, key: format!("{:x}", Sha256::digest(identity)) });
    }
    Ok(Draft { request, pair, uses, facts, refresh, groups })
}

impl Draft<'_> {
    pub fn groups(&self) -> &BTreeMap<Usage, Group> { &self.groups }
    pub fn comparison(&self) -> &Comparison<'_> { &self.pair }
    pub fn facts(&self) -> &impact::Report<'_> { &self.facts }
    pub fn refresh(&self) -> &incremental::Refresh { &self.refresh }
    pub fn into_state(self) -> incremental::State { self.refresh.current }
    pub fn uses(&self) -> &BTreeMap<Nat, replay::Replay<'_>> { &self.uses }

    /// For release::Producer::program. Repository-list subscriptions initiate
    /// work. Only checked S15 records enter the semantic join. A host routes
    /// these claims to the unit keyed by the production input, index s15.use.
    pub fn program(&self, host: &impl Host) -> Result<release::Program, Error> {
        enabled(&self.request)?;
        if !host.pinned(&self.request) { return Err(Error::Authorization); }
        let input = self.request.input;
        let unit = dispatch::Unit {
            target: self.pair.target.target.fingerprint.clone(),
            context: self.pair.baseline.target.fingerprint.clone(),
            environment: self.request.environment.clone(),
        };
        Ok(release::Program { units: BTreeMap::from([(input, unit)]), plans: vec![plan()] })
    }

    /// Called by release::Producer::ingest for this plugin. A cold file hit
    /// is a trigger only; both the revision and the exact bytes must match.
    pub fn ingest(
        &self, tree: &Frozen, batch: &boot::Batch, ordinals: &[usize], input: Id, host: &impl Host,
    ) -> Result<Vec<Support>, Error> {
        let program = self.program(host)?;
        let unit = program.units.get(&input).ok_or(Error::Authorization)?;
        if batch.subscribers.get(&ID).map(Vec::as_slice) != Some(ordinals) {
            return Err(Error::Authorization);
        }
        let mut paths = BTreeSet::new();
        for &index in ordinals {
            paths.insert(&batch.added.get(index).ok_or(Error::Source)?.path);
        }
        let matches = |capture: &Capture, file: &File| {
            let Some(bound) = super::binding(capture.snapshot(), file.slot.as_deref()) else {
                return false;
            };
            let Some(Item::File { bytes, .. }) = tree.files.get(&file.path) else { return false };
            paths.contains(&file.path) && bound.mount == &tree.entry.mount
                && Some(bound.revision) == tree.revision.as_ref()
                && capture.source(file.slot.as_deref(), &file.path) == Some(bytes.as_slice())
        };
        let mut seeds = Vec::new();
        for (usage, group) in &self.groups {
            if group.stage == Stage::Collect { continue; }
            let item = &self.uses[&self.request.links[usage].site];
            if !matches(self.request.old.capture, &item.input.site.file)
                && !item.outcomes.keys().any(|e| matches(self.request.new.capture, &e.file)) {
                continue;
            }
            let parts = host.observations(self, usage).ok_or(Error::Source)?;
            for (support, predicate) in parts.into_iter().zip(PARTS) {
                let record = support.observation().record();
                let claim = &record.claim;
                if claim.input != input || claim.target != unit.target || claim.context != unit.context
                    || claim.predicate != predicate || claim.proposition != Proposition::Observation
                    || claim.arguments.as_slice() != std::slice::from_ref(&group.key)
                    || support.conditions() != self.request.links[usage].conditions.as_slice()
                    || record.producer.scene != ID.scene.as_str()
                    || record.producer.version != "1.0.0" || record.producer.rule != "observe" {
                    return Err(Error::Authorization);
                }
                seeds.push(support);
            }
        }
        Ok(seeds)
    }

    /// The dispatcher still checks the proposed record against its exact
    /// joint premises. No correspondence decision is produced by this join.
    pub fn derive(&self, task: &dispatch::Task, parts: &[&Support]) -> dispatch::Decision {
        if task.plugin != ID || task.rule != "join" || task.unit != self.request.input
            || parts.len() != PARTS.len() || enabled(&self.request).is_err() {
            return dispatch::Decision::NoMatch;
        }
        let mut joint = parts[0].observation().record().clone();
        let [key] = joint.claim.arguments.as_slice() else { return dispatch::Decision::NoMatch };
        let Some((usage, group)) = self.groups.iter().find(|(_, g)| &g.key == key)
            else { return dispatch::Decision::NoMatch };
        if group.stage != Stage::Ready {
            return dispatch::Decision::Pending(format!("S15 {:?}", group.stage));
        }
        let guards = &self.request.links[usage].conditions;
        joint.premises.clear();
        joint.reads.clear();
        joint.positive.clear();
        for (part, expected) in parts.iter().zip(PARTS) {
            let observation = part.observation();
            let claim = observation.claim();
            if claim.input != task.unit || claim.arguments != joint.claim.arguments
                || claim.predicate != expected || claim.proposition != Proposition::Observation
                || claim.target != self.pair.target.target.fingerprint
                || claim.context != self.pair.baseline.target.fingerprint
                || part.conditions() != guards.as_slice() {
                return dispatch::Decision::NoMatch;
            }
            joint.premises.push(observation.id());
            joint.reads.extend(observation.record().reads.iter().cloned());
            joint.positive.extend(observation.record().positive.iter().cloned());
        }
        joint.producer.rule = "join".into();
        joint.producer.rule_version = "1.0.0".into();
        joint.claim.predicate = GROUP.into();
        joint.claim.conditions = guards.clone();
        match Observation::new(joint) {
            Ok(observation) => dispatch::Decision::Proposed(Box::new(observation)),
            Err(_) => dispatch::Decision::Pending("S15 inconsistent premises".into()),
        }
    }

    /// Validate projection before detached sealing. Independent deterministic
    /// facts may survive a missing migration. Internal summaries are allowed
    /// only inside the joint proof, never as rows or human decisions.
    pub fn project(
        &self, frozen: &dispatch::Frozen, gate: &Admission<'_>, host: &impl Host,
    ) -> Result<Package, Error> {
        enabled(&self.request)?;
        if gate.input != self.request.input || !host.pinned(&self.request) {
            return Err(Error::Authorization);
        }
        let package = self.request.archive.archive;
        let objects: BTreeMap<_, _> = package.objects.iter().map(|(id, b)| (id, b.as_slice())).collect();
        let groups: BTreeMap<_, _> = self.groups.iter()
            .map(|(usage, group)| (&group.key, (usage, group.stage))).collect();
        for source in &package.sources {
            let bytes = objects.get(&source.1).ok_or(Error::Source)?;
            let root = archive::replay(source, bytes, gate).map_err(|_| Error::Source)?;
            let record = root.observation().record();
            if record.producer.scene != ID.scene.as_str() { continue; }
            if record.producer.rule != "project" || record.producer.version != "1.0.0"
                || record.claim.input != gate.input
                || record.claim.target != self.pair.target.target.fingerprint
                || record.claim.context != self.pair.baseline.target.fingerprint
                || !BASE.contains(&source.0.0.as_str()) || record.claim.predicate != source.0.0 {
                return Err(Error::Authorization);
            }
            // Only the exact joined proof for this group may support a
            // migration-sensitive projection. Withdrawal removes its receipt.
            let mut required_groups = host.required(self, &root).ok_or(Error::Authorization)?;
            for id in &record.premises {
                let proof = frozen.supports.get(id).ok_or(Error::Source)?;
                let joint = proof.observation().record();
                if joint.claim.predicate != GROUP { continue; }
                let [key] = joint.claim.arguments.as_slice() else { return Err(Error::Source) };
                let &(usage, stage) = groups.get(key).ok_or(Error::Source)?;
                if stage != Stage::Ready || !required_groups.remove(usage)
                    || joint.producer.scene != ID.scene.as_str()
                    || joint.producer.version != "1.0.0" || joint.producer.rule != "join"
                    || joint.claim.input != gate.input || joint.claim.target != record.claim.target
                    || joint.claim.context != record.claim.context || joint.premises.len() != PARTS.len()
                    || proof.conditions() != self.request.links[usage].conditions.as_slice() {
                    return Err(Error::Authorization);
                }
                let expected = host.observations(self, usage).ok_or(Error::Source)?;
                let mut required: BTreeMap<_, _> = PARTS.into_iter().zip(expected.iter()
                    .map(|item| item.observation().id())).collect();
                for parent in &joint.premises {
                    let item = frozen.supports.get(parent).ok_or(Error::Source)?;
                    let claim = item.observation().claim();
                    if claim.target != joint.claim.target || claim.context != joint.claim.context
                        || claim.arguments != joint.claim.arguments || item.conditions() != proof.conditions()
                        || required.remove(claim.predicate.as_str()) != Some(*parent) {
                        return Err(Error::Authorization);
                    }
                }
            }
            if !required_groups.is_empty() { return Err(Error::Authorization); }
        }
        Ok(package.clone())
    }

    pub fn seal(
        &self, history: &History, gate: &Admission<'_>, frozen: &dispatch::Frozen,
        rules: String, host: &impl Host,
    ) -> Result<release::Candidate, Error> {
        let package = self.project(frozen, gate, host)?;
        let pinned = &self.pair.target.target;
        let target = Target { generation: pinned.generation, fingerprint: pinned.fingerprint.clone() };
        let output = release::seal(history, gate, target, rules, package, frozen).map_err(Error::Release)?;
        if !host.pinned(&self.request) { return Err(Error::Authorization); }
        Ok(output)
    }

    pub fn window(
        &self, usage: &Usage, q: agent::Question, host: &impl Host,
    ) -> Result<agent::Window<'_>, Error> {
        enabled(&self.request)?;
        if !host.pinned(&self.request)
            || self.groups.get(usage).is_none_or(|g| g.stage != Stage::Propose) {
            return Err(Error::Authorization);
        }
        let site = &self.request.links[usage].site;
        agent::prepare(&self.pair, self.request.old.capture, self.request.new.capture,
            &self.uses[site], q, |pair, item, question| host.question(pair, item, question))
            .map_err(Error::Window)
    }
}
