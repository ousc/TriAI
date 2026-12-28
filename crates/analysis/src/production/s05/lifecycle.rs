//! Direct runtime probe records. Only an importer authorized for successful
//! runtime operations may supply these events. Never synthesize them from
//! target discovery, debugger attachment, script parsing or a pause.
//! Sequence fields refer to prior records in this same host recorder stream.
use super::{Error, EventIndex, EventKey, Nat, Report, name, stream};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub runtime: String,
    /// Sequence of the create event, including on create itself.
    pub created: Nat,
    pub action: Action,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Create { engine: String, version: String },
    Destroy {},
    Enter { thread: String, context: String },
    Exit { thread: String, entered: Nat },
    Load { thread: String, entered: Nat, module: String, revision: String },
    Acquire { thread: String, entered: Nat, module: String, loaded: Nat, handle: String },
    Use { thread: String, entered: Nat, handle: String, acquired: Nat },
    Member {
        thread: String,
        entered: Nat,
        handle: String,
        acquired: Nat,
        operation: super::dispatch::Member,
    },
    Release { thread: String, entered: Nat, handle: String, acquired: Nat },
}

/// Build and run provenance, creation, binding scope, load generation and
/// acquisition all participate in identity. Reused addresses never suffice.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub build: Nat,
    pub deployment: Nat,
    pub runtime: String,
    pub created: EventKey,
    pub thread: String,
    pub context: String,
    pub entered: EventKey,
    pub module: String,
    pub revision: String,
    pub loaded: EventKey,
    pub handle: String,
    pub acquired: EventKey,
}

struct Scope {
    context: String,
    entered: EventKey,
    handles: BTreeMap<String, usize>,
}

struct Instance {
    created: EventKey,
    stacks: BTreeMap<String, Vec<Scope>>,
    // A reload is visible to every active entry of this context.
    modules: BTreeMap<(String, String), (String, EventKey)>,
}

pub struct History {
    index: EventIndex,
    events: BTreeMap<EventKey, Probe>,
    instances: BTreeMap<String, Instance>,
    references: Vec<Reference>,
    // For an observed use, None denotes a stale or unobserved reference.
    uses: BTreeMap<EventKey, Option<usize>>,
}

impl History {
    pub fn events(&self) -> &BTreeMap<EventKey, Probe> { &self.events }
    pub fn sources(&self, key: &EventKey) -> &[Report] { self.index.sources(key) }
    pub fn references(&self) -> &[Reference] { &self.references }
    pub fn uses(&self) -> impl Iterator<Item = (&EventKey, Option<&Reference>)> {
        self.uses.iter().map(|(key, index)| (key, index.map(|i| &self.references[i])))
    }
    pub fn current(&self, reference: &Reference) -> bool {
        self.instances.get(&reference.runtime)
            .and_then(|vm| vm.stacks.get(&reference.thread))
            .and_then(|stack| stack.last())
            .and_then(|scope| scope.handles.get(&reference.handle))
            .is_some_and(|&i| &self.references[i] == reference)
    }

    fn apply(&mut self, key: &EventKey, probe: &Probe) -> Result<(), Error> {
        use Action::*;
        let runtime = &probe.runtime;
        if let Create { engine, version } = &probe.action {
            name(runtime.clone())?;
            name(engine.clone())?;
            name(version.clone())?;
            if probe.created != key.sequence || self.instances.contains_key(runtime) {
                return Err(Error::Lifecycle);
            }
            self.instances.insert(runtime.clone(), Instance {
                created: key.clone(), stacks: BTreeMap::new(), modules: BTreeMap::new(),
            });
            return Ok(());
        }
        let vm = self.instances.get_mut(runtime).ok_or(Error::Lifecycle)?;
        if vm.created.sequence != probe.created { return Err(Error::Lifecycle); }
        match &probe.action {
            Create { .. } => return Err(Error::Lifecycle),
            Destroy {} => { self.instances.remove(runtime); }
            Enter { thread, context } => {
                vm.stacks.entry(name(thread.clone())?).or_default().push(Scope {
                    context: name(context.clone())?, entered: key.clone(), handles: BTreeMap::new(),
                });
            }
            Exit { thread, entered } => {
                let scope = vm.stacks.get_mut(thread).and_then(Vec::pop).ok_or(Error::Lifecycle)?;
                if &scope.entered.sequence != entered { return Err(Error::Lifecycle); }
                if !vm.stacks.values().flatten().any(|s| s.context == scope.context) {
                    vm.modules.retain(|(context, _), _| *context != scope.context);
                }
            }
            Load { thread, entered, module, revision } => {
                let scope = vm.stacks.get(thread).and_then(|s| s.last()).ok_or(Error::Lifecycle)?;
                if &scope.entered.sequence != entered { return Err(Error::Lifecycle); }
                let context = scope.context.clone();
                vm.modules.insert((context.clone(), name(module.clone())?),
                    (name(revision.clone())?, key.clone()));
                for scope in vm.stacks.values_mut().flatten().filter(|s| s.context == context) {
                    scope.handles.retain(|_, i| &self.references[*i].module != module);
                }
            }
            Acquire { thread, entered, module, loaded, handle } => {
                let scope = vm.stacks.get_mut(thread).and_then(|s| s.last_mut()).ok_or(Error::Lifecycle)?;
                let (revision, generation) = vm.modules.get(&(scope.context.clone(), module.clone()))
                    .ok_or(Error::Lifecycle)?;
                if &scope.entered.sequence != entered || &generation.sequence != loaded
                    || scope.handles.contains_key(handle)
                {
                    return Err(Error::Lifecycle);
                }
                let header = self.index.sources(key).first().ok_or(Error::Stream)?.header();
                scope.handles.insert(name(handle.clone())?, self.references.len());
                self.references.push(Reference {
                    build: header.build.clone(), deployment: header.deployment.clone(),
                    runtime: runtime.clone(), created: vm.created.clone(), thread: thread.clone(),
                    context: scope.context.clone(), entered: scope.entered.clone(),
                    module: module.clone(), revision: revision.clone(), loaded: generation.clone(),
                    handle: handle.clone(), acquired: key.clone(),
                });
            }
            Use { thread, entered, handle, acquired }
            | Member { thread, entered, handle, acquired, .. }
            | Release { thread, entered, handle, acquired } => {
                let scope = vm.stacks.get_mut(thread).and_then(|s| s.last_mut())
                    .filter(|s| &s.entered.sequence == entered);
                let index = scope.as_ref().and_then(|s| s.handles.get(handle)).copied()
                    .filter(|&i| &self.references[i].acquired.sequence == acquired);
                if !matches!(&probe.action, Release { .. }) {
                    self.uses.insert(key.clone(), index);
                } else if index.is_some() {
                    scope.ok_or(Error::Lifecycle)?.handles.remove(handle);
                } else {
                    return Err(Error::Lifecycle);
                }
            }
        }
        Ok(())
    }
}

/// Each event excerpt must be an independently authenticated Probe. The
/// host checks the emitter's authority, not merely its claimed producer.
pub fn collect(reports: &[Report], authorize: impl FnMut(&Report) -> bool) -> Result<History, Error> {
    let (index, keys) = stream(reports, authorize)?;
    let mut history = History {
        index, events: BTreeMap::new(), instances: BTreeMap::new(),
        references: Vec::new(), uses: BTreeMap::new(),
    };
    for key in keys {
        let report = history.index.sources(&key).first().ok_or(Error::Stream)?;
        let probe = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Decode)?;
        history.apply(&key, &probe)?;
        history.events.insert(key, probe);
    }
    Ok(history)
}
