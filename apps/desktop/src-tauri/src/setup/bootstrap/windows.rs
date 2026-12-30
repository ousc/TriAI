//! First publication and offline receipt checks. No reader or previous grant
//! is inferred from a saved selection or an installed executable.
use super::super::record;
use serde_json::Value;
use std::{ffi::OsString, path::{Path, PathBuf}, sync::OnceLock};
use triai_daemon::windows_policy::{pin_parent, private_guard, private_stamped};

mod assets;
mod process;
mod receipt;
#[cfg(installed_bootstrap)]
mod launch;
#[cfg(installed_bootstrap)]
pub(crate) use launch::{after_build, start};

const DENY: &str = "FORBIDDEN";
static ROOTS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

#[cfg(installed_bootstrap)]
pub(super) fn install_roots(resources: PathBuf, data: PathBuf) {
    if !cfg!(debug_assertions) && resources.is_absolute() && data.is_absolute()
        && assets::pin(&resources).is_ok()
    {
        let _ = ROOTS.set((resources, data));
    }
}

#[cfg(installed_bootstrap)]
pub(crate) fn installed_build_available() -> Result<bool, &'static str> {
    let (_, data) = ROOTS.get().ok_or(DENY)?;
    crate::setup::initial_available(data)
}

#[cfg(installed_bootstrap)]
pub(super) fn verify_published_selection(expected: &Value) -> Result<bool, &'static str> {
    let (resources, data) = ROOTS.get().ok_or(DENY)?;
    // Validate the original data path before verbatim Windows joins. Never
    // create a missing parent or resolve a path recorded in the selection.
    if crate::setup::initial_available(data)? { return Err("STALE"); }
    let (_, _, digest, _assets) = assets::pin(resources)?;
    let store = data.join("initial").join("knowledge");
    receipt::published(&store, expected, &digest).map(|(_, api_slot, _)| api_slot)
}

// Called under the selection lock, before the final publication check.
#[cfg(installed_bootstrap)]
pub(crate) fn verify_edit_assets(data: &Path) -> Result<(), &'static str> {
    let (resources, original) = ROOTS.get().ok_or(DENY)?;
    if data.as_os_str() != original.as_os_str() { return Err(DENY); }
    assets::pin(resources).map(|_| ())
}

pub(super) fn enabled() -> bool {
    ROOTS.get().is_some_and(|(_, data)| record::unpublished(data).is_ok())
}

pub(super) fn run(
    dir: &Path, expected: &Value, roots: &[PathBuf], api_slot: bool, active: impl Fn() -> bool,
) -> Result<Value, &'static str> {
    let (resources, data) = ROOTS.get().ok_or(DENY)?;
    run_at(resources, data, dir, expected, roots, api_slot, active)
}

#[cfg(installed_bootstrap)]
pub(super) fn extend(data:&Path, expected:&Value, roots:&[PathBuf], active:impl Fn()->bool) -> Result<Value,&'static str> {
    let (resources, _) = ROOTS.get().ok_or(DENY)?;
    run_at(resources, data, &data.join("selection"), expected, roots, false, active)
}

fn run_at(resources:&Path,data:&Path,dir:&Path,expected:&Value,roots:&[PathBuf],api_slot:bool,active:impl Fn()->bool)
    -> Result<Value,&'static str>
{
    let rows = expected["repositories"].as_array().ok_or(DENY)?;
    if rows.len() != roots.len() || !active() || roots.iter().zip(rows).any(|(root, row)| {
        !root.is_absolute() || root.to_str().is_none() || root.to_str() != row["path"].as_str()
    }) {
        return Err(DENY);
    }
    if api_slot && (roots.len() != 2 || roots[0] == roots[1]) { return Err(DENY); }
    let (exe, grammar, digest, _assets) = assets::pin(resources)?;
    // Keep this build's authorized resources fixed until the published
    // receipt is checked. No model pin means no model directory access.
    let _model = if option_env!("TRIAI_INSTALLED_MODEL_SHA256").is_some() {
        Some(assets::model(&grammar)?)
    } else {
        None
    };
    let workspace = super::workspace(expected, api_slot.then_some(digest.as_str()))?;
    let profile = dir.join("profile.json");
    let (bytes, stamp, _guard) = private_guard(&profile).map_err(|_| DENY)?;
    if bytes.len() > triai_daemon::selection_binding::MAX_PROFILE || serde_json::from_slice::<Value>(&bytes).as_ref().ok() != Some(expected) {
        return Err("STALE");
    }
    if !active() { return Err("STALE"); }
    let store = record::prepare_initial(data)?;
    let _pins = pin_parent(store.parent().ok_or(DENY)?).map_err(|_| DENY)?;
    let mut args: Vec<OsString> = vec![
        "--staged".into(), "--expect-stdin".into(), "--profile".into(), profile.as_os_str().into(),
        "--store".into(), store.as_os_str().into(), "--workspace".into(), workspace.as_str().into(),
        "--release".into(), "first".into(), "--grammar".into(), grammar.into_os_string(),
        "--sha256".into(), digest.as_str().into(),
    ];
    if api_slot { args.push("--api-slot".into()); }
    if super::pipe_grants(roots) {
        args.push("--grants-stdin".into());
    } else {
        for root in roots {
            args.push("--allow".into());
            args.push(root.as_os_str().into());
        }
    }
    let input = super::build_input(roots, &bytes)?;
    let output = process::run(&exe, &args, &input, &active)?;
    if !active() || private_stamped(&profile).map_err(|_| DENY)? != (bytes, stamp) {
        return Err("STALE");
    }
    receipt::verify(&store, expected, &workspace, &digest, api_slot, &output)
}
