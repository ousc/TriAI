//! Enumerate verified S01 actions, not the repository's extension inventory.
//! An unchanged action can replay a receipt, never a previous set of rows.
use super::{Collected, Draft, File, Group, ID, Id, Input, Invocation, Key, Language,
    Output, Registry, Scope, Selection, Target, Unit, action_id, observe, plugin, schedule};
use crate::{
    production::s01::actions::{Action, Kind},
    workspace::{capture::Capture, manifest::Manifest},
};
use sha2::{Digest, Sha256};
use std::{cell::Cell, collections::{BTreeMap, BTreeSet}, sync::atomic::{AtomicBool, Ordering}};

/// Supplied by the trusted installation. The action's argv never chooses a
/// binary or a grammar. The host binds this registration to the real tool.
pub struct Tool {
    pub digest: Id,
    pub language: Language,
    pub environment: Target,
    pub manifest: Manifest,
    pub producer: String,
    pub version: String,
    pub grammar: tree_sitter::Language,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error { Revoked, Scope, AmbiguousTool }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Tool,
    Language,
    Disabled,
    Generated,
    Source,
    Manifest,
    Approval,
    Frontend,
    Incomplete(BTreeSet<File>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub group: Group,
    pub action: Id,
    pub order: u64,
    pub reason: Missing,
}

pub struct Task<'a> {
    pub group: &'a Group,
    pub action: &'a Action,
    pub id: Id,
    pub files: &'a [File],
    pub tool: &'a Tool,
    pub rebuild: bool,
    replaces: bool,
}

impl Task<'_> {
    fn gap(&self, reason: Missing) -> Gap {
        Gap {group: self.group.clone(), action: self.id, order: self.action.order, reason}
    }
}

