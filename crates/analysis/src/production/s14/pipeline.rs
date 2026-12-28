//! A frozen repository-list batch schedules work; it never proves that a
//! document applies. Only the reviewed release can supply semantic witnesses.
use super::{Document, Id, Markdown, Reference, agent, incremental, terms, verify};
use crate::{
    documents::verifier::{Ledger, Reviewed},
    production::{
        archive, dispatch, observation::{Claim, Condition, Observation, Producer, Proposition, Read,
            Record, Status, Support},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version}, release,
    },
    workspace::{boot, frozen::Frozen},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{EvidenceVerifier, History, Nat, Package, Source, identity_key},
    workspace::{Snapshot, snapshot::Publication},
};

pub const ID: Identity = Identity { scene: Scene::S14, version: Version::new(1, 0, 0) };
const PARTS: [&str; 3] = ["s14.anchor", "s14.terms", "s14.decision"];
const GROUP: &str = "s14.group";

fn trigger(name: &str) -> Trigger {
    let index = if name == "file" { "workspace.source" } else { "s14.fragment" };
    Trigger { input: name.into(), index: index.into() }
}

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    let reads: BTreeSet<_> = PARTS.iter().copied().chain(["file"]).map(str::to_owned).collect();
    Plugin {
        id: ID, minimum_host_api: ID.version,
        languages: set(&["unknown", "markdown", "cangjie", "arkts", "cpp", "c", "cmake", "npm"]),
        conditions: BTreeSet::new(), requires: BTreeSet::new(),
        triggers: reads.iter().map(|s| trigger(s)).collect(), reads,
        writes: set(&PARTS).into_iter().chain(set(&[GROUP, "rangeAtDoc", "sectionAnchor"])).collect(),
        rules: set(&["observe", "join", "project"]),
        agent_templates: set(&["s14.claim/1"]), validators: set(&["s14.reread/1", "s14.audit/1"]),
        dependency_keys: set(&["anchor", "original", "lookup", "target", "decision", "assumption", "claim"]),
        acceptance: set(&["R36","R37","R38","R39","R55","R56","R57","R58","R59","R60",
            "R61","R62","R63","R64","R67","R73","R74","R75","R76","R77","R78","R79","R80"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> {
    registry.register(plugin())
}

#[derive(Debug)]
pub enum Error {
    Disabled(registry::Error),
    Authorization,
    Source,
    Audit(terms::Failure),
    Proposal,
}

pub struct Host<'a> {
    pub registry: &'a Registry,
    pub environment: &'a registry::Target,
    pub authorized: &'a dyn Fn() -> bool,
}

impl Host<'_> {
    fn check(&self) -> Result<(), Error> {
        if !(self.authorized)() ||
            self.registry.resolve(ID, self.environment).map_err(Error::Disabled)? != &plugin()
        { return Err(Error::Authorization); }
        Ok(())
    }
}

/// The application keeps this value across projection and independent ledger
/// approval. Projection has no authority to decide its own applicable scope.
pub struct Intake<'a> {
    markdown: Markdown<'a>,
    environment: registry::Target,
}

pub fn collect<'a>(
    host: &Host<'_>, tree: &'a Frozen, batch: &'a boot::Batch, snapshot: &'a Snapshot,
    slot: Option<&'a str>, target: &'a str,
) -> Result<Vec<Intake<'a>>, Error> {
    host.check()?;
    let revision = match slot {
        None => snapshot.root(),
        Some(name) => snapshot.dependency(name).ok_or(Error::Source)?,
    };
    if tree.revision.as_ref() != Some(revision) || !revision.changes.is_empty() {
        return Err(Error::Source);
    }
    let mut documents = Vec::new();
    let mut seen = BTreeSet::new();
    for &ordinal in batch.subscribers.get(&ID).into_iter().flatten() {
        let hit = batch.added.get(ordinal).ok_or(Error::Source)?;
        if hit.trigger != trigger("file") || !hit.path.ends_with(b".md") { continue; }
        host.check()?;
        let path = std::str::from_utf8(&hit.path).map_err(|_| Error::Source)?;
        let source = Document::open(tree, snapshot, slot, target, path).map_err(|_| Error::Source)?;
        if hit.key != boot::KeyAt::Object(source.object) || hit.span != (0..source.text.len())
            || !seen.insert(path) { return Err(Error::Source); }
        documents.push(Intake { markdown: source.markdown().map_err(|_| Error::Source)?,
            environment: host.environment.clone() });
    }
    host.check()?;
    Ok(documents)
}

