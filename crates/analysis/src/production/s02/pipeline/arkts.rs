//! Read-only import of an optional pre-existing ETS checker archive.
//! Type and call buffers are outside native.json. Their expected digests and
//! local identity maps must come from the host that registered the checker.
use super::{Collected, Scope, fields::{Error, Fields, Source}};
use crate::{
    compiler::{Archive, delivery::{Kind, Pinned, Sidecar}},
    contract::Language,
    publish::Key,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use triai_core::package::{Nat, identity_key};

#[derive(Default)]
pub struct Reports<'a> {
    pub types: Option<&'a [u8]>,
    pub calls: Option<&'a [u8]>,
    pub control: Option<&'a [u8]>,
    pub flow: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Part { Types, Calls, Control, Flow }

#[derive(PartialEq, Eq)]
pub struct Permit {
    pub sha256: [u8; 32],
    pub dictionary: BTreeMap<Nat, Key>,
}

#[derive(PartialEq, Eq)]
pub struct Approval {
    /// Recorded checker version, independent of the adapter version.
    pub compiler: String,
    pub parts: BTreeMap<Part, Permit>,
}

pub trait Policy {
    /// Look up an existing approval for this action, provenance and exact collection
    /// receipt. Called again before returning the group to detect revocation.
    fn approved(&self, scope: &Scope, archive: &Archive, receipt: &[u8]) -> Option<Approval>;
    /// Validate the checker observations and mapping for this projection,
    /// including signature IDs, lowering and shared operation identities.
    fn projection(&self, scope: &Scope, archive: &Archive, sidecar: &Sidecar<'_>) -> bool;
}

#[derive(Deserialize)]
struct Graph {
    target: Nat,
    file: Nat,
    complete: bool,
    sidecar: [u8; 32],
}

#[derive(Deserialize)]
struct Native {
    format: String,
    invocation: [u8; 32],
    sdk: Option<String>,
    compiler: String,
    input: String,
    types: Option<serde::de::IgnoredAny>,
    control: Option<Graph>,
    flow: Option<Graph>,
    #[serde(rename = "flowGap")]
    flow_gap: Option<String>,
}

impl Collected {
    /// Only the named-import path needs a grammar and additional files.
    /// No inferred bindings, imported declarations or scope certificates
    /// enter through this single-file route.
    pub fn arkts_collect(
        &self, source: Source<'_>, reports: Reports<'_>, policy: &dyn Policy,
    ) -> Result<Vec<Fields>, Error> {
        let scope = &self.scope;
        let file = source.file;
        if scope.language != Language::ArkTs || !scope.revisions.contains_key(file)
            || self.missing.contains(file) || !file.path.ends_with(b".ets")
            || scope.snapshot != source.workspace.snapshot().fingerprint()
        { return Err(Error::Scope); }
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let archive = accepted.archive();
        let call = &archive.invocation;
        if call.workspace_fingerprint != scope.snapshot || !archive.report.success
            || !archive.gaps.is_empty() || !accepted.uncovered().is_empty()
        { return Err(Error::Incomplete); }
        let pinned = Pinned::open(source.workspace, file, source.manifest, Language::ArkTs,
            &call.producer, &call.version).map_err(|_| Error::Scope)?;
        let records = pinned.observations(accepted).map_err(|_| Error::Scope)?;
        let [_, _, receipt, raw, blob] = records.as_slice() else { return Err(Error::Incomplete) };
        if raw.bytes.len() > 128 * 1024 * 1024 { return Err(Error::Limit); }
        let approved = policy.approved(scope, archive, &receipt.bytes).ok_or(Error::Scope)?;
        let native: Native = serde_json::from_slice(&raw.bytes).map_err(|_| Error::Projection)?;
        if native.format != "triai-arkts-program/1" || native.invocation != call.fingerprint()
            || call.sdk != native.sdk || native.sdk.as_deref().is_some_and(|s| s.trim().is_empty())
            || native.compiler.trim().is_empty() || native.compiler != approved.compiler
            || native.input != format!("sha256:{:x}", Sha256::digest(&blob.bytes))
            || call.source_digest != <[u8; 32]>::from(Sha256::digest(&blob.bytes))
        { return Err(Error::Source); }
        if approved.parts.is_empty() || native.flow_gap.is_some()
            || (native.types.is_some() && reports.types.is_none())
            || native.control.is_some() != reports.control.is_some()
            || native.flow.is_some() != reports.flow.is_some()
            || (reports.flow.is_some() && reports.control.is_none())
        { return Err(Error::Incomplete); }
        let target = &scope.group.target;
        let target_key: Key = ("target".into(), identity_key(&[&scope.snapshot, &target.platform, &target.name]));
        let tag = serde_json::to_string(&(&file.slot, &file.path)).map_err(|_| Error::Identity)?;
        let file_key: Key = ("file".into(), identity_key(&[&tag, &blob.object.1]));
        if let (Some(graph), Some(flow)) = (&native.control, &native.flow) {
            if flow.file != graph.file || flow.target != graph.target { return Err(Error::Scope); }
            let values = approved.parts.get(&Part::Flow).ok_or(Error::Incomplete)?;
            for part in [Part::Control, Part::Calls] {
                if let Some(other) = approved.parts.get(&part) {
                    for (id, key) in &values.dictionary {
                        if other.dictionary.get(id).is_some_and(|v| v != key) {
                            return Err(Error::Identity);
                        }
                    }
                }
            }
        }
        let mut fields = Vec::new();
        for (part, raw) in [
            (Part::Types, reports.types), (Part::Calls, reports.calls),
            (Part::Control, reports.control), (Part::Flow, reports.flow),
        ] {
            let permit = approved.parts.get(&part);
            let (raw, permit) = match (raw, permit) {
                (Some(raw), Some(permit)) => (raw, permit),
                (None, None) => continue,
                _ => return Err(Error::Incomplete),
            };
            if raw.len() > 32 * 1024 * 1024 || permit.dictionary.len() > 1_000_000 {
                return Err(Error::Limit);
            }
            if permit.dictionary.is_empty() || permit.dictionary.last_key_value()
                .is_some_and(|(n, _)| n > &Nat::from(9_007_199_254_740_991u64))
            { return Err(Error::Identity); }
            if permit.sha256 != <[u8; 32]>::from(Sha256::digest(raw)) { return Err(Error::Projection); }
            let kind = match part {
                Part::Types => Kind::Types,
                Part::Calls => Kind::Calls,
                Part::Control => {
                    let graph = native.control.as_ref().ok_or(Error::Incomplete)?;
                    if !graph.complete || graph.sidecar != permit.sha256 { return Err(Error::Incomplete); }
                    if permit.dictionary.get(&graph.file) != Some(&file_key)
                        || permit.dictionary.get(&graph.target) != Some(&target_key)
                    { return Err(Error::Identity); }
                    Kind::Control { target: graph.target.clone(), file: graph.file.clone() }
                }
                Part::Flow => {
                    let flow = native.flow.as_ref().ok_or(Error::Incomplete)?;
                    if !flow.complete || flow.sidecar != permit.sha256 { return Err(Error::Incomplete); }
                    Kind::Flow
                }
            };
            let sidecar = Sidecar { kind, raw, dictionary: &permit.dictionary };
            fields.push(self.native_fields(
                Source { workspace: source.workspace, manifest: source.manifest, file },
                sidecar, None, |archive, sidecar| policy.projection(scope, archive, sidecar),
            )?);
        }
        if policy.approved(scope, archive, &receipt.bytes).as_ref() != Some(&approved) {
            return Err(Error::Scope);
        }
        Ok(fields)
    }
}
