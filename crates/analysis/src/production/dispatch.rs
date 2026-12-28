//! Positive production rounds over frozen host inputs. A unit identifies one
//! target and execution context. Only independently checked supports enter joins.
use super::{
    observation::{Claim, Condition, Id, Observation, Proposition, Record, Support},
    registry::{self, Identity, Plugin, Registry, Target, Trigger},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    incremental::join::{self, Atom, Fact, Index, Rule, Term},
    package::Nat,
};

pub struct Unit {
    pub target: String,
    pub context: String,
    pub environment: Target,
}

pub enum Argument {
    Variable(usize),
    Literal(String),
}

pub struct Port {
    pub trigger: Trigger,
    pub kind: Proposition,
    pub arguments: Vec<Argument>,
}

/// Host-pinned plan, not a rule or a routing table supplied by a proposal.
pub struct Plan {
    pub plugin: Identity,
    pub rule: String,
    pub phase: u32,
    pub inputs: Vec<Port>,
    pub output: String,
    pub kind: Proposition,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct Task {
    pub phase: u32,
    pub unit: Id,
    pub plugin: Identity,
    pub rule: String,
}

pub enum Decision {
    NoMatch,
    Pending(String),
    Proposed(Box<Observation>),
}

#[derive(Clone, Copy, Debug)]
pub enum Direction {
    Sources,
    Uses,
}

/// Routing uses the frozen object's reverse and forward indexes. The same
/// semantic input must return identical routes irrespective of its producer.
pub trait Host {
    fn routes(&self, claim: &Claim, inherited: &[Condition]) -> BTreeSet<(Id, String)>;
    fn derive(&self, task: &Task, ordered: &[&Support]) -> Decision;
    fn verify(&self, unit: Id, plugin: &Plugin, record: &Record, joint: &[Support]) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    InvalidPlan,
    InvalidRoute,
    WrongInput,
    InvalidOutput,
    Join(join::Error),
    Interrupted(E),
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Reason {
    Blocked(registry::Error),
    MissingJointInput,
    Unresolved(String),
    Rejected,
}

/// Keys of pending work include the contributing observations. A blocked
/// subscription is not evidence that its result set is empty.
#[derive(Debug, Default)]
pub struct Frozen {
    pub supports: BTreeMap<Id, Support>,
    pub alternatives: BTreeMap<(Claim, Vec<Condition>), BTreeSet<Id>>,
    pub sources: BTreeMap<Id, BTreeSet<Id>>,
    pub uses: BTreeMap<Id, BTreeSet<Id>>,
    pub pending: BTreeMap<(Task, Vec<Id>), Reason>,
    pub rounds: BTreeMap<Task, usize>,
}

fn number(bytes: Id) -> Nat {
    let mut value = Nat::default();
    for byte in bytes {
        value.0 <<= 8usize;
        value.0 += u32::from(byte);
    }
    value
}

fn value(text: &str) -> Nat {
    number(Sha256::digest(text.as_bytes()).into())
}

impl Plan {
    fn index<E>(&self, plugin: &Plugin) -> Result<Index, Error<E>> {
        if !plugin.rules.contains(&self.rule) || !plugin.writes.contains(&self.output) {
            return Err(Error::InvalidPlan);
        }
        let mut body = Vec::new();
        for (i, port) in self.inputs.iter().enumerate() {
            if !plugin.triggers.contains(&port.trigger) {
                return Err(Error::InvalidPlan);
            }
            // One hidden column per position identifies the checked support
            // without conflating different guards on otherwise equal tuples.
            let mut terms = vec![Term::Var(i)];
            for arg in &port.arguments {
                terms.push(match arg {
                    Argument::Literal(text) => Term::Const(value(text)),
                    Argument::Variable(v) => Term::Var(
                        v.checked_add(self.inputs.len()).ok_or(Error::InvalidPlan)?,
                    ),
                });
            }
            body.push(Atom { relation: i.to_string(), terms });
        }
        // This intermediate head only groups matches. The actual conclusion
        // is checked by the host and can include generated declarations.
        Index::new(vec![Rule {
            id: self.rule.clone(),
            head: Atom { relation: "matched".into(), terms: Vec::new() },
            body,
        }]).map_err(Error::Join)
    }
}

struct Work<'a> {
    plan: &'a Plan,
    index: Index,
    delta: BTreeSet<Fact>,
    inputs: BTreeMap<Fact, Id>,
    waiting: BTreeSet<Fact>,
}

impl Frozen {
    /// Reachability in the verified support graph, not a conjunction of all
    /// alternative supports. Direct groups remain on the original records.
    pub fn trace<E>(
        &self,
        root: Id,
        direction: Direction,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<BTreeSet<Id>, Error<E>> {
        if !self.supports.contains_key(&root) {
            return Err(Error::WrongInput);
        }
        let edges = match direction {
            Direction::Sources => &self.sources,
            Direction::Uses => &self.uses,
        };
        let mut reached = BTreeSet::new();
        let mut queue = BTreeSet::from([root]);
        while let Some(node) = queue.pop_first() {
            charge().map_err(Error::Interrupted)?;
            if reached.insert(node) {
                for &next in edges.get(&node).into_iter().flatten() {
                    charge().map_err(Error::Interrupted)?;
                    queue.insert(next);
                }
            }
        }
        reached.remove(&root);
        Ok(reached)
    }

    fn accept(&mut self, support: Support, fresh: &mut BTreeSet<Id>) {
        let obs = support.observation();
        let id = obs.id();
        if self.supports.contains_key(&id) {
            return;
        }
        let key = (obs.claim().clone(), support.conditions().to_vec());
        let group = self.alternatives.entry(key).or_default();
        // A cycle may supply another proof, but cannot create another round
        // just by wrapping an existing fact in a new provenance record.
        if group.is_empty() {
            fresh.insert(id);
        }
        group.insert(id);
        for &source in &obs.record().premises {
            self.sources.entry(id).or_default().insert(source);
            self.uses.entry(source).or_default().insert(id);
        }
        self.supports.insert(id, support);
    }
}

type Plans<'a> = BTreeMap<(Identity, Trigger), Vec<(&'a Plan, usize)>>;

struct Dispatch<'a, H> {
    registry: &'a Registry,
    units: &'a BTreeMap<Id, Unit>,
    host: &'a H,
    plans: Plans<'a>,
    work: BTreeMap<Task, Work<'a>>,
    runnable: BTreeSet<Task>,
    frozen: Frozen,
}