/// Revalidate the immutable approval on every transition, including before
/// the host hands source bytes to a producer. Replayed receipts must pass
/// exactly the same independent authentication as fresh receipts.
pub trait Host {
    fn live(&self, input: Id) -> bool;
    fn missing(&self, _task: &Task<'_>) -> Option<Missing> { None }
    fn approved(&self, input: Id, task: &Task<'_>) -> bool;
    /// Canonical package selected by the approved build recipe.
    fn package(&self, task: &Task<'_>) -> Option<String>;
    fn replay(&self, _task: &Task<'_>, _package: Id) -> Option<BTreeMap<File, Output>> { None }
    fn collect(&self, task: &Task<'_>, package: Id, inputs: &[Input<'_>]) -> BTreeMap<File, Output>;
    fn verifies(&self, task: &Task<'_>, scope: &Scope, package: Id, call: &Invocation, receipt: &[u8]) -> bool;
}

pub struct Intake<'a> {
    host: &'a dyn Host,
    upstream: &'a Draft,
    workspace: &'a Capture,
    registry: &'a Registry,
    tasks: Vec<Task<'a>>,
    gaps: Vec<Gap>,
    withdraw: BTreeSet<Group>,
}

/// Whole-group invalidation is independent of receipt reuse. The caller
/// replaces the old group's supports atomically, even on partial collection.
pub struct Batch {
    pub input: Id,
    pub collected: BTreeMap<Group, BTreeMap<u64, Collected>>,
    pub gaps: Vec<Gap>,
    pub withdraw: BTreeSet<Group>,
}

fn active(host: &dyn Host, input: Id) -> Result<(), Error> {
    host.live(input).then_some(()).ok_or(Error::Revoked)
}

fn matches_language(tool: &Tool, files: &[File]) -> bool {
    let (name, suffix) = match tool.language {
        Language::Cangjie => ("cangjie", b".cj".as_slice()),
        Language::ArkTs => ("arkts", b".ets".as_slice()),
    };
    tool.environment.language == name && files.iter().all(|f| f.path.ends_with(suffix))
}

pub fn plan<'a>(
    registry: &'a Registry, workspace: &'a Capture, previous: Option<&Draft>, current: &'a Draft,
    changes: &[Key], tools: &'a [Tool], host: &'a dyn Host,
) -> Result<Intake<'a>, Error> {
    let input = current.input();
    active(host, input)?;
    let build = current.review().build();
    if !current.review().complete() || workspace.snapshot().fingerprint() != build.snapshot {
        return Err(Error::Scope);
    }
    let work = schedule(previous, current, changes).map_err(|_| Error::Scope)?;
    let mut withdraw = work.withdraw;
    let mut tasks = Vec::new();
    let mut gaps = Vec::new();
    let mut seen = BTreeSet::new();
    let contract = plugin();
    for (group, units) in &build.units {
        let rebuild = work.rebuild.contains(group);
        let old = previous.is_some_and(|d| d.review().build().units.contains_key(group));
        if rebuild && old { withdraw.insert(group.clone()); }
        for unit in units {
            active(host, input)?;
            let action = build.actions.get(&unit.order).ok_or(Error::Scope)?;
            if action.kind != Kind::Compile || action.exit != 0 || action.tool != group.tool
                || action.target != group.target.name || action.platform != group.target.platform
                || !seen.insert(unit.order)
            { return Err(Error::Scope); }
            let id = action_id(action).map_err(|_| Error::Scope)?;
            let mut missing = |reason| {
                if old { withdraw.insert(group.clone()); }
                gaps.push(Gap {group: group.clone(), order: unit.order, action: id, reason});
            };
            if !unit.generated.is_empty() {
                // The current Source API cannot manufacture original File
                // identities for generated artifacts. Wait for S03 provenance.
                missing(Missing::Generated);
                continue;
            }
            let files = &unit.files;
            if files.is_empty() || files.iter().collect::<BTreeSet<_>>().len() != files.len()
                || files.iter().any(|file| workspace.source(file.slot.as_deref(), &file.path).is_none())
            {
                missing(Missing::Source);
                continue;
            }
            let mut matching = tools.iter().filter(|t| t.digest == action.tool);
            let Some(first) = matching.next() else { missing(Missing::Tool); continue };
            let mut compatible = std::iter::once(first).chain(matching)
                .filter(|t| matches_language(t, files));
            let Some(tool) = compatible.next() else { missing(Missing::Language); continue };
            if compatible.next().is_some() { return Err(Error::AmbiguousTool); }
            if registry.resolve(ID, &tool.environment).ok() != Some(&contract) {
                missing(Missing::Disabled);
                continue;
            }
            if tool.producer.trim().is_empty() || tool.version.trim().is_empty()
                || tool.manifest.options.get("target").is_none_or(|s| s.trim().is_empty())
            { missing(Missing::Manifest); continue; }
            let task = Task {group, action, id, files, tool, rebuild, replaces: old};
            if let Some(reason) = host.missing(&task) {
                active(host, input)?;
                missing(reason);
                continue;
            }
            if !host.approved(input, &task) { return Err(Error::Revoked); }
            tasks.push(task);
        }
    }
    if build.actions.values().any(|a| a.kind == Kind::Compile && a.exit == 0 && !seen.contains(&a.order)) {
        return Err(Error::Scope);
    }
    tasks.sort_by_key(|task| task.action.order);
    gaps.sort_by_key(|gap| gap.order);
    active(host, input)?;
    Ok(Intake {host, upstream: current, workspace, registry, tasks, gaps, withdraw})
}

impl Intake<'_> {
    pub fn tasks(&self) -> &[Task<'_>] { &self.tasks }
    pub fn gaps(&self) -> &[Gap] { &self.gaps }
    pub fn withdraw(&self) -> &BTreeSet<Group> { &self.withdraw }

    pub fn run(self) -> Result<Batch, Error> {
        let host = self.host;
        let input = self.upstream.input();
        active(host, input)?;
        let mut batch = Batch { input, collected: BTreeMap::new(), gaps: self.gaps,
            withdraw: self.withdraw };
        for task in &self.tasks {
            let allowed = || host.live(input) && host.approved(input, task);
            if !allowed() { return Err(Error::Revoked); }
            let Some(package) = host.package(task).filter(|s|
                !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control))
            else {
                if task.replaces { batch.withdraw.insert(task.group.clone()); }
                batch.gaps.push(task.gap(Missing::Manifest));
                continue;
            };
            let tool = task.tool;
            let selection = Selection {
                upstream: self.upstream, environment: &tool.environment, group: task.group,
                order: task.action.order,
                unit: Unit {
                    workspace: self.workspace, manifest: &tool.manifest, package: &package,
                    files: task.files, language: tool.language, producer: &tool.producer,
                    version: &tool.version,
                },
            };
            // A transient denial must invalidate the entire detached result,
            // even if the source grant is later restored.
            let revoked = Cell::new(false);
            let check = || {
                if revoked.get() || !allowed() { revoked.set(true); }
                !revoked.get()
            };
            let result = observe(self.registry, selection, tool.grammar.clone(), |fingerprint, inputs| {
                if !check() { return BTreeMap::new(); }
                if !task.rebuild {
                    if let Some(outputs) = host.replay(task, fingerprint) { return outputs; }
                }
                if !check() { return BTreeMap::new(); }
                host.collect(task, fingerprint, inputs)
            }, |scope, fingerprint, call, receipt| {
                check() && host.verifies(task, scope, fingerprint, call, receipt) && check()
            });
            if !check() { return Err(Error::Revoked); }
            match result {
                Ok(collected) => {
                    if !collected.recollect().is_empty() {
                        if task.replaces { batch.withdraw.insert(task.group.clone()); }
                        batch.gaps.push(task.gap(Missing::Incomplete(collected.recollect().clone())));
                    }
                    batch.collected.entry(task.group.clone()).or_default()
                        .insert(task.action.order, collected);
                }
                Err(super::Error::Collect(reason)) => {
                    if task.replaces { batch.withdraw.insert(task.group.clone()); }
                    let missing = match reason {
                        super::super::Error::Input(_) | super::super::Error::Unit => Missing::Manifest,
                        _ => Missing::Frontend,
                    };
                    batch.gaps.push(task.gap(missing));
                }
                Err(_) => return Err(Error::Scope),
            }
        }
        batch.gaps.sort_by_key(|gap| gap.order);
        if self.tasks.iter().any(|task| !host.approved(input, task)) { return Err(Error::Revoked); }
        active(host, input)?;
        Ok(batch)
    }
}

