//! Re-collect from S02's accepted native archive. Neither a caller-provided
//! Delivery nor serialized flow claims are inputs to this route.
use super::{Collected, File, Invocation, Language, Scope, fields::{Error, Fields, Source}};
use crate::{
    cangjie::flow::{Function, Links, sema::{self, Role}},
    compiler::{Archive, delivery::{Observed, Pinned, Sidecar}},
    publish::Key,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::ops::Range;
use triai_core::package::{Nat, identity_key};

// The authenticated LLVM projector emits this exact triple at the end of
// the declaration. No fabricated source byte is attributed to the exit.
fn exit_anchors(report: &crate::contract::Report, point: usize) -> bool {
    let mut empty = report.facts.iter().filter(|(_, span)| span.is_empty());
    let Some(((range, args), anchor)) = empty.next() else { return true };
    let Some(((token, role), second)) = empty.next() else { return false };
    let Some(((exit, target), third)) = empty.next() else { return false };
    let [op, file, start, end] = args.as_slice() else { return false };
    range == "rangeAt" && token == "tokenRole" && exit == "exitOf"
        && anchor.start == point && anchor.end == point && second == anchor && third == anchor
        && *file == Nat::from(2) && *start == Nat::from(point as u64) && end == start
        && matches!(role.as_slice(), [id, kind] if id == op && *kind == Nat::from(1909))
        && matches!(target.as_slice(), [t, id] if id == op && *t == Nat::from(1))
        && empty.next().is_none()
}

pub struct Input<'a> {
    pub function: &'a Function,
    pub ir: &'a [u8],
    pub calls: &'a [u8],
    pub keys: &'a [u8],
}

/// The host crosswalk is independent of the compiler's local numbering.
/// Bind it to this source and action, including any hidden ABI parameters.
/// For R23 the selected target must have a single authorized procedure exit.
pub trait Authority {
    fn collection(&self, scope: &Scope, invocation: &Invocation, receipt: &[u8]) -> bool;
    fn resolve(&self, scope: &Scope, file: &File, role: Role, span: Range<usize>) -> Option<Key>;
    fn sdk(&self, scope: &Scope, name: &str, version: &str) -> Option<Key>;
    /// Verify IR provenance under the actual build action and recheck the
    /// grant and exact projection for Calls, Control and Flow independently.
    fn projection(&self, scope: &Scope, archive: &Archive, function: &Function,
        ir: &[u8], links: Option<&Links>, sidecar: &Sidecar<'_>) -> bool;
}

#[derive(Deserialize)]
struct Native {
    status: i32,
    debug_types: Option<Debug>,
}

#[derive(Deserialize)]
struct Debug {
    sha256: String,
    filename: String,
    directory: String,
}

impl Collected {
    pub fn cangjie_flow_fields(
        &self, source: Source<'_>, input: Input<'_>, authority: &dyn Authority,
    ) -> Result<Fields, Error> {
        let scope = &self.scope;
        let file = source.file;
        let binding = &input.function.binding;
        if scope.language != Language::Cangjie || !file.path.ends_with(b".cj")
            || !scope.revisions.contains_key(file) || self.missing.contains(file)
            || scope.snapshot != source.workspace.snapshot().fingerprint()
        { return Err(Error::Scope); }
        if input.ir.len() > 64 * 1024 * 1024 { return Err(Error::Limit); }
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let archive = accepted.archive();
        let call = &archive.invocation;
        if call.producer != "cjc-frontend" || call.workspace_fingerprint != scope.snapshot
            || !archive.report.success || !archive.gaps.is_empty() || !accepted.uncovered().is_empty()
        { return Err(Error::Incomplete); }
        let pinned = Pinned::open(source.workspace, file, source.manifest, Language::Cangjie,
            &call.producer, &call.version).map_err(|_| Error::Scope)?;
        let original = pinned.observations(accepted).map_err(|_| Error::Scope)?;
        let [_, _, receipt, native, blob] = original.as_slice() else { return Err(Error::Incomplete) };
        if native.bytes.len() > 128 * 1024 * 1024 { return Err(Error::Limit); }
        let target = &scope.group.target;
        let tag = serde_json::to_string(&(&file.slot, &file.path)).map_err(|_| Error::Identity)?;
        let target_key = identity_key(&[&scope.snapshot, &target.platform, &target.name]);
        let file_key = identity_key(&[&tag, &blob.object.1]);
        if binding.file != ("file".into(), file_key) || binding.target != ("target".into(), target_key)
            || binding.ir != <[u8;32]>::from(Sha256::digest(input.ir))
            || binding.invocation != call.fingerprint()
            || binding.report != <[u8;32]>::from(Sha256::digest(&archive.raw))
        { return Err(Error::Identity); }
        let stamp: Native = serde_json::from_slice(&native.bytes).map_err(|_| Error::Projection)?;
        if stamp.status != 0 { return Err(Error::Incomplete); }
        // When type collection included IR, do not combine it with a second
        // independently valid IR for the same file.
        if let Some(debug) = stamp.debug_types {
            let hash = format!("{:x}", Sha256::digest(input.ir));
            if hash != debug.sha256 || debug.filename != binding.filename
                || debug.directory != binding.directory
            { return Err(Error::Scope); }
        }
        let observed = Observed { file, source:&blob.bytes, native:&native.bytes, export:&archive.raw,
            generated:accepted.generated().clone() };
        let calls = sema::collect(&pinned,
            sema::Dump { observed, events:input.calls, keys:input.keys }, scope.group.tool,
            |invocation, raw| invocation == call && raw == receipt.bytes.as_slice()
                && authority.collection(scope, invocation, raw),
            |role, span| authority.resolve(scope, file, role, span),
            |name, version| authority.sdk(scope, name, version),
        ).map_err(|_| Error::Projection)?;
        let joint = calls.with_flow(&pinned, input.function, input.ir,
            |archive, function, ir, links, sidecar|
                authority.projection(scope, archive, function, ir, links, sidecar)
        ).map_err(|_| Error::Projection)?;
        if !joint.unresolved.is_empty() { return Err(Error::Incomplete); }

        // Only the control projection may carry report-backed empty anchors.
        if !exit_anchors(joint.control.checked.report(), binding.declaration.end)
            || [&joint.calls, &joint.flow].iter().any(|delivery|
                delivery.checked.report().facts.iter().any(|(_, span)| span.is_empty()))
        { return Err(Error::Incomplete); }
        let mut source: Option<crate::publish::Capture> = None;
        let mut records = Vec::new();
        for delivery in [joint.calls, joint.control, joint.flow] {
            let report = delivery.checked.report();
            if !report.diagnostics.is_empty() || report.facts.is_empty()
            { return Err(Error::Incomplete); }
            for capture in delivery.captures {
                if capture.object.0 != "blob" {
                    records.push(capture);
                    continue;
                }
                if capture.object != blob.object || capture.bytes != blob.bytes
                    || capture.producer != call.producer || capture.version != call.version
                { return Err(Error::Source); }
                match &mut source {
                    None => source = Some(capture),
                    Some(previous) => previous.facts.extend(capture.facts),
                }
            }
        }
        records.push(source.ok_or(Error::Incomplete)?);
        let mut fields = self.control_fields(file, records)?;
        fields.retain_material(input.keys.to_vec());
        Ok(fields)
    }
}
