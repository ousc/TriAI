//! A Delivery is transferable, not a capability. Replay the approved projection
//! against S02's own accepted compiler run before admitting any source rows.
mod collect;
pub use collect::{Occurrence, Policy, Projected, Reports};
use super::{Collected, Scope, fields::{Error, Fields, Source}};
use crate::{
    compiler::{Archive, delivery::{Delivery, Kind, Pinned, Sidecar}},
    contract::Language,
    publish::{Capture, Key, Value},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

type Digest32 = [u8; 32];
type Projection = (String, String, Vec<(Nat, Key)>, Key, Key, Digest32, Digest32);

#[derive(Deserialize)]
struct Stamp {
    sidecar: Digest32,
}

#[derive(Deserialize)]
struct Frontend {
    format: String,
    status: i32,
    invocation: Digest32,
    frontend_sha256: String,
    semantic_types: Option<Stamp>,
    debug_types: Option<Stamp>,
    sema_calls: Option<Stamp>,
}

fn same(a: &Capture, b: &Capture) -> bool {
    a.object == b.object && a.bytes == b.bytes
        && a.producer == b.producer && a.version == b.version
        && a.facts.len() == b.facts.len()
        && a.facts.iter().zip(&b.facts).all(|(x, y)| {
            x.name == y.name && x.span == y.span && x.values.len() == y.values.len()
                && x.values.iter().zip(&y.values).all(|(v, w)| match (v, w) {
                    (Value::Id(i), Value::Id(j)) => i == j,
                    (Value::Scalar(i), Value::Scalar(j)) => i == j,
                    _ => false,
                })
        })
}

impl Collected {
    /// Accept only Types or Calls. The host authenticates the mapping and
    /// sidecar for this specific action, including SDK and optional IR inputs.
    pub fn cangjie_fields(
        &self, source: Source<'_>, delivery: &Delivery,
        authorize: impl FnOnce(&Scope, &Archive, &Sidecar<'_>) -> bool,
    ) -> Result<Fields, Error> {
        let file = source.file;
        if self.scope.language != Language::Cangjie || !self.scope.revisions.contains_key(file)
            || self.scope.snapshot != source.workspace.snapshot().fingerprint()
            || !file.path.ends_with(b".cj") || self.missing.contains(file)
            || !delivery.imports.is_empty() || !delivery.named.origins.is_empty()
            || !delivery.named.calls.is_empty()
        { return Err(Error::Scope); }
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let archive = accepted.archive();
        let call = &archive.invocation;
        let report = delivery.checked.report();
        if call.producer != "cjc-frontend" || call.workspace_fingerprint != self.scope.snapshot
            || !archive.report.success || !archive.gaps.is_empty() || !accepted.uncovered().is_empty()
            || report.facts.is_empty() || !report.diagnostics.is_empty()
        { return Err(Error::Incomplete); }
        let pinned = Pinned::open(source.workspace, file, source.manifest, Language::Cangjie,
            &call.producer, &call.version).map_err(|_| Error::Scope)?;
        // Pinned::project emits invocation, report, collection, native,
        // projection, sidecar and source for a single Cangjie file.
        let [_, _, _, native, index, evidence, blob] = delivery.captures.as_slice()
            else { return Err(Error::Projection) };
        if native.bytes.len() > 128 * 1024 * 1024 || index.bytes.len() > 32 * 1024 * 1024
            || evidence.bytes.len() > 32 * 1024 * 1024
        { return Err(Error::Limit); }
        let bytes = source.workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Source)?;
        let text = std::str::from_utf8(bytes).map_err(|_| Error::Source)?;
        if bytes != blob.bytes.as_slice() || call.source_digest != Digest32::from(Sha256::digest(bytes))
            || report.facts.iter().any(|(_, span)| {
                text.get(span.clone()).is_none_or(|part| part.trim().is_empty())
            })
        { return Err(Error::Source); }
        // Never ask the host to approve an index from an unrelated run.
        let observations = pinned.observations(accepted).map_err(|_| Error::Scope)?;
        if observations.len() != 5 || observations[..4].iter().zip(&delivery.captures)
            .any(|(a,b)| !same(a,b))
        { return Err(Error::Scope); }
        drop(observations);
        let stamp: Frontend = serde_json::from_slice(&native.bytes).map_err(|_| Error::Projection)?;
        let (schema, name, entries, source_key, proof_key, invocation, export): Projection =
            serde_json::from_slice(&index.bytes).map_err(|_| Error::Projection)?;
        let (kind, signature) = match name.as_str() {
            "Types" => (Kind::Types, stamp.semantic_types.or(stamp.debug_types)),
            "Calls" => (Kind::Calls, stamp.sema_calls),
            _ => return Err(Error::Projection),
        };
        let expected = self.scope.group.tool.iter().map(|b| format!("{b:02x}")).collect::<String>();
        if schema != "triai-compiler-projection/1" || stamp.format != "triai-cangjie-frontend/1"
            || stamp.status != 0 || stamp.frontend_sha256 != expected
            || invocation != call.fingerprint() || stamp.invocation != invocation
            || export != Digest32::from(Sha256::digest(&archive.raw))
            || source_key != blob.object || proof_key != evidence.object
            || signature.ok_or(Error::Incomplete)?.sidecar != Digest32::from(Sha256::digest(&evidence.bytes))
        { return Err(Error::Projection); }
        let count = entries.len();
        let dictionary: BTreeMap<_, _> = entries.into_iter().collect();
        if count == 0 || dictionary.len() != count
            || dictionary.values().collect::<BTreeSet<_>>().len() != count
            || dictionary.keys().enumerate().any(|(i,k)| k != &Nat::from(256 + i as u64))
        { return Err(Error::Identity); }
        let sidecar = Sidecar { kind, raw: &evidence.bytes, dictionary: &dictionary };
        let replay = pinned.project(accepted, sidecar, |archive, sidecar| {
            authorize(&self.scope, archive, sidecar)
        }).map_err(|_| Error::Projection)?;
        if replay.checked != delivery.checked || replay.captures.len() != delivery.captures.len()
            || replay.captures.iter().zip(&delivery.captures).any(|(a,b)| !same(a,b))
        { return Err(Error::Projection); }
        self.fields(file, replay.captures)
    }
}