/// The host authenticates the exact bytes of this lock independently of the
/// collector. No path, dynamic library or command is read from it. A missing
/// action/receipt is deliberately representable for partial installations.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub input: Id,
    pub snapshot: String,
    pub runs: Vec<Run>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub order: u64,
    pub action: Id,
    pub tool: Id,
    pub language: String,
    /// Digest of the installed grammar's pinned source.json. The language
    /// handle itself comes only from the trusted registration supplied to open.
    pub grammar: Id,
    /// Optional provenance on an existing report. No local tool is required.
    pub sdk: Option<String>,
    pub producer: String,
    pub version: String,
    pub conditions: BTreeSet<String>,
    pub package: String,
    /// Ordered package fingerprint computed by s02::collect.
    pub fingerprint: Id,
    pub receipts: Vec<Receipt>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub invocation: Id,
    /// SHA-256 of delivery::Observed::receipt, including the original input,
    /// native report, export, generated files, mount and raw path.
    pub digest: Id,
}

pub type Records = BTreeMap<Id, BTreeMap<File, Output>>;

struct Registration {
    run: Run,
    receipts: BTreeMap<Id, Id>,
    group: Group,
}

/// Offline adapter. Register only installation-owned grammar handles and
/// compiler identities. The host must check the current grant for the pair
/// (S01 input, approved lock digest), including on subsequent replays.
pub struct Installed<'a> {
    current: &'a Draft,
    tools: &'a [Tool],
    records: &'a Records,
    runs: BTreeMap<Id, Registration>,
    lock: Id,
    authorized: &'a dyn Fn(Id, Id) -> bool,
    revoked: AtomicBool,
}

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

pub fn grammar_lock(language: Language) -> Id {
    match language {
        Language::Cangjie => digest(include_bytes!("../../../../grammars/cangjie/source.json")),
        Language::ArkTs => digest(include_bytes!("../../../../grammars/arkts/source.json")),
    }
}

impl<'a> Installed<'a> {
    pub fn open(
        current: &'a Draft, tools: &'a [Tool], records: &'a Records,
        raw: &[u8], approved: Id, authorized: &'a dyn Fn(Id, Id) -> bool,
    ) -> Result<Self, Error> {
        let input = current.input();
        if !authorized(input, approved) { return Err(Error::Revoked); }
        if !current.review().complete() || digest(raw) != approved { return Err(Error::Scope); }
        let lock: Approval = serde_json::from_slice(raw).map_err(|_| Error::Scope)?;
        let build = current.review().build();
        if input != lock.input || lock.snapshot != build.snapshot { return Err(Error::Scope); }
        let mut runs = BTreeMap::new();
        for mut run in lock.runs {
            let action = build.actions.get(&run.order).ok_or(Error::Scope)?;
            if action.kind != Kind::Compile || action.exit != 0 || action.order != run.order
                || run.tool != action.tool || run.tool == [0; 32]
                || action_id(action).map_err(|_| Error::Scope)? != run.action
            { return Err(Error::Scope); }
            let group = Group {
                target: crate::production::s01::actions::Target {
                    name: action.target.clone(), platform: action.platform.clone(),
                },
                tool: action.tool,
            };
            let unit = build.units.get(&group).and_then(|units|
                units.iter().find(|unit| unit.order == run.order)
            ).ok_or(Error::Scope)?;
            if run.receipts.len() > unit.files.len() { return Err(Error::Scope); }
            let mut receipts = BTreeMap::new();
            for entry in run.receipts.drain(..) {
                if receipts.insert(entry.invocation, entry.digest).is_some() {
                    return Err(Error::Scope);
                }
            }
            if runs.insert(run.action, Registration { run, receipts, group }).is_some() {
                return Err(Error::Scope);
            }
        }
        let host = Self { current, tools, records, runs, lock: approved, authorized,
            revoked: AtomicBool::new(false) };
        active(&host, input)?;
        Ok(host)
    }

