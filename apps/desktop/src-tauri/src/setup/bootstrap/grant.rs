//! An installed publication grants no original text. Only the optional private
//! initial/source-grant.json can enable a single family of exact subjects on reopen.
use super::approvals::{self, ArchiveSource, Call, Position};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{path::{Path, PathBuf}, process::Command, sync::{OnceLock, atomic::{AtomicBool, Ordering}}};

#[cfg(target_os = "macos")]
pub(super) type Stamp = (u64, u64, i64, i64);
#[cfg(windows)]
use triai_daemon::windows_policy::Stamp;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    workspace: String,
    release: String,
    approved: Option<Vec<Position>>,
    calls: Option<Vec<Call>>,
    archives: Option<Vec<ArchiveSource>>,
}

struct Pin {
    raw: String,
    stamp: Stamp,
    retired: AtomicBool,
    grant: Grant,
}

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static PIN: OnceLock<Option<Pin>> = OnceLock::new();

pub(super) fn register(data: &Path) {
    if data.is_absolute() {
        let _ = ROOT.set(data.join("initial"));
    }
}

fn read() -> Option<(String, Stamp)> {
    let parent = ROOT.get()?;
    #[cfg(target_os = "macos")]
    let (bytes, stamp) = super::unix::grant_bytes(parent).ok()?;
    #[cfg(windows)]
    let (bytes, stamp) = triai_daemon::windows_policy::private_stamped(
        &parent.join("source-grant.json"),
    ).ok()?;
    if bytes.len() > 32768 { return None; }
    Some((String::from_utf8(bytes).ok()?, stamp))
}

impl Grant {
    fn matches(&self, relation: &str, ids: &[&str], handle: &str) -> bool {
        let Ok(args) = ids.iter().map(|id| serde_json::from_str::<triai_core::package::Nat>(id))
            .collect::<Result<Vec<_>,_>>() else { return false };
        let Ok(bytes) = serde_json::to_vec(&(&self.workspace, &self.release, relation, args))
            else { return false };
        format!("{:x}", Sha256::digest(bytes)) == handle
    }

    fn validate(&self) -> Option<&'static str> {
        if self.release != "first" || !approvals::valid_handle(self.workspace.strip_prefix("local-")?) {
            return None;
        }
        match (&self.approved, &self.calls, &self.archives) {
            (Some(rows), None, None) => {
                approvals::positions(rows).ok()?;
                rows.iter().all(|p| self.matches("R04", &[&p.file, &p.entity], &p.honey_id))
                    .then_some("approved")
            }
            (None, Some(rows), None) => {
                approvals::calls(rows).ok()?;
                rows.iter().all(|p| self.matches("R18", &[&p.target, &p.site, &p.callee], &p.honey_id))
                    .then_some("calls")
            }
            (None, None, Some(rows)) => {
                approvals::archives(rows, &self.workspace, &self.release).ok()?;
                Some("archives")
            }
            _ => None,
        }
    }
}

fn load() -> Option<Pin> {
    let (raw, stamp) = read()?;
    let grant: Grant = serde_json::from_str(&raw).ok()?;
    let kind = grant.validate()?;
    let input: Value = serde_json::from_str(&raw).ok()?;
    // Disallow null alternatives and positional records, as well as duplicate
    // fields (rejected by the typed decoder). Never reinterpret a partial list.
    if input.as_object()?.len() != 3 || !input[kind].as_array()?.iter().all(Value::is_object) {
        return None;
    }
    Some(Pin { raw, stamp, grant, retired: AtomicBool::new(false) })
}

fn current() -> Option<&'static Pin> {
    let pin = PIN.get()?.as_ref()?;
    if !read().is_some_and(|(raw, stamp)| stamp == pin.stamp && raw == pin.raw) {
        pin.retired.store(true, Ordering::Release);
    }
    (!pin.retired.load(Ordering::Acquire)).then_some(pin)
}

pub(super) fn source_enabled() -> bool {
    PIN.get_or_init(load).is_some()
}

pub(super) fn call_enabled() -> bool {
    PIN.get().and_then(Option::as_ref).is_some_and(|p| p.grant.calls.is_some())
}

pub(super) fn archive_enabled() -> bool {
    PIN.get().and_then(Option::as_ref).is_some_and(|p| p.grant.archives.is_some())
}

pub(super) fn enable(command: &mut Command, workspace: &str, release: &str, api_slot: bool) -> bool {
    let Some(pin) = current() else { return false };
    if pin.grant.workspace != workspace || pin.grant.release != release
        || (pin.grant.calls.is_some() && !api_slot)
    { return false; }
    command.env("TRIAI_OWNER_PID", std::process::id().to_string())
        .env("TRIAI_POSITION_GRANT", &pin.raw);
    true
}

fn bound(request: &Value) -> Option<&'static Grant> {
    let grant = &current()?.grant;
    (request["workspace"] == grant.workspace && request["release"] == grant.release).then_some(grant)
}

pub(crate) fn approved_source(request: &Value) -> bool {
    let Some(grant) = bound(request) else { return false };
    match (&grant.approved, &grant.calls, &grant.archives) {
        (Some(rows), None, None) => rows.iter().any(|p|
            request["file"] == p.file && request["entity"] == p.entity && request["honey_id"] == p.honey_id),
        (None, Some(rows), None) => rows.iter().any(|p|
            request["target"] == p.target && request["site"] == p.site
            && request["callee"] == p.callee && request["honey_id"] == p.honey_id),
        (None, None, Some(rows)) => approvals::archive_allowed(rows, request, None),
        _ => false,
    }
}

pub(crate) fn archive_allowed(request: &Value, response: Option<(&Value, u64)>) -> bool {
    bound(request).and_then(|grant| grant.archives.as_deref())
        .is_some_and(|rows| approvals::archive_allowed(rows, request, response))
}