impl Intake<'_> {
    pub fn markdown(&self) -> &Markdown<'_> { &self.markdown }

    pub fn project(&self, host: &Host<'_>, history: &History, release: &str) -> Result<Package, Error> {
        host.check()?;
        if host.environment != &self.environment { return Err(Error::Authorization); }
        let package = self.markdown.project(history, release).map_err(|_| Error::Source)?;
        host.check()?;
        Ok(package)
    }
}

pub struct Request<'a, V> {
    pub intake: &'a Intake<'a>,
    pub base: &'a Package,
    pub snapshot: &'a Nat,
    pub input: Id,
    pub trusted: &'a Reviewed<V>,
    pub publication: &'a Publication,
    pub ledger: &'a Ledger,
    pub budget: usize,
    pub fields: &'a dyn Fn(&Reference) -> Vec<(Nat, Nat)>,
    pub conditions: Vec<Condition>,
    /// Host-detected missing evidence and unresolved readings by anchor.
    pub missing: BTreeMap<Id, BTreeSet<Id>>,
    pub proposals: BTreeMap<Id, agent::Purpose>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage { Collect, Excluded, Conflict, Propose(agent::Purpose), Ready }

pub struct Group {
    pub key: String,
    pub stage: Stage,
    parts: Vec<Observation>,
}

pub struct Draft<'a, V> {
    request: Request<'a, V>,
    refresh: incremental::Refresh,
    groups: BTreeMap<Id, Group>,
    retired_groups: BTreeSet<String>,
    receipt: Vec<u8>,
}

fn hashed(value: &impl serde::Serialize) -> Result<Id, Error> {
    Ok(Sha256::digest(serde_json::to_vec(value).map_err(|_| Error::Source)?).into())
}

fn observe(
    request: &Request<'_, impl EvidenceVerifier>, current: &incremental::State,
    id: Id, key: &str, archive: Id,
) -> Result<Vec<Observation>, Error> {
    let md = &request.intake.markdown;
    let audit = current.audit();
    let report = &audit.index.document;
    let anchor = &md.anchors[&id];
    let mut parts = Vec::new();
    for name in PARTS {
        let mut positive = vec![anchor.honey.clone()];
        let mut reads = vec![Read::Point { object: md.source.object }, Read::Point { object: archive }];
        if name == PARTS[1] {
            for lookup in report.lookups.iter().filter(|l| l.owner == id) {
                positive.push(lookup.honey.clone());
                reads.push(Read::Range {
                    namespace: "s14.destination".into(), receiver: key.into(),
                    pattern: format!("{:x}", Sha256::digest(lookup.destination.as_bytes())),
                    search: vec![report.document.to_string()], conditions: request.conditions.clone(),
                    hits: lookup.candidates.len() as u64,
                });
            }
            for clause in &report.clauses {
                if report.lookups[clause.subject].owner == id { positive.push(clause.honey.clone()); }
            }
        }
        if name == PARTS[2] {
            // A quote witnesses the existence of an objection, never assent.
            positive.extend(audit.index.excerpts.iter().filter(|e| e.owner == id).map(|e| e.honey.clone()));
            positive.extend(audit.classifications.iter().filter(|c| c.owner == id).map(|c| c.quote.clone()));
        }
        parts.push(Observation::new(Record {
            producer: Producer { scene: "S14".into(), version: "1.0.0".into(),
                rule: "observe".into(), rule_version: "1".into() },
            claim: Claim { input: request.input, proposition: Proposition::Observation,
                predicate: name.into(), target: report.workspace_fingerprint.clone(),
                context: report.target.clone(), arguments: vec![key.into()],
                conditions: request.conditions.clone() },
            status: Status::Observed, positive, reads, negative: vec![], missing: vec![], premises: vec![],
        }).map_err(|_| Error::Source)?);
    }
    Ok(parts)
}