impl<H: Host> Dispatch<'_, H> {
    fn route<E>(&mut self, id: Id, charge: &mut impl FnMut() -> Result<(), E>) -> Result<(), Error<E>> {
        let support = &self.frozen.supports[&id];
        let claim = support.observation().claim();
        for (unit, index) in self.host.routes(claim, support.conditions()) {
            charge().map_err(Error::Interrupted)?;
            let scope = self.units.get(&unit).ok_or(Error::InvalidRoute)?;
            if scope.target != claim.target || scope.context != claim.context {
                return Err(Error::InvalidRoute);
            }
            let trigger = Trigger { input: claim.predicate.clone(), index };
            for (plugin, resolved) in self.registry.subscribers(&trigger, &scope.environment) {
                let ports = self.plans.get(&(plugin, trigger.clone())).ok_or(Error::InvalidPlan)?;
                for &(plan, i) in ports {
                    charge().map_err(Error::Interrupted)?;
                    let port = &plan.inputs[i];
                    if claim.proposition != port.kind {
                        continue;
                    }
                    if claim.arguments.len() != port.arguments.len() {
                        return Err(Error::WrongInput);
                    }
                    let task = Task { phase: plan.phase, unit, plugin, rule: plan.rule.clone() };
                    let approved = match resolved {
                        Ok(approved) => approved,
                        Err(reason) => {
                            self.frozen.pending.insert((task, vec![id]), Reason::Blocked(reason));
                            continue;
                        }
                    };
                    let state = match self.work.entry(task.clone()) {
                        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::btree_map::Entry::Vacant(entry) => entry.insert(Work {
                            plan,
                            index: plan.index(approved)?,
                            delta: BTreeSet::new(),
                            inputs: BTreeMap::new(),
                            waiting: BTreeSet::new(),
                        }),
                    };
                    let mut args = vec![number(id)];
                    args.extend(claim.arguments.iter().map(|s| value(s)));
                    let fact = Fact { context: number(unit), row: (i.to_string(), args) };
                    if state.inputs.insert(fact.clone(), id).is_none() {
                        state.waiting.insert(fact.clone());
                        state.delta.insert(fact);
                        self.runnable.insert(task);
                    }
                }
            }
        }
        Ok(())
    }

    fn execute<E>(
        &mut self,
        task: Task,
        fresh: &mut BTreeSet<Id>,
        charge: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(), Error<E>> {
        let scope = &self.units[&task.unit];
        let plugin = self.registry.resolve(task.plugin, &scope.environment)
            .map_err(|_| Error::InvalidPlan)?;
        let state = self.work.get_mut(&task).ok_or(Error::InvalidPlan)?;
        let joined = state.index.advance(&state.delta, |_, _| true, &mut *charge)
            .map_err(Error::Interrupted)?;
        state.delta.clear();
        *self.frozen.rounds.entry(task.clone()).or_default() += 1;
        for proof in joined.into_values().flatten() {
            charge().map_err(Error::Interrupted)?;
            let ids: Vec<_> = proof.premises.iter().map(|fact| state.inputs[fact]).collect();
            let ordered: Vec<_> = ids.iter().map(|id| &self.frozen.supports[id]).collect();
            if !compatible(&state.plan.inputs, &ordered) {
                continue;
            }
            for premise in &proof.premises {
                state.waiting.remove(premise);
            }
            let obs = match self.host.derive(&task, &ordered) {
                Decision::NoMatch => continue,
                Decision::Pending(reason) => {
                    if reason.trim().is_empty() {
                        return Err(Error::InvalidOutput);
                    }
                    self.frozen.pending.insert((task.clone(), ids), Reason::Unresolved(reason));
                    continue;
                }
                Decision::Proposed(obs) => obs,
            };
            let producer = &obs.record().producer;
            let claim = obs.claim();
            let version = plugin.id.version;
            if producer.scene != plugin.id.scene.as_str()
                || producer.version != format!("{}.{}.{}", version.major, version.minor, version.patch)
                || producer.rule != task.rule
                || claim.target != scope.target
                || claim.context != scope.context
                || claim.predicate != state.plan.output
                || claim.proposition != state.plan.kind
            {
                return Err(Error::InvalidOutput);
            }
            // A repeated body position is significant to the plugin, but
            // observation verification takes a set of distinct support IDs.
            let joint: Vec<_> = ids.iter().copied().collect::<BTreeSet<_>>()
                .into_iter().map(|id| self.frozen.supports[&id].clone()).collect();
            charge().map_err(Error::Interrupted)?;
            match obs.verify(&joint, |record, premises| {
                self.host.verify(task.unit, plugin, record, premises)
            }) {
                Ok(support) => self.frozen.accept(support, fresh),
                Err(_) => {
                    self.frozen.pending.insert((task.clone(), ids), Reason::Rejected);
                }
            }
        }
        Ok(())
    }
}

