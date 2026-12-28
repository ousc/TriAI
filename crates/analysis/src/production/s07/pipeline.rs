//! Detached S07 intake. Native facts, language-query checks and extension
//! activity stay distinct. A runtime invocation cannot create a static R18.
mod intake;
mod release;
use super::{agent, incremental, verify, Id};
use crate::{
    interop::native,
    production::{
        admission::Admission, archive::{self, Materials, Verifier}, coverage, dispatch,
        lifecycle, observation::{self, Claim, Condition, Honey, Observation, Producer,
            Proposition, Read, Record, Status, Support},
        queue::{SliceKey, TaskKey},
        registry::{self, Identity, Plugin, Registry, Scene, Trigger, Version},
    },
    runtime::{EventKey, Report},
    workspace::capture::Capture,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{self, History, Nat, Package, Row},
    workspace::snapshot::Publication,
};

pub use intake::produce;

pub const ID: Identity = Identity { scene: Scene::S07, version: Version::new(1, 0, 0) };
const INPUTS: [&str; 3] = ["s07.discovery", "s07.registration", "s07.dispatch"];
const TABLES: [&str; 4] = ["foreignSig", "exportSig", "debugOrigin", "loaded"];
const JOINT: &str = "s07.checked";

fn trigger(input: &str) -> Trigger {
    Trigger { input: input.into(), index: "s07.target-load".into() }
}

pub fn plugin() -> Plugin {
    let set = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    Plugin {
        id: ID, minimum_host_api: ID.version, conditions: BTreeSet::new(),
        languages: set(&["C", "C++", "c", "cpp", "cmake", "cangjie", "arkts"]),
        requires: BTreeSet::new(),
        reads: set(&INPUTS).into_iter().chain(set(&["R18", "R27"])).collect(),
        triggers: INPUTS.iter().map(|s| trigger(s)).collect(),
        writes: set(&INPUTS).into_iter().chain(set(&TABLES)).chain([JOINT.into()]).collect(),
        rules: set(&["read", "join", "project"]),
        agent_templates: set(&["s07.custom-scan/1", "s07.reflective-construction/1"]),
        validators: set(&["s07.replay/1", "s07.native/1"]),
        dependency_keys: set(&["directory", "order", "descriptor", "flag", "artifact",
            "initializer", "registry", "factory", "effect", "slot", "load", "debug"]),
        acceptance: set(&["19.178"]),
    }
}

pub fn register(registry: &mut Registry) -> Result<(), registry::Error> {
    registry.register(plugin())
}

#[derive(Debug)]
pub enum Error {
    Scope,
    Limit,
    Encoding,
    Query,
    Registry(registry::Error),
    Native(native::Error),
    Package(package::Error),
    Observation(observation::Error),
    Agent(agent::Error),
    Archive(archive::Error),
    Dispatch(dispatch::Error<()>),
    Coverage(coverage::Error),
}

/// Authorized compiler coordinates for a particular extension entry.
/// A missing crosswalk remains unknown, including under open dispatch.
pub struct Coordinates {
    pub call: [Nat; 3],
    pub effects: BTreeSet<[Nat; 4]>,
}

pub struct Language<'a> {
    pub package: &'a Package,
    pub target: Nat,
    pub coordinates: &'a BTreeMap<EventKey, Coordinates>,
}

pub struct Request<'a, 'b> {
    pub capture: &'a Capture,
    pub publication: &'a Publication,
    pub environment: &'a registry::Target,
    pub inputs: &'a verify::Inputs<'a, 'b>,
    pub summaries: &'a incremental::Summaries,
    pub language: Option<Language<'a>>,
    /// Exact authorized compiler/registration supplement for the S03 handoff.
    pub supplement: &'a [u8],
}