pub struct Checkpoint {
    state: incremental::State,
    groups: BTreeSet<String>,
}

impl Checkpoint {
    /// Removing a document or disabling S14 invalidates all its old groups.
    pub fn withdraw(self) -> BTreeSet<String> { self.groups }
}

pub fn run<'a, V: EvidenceVerifier>(
    host: &Host<'_>, request: Request<'a, V>, prior: Option<&Checkpoint>,
) -> Result<Draft<'a, V>, Error> {
    host.check()?;
    let md = &request.intake.markdown;
    let publication = request.publication;
    if request.ledger.bind_publication(request.base, publication).map_err(|_| Error::Authorization)?
        != *publication { return Err(Error::Authorization); }
    let manifest = md.source.workspace.archive(publication).map_err(|_| Error::Authorization)?;
    let origin = identity_key(&["inventory", "1"]);
    let mut pins = request.base.sources.iter()
        .filter(|s| s.0.0 == "validTarget" && s.4 == origin);
    let Some(((_, target), object, lo, hi, _)) = pins.next() else { return Err(Error::Authorization) };
    if pins.next().is_some() || target.as_slice() != std::slice::from_ref(request.snapshot)
        || lo != &Nat::default() || hi != &Nat::from(manifest.len() as u64)
        || !request.base.objects.iter().any(|(id, raw)| id == object && raw == &manifest)
    { return Err(Error::Authorization); }
    if host.environment != &request.intake.environment || request.budget == 0
        || request.conditions.windows(2).any(|p| p[0].key >= p[1].key)
        || request.proposals.keys().chain(request.missing.keys()).any(|id| !md.anchors.contains_key(id))
    { return Err(Error::Source); }
    let mut refresh = if let Some(old) = prior {
        incremental::refresh(&old.state, md, request.base, request.snapshot, request.budget,
            request.fields, request.trusted).map_err(Error::Audit)?
    } else {
        let current = incremental::capture(md, request.base, request.snapshot, request.budget,
            request.fields, request.trusted).map_err(Error::Audit)?;
        incremental::Refresh {
            current, relocated: BTreeMap::new(), retired: BTreeSet::new(),
            affected: md.anchors.keys().copied().collect(), pending: BTreeSet::new(),
        }
    };
    let audit = refresh.current.audit();
    let report = &audit.index.document;
    let owners = verify::anchors(md, request.base, &report.document).map_err(Error::Audit)?;
    let covered: BTreeSet<_> = owners.values().copied().collect();
    let conflict: BTreeSet<_> = refresh.current.conflicts().map(|(id, _)| id).collect();
    let excluded = report.applies == terms::Applies::Excluded
        || report.replacements.iter().any(|s| s.0.1.last() == Some(&report.document));
    // This receipt commits to the authenticated package, without copying
    // other documents, proposals or private decision bytes into every proof.
    let receipt = serde_json::to_vec(&("s14.receipt/1", publication, request.snapshot,
        hashed(request.base)?, md.source.object)).map_err(|_| Error::Source)?;
    let archive = Id::from(Sha256::digest(&receipt));
    let mut groups = BTreeMap::new();
    let mut retired_groups = prior.map(|old| old.groups.clone()).unwrap_or_default();
    for anchor in md.anchors() {
        host.check()?;
        let id = anchor.id;
        let stage = if excluded {
            Stage::Excluded
        } else if !covered.contains(&id) || report.applies == terms::Applies::Unknown
            || request.missing.get(&id).is_some_and(|m| !m.is_empty())
            || report.lookups.iter().any(|l| l.owner == id && l.resolved.is_none())
        {
            Stage::Collect
        } else if conflict.contains(&id) {
            Stage::Conflict
        } else if let Some(purpose) = request.proposals.get(&id) {
            Stage::Propose(*purpose)
        } else {
            Stage::Ready
        };
        match stage {
            Stage::Conflict | Stage::Excluded => { refresh.pending.remove(&id); }
            Stage::Collect | Stage::Propose(_) => { refresh.pending.insert(id); }
            Stage::Ready => {}
        }
        let scope = serde_json::to_vec(&("s14.fragment/1", request.input, archive, id,
            &report.workspace_fingerprint, &report.target, &report.document, &request.conditions))
            .map_err(|_| Error::Source)?;
        let key = format!("{:x}", Sha256::digest(scope));
        let parts = if stage == Stage::Ready {
            retired_groups.remove(&key);
            observe(&request, &refresh.current, id, &key, archive)?
        } else { Vec::new() };
        groups.insert(id, Group { key, stage, parts });
    }
    host.check()?;
    Ok(Draft { request, refresh, groups, retired_groups, receipt })
}

