//! Installation-owned projection material, keyed by the already authenticated
//! S01 action and S02 collection. Never consume candidate rows or Fields.
use super::{
    arkts, cangjie, llvm_flow, Batch, Capture, Collected, Error, Fields, File,
    Invocation, Key, Language, Nat, Policy, Report, Reports, Scope, Source, Tool,
};
use super::super::{imports, intake::grammar_lock};
use crate::{
    cangjie::imports::{Directory, Exports, NamedContext},
    compiler::delivery::{Delivery, Kind, Pinned, Sidecar},
    production::observation::Id,
    projection, publish,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Pin {
    pub input: Id,
    pub action: Id,
    pub target: Id,
    pub tool: Id,
    pub grammar: Id,
    pub package: Id,
    pub file: File,
    pub revision: String,
    pub snapshot: String,
    pub invocation: Id,
    pub receipt: Id,
}

pub enum Imports<'a> {
    /// Positive authorization for an empty inventory, checked against the run.
    Empty,
    ArkTs {
        raw: &'a [u8],
        dictionary: &'a BTreeMap<Nat, Key>,
    },
    Cangjie {
        /// Exact source -> upstream compile action, not a package name lookup.
        actions: &'a BTreeMap<File, Id>,
        exports: &'a [Exports],
        visible: &'a BTreeMap<File, publish::Capture>,
        exposed: &'a BTreeSet<String>,
        authority: &'a (dyn imports::Authority + Send + Sync),
    },
}

pub struct Material<'a> {
    /// Independent grant identity covering SDK mappings, import permissions
    /// and dependency receipts, including opaque .cjo and syntax observations.
    pub grant: Id,
    pub reports: Reports<'a>,
    pub imports: Imports<'a>,
}

/// Receipt lookup is from a trusted installation, never a request from the
/// workspace. Keep the same generation for lookup, lexical and live checks.
pub trait Host: Send + Sync {
    fn material(&self, pin: &Pin) -> Option<Material<'_>>;
    fn live(&self, input: Id, digest: Id) -> bool;
    fn lexical(&self, pin: &Pin, report: &Report, dictionary: &BTreeMap<Nat, Key>) -> bool;
    fn cangjie(&self) -> &dyn cangjie::Policy;
    fn arkts(&self) -> &dyn arkts::Policy;
    fn flow(&self) -> &dyn llvm_flow::Authority;
}

struct Entry<'a> {
    pin: Pin,
    tool: &'a Tool,
    material: Material<'a>,
}

pub struct Installed<'a> {
    input: Id,
    digest: Id,
    host: &'a dyn Host,
    entries: BTreeMap<(Id, File), Entry<'a>>,
    revoked: AtomicBool,
}

fn digest(bytes: &[u8]) -> Id { Sha256::digest(bytes).into() }

fn hash<T: serde::Serialize>(value: T) -> Result<Id, Error> {
    serde_json::to_vec(&value).map(|bytes| digest(&bytes)).map_err(|_| Error::Projection)
}

fn bounded(bytes: &[u8]) -> Result<Id, Error> {
    if bytes.is_empty() || bytes.len() > 32 * 1024 * 1024 { return Err(Error::Limit); }
    Ok(digest(bytes))
}

