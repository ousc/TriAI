//! Start only the installed service for the bound syntax or API publication.
//! Saved repository paths are identity inputs, never permission to reopen Git.
use super::{DENY, Host, IO, MAX_POLICY, Reply, Worker, checked, installed, launch,
            private_bytes, valid_handle};
use serde_json::Value;
use std::{
    fs::File,
    os::unix::fs::MetadataExt,
    path::PathBuf,
    process::{Child, Command},
    time::Duration,
};

const STALE: &str = "STALE";

// Anchor the store across the user prompt and daemon startup. Creating
// the choice receipt or the IPC socket may change directory timestamps.
fn binding(host: &Host, expected: &Value, anchor: &File) -> Reply<Vec<u8>> {
    let held = anchor.metadata().map_err(|_| STALE)?;
    let same = || {
        let current = checked(&host.store, true).map_err(|_| STALE)?;
        if (current.dev(), current.ino()) != (held.dev(), held.ino()) { return Err(STALE); }
        Ok(())
    };
    same()?;
    let receipt = private_bytes(anchor, "selection.sha256", 64)?;
    let policy = private_bytes(anchor, "policy.json", MAX_POLICY)?;
    let document: Value = serde_json::from_slice(&policy).map_err(|_| STALE)?;
    let approved = document["approved"].as_object().ok_or(STALE)?;
    if document["workspace"].as_str() != Some(host.workspace.as_str())
        || document["replay"] != false || approved.len() != 1
        || !approved.get(&host.release).and_then(Value::as_str).is_some_and(valid_handle)
    { return Err(DENY); }
    host.check_publication(expected, false)?;
    if private_bytes(anchor, "selection.sha256", 64)? != receipt
        || private_bytes(anchor, "policy.json", MAX_POLICY)? != policy
    { return Err(STALE); }
    same()?;
    Ok(receipt)
}

pub(crate) fn start(
    expected: &Value,
    active: impl Fn() -> bool,
) -> Result<(PathBuf, String, String, Child), &'static str> {
    open_publication(expected, None, active)
}

pub(crate) fn after_build(
    expected: &Value,
    api_slot: bool,
    active: impl Fn() -> bool,
) -> Result<(PathBuf, String, String, Child), &'static str> {
    open_publication(expected, Some(api_slot), active)
}

fn open_publication(
    expected: &Value,
    required_mode: Option<bool>,
    active: impl Fn() -> bool,
) -> Reply<(PathBuf, String, String, Child)> {
    if !active() { return Err(STALE); }
    let host = installed::published_host(expected)?;
    if required_mode.is_some_and(|requested| requested != host.api_slot) { return Err(STALE); }
    let anchor = host.publication_directory()?;
    let receipt = binding(&host, expected, &anchor)?;
    let current = || active() && binding(&host, expected, &anchor).is_ok_and(|v| v == receipt);
    if !current() { return Err(STALE); }
    super::super::query_mode::choose(&host.store, &host.workspace, current);
    if !current() { return Err(STALE); }

    // Reopen the fixed bundle paths and verify all executable pins after
    // the prompt. No inherited environment, publisher or source handles.
    let installed = installed::published_host(expected)?;
    if installed.store != host.store || installed.daemon != host.daemon
        || installed.workspace != host.workspace || installed.release != host.release
        || installed.api_slot != host.api_slot
        || !current()
    { return Err(STALE); }
    let mut command = Command::new(installed.daemon.as_ref().ok_or(DENY)?);
    command.env_clear().current_dir("/")
        .env("TRIAI_OWNER_PID", std::process::id().to_string())
        .env("TRIAI_STORE", &host.store)
        .env("TRIAI_WORKSPACE", &host.workspace);
    super::super::clause_host(&mut command);
    let sources = required_mode.is_none()
        && super::super::grant::enable(&mut command, &host.workspace, &host.release, host.api_slot);
    let mut worker = Worker(Some(launch(command, &active, Duration::from_secs(180), sources)?));
    if !current() { return Err(STALE); }
    Ok((host.store, host.workspace, host.release, worker.0.take().ok_or(IO)?))
}