pub trait Host {
    /// Bind the manifest, target, load layout, generated operations, summary
    /// read sets and optional language coordinates to this same frozen input.
    fn authorizes(&self, request: &Request<'_, '_>, manifest: &[u8]) -> bool;
    fn accepts(&self, target: Id, report: &Report) -> bool;
    /// The absence of constructed objects does not by itself identify a
    /// reflection gap. The host must have a concrete unresolved operation.
    fn gaps(&self, request: &Request<'_, '_>, checked: &verify::Checked) -> BTreeSet<agent::Gap>;
    fn permits_slices(&self, input: Id, task: &TaskKey, roles: &BTreeMap<agent::Role, SliceKey>) -> bool;
}

pub enum Stage {
    Collect(&'static str),
    Ready(Box<Draft>),
}

pub struct Draft {
    environment: registry::Target,
    checked: verify::Checked,
    index: incremental::Index,
    package: Package,
    seeds: Vec<Observation>,
    joint: Observation,
    roots: Vec<(Row, Observation)>,
    materials: BTreeMap<Id, Vec<u8>>,
    missing: BTreeSet<String>,
    gaps: BTreeSet<agent::Gap>,
}

impl Draft {
    pub fn checked(&self) -> &verify::Checked { &self.checked }
    pub fn index(&self) -> &incremental::Index { &self.index }
    pub fn input(&self) -> Id { self.joint.claim().input }
    pub fn materials(&self) -> &BTreeMap<Id, Vec<u8>> { &self.materials }
    pub fn missing(&self) -> &BTreeSet<String> { &self.missing }
    pub fn gaps(&self) -> &BTreeSet<agent::Gap> { &self.gaps }
    pub fn dictionary(&self) -> &[package::Identity] { &self.package.dictionary }
    pub fn observations(&self) -> impl Iterator<Item = &Observation> {
        self.seeds.iter().chain([&self.joint]).chain(self.roots.iter().map(|(_, o)| o))
    }
    pub fn projections(&self) -> impl Iterator<Item = (&Row, &Observation)> {
        self.roots.iter().map(|(row, obs)| (row, obs))
    }
    pub fn mapping(&self, row: &Row) -> Option<&Claim> {
        self.roots.iter().find(|(r, _)| r == row).map(|(_, obs)| obs.claim())
    }

    /// Only host-selected slices in this frozen archive can become prompts.
    /// A proposal cannot mutate this draft. Accepted changes require re-intake.
    pub fn propose<'a>(
        &'a self, registry: &Registry, task: TaskKey, gap: agent::Gap,
        roles: &BTreeMap<agent::Role, SliceKey>, model: &'a [u8], host: &impl Host,
    ) -> Result<agent::Job<'a>, Error> {
        if registry.resolve(ID, &self.environment).map_err(Error::Registry)? != &plugin()
            || !self.missing.is_empty() || !self.gaps.contains(&gap)
            || task.plugin != ID || task.target != self.joint.claim().target
            || task.coverage != self.input() || !host.permits_slices(self.input(), &task, roles) {
            return Err(Error::Scope);
        }
        agent::prepare(task, gap, roles, &self.materials, model).map_err(Error::Agent)
    }
}

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

fn report(archive: Id, scope: &str) -> Honey {
    Honey::Report { archive, scope: scope.into() }
}

fn observed(
    claim: Claim, rule: &str, premises: Vec<Id>, positive: Vec<Honey>,
) -> Result<Observation, Error> {
    let reads = positive.iter().map(|h| Read::Point { object: match h {
        Honey::Report { archive, .. } | Honey::Generated { archive, .. } |
        Honey::Runtime { archive, .. } => *archive,
        Honey::Source { object, .. } => *object,
    }}).collect();
    Observation::new(Record {
        producer: Producer { scene: "S07".into(), version: "1.0.0".into(),
            rule: rule.into(), rule_version: "1".into() },
        claim, status: Status::Observed, premises, reads, positive,
        missing: Vec::new(), negative: Vec::new(),
    }).map_err(Error::Observation)
}