fn summary(pin: &Pin, m: &Material<'_>, language: Language) -> Result<Id, Error> {
    if m.grant == [0; 32] { return Err(Error::Scope); }
    let raw = match (language, &m.reports) {
        (Language::Cangjie, Reports::Cangjie(r, functions)) => {
            if r.types.is_none() && r.calls.is_none() { return Err(Error::Incomplete); }
            if functions.len() > 65_536 { return Err(Error::Limit); }
            let mut links = BTreeMap::new();
            let mut ir = None;
            type Shared<'b> = ((&'b [u8], &'b [u8], &'b [u8]), (Id, Id));
            let mut cached: Option<Shared<'_>> = None;
            let mut budget = 256usize << 20;
            for f in functions {
                let binding = &f.function.binding;
                if f.ir.len() > 64 * 1024 * 1024 || f.ir.is_empty()
                    || binding.invocation != pin.invocation
                    || binding.linkage.is_empty() || links.contains_key(&binding.linkage)
                { return Err(Error::Identity); }
                // Shared compiler output is normally one immutable byte slice
                // for all functions. Bound work for separately allocated copies.
                let pair = (f.ir, f.keys, f.calls);
                let (sha, keys) = match cached {
                    Some(((bytes, table, calls), ids)) if std::ptr::eq(bytes, f.ir)
                        && std::ptr::eq(table, f.keys) && std::ptr::eq(calls, f.calls) => ids,
                    _ => {
                        for len in [f.ir.len(), f.keys.len(), f.calls.len()] {
                            budget = budget.checked_sub(len).ok_or(Error::Limit)?;
                        }
                        if Some(f.calls) != r.calls { return Err(Error::Source); }
                        let ids = (digest(f.ir), bounded(f.keys)?);
                        cached = Some((pair, ids));
                        ids
                    }
                };
                if binding.ir != sha || ir.replace(sha).is_some_and(|old| old != sha) {
                    return Err(Error::Source);
                }
                links.insert(binding.linkage.clone(), (hash(f.function)?, keys));
            }
            hash(("cangjie", r.types.map(bounded).transpose()?,
                r.calls.map(bounded).transpose()?, ir, links))?
        }
        (Language::ArkTs, Reports::ArkTs(r)) => {
            let parts = [r.types, r.calls, r.control, r.flow];
            if parts.iter().all(Option::is_none) { return Err(Error::Incomplete); }
            hash(("arkts", parts.into_iter().map(|b| b.map(bounded).transpose())
                .collect::<Result<Vec<_>,_>>()?))?
        }
        _ => return Err(Error::Scope),
    };
    let routes = match &m.imports {
        Imports::Empty => hash("empty")?,
        Imports::ArkTs {raw, dictionary} if language == Language::ArkTs => {
            if dictionary.is_empty() || dictionary.len() > 1_000_000 { return Err(Error::Identity); }
            hash(("arkts", bounded(raw)?, dictionary.iter().collect::<Vec<_>>()))?
        }
        Imports::Cangjie {actions, exports, exposed, visible, ..} if language == Language::Cangjie => {
            if actions.is_empty() || exports.is_empty() || exposed.is_empty()
                || actions.contains_key(&pin.file) || !visible.contains_key(&pin.file)
                || actions.keys().any(|file| !visible.contains_key(file))
            { return Err(Error::Incomplete); }
            hash(("cangjie", exposed, actions.iter().map(|(f,id)| (&f.slot,&f.path,id))
                .collect::<Vec<_>>(), exports.len()))?
        }
        _ => return Err(Error::Scope),
    };
    hash((pin.input, pin.action, pin.target, pin.tool, pin.grammar, pin.package,
        &pin.file.slot, &pin.file.path, &pin.revision, &pin.snapshot,
        pin.invocation, pin.receipt, m.grant, raw, routes))
}

fn pin(
    unit: &Collected, workspace: &Capture, file: &File, tool: &Tool,
) -> Result<(Pin, Vec<u8>), Error> {
    let scope = unit.scope();
    let accepted = unit.package.compiler.get(file).ok_or(Error::Incomplete)?;
    let archive = accepted.archive();
    let call = &archive.invocation;
    if unit.missing.contains(file) || !archive.report.success || !archive.gaps.is_empty()
        || !accepted.uncovered().is_empty() || scope.language != tool.language
        || archive.language != scope.language || tool.digest != scope.group.tool
        || tool.producer != call.producer || tool.version != call.version
        || tool.environment != unit.environment || scope.snapshot != call.workspace_fingerprint
        || scope.snapshot != workspace.snapshot().fingerprint()
    { return Err(Error::Scope); }
    let pinned = Pinned::open(workspace, file, &tool.manifest, tool.language,
        &call.producer, &call.version).map_err(|_| Error::Scope)?;
    let records = pinned.observations(accepted).map_err(|_| Error::Scope)?;
    let [_, _, binding, native, blob]: [publish::Capture; 5] =
        records.try_into().map_err(|_| Error::Incomplete)?;
    if call.source_digest != digest(&blob.bytes) { return Err(Error::Source); }
    Ok((Pin {
        input: scope.upstream, action: scope.action, target: scope.target,
        tool: tool.digest, grammar: grammar_lock(tool.language), package: unit.package.fingerprint,
        file: file.clone(), revision: scope.revisions.get(file).ok_or(Error::Scope)?.clone(),
        snapshot: scope.snapshot.clone(), invocation: call.fingerprint(), receipt: digest(&binding.bytes),
    }, native.bytes))
}

