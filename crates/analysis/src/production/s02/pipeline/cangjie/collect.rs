//! Read collector output without taking a caller-supplied Delivery, dictionary
//! or path. The original key manifests are inside the signed native envelope.
use super::{Archive, Collected, Delivery, Digest32, Error, Fields, Key, Language, Pinned, Scope, Sidecar, Source};
use crate::{
    cangjie::{flow::sema, types},
    compiler::{Invocation, delivery::Observed},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};

/// The files emitted next to native.json. An advertised report may not be
/// omitted, and absence never stands for a successful empty analysis.
pub struct Reports<'a> {
    pub types: Option<&'a [u8]>,
    pub calls: Option<&'a [u8]>,
}

pub struct Projected {
    pub fields: Vec<Fields>,
    /// Selected reference -> declaration for independent verification of R18.
    pub selected: BTreeMap<Key, Key>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Occurrence {
    Declaration,
    Reference,
    Annotation,
    Base,
    Substitution,
    Access,
    Literal,
    Call,
    Argument,
}

/// The host supplies identity lookup and approvals, never rows. The same
/// declaration/reference anchors and SDK versions are shared across reports.
/// Approval must be repeatable: acquisition and replay are distinct checks.
pub trait Policy {
    fn collection(&self, scope: &Scope, call: &Invocation, receipt: &[u8]) -> bool;
    fn projection(&self, scope: &Scope, archive: &Archive, sidecar: &Sidecar<'_>) -> bool;
    fn resolve(&self, scope: &Scope, call: &Invocation, role: Occurrence, span: Range<usize>) -> Option<Key>;
    fn sdk(&self, scope: &Scope, call: &Invocation, name: &str, version: &str) -> Option<Key>;
    fn ir(&self, _scope: &Scope, _call: &Invocation) -> Option<Digest32> { None }
}

#[derive(Deserialize)]
struct Manifest<'a> {
    #[serde(borrow)]
    semantic_types: Option<Table<'a>>,
    #[serde(borrow)]
    sema_calls: Option<Table<'a>>,
    #[serde(borrow)]
    debug_types: Option<Table<'a>>,
}

#[derive(Deserialize)]
struct Table<'a> {
    keys_b64: &'a str,
}

impl Table<'_> {
    fn decode(&self) -> Result<Vec<u8>, Error> {
        const LIMIT: usize = 32 * 1024 * 1024;
        if self.keys_b64.len() > LIMIT.div_ceil(3) * 4 { return Err(Error::Limit); }
        let bytes = STANDARD.decode(self.keys_b64).map_err(|_| Error::Projection)?;
        if bytes.len() > LIMIT { return Err(Error::Limit); }
        Ok(bytes)
    }
}

