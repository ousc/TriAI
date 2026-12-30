//! Launch only the bootstrap explicitly configured by the native host.
use serde_json::Value;
use std::path::Path;

// Bound argv bytes, not repository count. The independent picker grant travels
// before the expected profile on the existing private stdin pipe for large sets.
fn pipe_grants(roots: &[std::path::PathBuf]) -> bool {
    roots.iter().map(|p| p.as_os_str().len() + 12).sum::<usize>() > 8192
}

fn build_input(roots: &[std::path::PathBuf], expected: &[u8]) -> Result<Vec<u8>, &'static str> {
    use triai_daemon::selection_binding::MAX_PROFILE;
    if expected.len() > MAX_PROFILE { return Err("BAD_FRAME"); }
    if !pipe_grants(roots) { return Ok(expected.to_vec()); }
    let paths = serde_json::to_vec(roots).map_err(|_| "BAD_FRAME")?;
    if paths.len() > MAX_PROFILE { return Err("BAD_FRAME"); }
    let mut frame = Vec::with_capacity(8 + paths.len() + expected.len());
    frame.extend_from_slice(&(paths.len() as u64).to_be_bytes());
    frame.extend_from_slice(&paths);
    frame.extend_from_slice(expected);
    Ok(frame)
}

// Initial indexing includes grammar replay and publication. Keep cancellation
// active throughout, even while a large checkout is still making progress.
const INDEX_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

// Only fixed categories can cross the webview boundary. Never pass through
// process diagnostics, repository paths or the original error string.
pub(super) fn safe_error(code: &str) -> &'static str {
    const ERRORS: &[&str] = &[
        "BAD_FRAME", "STALE", "BUSY", "FORBIDDEN", "ARGUMENTS", "BAD_PROFILE",
        "NO_GRANT", "OVERLAP", "STORE_INSIDE_REPOSITORY", "GRAMMAR", "BUILD",
        "INVALID_INVENTORY", "REVOKED", "STORE_PATH", "STORE_MODEL", "STORE_CHANGED",
        "STORE_EXISTS", "STORE_INIT", "STORE_OBJECTS", "STORE_OPEN", "STORE_PACKAGE",
        "STORE_PARENT", "STORE_POLICY", "STORE_PUBLISH", "STORE_STAGE", "STORE_SYNC",
        "STORE_TARGET", "STORE_WRITE", "BOOTSTRAP_TIMEOUT", "BOOTSTRAP_LAUNCH",
        "BOOTSTRAP_EXIT", "NO_SOURCES", "INVALID_SOURCES", "OFFLINE",
    ];
    ERRORS.iter().copied().find(|&key| key == code).unwrap_or("UNAVAILABLE")
}

#[cfg(any(
    test,
    installed_bootstrap,
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", feature = "custom-protocol", not(feature = "offline-smoke")),
))]
mod resources;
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
pub(super) fn workspace(expected: &Value, api_digest: Option<&str>) -> Result<String, &'static str> {
    use sha2::{Digest, Sha256};
    const DENY: &str = "FORBIDDEN";
    let rows = expected["repositories"].as_array().ok_or(DENY)?;
    if rows.is_empty() { return Err(DENY); }
    let mut identity = Sha256::new();
    if let Some(digest) = api_digest {
        if rows.len() != 2 || digest.len() != 64 || !digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) { return Err(DENY); }
        identity.update(b"triai/installed/api-slot/1\0");
        identity.update((digest.len() as u64).to_be_bytes());
        identity.update(digest.as_bytes());
    } else {
        identity.update(b"triai/installed/1\0");
    }
    let scoped=rows.iter().any(|r| r.get("includeDirs").is_some());
    if scoped { identity.update(b"directory-scope/1\0"); }
    for row in rows {
        if scoped {
            let dirs = serde_json::to_vec(&row["includeDirs"]).map_err(|_|DENY)?;
            identity.update((dirs.len() as u64).to_be_bytes());
            identity.update(dirs);
        }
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

// Build into a new root without modifying the process's live read grant.
#[cfg(installed_bootstrap)]
pub(super) fn extend(data: &Path, expected: &Value, roots: &[std::path::PathBuf], active: impl Fn()->bool) -> Result<Value,&'static str> {
    if !active() { return Err("STALE"); }
    #[cfg(unix)]
    { unix::extend(data, expected, roots, active) }
    #[cfg(windows)]
    { windows::extend(data, expected, roots, active) }
}

// The successor profile is staged in a different directory. Keep using
// the host's active authorization, never the candidate repository's data.
fn clause_dir() -> Option<&'static Path> {
    #[cfg(installed_bootstrap)]
    { super::extension::active().map(|a| a.selection.as_path()) }
    #[cfg(not(installed_bootstrap))]
    { None }
}
fn clause_host(command: &mut std::process::Command) {
    if let Some(dir) = clause_dir() { command.env("TRIAI_CLAUSE_HOST", dir); }
}
