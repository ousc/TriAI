//! Immutable plugin cutovers. The host stages each version under a separate
//! approved registry, compares the results, then decides whether to publish.
//! A previous receipt is not an authority for a new version.
use super::{
    archive::{self, Materials, Verifier},
    coverage::{Coverage, Scope, Summary},
    observation::{Claim, Id, Observation, Record, Status, Support},
    registry::{self, Identity, Plugin, Registry, Scene, Target},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
};
use triai_core::{
    incremental::{
        contributions::Contributions,
        join::{Derived, Fact, Proof},
        rederive::{self, Inventory, State},
        strata::{Clause, Domain},
    },
    package::{Nat, Row, Source},
};

/// One target and execution context, with input covering the frozen
/// repository revisions, evidence, environment and accepted proposal set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub digest: Id,
    pub target: String,
    pub context: String,
    pub context_id: Nat,
}

/// Pinned by the host, never inferred from a proposed observation. The digest
/// covers executable tools, validators, templates and implementation bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub contract: Plugin,
    pub implementation: Id,
    pub rules: BTreeMap<String, String>,
}

pub struct Run {
    pub pin: Pin,
    pub coverage: Coverage,
    pub conflicts: Vec<Observation>,
    /// Complete joint reports, not individual necessary fragments.
    pub reports: BTreeMap<Source, Vec<u8>>,
}

pub struct Frozen {
    pub input: Input,
    pub target: Target,
    /// Omit a disabled scene. A replacement supplies a fresh Run in its slot.
    pub runs: BTreeMap<Scene, Run>,
    /// The host pins the owner of every executable rule, independently
    /// of whether that plugin is available for this particular target.
    pub clauses: Vec<(Identity, Clause)>,
    /// Complete host inventory of external providers per base relation.
    /// A required missing provider opens the domain, including on zero hits.
    pub providers: BTreeMap<String, BTreeSet<Identity>>,
    pub domains: BTreeMap<String, Domain>,
}

/// Independent host policy binds the exact frozen input, executable and
/// validator digests, rule versions, program, coverage and provider inventory.
/// In particular it must not accept a different program under an old pin.
pub trait Authority: Verifier {
    fn approves(&self, frozen: &Frozen) -> bool;
}

#[derive(Debug)]
pub enum Error<E> {
    WrongInput,
    InvalidPin,
    ChangedWithoutUpgrade(Identity),
    Rejected(archive::Error),
    Registry(registry::Error),
    Evaluation(rederive::Error<E>),
    Interrupted(E),
    ReplayMismatch,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Receipt<'a> {
    input: &'a Input,
    target: &'a Target,
    pins: BTreeMap<Scene, &'a Pin>,
    pub coverage: BTreeMap<Scene, Summary<'a>>,
    pub conflicts: BTreeSet<(Identity, Claim, Id)>,
    pub blocked: BTreeMap<Identity, registry::Error>,
    pub withheld: BTreeSet<Source>,
    pub groups: Inventory,
    pub members: BTreeSet<Fact>,
    pub proofs: Derived,
    pub unknown: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug)]
pub struct Difference {
    pub sources: Contributions,
    pub added: BTreeSet<Fact>,
    pub removed: BTreeSet<Fact>,
    pub coverage_changed: BTreeSet<Scene>,
    pub conflicts_added: BTreeSet<(Identity, Claim, Id)>,
    pub conflicts_removed: BTreeSet<(Identity, Claim, Id)>,
    pub changed_domains: BTreeSet<String>,
}