/// Digest indexes only select tuples. Recheck exact values and path bindings
/// before presenting anything to a plugin, including repeated variables.
fn compatible(ports: &[Port], ordered: &[&Support]) -> bool {
    let mut guards = BTreeMap::new();
    let mut bindings = BTreeMap::new();
    for (port, support) in ports.iter().zip(ordered) {
        for condition in support.conditions() {
            if guards.insert(&condition.key, &condition.value).is_some_and(|v| v != &condition.value) {
                return false;
            }
        }
        for (arg, actual) in port.arguments.iter().zip(&support.observation().claim().arguments) {
            match arg {
                Argument::Literal(expected) if expected != actual => return false,
                Argument::Variable(key) if bindings.insert(*key, actual).is_some_and(|v| v != actual) => {
                    return false;
                }
                _ => {}
            }
        }
    }
    true
}

/// A single production attempt. Inputs and plugin versions are pinned by
/// the host. Interruptions never return an incomplete frozen result.
pub fn run<E>(
    registry: &Registry,
    input: Id,
    units: &BTreeMap<Id, Unit>,
    plans: &[Plan],
    seeds: impl IntoIterator<Item = Support>,
    host: &impl Host,
    mut charge: impl FnMut() -> Result<(), E>,
) -> Result<Frozen, Error<E>> {
    let mut dispatcher = Dispatch {
        registry,
        units,
        host,
        plans: Plans::new(),
        work: BTreeMap::new(),
        runnable: BTreeSet::new(),
        frozen: Frozen::default(),
    };
    let mut keys = BTreeSet::new();
    for plan in plans {
        charge().map_err(Error::Interrupted)?;
        if plan.inputs.is_empty() || !keys.insert((plan.plugin, &plan.rule)) {
            return Err(Error::InvalidPlan);
        }
        // A typo in an index would otherwise prevent dispatch altogether.
        // Check the pinned contract even when a valid trigger has no hits.
        for unit in units.values() {
            charge().map_err(Error::Interrupted)?;
            match registry.resolve(plan.plugin, &unit.environment) {
                Ok(plugin) => {
                    plan.index(plugin)?;
                    break;
                }
                Err(registry::Error::MissingCapability
                    | registry::Error::MissingCondition
                    | registry::Error::UnsupportedLanguage) => continue,
                Err(_) => return Err(Error::InvalidPlan),
            }
        }
        for (i, port) in plan.inputs.iter().enumerate() {
            dispatcher.plans.entry((plan.plugin, port.trigger.clone()))
                .or_default().push((plan, i));
        }
    }
    let mut initial = BTreeMap::new();
    for seed in seeds {
        charge().map_err(Error::Interrupted)?;
        if seed.observation().claim().input != input {
            return Err(Error::WrongInput);
        }
        initial.insert(seed.observation().id(), seed);
    }
    let mut fresh = BTreeSet::new();
    for support in initial.into_values() {
        dispatcher.frozen.accept(support, &mut fresh);
    }
    // Route all newly checked facts before choosing the earliest ready
    // stage. Later-stage outputs can reopen an earlier stage in one unit
    // without resetting the join state of that stage or its peers.
    loop {
        for id in std::mem::take(&mut fresh) {
            charge().map_err(Error::Interrupted)?;
            dispatcher.route(id, &mut charge)?;
        }
        let Some(task) = dispatcher.runnable.pop_first() else { break };
        dispatcher.execute(task, &mut fresh, &mut charge)?;
    }
    for (task, state) in dispatcher.work {
        for fact in state.waiting {
            charge().map_err(Error::Interrupted)?;
            dispatcher.frozen.pending.entry((task.clone(), vec![state.inputs[&fact]]))
                .or_insert(Reason::MissingJointInput);
        }
    }
    charge().map_err(Error::Interrupted)?;
    Ok(dispatcher.frozen)
}
