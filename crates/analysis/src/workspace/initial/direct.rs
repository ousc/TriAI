//! A closed two-module lookup, allowed only by the api-slot/1 build profile.
//! Recompute the complete syntax inventory against the pinned capture before
//! adding any language semantics. No synthetic facts enter the syntax cache.
use super::{File, Initial, Failure, Tool};
use crate::{
    contract::Owner,
    publish::{self, Capture, Key, Fact, Value},
    workspace::{capture::Capture as Input, sync_build::{assembly, Producer, Source}, sync_language::Languages},
};
use sha2::{Digest, Sha256};
use std::{ops::Range, sync::Arc};
use triai_core::package::{History, Package, identity_key, Nat};

mod parse;
mod anchors;
mod semantics;
mod binding;
mod certificate;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod live;

const SEM: &str = "triai-arkts-bound";
const CERT: &str = "triai-arkts-scope";
const VERSION: &str = "1";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Spans {
    import: Range<usize>,
    imported: Range<usize>,
    owner: Range<usize>,
    reference: Range<usize>,
    call: Range<usize>,
    declaration: Range<usize>,
    export_start: usize,
}

struct Pair<'a> {
    app: &'a Capture,
    lib: &'a Capture,
    app_tag: String,
    lib_tag: String,
    target: Key,
    spans: Spans,
}

struct Anchors {
    owner: Key,
    site: Key,
    reference: Key,
    declaration: Key,
    app_file: Key,
    lib_file: Key,
}

pub(super) fn preflight(input: &Input, files: &[File]) -> Result<(), Failure> {
    let [root, dep] = files else { return Err(Failure::Invalid) };
    if root.slot.is_some() || !root.path.ends_with(b".ets") ||
        dep.slot.as_deref() != Some("api") || dep.path != b"api.ets"
    { return Err(Failure::Invalid); }
    let app = input.source(None, &root.path).ok_or(Failure::Missing)?;
    let lib = input.source(Some("api"), &dep.path).ok_or(Failure::Missing)?;
    parse::parse(app, lib).ok_or(Failure::Invalid)?;
    Ok(())
}

pub(super) fn derive(
    input: &Input, syntax: &Initial, tool: Arc<Tool>, cancelled: &dyn Fn() -> bool,
) -> Result<Package, Failure> {
    if input.language_files(cancelled)? != syntax.files { return Err(Failure::Build); }
    let mut adapter = Languages::new(tool.clone(), syntax.files.clone());
    let mut policy = adapter.policy();
    let units = adapter.units(input)?;
    let mut inputs = Vec::new();
    for unit in &units {
        super::check(cancelled)?;
        let bytes = input.source(unit.source.slot.as_deref(), &unit.source.path).ok_or(Failure::Missing)?;
        let hash = format!("{:x}", Sha256::digest(bytes));
        let object = ("blob".into(), identity_key(&[&hash]));
        let facts = adapter.facts(Source { unit, capture: input, blob: object.clone(), bytes }, cancelled)?;
        inputs.push(Capture { object, bytes: bytes.to_vec(), producer: unit.producer.clone(),
                              version: tool.digest().into(), facts });
    }
    assembly::append(input, &syntax.publication, &units, &mut inputs, &mut policy, cancelled)?;
    let history = History::default();
    let prepare = |policy: &publish::Policy, inputs: &[Capture]| {
        super::check(cancelled)?;
        let mut package=publish::prepare(&history, &syntax.publication.release, policy, inputs).map_err(|_| Failure::Build)?;
        crate::production::source_inventory::attach(&mut package).map_err(|_|Failure::Build)?;
        Ok::<_,Failure>(package)
    };
    if prepare(&policy, &inputs)? != syntax.package { return Err(Failure::Build); }
    let boundary = inputs.len();
    let pair = binding::bind(&syntax.files, &inputs, &syntax.publication).ok_or(Failure::Build)?;
    let anchors = anchors::checked(&pair).ok_or(Failure::Build)?;
    let derived = semantics::derive(&pair, &anchors);
    inputs.extend(derived);
    policy.versions.insert(SEM.into(), (VERSION.into(), Owner::Language));
    let candidate = prepare(&policy, &inputs)?;
    let pair = binding::bind(&syntax.files, &inputs[..boundary], &syntax.publication).ok_or(Failure::Build)?;
    let proof = certificate::issue(&candidate, &inputs, &pair, &anchors).ok_or(Failure::Build)?;
    inputs.push(proof);
    policy.versions.insert(CERT.into(), (VERSION.into(), Owner::Certificate));
    prepare(&policy, &inputs)
}