    fn registration(&self, task: &Task<'_>) -> Option<&Registration> {
        let registration = self.runs.get(&task.id)?;
        let run = &registration.run;
        let tool = task.tool;
        let build = self.current.review().build();
        let unit = build.units.get(task.group)?.iter().find(|unit| unit.order == run.order)?;
        // Independent replay reconstructs the same action in a fresh Draft.
        // Compare its canonical identity, never the address of an S01 object.
        (self.tools.iter().any(|t| std::ptr::eq(t, tool))
            && action_id(task.action).ok() == Some(run.action) && task.group == &registration.group
            && task.files == unit.files.as_slice() && unit.generated.is_empty()
            && run.tool == tool.digest && run.language == tool.environment.language
            && matches_language(tool, task.files) && run.grammar == grammar_lock(tool.language)
            && run.producer == tool.producer && run.version == tool.version
            && run.conditions == tool.environment.conditions
            && run.sdk.as_ref() == tool.manifest.external.get("sdk"))
            .then_some(registration)
    }

}

impl Host for Installed<'_> {
    fn live(&self, input: Id) -> bool {
        if self.revoked.load(Ordering::Acquire) || input != self.current.input() {
            return false;
        }
        if !(self.authorized)(input, self.lock) {
            self.revoked.store(true, Ordering::Release);
            return false;
        }
        !self.revoked.load(Ordering::Acquire)
    }

    fn missing(&self, task: &Task<'_>) -> Option<Missing> {
        let Some(entry) = self.runs.get(&task.id) else { return Some(Missing::Approval) };
        let manifest = &task.tool.manifest;
        // An explicitly pinned producer identity must agree even for an
        // offline receipt. No language requires one when both sides omit it.
        if entry.run.sdk.as_ref() != manifest.external.get("sdk") {
            return Some(Missing::Manifest);
        }
        None
    }

    fn approved(&self, input: Id, task: &Task<'_>) -> bool {
        self.live(input) && self.registration(task).is_some()
    }

    fn package(&self, task: &Task<'_>) -> Option<String> {
        let entry = self.registration(task)?;
        self.live(self.current.input()).then(|| entry.run.package.clone())
    }

    fn collect(&self, task: &Task<'_>, package: Id, inputs: &[Input<'_>]) -> BTreeMap<File, Output> {
        use crate::compiler::delivery::Observed;
        let mut outputs = BTreeMap::new();
        let Some(entry) = self.registration(task) else { return outputs };
        let run = &entry.run;
        let input = self.current.input();
        if !self.live(input) || package != run.fingerprint
            || !inputs.iter().map(|i| i.file).eq(task.files.iter())
        { return outputs; }
        let Some(records) = self.records.get(&task.id) else { return outputs };
        for item in inputs {
            if !self.live(input) { return BTreeMap::new(); }
            let Some(raw) = records.get(item.file) else { continue };
            let call = &item.invocation;
            let Some(expected) = entry.receipts.get(&call.fingerprint()) else { continue };
            if raw.source.as_slice() != item.source || raw.native.is_empty() || raw.export.is_empty()
                || call.workspace_fingerprint != self.current.review().build().snapshot
                || call.source_digest != digest(item.source)
                || call.sdk != run.sdk || call.producer != run.producer || call.version != run.version
            { continue; }
            let observed = Observed {
                file: item.file, source: &raw.source, native: &raw.native,
                export: &raw.export, generated: raw.generated.clone(),
            };
            if !observed.receipt(call).is_ok_and(|bytes| digest(&bytes) == *expected) {
                continue;
            }
            outputs.insert(item.file.clone(), Output {
                source: raw.source.clone(), native: raw.native.clone(), export: raw.export.clone(),
                generated: observed.generated,
            });
        }
        if self.live(input) { outputs } else { BTreeMap::new() }
    }

    fn verifies(&self, task: &Task<'_>, scope: &Scope, package: Id, call: &Invocation, receipt: &[u8]) -> bool {
        let Some(entry) = self.registration(task) else { return false };
        let run = &entry.run;
        let build = self.current.review().build();
        self.live(scope.upstream) && scope.action == task.id && scope.group == entry.group
            && scope.language == task.tool.language && scope.snapshot == build.snapshot
            && scope.conditions == run.conditions && scope.revisions.len() == task.files.len()
            && task.files.iter().all(|f| scope.revisions.get(f).is_some_and(|revision|
                build.revisions.get(f) == Some(revision)))
            && package == run.fingerprint && call.workspace_fingerprint == scope.snapshot
            && call.sdk == run.sdk && call.producer == run.producer && call.version == run.version
            && entry.receipts.get(&call.fingerprint()) == Some(&digest(receipt))
            && self.live(scope.upstream)
    }
}