impl<'a> Installed<'a> {
    /// Derive a reviewable pin from the captured installation. This path
    /// returns no capabilities and cannot authorize the proposed digest.
    pub fn fingerprint(
        batch: &Batch, workspace: &Capture, tools: &'a [Tool], host: &'a dyn Host,
    ) -> Result<Id, Error> {
        Ok(Self::index(batch, workspace, tools, host)?.digest)
    }

    pub fn open(
        batch: &Batch, workspace: &Capture, tools: &'a [Tool], host: &'a dyn Host,
    ) -> Result<Self, Error> {
        let result = Self::index(batch, workspace, tools, host)?;
        if !result.live(batch.input) { return Err(Error::Scope); }
        Ok(result)
    }

    fn index(
        batch: &Batch, workspace: &Capture, tools: &'a [Tool], host: &'a dyn Host,
    ) -> Result<Self, Error> {
        if batch.collected.is_empty() || !batch.gaps.is_empty() { return Err(Error::Incomplete); }
        let mut entries = BTreeMap::new();
        let mut summaries = Vec::new();
        for (group, units) in &batch.collected {
            if units.is_empty() { return Err(Error::Incomplete); }
            for (&order, unit) in units {
                let scope = unit.scope();
                if &scope.group != group || unit.order != order || scope.upstream != batch.input
                    || scope.revisions.is_empty() || !unit.recollect().is_empty()
                { return Err(Error::Scope); }
                let mut selected = tools.iter().filter(|t| t.digest == group.tool
                    && t.language == scope.language && t.environment == unit.environment);
                let tool = selected.next().ok_or(Error::Incomplete)?;
                if selected.next().is_some() { return Err(Error::Identity); }
                for file in scope.revisions.keys() {
                    let (pin, _) = pin(unit, workspace, file, tool)?;
                    let material = host.material(&pin).ok_or(Error::Incomplete)?;
                    summaries.push(summary(&pin, &material, scope.language)?);
                    if entries.insert((pin.action, file.clone()), Entry { pin, tool, material }).is_some() {
                        return Err(Error::Identity);
                    }
                }
            }
        }
        let digest = hash(("triai-s02-project/1", batch.input, summaries))?;
        Ok(Self { input: batch.input, digest, host, entries, revoked: AtomicBool::new(false) })
    }

    pub fn digest(&self) -> Id { self.digest }

    pub fn live(&self, input: Id) -> bool {
        if input != self.input || self.revoked.load(Ordering::Acquire) { return false; }
        if !self.host.live(input, self.digest) { self.revoked.store(true, Ordering::Release); }
        !self.revoked.load(Ordering::Acquire)
    }

    fn entry(&self, scope: &Scope, file: &File) -> Option<&Entry<'_>> {
        if !self.live(scope.upstream) { return None; }
        let entry = self.entries.get(&(scope.action, file.clone()))?;
        let p = &entry.pin;
        (p.target == scope.target && p.snapshot == scope.snapshot && p.tool == scope.group.tool
            && entry.tool.language == scope.language && scope.revisions.get(file) == Some(&p.revision))
            .then_some(entry)
    }
}

// named_import_fields expects a sized verifier. Forward every independent
// check to the installation, including the final multi-action material check.
struct Named<'a>(&'a dyn imports::Authority);
impl imports::Authority for Named<'_> {
    fn collection(&self, scope: &Scope, call: &Invocation, receipt: &[u8]) -> bool {
        self.0.collection(scope, call, receipt)
    }
    fn lookup(&self, scope: &Scope, root: Directory<'_>, path: &str)
        -> Result<Option<Id>, projection::Error>
    {
        self.0.lookup(scope, root, path)
    }
    fn projection(&self, scope: &Scope, plan: &[u8]) -> bool {
        self.0.projection(scope, plan)
    }
    fn materials(&self, scope: &Scope, file: &File, actions: &BTreeMap<File, (Id, &[u8])>,
        syntax: &BTreeMap<File, publish::Capture>, delivery: &Delivery) -> bool
    {
        self.0.materials(scope, file, actions, syntax, delivery)
    }
}

