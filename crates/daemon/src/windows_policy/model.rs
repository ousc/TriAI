//! Installed model authority is compiled into each consumer. The resource
//! directory is read-only; mutable indexes live outside the publication.
use super::{Forbidden, Result, local_path, pin_directory, pin_parent, pin_resource, security::Private, valid};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File},
    io::{self, Read},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::{Foundation::ERROR_ALREADY_EXISTS, Storage::FileSystem::CreateDirectoryW};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    file: String,
    sha256: String,
}

// Desktop builds do not link a model engine. Check the same manifest wire
// format here; the inference backend still performs its own preflight.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    model: String,
    license_id: String,
    dimensions: usize,
    license: Asset,
    tokenizer: Asset,
    weights: Asset,
    runtime: Asset,
    launcher: Asset,
}

fn digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        && text.bytes().any(|c| c != b'0')
}

fn approved() -> Result<&'static str> {
    if env::var_os("TRIAI_INSTALLED_MODEL_SHA256").is_some()
        || env::var_os("TRIAI_LOCAL_MODEL_SHA256").is_some()
    {
        return Err(Forbidden);
    }
    option_env!("TRIAI_INSTALLED_MODEL_SHA256").filter(|s| digest(s)).ok_or(Forbidden)
}

/// Hold every approved file and its directory chain while consuming it.
/// The caller cannot opt in by providing a hash of an arbitrary folder.
pub fn pin_model(model: &Path, sha: &str) -> Result<Vec<File>> {
    let exe = env::current_exe().map_err(|_| Forbidden)?;
    let expected = exe.parent().ok_or(Forbidden)?.join("staged").join("assets").join("model");
    if approved()? != sha || local_path(model)? != local_path(&expected)?
        || !matches!(exe.file_name().and_then(|name| name.to_str()),
            Some("triai-desktop.exe" | "triai-bootstrap.exe" | "triai-daemon.exe"))
    {
        return Err(Forbidden);
    }
    let manifest = model.join("installation.json");
    let mut pins = pin_resource(&manifest)?;
    let mut raw = Vec::new();
    pins.last().ok_or(Forbidden)?.take(1_048_577).read_to_end(&mut raw).map_err(|_| Forbidden)?;
    if raw.len() > 1_048_576 || format!("{:x}", Sha256::digest(&raw)) != sha {
        return Err(Forbidden);
    }
    let spec: Manifest = serde_json::from_slice(&raw).map_err(|_| Forbidden)?;
    if spec.model.trim().is_empty() || spec.license_id.trim().is_empty()
        || !(1..=65536).contains(&spec.dimensions)
        || spec.launcher.file != "triai-embed-worker.exe"
    {
        return Err(Forbidden);
    }
    let mut names = BTreeSet::from([String::from("installation.json")]);
    let mut files = BTreeSet::from([manifest]);
    let mut directories = BTreeSet::from([model.to_owned()]);
    for asset in [&spec.license, &spec.tokenizer, &spec.weights, &spec.runtime, &spec.launcher] {
        if !digest(&asset.sha256) || !names.insert(asset.file.to_lowercase()) {
            return Err(Forbidden);
        }
        // Installation names are portable slash-separated paths. Check every
        // component before joining; reject drives, aliases and parent walks.
        let mut path = model.to_owned();
        let mut parts = asset.file.split('/').peekable();
        while let Some(part) = parts.next() {
            if !valid(part) { return Err(Forbidden); }
            path.push(part);
            if parts.peek().is_some() { directories.insert(path.clone()); }
        }
        pins.extend(pin_resource(&path)?);
        let file = pins.last().ok_or(Forbidden)?;
        let len = file.metadata().map_err(|_| Forbidden)?.len();
        let mut hash = Sha256::new();
        if len == 0 || io::copy(&mut file.take(len.saturating_add(1)), &mut hash)
            .map_err(|_| Forbidden)? != len || format!("{:x}", hash.finalize()) != asset.sha256
        {
            return Err(Forbidden);
        }
        files.insert(path);
    }
    // Only descend into directories already pinned through a listed asset.
    // Unlisted libraries alongside the launcher are not authorized inputs.
    for dir in &directories {
        for item in fs::read_dir(dir).map_err(|_| Forbidden)? {
            let path = item.map_err(|_| Forbidden)?.path();
            if !files.contains(&path) && !directories.contains(&path) { return Err(Forbidden); }
        }
    }
    Ok(pins)
}

fn directory(path: &Path, acl: &Private, create: bool) -> Result<Vec<File>> {
    if create {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the caller pins the parent before each single-component
        // creation; both the terminated path and the descriptor are live.
        if unsafe { CreateDirectoryW(name.as_ptr(), &acl.attributes()) } == 0
            && io::Error::last_os_error().raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32)
        {
            return Err(Forbidden);
        }
    }
    let pins = pin_directory(path)?;
    acl.check(pins.last().ok_or(Forbidden)?)?;
    Ok(pins)
}

fn cache(store: &Path, workspace: &str, create: bool) -> Result<Vec<File>> {
    approved()?;
    let parent = store.parent().ok_or(Forbidden)?;
    if store.file_name().and_then(|n| n.to_str()) != Some("knowledge")
        || parent.file_name().and_then(|n| n.to_str()) != Some("initial")
        || !workspace.strip_prefix("local-").is_some_and(digest)
    {
        return Err(Forbidden);
    }
    let mut pins = pin_parent(parent)?;
    let base: PathBuf = parent.join("vector-index");
    pins.extend(directory(&base, &Private::new()?, create)?);
    pins.extend(directory(&base.join(workspace), &Private::cache()?, create)?);
    Ok(pins)
}

/// The installer or authenticated desktop may create a missing cache root.
/// Existing roots must already be private. Never repair or replace them.
pub fn prepare_vector_cache(store: &Path, workspace: &str) -> Result<Vec<File>> {
    cache(store, workspace, true)
}

/// Read-only daemon check. No cold-start directory creation in this path.
pub fn pin_vector_cache(store: &Path, workspace: &str) -> Result<Vec<File>> {
    cache(store, workspace, false)
}
