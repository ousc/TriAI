//! Verify a Windows publication before displaying counters or a saved summary.
//! The caller supplies the original selection and the pinned resources.json
//! digest. The child cannot choose which path, workspace or release to verify.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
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

// The Windows producer grants one release without text search or replay.
// Typed fields reject duplicate release names before any map can merge them.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    workspace: String,
    replay: bool,
    approved: Approval,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    first: String,
}

pub(super) fn verify(
    store: &Path,
    expected: &Value,
    workspace: &str,
    grammar: &str,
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
        || !(1..=(1u64 << 53) - 1).contains(&receipt.files) || receipt.spans != 0
    {
        return Err(INVALID);
    }

    verify_binding(store, expected, workspace, grammar)?;
    Ok(json!({"files": receipt.files, "spans": receipt.spans}))
}

pub(super) fn verify_binding(
    store: &Path,
    expected: &Value,
    workspace: &str,
    grammar: &str,
) -> Result<(), &'static str> {
    // Keep all checked names pinned together through the binding comparison.
    // verify_root also requires the private objects directory, a nonempty
    // catalog and a store which needs no writable checkpoint recovery.
    let _parent = windows_policy::pin_parent(store.parent().ok_or(STALE)?).map_err(|_| STALE)?;
    let _root = windows_policy::verify_root(store).map_err(|_| STALE)?;
    let (marker, _, _marker) = windows_policy::private_guard(&store.join("workspace"))
        .map_err(|_| STALE)?;
    if marker != workspace.as_bytes() { return Err(STALE); }
    let (bound, _, _bound) = windows_policy::private_guard(&store.join("selection.sha256"))
        .map_err(|_| STALE)?;
    if bound.len() != 64 { return Err(STALE); }
    let (raw, _, _policy) = windows_policy::private_guard(&store.join("policy.json"))
        .map_err(|_| STALE)?;
    let policy: Policy = serde_json::from_slice(&raw).map_err(|_| STALE)?;
    let digest = &policy.approved.first;
    if policy.workspace != workspace || policy.replay || digest.len() != 64
        || !digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || serde_json::to_vec(&policy).map_err(|_| STALE)? != raw
    {
        return Err(STALE);
    }
    let actual = selection_binding::digest_for(expected, workspace, RELEASE, grammar, &raw, false)
        .map_err(|_| STALE)?;
    if bound != actual.as_bytes() { return Err(STALE); }
    Ok(())
}