impl Receipt<'_> {
    pub fn compare(&self, next: &Receipt<'_>) -> Result<Difference, Error<std::convert::Infallible>> {
        if self.input != next.input || self.target.language != next.target.language
            || self.target.conditions != next.target.conditions
        {
            return Err(Error::WrongInput);
        }
        for (scene, old) in &self.pins {
            if let Some(new) = next.pins.get(scene) {
                if old.contract.id == new.contract.id && old != new {
                    return Err(Error::ChangedWithoutUpgrade(old.contract.id));
                }
            }
        }
        let coverage_changed = Scene::ALL.into_iter().filter(|scene| {
            self.coverage.get(scene) != next.coverage.get(scene)
        }).collect();
        let changed_domains = self.unknown.keys().chain(next.unknown.keys())
            .filter(|name| self.unknown.get(*name) != next.unknown.get(*name))
            .cloned().collect();
        Ok(Difference {
            sources: Contributions {
                withdrawn: self.groups.keys().filter(|s| !next.groups.contains_key(*s)).cloned().collect(),
                added: next.groups.keys().filter(|s| !self.groups.contains_key(*s)).cloned().collect(),
            },
            added: next.members.difference(&self.members).cloned().collect(),
            removed: self.members.difference(&next.members).cloned().collect(),
            coverage_changed,
            conflicts_added: next.conflicts.difference(&self.conflicts).cloned().collect(),
            conflicts_removed: self.conflicts.difference(&next.conflicts).cloned().collect(),
            changed_domains,
        })
    }
}

fn matches(pin: &Pin, record: &Record, input: &Input) -> bool {
    let id = pin.contract.id;
    let version = id.version;
    let producer = &record.producer;
    producer.scene == id.scene.as_str()
        && producer.version == format!("{}.{}.{}", version.major, version.minor, version.patch)
        && pin.rules.get(&producer.rule) == Some(&producer.rule_version)
        && pin.contract.writes.contains(&record.claim.predicate)
        && record.claim.input == input.digest
        && record.claim.target == input.target
        && record.claim.context == input.context
}

// Recheck every transitive premise before it can be used by the root.
// A disabled or replaced producer removes the entire dependent group.
struct Check<'a> {
    input: &'a Input,
    active: &'a BTreeMap<Scene, &'a Pin>,
    authority: &'a dyn Authority,
    unavailable: Cell<bool>,
    dependencies: RefCell<BTreeSet<Id>>,
}

impl Verifier for Check<'_> {
    fn verify(&self, record: &Record, joint: &[Support], materials: &Materials<'_>) -> bool {
        let Ok(scene) = record.producer.scene.parse::<Scene>() else {
            return false;
        };
        if !self.active.get(&scene).is_some_and(|p| matches(p, record, self.input)) {
            self.unavailable.set(true);
            return false;
        }
        if !self.authority.verify(record, joint, materials) {
            return false;
        }
        let mut deps = self.dependencies.borrow_mut();
        deps.extend(materials.keys().copied());
        deps.extend(record.premises.iter().copied());
        true
    }

    fn projects(&self, support: &Support, row: &Row) -> bool {
        self.authority.projects(support, row)
    }
}

impl Frozen {
    /// Require equality with the archived result of this exact generation.
    /// A rollback never infers the intended version from the current registry.
    pub fn rollback<E>(
        &self,
        expected: &Receipt<'_>,
        registry: &Registry,
        authority: &dyn Authority,
        allow: impl FnMut(&Fact, &Proof) -> bool,
        charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Receipt<'_>, Error<E>> {
        let restored = self.evaluate(registry, authority, allow, charge)?;
        if &restored != expected {
            return Err(Error::ReplayMismatch);
        }
        Ok(restored)
    }

