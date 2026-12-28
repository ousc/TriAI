//! Verify a Windows publication before displaying counters or a saved summary.
//! The caller supplies the original selection and the pinned resources.json
//! digest. The child cannot choose which path, workspace or release to verify.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};
use triai_core::package::Nat;
use triai_daemon::{selection_binding, windows_policy};

const RELEASE: &str = "first";
const INVALID: &str = "BAD_FRAME";
const STALE: &str = "STALE";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    workspace: String,
    release: String,
    files: u64,
    spans: u64,
}

// One release, no replay, optional installed model. Legacy publications have no
// text_search field. A new publication must explicitly report its selection.
// Typed fields reject duplicate release names before any map can merge them.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    workspace: String,
    replay: bool,
    approved: Approval,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_search: Option<Vec<Selection>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    first: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    release: String,
    build: String,
    spans: Vec<SymbolSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vector_manifest: Option<String>,
}

// Match the producer's numeric object and entity IDs without rounding them
// through JSON floats or accepting arbitrary object names.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SymbolSpan {
    entity: Nat,
    kind: String,
    object: Nat,
    lo: usize,
    hi: usize,
}

fn digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn count(policy: &Policy) -> Result<Option<u64>, &'static str> {
    let Some(entries) = &policy.text_search else { return Ok(None) };
    if entries.is_empty() { return Ok(Some(0)); }
    let [entry] = entries.as_slice() else { return Err(STALE) };
    let mut entities = BTreeSet::new();
    if entry.release != RELEASE || !digest(&entry.build) || entry.spans.is_empty()
        || entry.spans.iter().any(|s| {
            s.kind != "symbol" || s.lo >= s.hi || !entities.insert(&s.entity)
        })
    {
        return Err(STALE);
    }
    Ok(Some(entry.spans.len() as u64))
}

pub(super) fn verify(
    store: &Path,
    expected: &Value,
    workspace: &str,
    grammar: &str,
    api_slot: bool,
    stdout: &[u8],
) -> Result<Value, &'static str> {
    let line = stdout.strip_suffix(b"\n").ok_or(INVALID)?;
    if stdout.len() > 4096 || !line.starts_with(b"{") || !line.ends_with(b"}")
        || line.contains(&b'\r') || line.contains(&b'\n')
    {
        return Err(INVALID);
    }
    let receipt: Receipt = serde_json::from_slice(line).map_err(|_| INVALID)?;
    if receipt.workspace != workspace || receipt.release != RELEASE
        || !(1..=(1u64 << 53) - 1).contains(&receipt.files)
        || receipt.spans > (1u64 << 53) - 1
        || (api_slot && (receipt.files != 2 || receipt.spans != 3))
    {
        return Err(INVALID);
    }

    let bound = binding(store, expected, grammar)?;
    if bound.workspace != workspace || bound.api_slot != api_slot || bound.spans != Some(receipt.spans)
        || (receipt.spans != 0 && bound.vector != option_env!("TRIAI_INSTALLED_MODEL_SHA256").is_some())
    {
        return Err(INVALID);
    }
    Ok(json!({"files": receipt.files, "spans": receipt.spans}))
}

#[cfg(installed_bootstrap)]
pub(super) fn published(
    store: &Path,
    expected: &Value,
    grammar: &str,
) -> Result<(String, bool, bool), &'static str> {
    let bound = binding(store, expected, grammar)?;
    Ok((bound.workspace, bound.api_slot, bound.vector))
}

struct Binding {
    workspace: String,
    api_slot: bool,
    spans: Option<u64>,
    vector: bool,
}

fn binding(
    store: &Path,
    expected: &Value,
    grammar: &str,
) -> Result<Binding, &'static str> {
    // Keep all checked names pinned together through the binding comparison.
    // verify_root also requires the private objects directory, a nonempty
    // catalog and a store which needs no writable checkpoint recovery.
    let _parent = windows_policy::pin_parent(store.parent().ok_or(STALE)?).map_err(|_| STALE)?;
    let _root = windows_policy::verify_root(store).map_err(|_| STALE)?;
    let (marker, _, _marker) = windows_policy::private_guard(&store.join("workspace"))
        .map_err(|_| STALE)?;
    // The publication marker selects the identity only on an offline reopen.
    // Both the policy and selection digest must then match that exact mode.
    let syntax = super::super::workspace(expected, None).map_err(|_| STALE)?;
    let api = if expected["repositories"].as_array().is_some_and(|rows| rows.len() == 2) {
        Some(super::super::workspace(expected, Some(grammar)).map_err(|_| STALE)?)
    } else { None };
    let (workspace, api_slot) = match (syntax.as_bytes() == marker.as_slice(),
        api.filter(|key| key.as_bytes() == marker.as_slice())) {
        (true, None) => (syntax, false),
        (false, Some(key)) => (key, true),
        _ => return Err(STALE),
    };
    let (bound, _, _bound) = windows_policy::private_guard(&store.join("selection.sha256"))
        .map_err(|_| STALE)?;
    if bound.len() != 64 { return Err(STALE); }
    let (raw, _, _policy) = windows_policy::private_guard(&store.join("policy.json"))
        .map_err(|_| STALE)?;
    let policy: Policy = serde_json::from_slice(&raw).map_err(|_| STALE)?;
    if policy.workspace != workspace || policy.replay || !digest(&policy.approved.first)
        || serde_json::to_vec(&policy).map_err(|_| STALE)? != raw
    {
        return Err(STALE);
    }
    let actual = selection_binding::digest_for(expected, &workspace, RELEASE, grammar, &raw, api_slot)
        .map_err(|_| STALE)?;
    if bound != actual.as_bytes() { return Err(STALE); }
    let spans = count(&policy)?;
    if api_slot && spans != Some(3) { return Err(STALE); }
    // Old text-only stores never gain a model when the installed bundle
    // changes. A model-bound publication requires its exact original pin.
    let model = policy.text_search.as_deref().and_then(|rows| rows.first())
        .and_then(|row| row.vector_manifest.as_deref());
    if let Some(pin) = model
        && (!digest(pin) || pin.bytes().all(|b| b == b'0')
            || Some(pin) != option_env!("TRIAI_INSTALLED_MODEL_SHA256"))
    {
        return Err(STALE);
    }
    Ok(Binding { workspace, api_slot, spans, vector: model.is_some() })
}