impl Policy for Installed<'_> {
    fn reports(&self, scope: &Scope, file: &File) -> Option<Reports<'_>> {
        let entry = self.entry(scope, file)?;
        Some(match &entry.material.reports {
            Reports::Cangjie(raw, functions) => Reports::Cangjie(
                cangjie::Reports { types: raw.types, calls: raw.calls },
                functions.iter().map(|f| llvm_flow::Input {
                    function: f.function, ir: f.ir, calls: f.calls, keys: f.keys,
                }).collect(),
            ),
            Reports::ArkTs(raw) => Reports::ArkTs(arkts::Reports {
                types: raw.types, calls: raw.calls, control: raw.control, flow: raw.flow,
            }),
        })
    }

    fn lexical(&self, scope: &Scope, file: &File, call: &Invocation,
        report: &Report, dictionary: &BTreeMap<Nat, Key>) -> bool
    {
        let Some(entry) = self.entry(scope, file) else { return false };
        let p = &entry.pin;
        call.fingerprint() == p.invocation && call.workspace_fingerprint == p.snapshot
            && !dictionary.is_empty() && !report.facts.is_empty() && report.diagnostics.is_empty()
            && self.host.lexical(p, report, dictionary) && self.live(p.input)
    }

    fn cangjie(&self) -> &dyn cangjie::Policy { self.host.cangjie() }
    fn arkts(&self) -> &dyn arkts::Policy { self.host.arkts() }
    fn flow(&self) -> &dyn llvm_flow::Authority { self.host.flow() }

    fn imports(&self, batch: &Batch, workspace: &Capture, unit: &Collected,
        file: &File) -> Result<Vec<Fields>, Error>
    {
        let scope = unit.scope();
        let entry = self.entry(scope, file).ok_or(Error::Scope)?;
        let (current, native) = pin(unit, workspace, file, entry.tool)?;
        if current != entry.pin || batch.input != self.input { return Err(Error::Scope); }
        let archive = unit.package.compiler.get(file).ok_or(Error::Incomplete)?.archive();
        let syntax = unit.package.syntax.get(file).ok_or(Error::Incomplete)?;
        let fields = match &entry.material.imports {
            Imports::Empty => {
                if !syntax.imports.is_empty() || !archive.report.modules.is_empty() {
                    return Err(Error::Incomplete);
                }
                Vec::new()
            }
            Imports::ArkTs { raw, dictionary } => {
                let source = Source { workspace, file, manifest: &entry.tool.manifest };
                let sidecar = Sidecar { kind: Kind::Imports, raw, dictionary };
                vec![unit.native_fields(source, sidecar, Some(entry.tool.grammar.clone()),
                    |a,s| self.live(current.input) && self.host.arkts().projection(scope, a, s))?]
            }
            Imports::Cangjie { actions, exports, visible, exposed, authority } => {
                let mut dependencies = BTreeMap::new();
                for (path, action) in *actions {
                    let mut units = batch.collected.values().flat_map(|units| units.values())
                        .filter(|u| u.scope().action == *action && u.scope().revisions.contains_key(path));
                    let other = units.next().ok_or(Error::Incomplete)?;
                    if units.next().is_some() { return Err(Error::Identity); }
                    let bound = self.entry(other.scope(), path).ok_or(Error::Scope)?;
                    if pin(other, workspace, path, bound.tool)?.0 != bound.pin {
                        return Err(Error::Scope);
                    }
                    dependencies.insert(path.clone(), (other, &bound.tool.manifest));
                }
                let context = NamedContext {
                    workspace, manifest: &entry.tool.manifest, version: &entry.tool.version,
                    dependencies: exports, visible, exposed,
                };
                unit.named_import_fields(imports::NamedInput {
                    context, file, native: &native, dependencies: &dependencies,
                }, &Named(*authority))?
            }
        };
        if !self.live(current.input) { return Err(Error::Scope); }
        Ok(fields)
    }
}