impl<V: EvidenceVerifier> Draft<'_, V> {
    pub fn groups(&self) -> &BTreeMap<Id, Group> { &self.groups }
    pub fn refresh(&self) -> &incremental::Refresh { &self.refresh }
    pub fn retired_groups(&self) -> &BTreeSet<String> { &self.retired_groups }

    pub fn checkpoint(self) -> Checkpoint {
        Checkpoint { state: self.refresh.current,
            groups: self.groups.into_values().filter(|g| g.stage == Stage::Ready).map(|g| g.key).collect() }
    }

    fn check(&self, host: &Host<'_>) -> Result<(), Error> {
        host.check()?;
        if host.environment != &self.request.intake.environment { return Err(Error::Authorization); }
        Ok(())
    }

    pub fn window(&self, host: &Host<'_>, selection: agent::Selection) -> Result<agent::Window<'_>, Error> {
        self.check(host)?;
        if self.groups.get(&selection.focus).map(|g| g.stage) != Some(Stage::Propose(selection.purpose)) {
            return Err(Error::Proposal);
        }
        let req = &self.request;
        let window = agent::prepare(&req.intake.markdown, req.base, req.snapshot, req.budget,
            req.fields, selection).map_err(Error::Audit)?;
        if window.pieces().iter().any(|(_, id, _)| !matches!(
            self.groups.get(id).map(|g| g.stage), Some(Stage::Propose(_) | Stage::Ready)
        )) { return Err(Error::Proposal); }
        self.check(host)?;
        Ok(window)
    }

    /// Rebuild the same authorized window before parsing each response. Even
    /// a validated reading must travel through the independent review ledger.
    pub fn reread(&self, host: &Host<'_>, selection: agent::Selection, response: &[u8])
        -> Result<verify::Pending, Error>
    {
        let window = self.window(host, selection)?;
        let review = window.review(response).map_err(|_| Error::Proposal)?;
        let req = &self.request;
        let pending = verify::reread(&req.intake.markdown, req.base, req.snapshot, req.budget,
            req.fields, req.trusted, &review).map_err(Error::Audit)?;
        self.check(host)?;
        Ok(pending)
    }

    pub fn program(&self, host: &Host<'_>) -> Result<release::Program, Error> {
        self.check(host)?;
        let report = &self.refresh.current.audit().index.document;
        let unit = dispatch::Unit { target: report.workspace_fingerprint.clone(),
            context: report.target.clone(), environment: host.environment.clone() };
        let plan = dispatch::Plan {
            plugin: ID, phase: 14, rule: "join".into(), output: GROUP.into(),
            kind: Proposition::Observation,
            inputs: PARTS.iter().map(|part| dispatch::Port {
                trigger: trigger(part), kind: Proposition::Observation,
                arguments: vec![dispatch::Argument::Variable(0)],
            }).collect(),
        };
        Ok(release::Program { units: BTreeMap::from([(self.request.input, unit)]), plans: vec![plan] })
    }

    pub fn ingest(&self, host: &Host<'_>, mut authorize: impl FnMut(Id, &Record) -> bool)
        -> Result<Vec<Support>, Error>
    {
        self.check(host)?;
        let mut seeds = Vec::new();
        for (&id, group) in &self.groups {
            for part in &group.parts {
                seeds.push(part.verify(&[], |record, _| authorize(id, record))
                    .map_err(|_| Error::Authorization)?);
            }
        }
        self.check(host)?;
        Ok(seeds)
    }

    /// Only replayed fragment and heading rows may enter this projector.
    /// No S14 internal predicate or proposed interpretation becomes a row.
    pub fn proof(&self, host: &Host<'_>, id: Id, source: &Source, frozen: &dispatch::Frozen,
        verifier: &dyn archive::Verifier) -> Result<archive::Report, Error>
    {
        self.check(host)?;
        let req = &self.request;
        let md = &req.intake.markdown;
        let group = self.groups.get(&id).ok_or(Error::Source)?;
        let anchor = md.anchors.get(&id).ok_or(Error::Source)?;
        let doc = &self.refresh.current.audit().index.document.document;
        let ((table, args), object, lo, hi, producer) = source;
        if group.stage != Stage::Ready || !req.base.sources.contains(source)
            || producer != super::VERSION || *lo != Nat::from(anchor.bytes.start as u64)
            || *hi != Nat::from(anchor.bytes.end as u64)
            || object != &triai_core::package::ObjectId::Name(format!("{:x}", Sha256::digest(md.source.text.as_bytes())))
        { return Err(Error::Source); }
        let fragment = match (table.as_str(), args.as_slice()) {
            ("rangeAtDoc", [fragment, d]) if d == doc => fragment,
            ("sectionAnchor", [d, token, fragment]) if d == doc => {
                let title = anchor.title.as_ref().ok_or(Error::Source)?;
                if !req.base.dictionary.contains(&(token.clone(), "anchor".into(), identity_key(&[title]))) {
                    return Err(Error::Source);
                }
                fragment
            }
            _ => return Err(Error::Source),
        };
        if verify::anchors(md, req.base, doc).map_err(Error::Audit)?.get(fragment) != Some(&id) {
            return Err(Error::Source);
        }
        let ordered = group.parts.iter().map(|p| frozen.supports.get(&p.id()).ok_or(Error::Source))
            .collect::<Result<Vec<_>, _>>()?;
        let task = dispatch::Task { phase: 14, unit: req.input, plugin: ID, rule: "join".into() };
        let dispatch::Decision::Proposed(joint) = self.derive(host, &task, &ordered)
            else { return Err(Error::Source) };
        if !frozen.supports.contains_key(&joint.id()) { return Err(Error::Source); }
        let mut root = joint.record().clone();
        root.producer.rule = "project".into();
        root.claim.predicate = table.clone();
        root.claim.arguments = args.iter().map(ToString::to_string).collect();
        root.premises = vec![joint.id()];
        let root = Observation::new(root).map_err(|_| Error::Source)?;
        let mut observations = group.parts.clone();
        observations.push(*joint);
        let root_id = root.id();
        observations.push(root);
        let materials = BTreeMap::from([
            (md.source.object, md.source.text.as_bytes()),
            (Id::from(Sha256::digest(&self.receipt)), self.receipt.as_slice()),
        ]);
        let report = archive::Report::build(source.0.clone(), root_id, &observations, &materials, verifier)
            .map_err(|_| Error::Authorization)?;
        self.check(host)?;
        Ok(report)
    }

    pub fn derive(&self, host: &Host<'_>, task: &dispatch::Task, parts: &[&Support]) -> dispatch::Decision {
        use dispatch::Decision;
        if self.check(host).is_err() || task.plugin != ID || task.rule != "join"
            || task.phase != 14 || task.unit != self.request.input || parts.len() != PARTS.len()
        { return Decision::NoMatch; }
        let mut joint = parts[0].observation().record().clone();
        let [key] = joint.claim.arguments.as_slice() else { return Decision::NoMatch };
        let Some(group) = self.groups.values().find(|g| &g.key == key) else { return Decision::NoMatch };
        if group.stage != Stage::Ready || group.parts.len() != parts.len() { return Decision::NoMatch; }
        for (support, expected) in parts.iter().zip(&group.parts) {
            if support.observation().id() != expected.id()
                || support.conditions() != self.request.conditions.as_slice()
            { return Decision::NoMatch; }
            joint.premises.push(expected.id());
            joint.positive.extend(expected.record().positive.iter().cloned());
            joint.reads.extend(expected.record().reads.iter().cloned());
        }
        joint.claim.predicate = GROUP.into();
        joint.producer.rule = "join".into();
        match Observation::new(joint) {
            Ok(observation) => Decision::Proposed(Box::new(observation)),
            Err(_) => Decision::Pending("S14 joint evidence".into()),
        }
    }
}
