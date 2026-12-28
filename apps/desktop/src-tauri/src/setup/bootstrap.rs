//! Launch only the bootstrap explicitly configured by the native host.
use serde_json::Value;
use std::path::Path;

#[cfg(installed_bootstrap)]
mod query_mode;
#[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
mod approvals;
#[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
pub(super) mod grant;

#[cfg(any(all(unix, installed_bootstrap), all(target_os = "linux", target_arch = "x86_64")))]
mod unix;
#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;

#[cfg(all(installed_bootstrap, unix))]
pub(super) use unix::installed_build_available;
#[cfg(all(installed_bootstrap, windows))]
pub(super) use windows::{installed_build_available, verify_edit_assets};

// The read-only summary is bound to the syntax publication. Restoring it
// must never reopen a checkout, issue a reader grant or try another mode.
#[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
pub(super) fn verify_published_selection(expected: &Value) -> Result<(), &'static str> {
    #[cfg(target_os = "macos")]
    let id = workspace(expected, None).map_err(|_| "STALE")?;
    #[cfg(target_os = "macos")]
    let result = unix::verify_published_selection(expected, &id);
    #[cfg(windows)]
    let result = windows::verify_published_selection(expected).map(|_| ());
    result.map_err(|_| "STALE")
}

#[cfg(any(installed_bootstrap, all(windows, target_arch = "x86_64")))]
fn workspace(expected: &Value, api_digest: Option<&str>) -> Result<String, &'static str> {
    use sha2::{Digest, Sha256};
    const DENY: &str = "FORBIDDEN";
    let rows = expected["repositories"].as_array().ok_or(DENY)?;
    if !(1..=2).contains(&rows.len()) { return Err(DENY); }
    let mut identity = Sha256::new();
    if let Some(digest) = api_digest {
        if rows.len() != 2 || digest.len() != 64 || !digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) { return Err(DENY); }
        identity.update(b"triai/installed/api-slot/1\0");
        identity.update((digest.len() as u64).to_be_bytes());
        identity.update(digest.as_bytes());
    } else {
        identity.update(b"triai/installed/1\0");
    }
    for row in rows {
        for field in ["path", "device", "inode", "name", "branch", "commit"] {
            let value = row[field].as_str().filter(|s| !s.is_empty()).ok_or(DENY)?;
            identity.update((value.len() as u64).to_be_bytes());
            identity.update(value.as_bytes());
        }
    }
    Ok(format!("local-{:x}", identity.finalize()))
}

#[cfg(installed_bootstrap)]
pub(crate) fn install_roots(resources: std::path::PathBuf, data: std::path::PathBuf) {
    #[cfg(any(target_os = "macos", windows))]
    grant::register(&data);
    #[cfg(windows)]
    windows::install_roots(resources, data);
    #[cfg(unix)]
    unix::install_roots(resources, data);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) fn archive_allowed(request:&Value,response:Option<(&Value,u64)>)->bool {
    unix::archive_allowed(request,response)
}

#[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
pub(super) use grant::archive_allowed;

pub(super) fn archive_enabled() -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { unix::archive_enabled() }
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    { grant::archive_enabled() }
    #[cfg(not(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64"))))]
    { false }
}

pub(super) fn call_enabled() -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { unix::call_enabled() }
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    { grant::call_enabled() }
    #[cfg(not(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64"))))]
    { false }
}

pub(super) fn source_enabled() -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { unix::source_enabled() }
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    { grant::source_enabled() }
    #[cfg(not(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64"))))]
    { false }
}

pub(super) fn open_enabled(expected: &Value) -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { unix::reopen(expected).is_ok() }
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    { verify_published_selection(expected).is_ok() }
    #[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), all(installed_bootstrap, any(target_os = "macos", windows)))))]
    { let _ = expected; false }
}

/// Only the published store and its binding are needed on restart. Never
/// run the producer or resolve a branch from an offline checkout here.
pub(super) fn reopen(
    bridge: &crate::service::Bridge,
    expected: &Value,
    active: impl Fn() -> bool,
) -> Result<(), &'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if !active() { return Err("STALE"); }
        let host = unix::reopen(expected)?;
        let (root, workspace, release, child) = host.start(active)?;
        bridge.activate(root, workspace, &release, child)
    }
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    {
        if !active() { return Err("STALE"); }
        verify_published_selection(expected)?;
        #[cfg(target_os = "macos")]
        let (root, workspace, release, child) = unix::macos_launch::start(expected, active)?;
        #[cfg(windows)]
        let (root, workspace, release, child) = windows::start(expected, active)?;
        bridge.activate(root, workspace, &release, child)
    }
    #[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), all(installed_bootstrap, any(target_os = "macos", windows)))))]
    {
        let _ = (bridge, expected, active);
        Err("FORBIDDEN")
    }
}

/// Only a successful, independently checked build may attempt activation.
/// A spawned child is always transferred to the bridge, even on cancellation.
pub(super) fn connect(
    bridge: &crate::service::Bridge,
    expected: &Value,
    api_slot: bool,
    active: impl Fn() -> bool,
) -> Result<bool, &'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if !active() { return Err("STALE"); }
        let Some(host) = unix::after_build(expected, api_slot)? else { return Ok(false) };
        let (root, workspace, release, child) = host.start(active)?;
        bridge.activate(root, workspace, &release, child)?;
        Ok(true)
    }
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    {
        if !active() { return Err("STALE"); }
        #[cfg(target_os = "macos")]
        let (root, workspace, release, child) = unix::macos_launch::after_build(expected, api_slot, active)?;
        #[cfg(windows)]
        let (root, workspace, release, child) = windows::after_build(expected, api_slot, active)?;
        bridge.activate(root, workspace, &release, child)?;
        Ok(true)
    }
    #[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), all(installed_bootstrap, any(target_os = "macos", windows)))))]
    {
        let _ = (bridge, expected, api_slot, active);
        Ok(false)
    }
}

pub(super) fn enabled() -> bool {
    #[cfg(all(windows, target_arch = "x86_64"))]
    { windows::enabled() }
    #[cfg(any(all(unix, installed_bootstrap), all(target_os = "linux", target_arch = "x86_64")))]
    { unix::enabled() }
    #[cfg(not(any(installed_bootstrap, all(any(windows, target_os = "linux"), target_arch = "x86_64"))))]
    { false }
}

pub(super) fn run(
    dir: &Path,
    expected: &Value,
    roots: &[std::path::PathBuf],
    api_slot: bool,
    active: impl Fn() -> bool,
) -> Result<Value, &'static str> {
    if !active() { return Err("STALE"); }
    #[cfg(unix)]
    if api_slot {
        #[cfg(installed_bootstrap)]
        return unix::configured_api(expected, roots)?.run(dir, expected, active);
        #[cfg(not(installed_bootstrap))]
        return Err("FORBIDDEN");
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    { windows::run(dir, expected, roots, api_slot, active) }
    #[cfg(any(all(unix, installed_bootstrap), all(target_os = "linux", target_arch = "x86_64")))]
    { unix::configured(expected, roots)?.run(dir, expected, active) }
    #[cfg(not(any(installed_bootstrap, all(any(windows, target_os = "linux"), target_arch = "x86_64"))))]
    {
        let _ = (dir, expected, roots);
        Err("UNAVAILABLE")
    }
}