    /// Replaying a rollback uses the original Frozen plus the separately
    /// approved registry and authority for those exact pins. It never merges
    /// the previous generation's successful verifier outputs into this run.
    pub fn evaluate<E>(
        &self,
        registry: &Registry,
        authority: &dyn Authority,
        allow: impl FnMut(&Fact, &Proof) -> bool,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<Receipt<'_>, Error<E>> {
        if !authority.approves(self) {
            return Err(Error::InvalidPin);
        }
        let mut pins = BTreeMap::new();
        let mut active = BTreeMap::new();
        let mut blocked = BTreeMap::new();
        let mut coverage = BTreeMap::new();
        for (&scene, run) in &self.runs {
            charge().map_err(Error::Interrupted)?;
            let pin = &run.pin;
            let id = pin.contract.id;
            let summary = run.coverage.summary();
            if id.scene != scene || summary.scene != id || summary.input != self.input.digest
                || !pin.rules.keys().eq(pin.contract.rules.iter())
                || pin.rules.values().any(|v| v.trim().is_empty())
            {
                return Err(Error::InvalidPin);
            }
            pins.insert(scene, pin);
            match registry.resolve(id, &self.target) {
                Ok(plugin) if plugin == &pin.contract => {
                    active.insert(scene, pin);
                    coverage.insert(scene, summary);
                }
                Ok(_) => return Err(Error::InvalidPin),
                Err(reason @ (registry::Error::MissingCapability | registry::Error::MissingCondition
                    | registry::Error::UnsupportedLanguage | registry::Error::Disabled)) => {
                    blocked.insert(id, reason);
                }
                Err(other) => return Err(Error::Registry(other)),
            }
        }
        let mut groups = Inventory::new();
        let mut conflicts = BTreeSet::new();
        let mut withheld = BTreeSet::new();
        let mut domains = self.domains.clone();
        let withdrawn: BTreeSet<Id> = coverage.values()
            .flat_map(|summary| summary.withdrawn.keys().copied()).collect();
        for (&scene, run) in &self.runs {
            if !active.contains_key(&scene) {
                withheld.extend(run.reports.keys().cloned());
                continue;
            }
            for conflict in &run.conflicts {
                let record = conflict.record();
                if record.status != Status::Conflict || !matches(&run.pin, record, &self.input) {
                    return Err(Error::InvalidPin);
                }
                conflicts.insert((run.pin.contract.id, record.claim.clone(), conflict.id()));
            }
            for (source, bytes) in &run.reports {
                charge().map_err(Error::Interrupted)?;
                if !self.providers.get(&(source.0).0).is_some_and(|owners| owners.contains(&run.pin.contract.id)) {
                    return Err(Error::InvalidPin);
                }
                let check = Check {
                    input: &self.input,
                    active: &active,
                    authority,
                    unavailable: Cell::new(false),
                    dependencies: RefCell::default(),
                };
                let support = match archive::replay(source, bytes, &check) {
                    Ok(support) => support,
                    Err(_) if check.unavailable.get() => {
                        withheld.insert(source.clone());
                        domains.insert((source.0).0.clone(), Domain::Open("missing premise".into()));
                        continue;
                    }
                    Err(e) => return Err(Error::Rejected(e)),
                };
                let root = support.observation();
                if !matches(&run.pin, root.record(), &self.input) {
                    return Err(Error::InvalidPin);
                }
                let mut dependencies = check.dependencies.into_inner();
                dependencies.insert(root.id());
                if !withdrawn.is_disjoint(&dependencies) {
                    withheld.insert(source.clone());
                    domains.insert((source.0).0.clone(), Domain::Open("withdrawn support".into()));
                    continue;
                }
                groups.insert(source.clone(), dependencies);
            }
        }

        let available = |id: &Identity| {
            active.get(&id.scene).is_some_and(|p| p.contract.id == *id)
        };
        for (relation, owners) in &self.providers {
            if owners.is_empty() || owners.iter().any(|id| !available(id)) {
                domains.insert(relation.clone(), Domain::Open("missing provider".into()));
            } else if owners.iter().any(|id| {
                let scan = &coverage[&id.scene];
                scan.failed != 0 || !scan.pending.is_empty()
                    || !matches!(scan.scope, Scope::Closed(units) if scan.successful == units.len())
                    || !self.runs[&id.scene].conflicts.is_empty()
            }) {
                domains.insert(relation.clone(), Domain::Open("incomplete coverage".into()));
            }
        }
        let mut clauses = Vec::new();
        for (id, clause) in &self.clauses {
            if !available(id) {
                domains.insert(clause.positive.head.relation.clone(), Domain::Open("missing rule".into()));
                continue;
            }
            if !active[&id.scene].rules.contains_key(&clause.positive.id) {
                return Err(Error::InvalidPin);
            }
            clauses.push(clause.clone());
        }
        // A version transition can change both the rule graph and coverage.
        // State::apply is only for source changes under an unchanged program.
        let state = State::build(
            self.input.context_id.clone(), &clauses, &domains, groups, allow, charge,
        ).map_err(Error::Evaluation)?;
        let solution = state.solution();
        Ok(Receipt {
            input: &self.input,
            target: &self.target,
            pins,
            coverage,
            conflicts,
            blocked,
            withheld,
            groups: state.groups().clone(),
            members: solution.ranks.keys().cloned().collect(),
            proofs: solution.supports.clone(),
            unknown: solution.unknown.clone(),
        })
    }
}