impl Collected {
    pub fn cangjie_collect(
        &self, source: Source<'_>, reports: Reports<'_>, policy: &dyn Policy,
    ) -> Result<Projected, Error> {
        let file = source.file;
        let scope = &self.scope;
        if scope.language != Language::Cangjie || !scope.revisions.contains_key(file)
            || self.missing.contains(file) || !file.path.ends_with(b".cj")
            || scope.snapshot != source.workspace.snapshot().fingerprint()
        { return Err(Error::Scope); }
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let archive = accepted.archive();
        let call = &archive.invocation;
        if call.producer != "cjc-frontend" || call.workspace_fingerprint != scope.snapshot
            || !archive.report.success || !archive.gaps.is_empty() || !accepted.uncovered().is_empty()
        { return Err(Error::Incomplete); }
        let pinned = Pinned::open(source.workspace, file, source.manifest, scope.language,
            &call.producer, &call.version).map_err(|_| Error::Scope)?;
        let records = pinned.observations(accepted).map_err(|_| Error::Scope)?;
        let [_, _, binding, native, blob] = records.as_slice() else { return Err(Error::Incomplete) };
        if native.bytes.len() > 128 * 1024 * 1024 { return Err(Error::Limit); }
        if !policy.collection(scope, call, &binding.bytes) { return Err(Error::Scope); }
        let manifest: Manifest<'_> = serde_json::from_slice(&native.bytes).map_err(|_| Error::Projection)?;
        let table = manifest.semantic_types.as_ref().or(manifest.debug_types.as_ref());
        if reports.types.is_some() != table.is_some()
            || reports.calls.is_some() != manifest.sema_calls.is_some()
            || (table.is_none() && manifest.sema_calls.is_none())
        { return Err(Error::Incomplete); }
        let observed = || Observed {
            file, source: &blob.bytes, native: &native.bytes, export: &archive.raw,
            generated: accepted.generated().clone(),
        };
        let collection = |invocation: &Invocation, receipt: &[u8]| {
            invocation == call && receipt == binding.bytes.as_slice()
                && policy.collection(scope, invocation, receipt)
        };
        let authorize = |a: &Archive, s: &Sidecar<'_>| policy.projection(scope, a, s);
        let mut origins = BTreeMap::new();
        let mut resolve = |role: Occurrence, span: Range<usize>| {
            let anchor = (role, span.start, span.end);
            let mapped = policy.resolve(scope, call, role, span)?;
            if origins.insert(anchor, mapped.clone()).is_some_and(|prior| prior != mapped) {
                return None;
            }
            Some(mapped)
        };
        let mut versions = BTreeMap::new();
        let mut sdk = |name: &str, version: &str| {
            let mapped = policy.sdk(scope, call, name, version)?;
            if versions.insert((name.to_owned(), version.to_owned()), mapped.clone())
                .is_some_and(|prior| prior != mapped) { return None; }
            Some(mapped)
        };
        let mut fields = Vec::new();
        let mut selected = BTreeMap::new();
        let accept = |delivery: &Delivery| self.cangjie_fields(
            Source { workspace: source.workspace, manifest: source.manifest, file },
            delivery, |scope, a, s| policy.projection(scope, a, s),
        );
        if let (Some(events), Some(t)) = (reports.types, table) {
            let keys = t.decode()?;
            let by_site = |site, span| {
                use types::Site;
                resolve(match site {
                    Site::Decl => Occurrence::Declaration,
                    Site::Ref => Occurrence::Reference,
                    Site::Annotation => Occurrence::Annotation,
                    Site::Base => Occurrence::Base,
                    Site::Substitution => Occurrence::Substitution,
                    Site::Access => Occurrence::Access,
                    Site::Literal => Occurrence::Literal,
                    Site::Intrinsic => return None, // separate SDK resolver
                }, span)
            };
            let ir = manifest.debug_types.as_ref().map(|_| policy.ir(scope, call).ok_or(Error::Scope))
                .transpose()?;
            let delivery = if manifest.semantic_types.is_some() {
                types::deliver_semantic(&pinned, observed(), scope.group.tool, ir, events,
                    &keys, by_site, &mut sdk, collection, authorize)
            } else {
                types::deliver_llvm(&pinned, observed(), ir.ok_or(Error::Scope)?, events,
                    &keys, by_site, collection, authorize)
            }.map_err(|_| Error::Projection)?;
            fields.push(accept(&delivery)?);
        }
        if let (Some(events), Some(t)) = (reports.calls, manifest.sema_calls.as_ref()) {
            let keys = t.decode()?;
            let calls = sema::collect(&pinned, sema::Dump { observed: observed(), events, keys: &keys },
                scope.group.tool, collection, |role, span| {
                    use sema::Role;
                    resolve(match role {
                        Role::Method | Role::Formal => Occurrence::Declaration,
                        Role::Reference => Occurrence::Reference,
                        Role::Argument => Occurrence::Argument,
                        Role::Site => Occurrence::Call,
                        Role::Primitive => return None,
                    }, span)
                }, sdk).map_err(|_| Error::Projection)?;
            let delivery = calls.deliver(&pinned, authorize).map_err(|_| Error::Projection)?;
            fields.push(accept(&delivery)?);
            selected = calls.selected().clone();
        }
        if !policy.collection(scope, call, &binding.bytes) { return Err(Error::Scope); }
        Ok(Projected { fields, selected })
    }
}
