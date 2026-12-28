//! A content-bound collection of ordinary report manifests. No compiler is
//! invoked. Membership is a consistency check; producer receipts are separate.
use super::{BindingConfig, Language};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use triai_core::workspace::Inputs;

pub(crate) const PRODUCER: &str = "git-language/1";
const FORMAT: &str = "triai-report-manifests/1";
type Id = [u8; 32];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: String,
    coverage: Id,
    implementations: (Id, Id),
    tools: Id,
    members: BTreeSet<Id>,
}

fn member(language: Language, producer: &str, version: &str, prepared: &Inputs) -> Option<Id> {
    let tag = match language { Language::ArkTs => "arkts", Language::Cangjie => "cangjie" };
    if producer.trim().is_empty() || version.trim().is_empty()
        || ![format!("{producer}@{version}"), format!("{producer}/{version}")].contains(&prepared.producer)
    { return None; }
    let bytes = serde_json::to_vec(&("triai-report-manifest/1", tag, producer, version,
        &prepared.producer, &prepared.configuration, &prepared.coverage)).ok()?;
    Some(Sha256::digest(bytes).into())
}

pub(crate) fn encode<'a>(
    coverage: Id, implementations: (Id, Id), tools: Id,
    registrations: impl Iterator<Item = (Language, &'a str, &'a str, Inputs)>,
) -> Option<Vec<u8>> {
    let members = registrations.map(|(lang, producer, version, inputs)|
        member(lang, producer, version, &inputs)).collect::<Option<BTreeSet<_>>>()?;
    if members.is_empty() || [coverage, tools, implementations.0, implementations.1].contains(&[0;32]) {
        return None;
    }
    serde_json::to_vec(&Index {format: FORMAT.into(), coverage, implementations, tools, members}).ok()
}

fn inner(inputs: &Inputs) -> Option<std::borrow::Cow<'_, [u8]>> {
    if inputs.producer != PRODUCER || inputs.coverage.len() != 32 { return None; }
    if inputs.configuration.first() == Some(&b'{') {
        return Some(std::borrow::Cow::Borrowed(&inputs.configuration));
    }
    let wrapper: BindingConfig = serde_json::from_slice(&inputs.configuration).ok()?;
    let (format, _, slots) = &wrapper;
    if format != "bindings/1" || !slots.keys().eq(inputs.dependencies.keys())
        || slots.values().flatten().any(|source| !slots.contains_key(source))
        || serde_json::to_vec(&wrapper).ok()? != inputs.configuration
    { return None; }
    Some(std::borrow::Cow::Owned(wrapper.1))
}

pub(crate) fn matches(inputs: &Inputs, expected: &[u8]) -> bool {
    inner(inputs).as_deref() == Some(expected)
}

pub(super) fn contains(inputs: &Inputs, language: Language, producer: &str,
    version: &str, prepared: &Inputs) -> bool {
    let Some(bytes) = inner(inputs) else { return false; };
    let Ok(index) = serde_json::from_slice::<Index>(&bytes) else { return false; };
    let Some(key) = member(language, producer, version, prepared) else { return false; };
    index.format == FORMAT && index.coverage.as_slice() == inputs.coverage.as_slice()
        && ![index.coverage, index.tools, index.implementations.0, index.implementations.1].contains(&[0;32])
        && index.members.contains(&key) && serde_json::to_vec(&index).ok().as_deref() == Some(bytes.as_ref())
}
