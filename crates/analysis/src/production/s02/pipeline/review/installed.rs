//! Offline review adapter. The host supplies original compiler sidecars and
//! independently pinned semantic inputs, never Pending, Fields or result rows.
use super::{Authority, Collected, Error, Evidence, File, Host, Id, Materials, flow, incremental, verify};
use super::super::{Package, Requirement, Scope, intake::Tool, resolve};
use crate::{
    compiler::{Archive, delivery::{Kind, Pinned, Sidecar}},
    contract::Language,
    workspace::capture::Capture,
};
use std::{collections::BTreeMap, ptr, sync::atomic::{AtomicBool, Ordering}};

/// Sidecars are in the same order as frontend.projections. Missing compiler
/// deliveries are omitted from both sequences, not replaced by empty reports.
pub struct Record<'a> {
    pub action: Id,
    pub target: Id,
    pub package: Id,
    pub materials: Materials<'a>,
    pub originals: Vec<Sidecar<'a>>,
}

/// The verifier is installed independently of the proposed release. The
/// semantic approval includes dictionaries, lookup proofs, body graphs,
/// declaration correspondences, predecessor, focus and tool generation.
pub trait Verifier {
    fn live(&self, input: Id) -> bool;
    fn permits(&self, unit: &Collected) -> bool;
    fn semantic(&self, scope: &Scope, package: &Package, record: &Record<'_>) -> bool;
    /// Check both the native collection receipt and completeness of this
    /// specific sidecar, including its local-to-package identity mapping.
    fn projection(&self, scope: &Scope, archive: &Archive, receipt: &[u8],
        original: &Sidecar<'_>, projected: &verify::Projection<'_>) -> bool;
    fn release(&self, scope: &Scope, checked: &verify::Checked<'_, '_>,
        release: &incremental::Release) -> bool;
}

/// Store an `Arc<dyn Factory>` in a long-lived host. Each call borrows only
/// this batch's immutable inputs. No grant or verifier survives by default.
pub trait Factory: Send + Sync {
    fn installed<'a>(&'a self, input: Id, workspace: &'a Capture, tools: &'a [Tool])
        -> Result<Installed<'a>, Error>;
}

pub struct Installed<'a> {
    input: Id,
    snapshot: String,
    workspace: &'a Capture,
    tools: &'a [Tool],
    records: BTreeMap<Id, Record<'a>>,
    verifier: &'a dyn Verifier,
    revoked: AtomicBool,
}

fn copy_kind(kind: &Kind) -> (Kind, Requirement) {
    match kind {
        Kind::Control { target, file } => (
            Kind::Control { target: target.clone(), file: file.clone() },
            Requirement::NativeControl,
        ),
        Kind::Types => (Kind::Types, Requirement::NativeTypes),
        Kind::Flow => (Kind::Flow, Requirement::NativeFlow),
        Kind::Imports => (Kind::Imports, Requirement::NativeImports),
        Kind::Calls => (Kind::Calls, Requirement::NativeCalls),
    }
}

impl<'a> Installed<'a> {
    pub fn open(input: Id, workspace: &'a Capture, tools: &'a [Tool],
        records: impl IntoIterator<Item = Record<'a>>, verifier: &'a dyn Verifier,
    ) -> Result<Self, Error> {
        if !verifier.live(input) { return Err(Error::Revoked); }
        let mut indexed = BTreeMap::new();
        for record in records {
            let evidence = &record.materials.evidence;
            if evidence.frontend.package != record.package
                || evidence.release.package != record.package || evidence.release.target != record.target
                || record.originals.len() > evidence.frontend.projections.len()
                || indexed.insert(record.action, record).is_some()
            { return Err(Error::Scope); }
        }
        let adapter = Self {
            input, snapshot: workspace.snapshot().fingerprint(), workspace, tools,
            records: indexed, verifier, revoked: AtomicBool::new(false),
        };
        if !adapter.live(input) { return Err(Error::Revoked); }
        Ok(adapter)
    }

    fn active(&self, allowed: bool) -> bool {
        if !allowed { self.revoked.store(true, Ordering::Release); }
        !self.revoked.load(Ordering::Acquire)
    }

    fn record(&self, scope: &Scope, package: &Package) -> Option<&Record<'a>> {
        if scope.snapshot != self.snapshot || !self.live(scope.upstream) { return None; }
        let record = self.records.get(&scope.action)?;
        if record.package != package.fingerprint || record.target != scope.target
            || !self.active(self.verifier.semantic(scope, package, record))
            || !self.live(scope.upstream)
        { return None; }
        Some(record)
    }

    fn replay(&self, scope: &Scope, package: &Package, original: &Sidecar<'_>,
        projection: &verify::Projection<'_>) -> Option<Requirement> {
        if original.raw.is_empty() || !self.live(scope.upstream) { return None; }
        let origin = projection.checked.origin();
        let file = File { slot: origin.slot.clone(), path: origin.path.clone() };
        if scope.revisions.get(&file) != Some(&origin.revision)
            || origin.workspace_fingerprint != scope.snapshot || origin.language != scope.language
        { return None; }
        let accepted = package.compiler.get(&file)?;
        let call = &accepted.archive().invocation;
        let mut tools = self.tools.iter().filter(|tool|
            tool.digest == scope.group.tool && tool.language == scope.language
                && tool.environment.conditions == scope.conditions
                && tool.producer == call.producer && tool.version == call.version);
        let tool = tools.next()?;
        if tools.next().is_some() { return None; }
        let mut pin = Pinned::open(self.workspace, &file, &tool.manifest, tool.language,
            &tool.producer, &tool.version).ok()?;
        if tool.language == Language::ArkTs {
            pin = pin.with_arkts(tool.grammar.clone()).ok()?;
        }
        let captures = pin.observations(accepted).ok()?;
        let [_, _, receipt, native, source] = captures.as_slice() else { return None };
        if receipt.bytes.is_empty() || native.bytes.is_empty()
            || self.workspace.source(file.slot.as_deref(), &file.path)? != source.bytes.as_slice()
        { return None; }
        let (kind, requirement) = copy_kind(&original.kind);
        let sidecar = Sidecar { kind, raw: original.raw, dictionary: original.dictionary };
        let result = pin.project(accepted, sidecar, |archive, raw|
            self.live(scope.upstream)
                && self.verifier.projection(scope, archive, &receipt.bytes, raw, projection)
                && self.live(scope.upstream)
        ).ok()?;
        (self.live(scope.upstream) && &result.checked == projection.checked).then_some(requirement)
    }
}

impl Host for Installed<'_> {
    fn live(&self, input: Id) -> bool {
        input == self.input && !self.revoked.load(Ordering::Acquire)
            && self.active(self.verifier.live(input))
    }

    fn permits(&self, unit: &Collected) -> bool {
        let scope = unit.scope();
        self.live(scope.upstream) && scope.snapshot == self.snapshot
            && self.active(self.verifier.permits(unit)) && self.live(scope.upstream)
    }

    fn materials<'a>(&'a self, unit: &'a Collected) -> Option<Materials<'a>> {
        if !self.permits(unit) { return None; }
        let record = self.record(unit.scope(), unit.package())?;
        let materials = &record.materials;
        let evidence = &materials.evidence;
        if record.originals.len() != evidence.frontend.projections.len() { return None; }
        // Do not let an unverified projection influence even tentative
        // bindings or incremental state. Missing kinds (absent on both sides)
        // remain visible in Pending::absent after analyze.
        for (original, projected) in record.originals.iter().zip(&evidence.frontend.projections) {
            self.replay(unit.scope(), unit.package(), original, projected)?;
        }
        if !self.permits(unit) { return None; }
        Some(Materials {
            evidence: Evidence {
                constraints: evidence.constraints, program: evidence.program,
                frontend: evidence.frontend, release: evidence.release,
            },
            focus: materials.focus, previous: materials.previous,
        })
    }
}

impl Authority for Installed<'_> {
    fn delivery(&self, scope: &Scope, package: &Package, projection: &verify::Projection<'_>)
        -> Option<Requirement>
    {
        let record = self.record(scope, package)?;
        let index = record.materials.evidence.frontend.projections.iter()
            .position(|item| ptr::eq(item, projection))?;
        let replay = self.replay(scope, package, record.originals.get(index)?, projection);
        // A failed recheck after materials() succeeded invalidates the batch.
        self.active(replay.is_some()).then_some(())?;
        replay
    }

    fn constraints(&self, scope: &Scope, package: &Package, constraints: &resolve::Constraints) -> bool {
        self.record(scope, package).is_some_and(|r|
            ptr::eq(r.materials.evidence.constraints, constraints))
    }

    fn frontend(&self, scope: &Scope, package: &Package, program: &flow::Program,
        frontend: &verify::Frontend<'_>) -> bool {
        self.record(scope, package).is_some_and(|r|
            ptr::eq(r.materials.evidence.program, program)
                && ptr::eq(r.materials.evidence.frontend, frontend))
    }

    fn program(&self, scope: &Scope, package: &Package, program: &flow::Program) -> bool {
        self.record(scope, package).is_some_and(|r| ptr::eq(r.materials.evidence.program, program))
    }

    fn release(&self, scope: &Scope, checked: &verify::Checked<'_, '_>,
        release: &incremental::Release) -> bool {
        let Some(record) = self.record(scope, checked.index.package) else { return false };
        let evidence = &record.materials.evidence;
        ptr::eq(evidence.release, release) && ptr::eq(evidence.program, checked.program)
            && ptr::eq(evidence.constraints, checked.index.constraints)
            && self.active(self.verifier.release(scope, checked, release))
            && self.live(scope.upstream)
    }
}
