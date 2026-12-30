//! Import all local heads into an independent object store. Keep the selected
//! commit pinned even if a future fetch advances the remote tracking refs.
use super::{Reply, Root, import::fetch, refs};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const BAD: &str = "BAD_REPOSITORY";
const STALE: &str = "STALE";
const IO: &str = "UNAVAILABLE";

fn field<'a>(row: &'a Value, name: &str) -> Reply<&'a str> {
    row[name].as_str().filter(|s| !s.is_empty()).ok_or(BAD)
}

fn key(row: &Value) -> Reply<String> {
    let mut hash = Sha256::new();
    for k in ["path", "device", "inode", "name"] {
        let v = field(row, k)?;
        hash.update((v.len() as u64).to_be_bytes());
        hash.update(v.as_bytes());
    }
    Ok(format!("mirror-{:x}", hash.finalize()))
}

fn check(root: &Root, row: &Value) -> Reply<()> {
    if root.path.file_name().and_then(|s| s.to_str()) != Some(field(row, "name")?)
        || root.identity.0.to_string() != field(row, "device")?
        || root.identity.1.to_string() != field(row, "inode")?
        || Root::resolve(&root.path)? != *root
    {
        return Err(STALE);
    }
    Ok(())
}

// The marker sits outside the checkout. Validate both its directory key and
// the saved destination identity before treating a path as triAI-managed.
pub(super) fn source(row: &Value) -> Reply<Value> {
    Ok(source_marker(row)?.0)
}

#[cfg(installed_bootstrap)]
pub(super) fn origin(row: &Value) -> Reply<Option<String>> {
    Ok(source_marker(row)?.1)
}

fn source_marker(row: &Value) -> Reply<(Value, Option<String>)> {
    let path = Path::new(field(row, "path")?);
    let parent = path.parent().ok_or(BAD)?;
    let Some(id) = parent.file_name().and_then(|n| n.to_str()).filter(|n| {
        n.len() == 71 && n.starts_with("mirror-") && n[7..].bytes().all(|c| c.is_ascii_hexdigit())
    }) else {
        return Ok((row.clone(), None));
    };
    let root = Root::resolve(path)?;
    check(&root, row)?;
    let file = parent.join("source.json");
    let meta = file.symlink_metadata().map_err(|_| STALE)?;
    if !meta.is_file() || meta.is_symlink() || meta.len() > 65536 {
        return Err(STALE);
    }
    let marker: Value =
        serde_json::from_slice(&fs::read(file).map_err(|_| IO)?).map_err(|_| STALE)?;
    let mut original = marker["source"].clone();
    if marker["device"] != row["device"]
        || marker["inode"] != row["inode"]
        || original["name"] != row["name"]
        || key(&original)? != id
    {
        return Err(STALE);
    }
    original["branch"] = row["branch"].clone();
    original["commit"] = row["commit"].clone();
    let origin = marker["origin"].as_str().and_then(super::import::safe_origin).map(str::to_owned);
    Ok((original, origin))
}

fn git(path: &Path) -> Reply<Command> {
    let mut cmd = fetch::command(path)?;
    cmd.env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0");
    Ok(cmd)
}

fn verify_commit(root: &Root, commit: &str) -> Reply<()> {
    let ok = git(&root.path)?
        .args(["cat-file", "-e", &format!("{commit}^{{commit}}")])
        .status()
        .map_err(|_| IO)?
        .success();
    if !ok {
        return Err(STALE);
    }
    Ok(())
}

pub(super) fn restore(row: &Value) -> Reply<(Root, Value)> {
    if source(row)? == *row {
        return Err(STALE);
    }
    let root = Root::resolve(Path::new(field(row, "path")?))?;
    check(&root, row)?;
    let offered = refs::inspect(&root.path).map_err(|_| BAD)?;
    if super::pinned(&root, &offered, row)? != *row {
        return Err(STALE);
    }
    verify_commit(&root, field(row, "commit")?)?;
    check(&root, row)?;
    Ok((root, offered))
}

fn read_origin(path: &Path) -> Option<String> {
    let metadata = path.join(".git/config").symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 1024 * 1024 {
        return None;
    }
    let output = git(path).ok()?
        .args(["config", "--file", ".git/config", "--no-includes", "--null",
            "--get-all", "remote.origin.url"])
        .stdout(std::process::Stdio::piped())
        .output().ok()?;
    if !output.status.success() {
        return None;
    }
    let url = std::str::from_utf8(&output.stdout).ok()?.strip_suffix('\0')?;
    super::import::safe_origin(url).map(str::to_owned)
}

fn populate(target: &Root, input: &Value, row: &Value) -> Reply<()> {
    let commit = field(row, "commit")?;
    let branch = field(row, "branch")?;
    let head = format!("refs/heads/{branch}");
    if !git(&target.path)?
        .args(["check-ref-format", &head])
        .status()
        .map_err(|_| IO)?
        .success()
    {
        return Err(BAD);
    }
    if verify_commit(target, commit).is_err() {
        let origin = Root::resolve(Path::new(field(input, "path")?))?;
        check(&origin, input)?;
        refs::inspect(&origin.path).map_err(|_| BAD)?;
        // A file transport (never a local clone) negotiates a real pack and
        // does not copy the source config, hooks, hardlinks, or alternates.
        let url = tauri::Url::from_file_path(&origin.path).map_err(|_| BAD)?;
        let upstream = read_origin(&origin.path);
        let keep = format!("{commit}:refs/triai/pins/{commit}");
        let ok = git(&target.path)?
            .args([
                "fetch",
                "--atomic",
                "--quiet",
                "--no-tags",
                "--no-write-fetch-head",
                "--no-recurse-submodules",
                "--no-auto-maintenance",
                "--update-shallow",
                "--update-head-ok",
                "--",
                url.as_str(),
                "+refs/heads/*:refs/heads/*",
                &keep,
            ])
            .status()
            .map_err(|_| IO)?
            .success();
        check(&origin, input)?;
        if !ok {
            return Err(STALE);
        }
        verify_commit(target, commit)?;
        if let Some(url) = upstream {
            fetch::save_origin(&target.path, &url)?;
        }
    }
    for reference in [format!("refs/triai/pins/{commit}"), head] {
        if !git(&target.path)?
            .args(["update-ref", "--no-deref", &reference, commit])
            .status()
            .map_err(|_| IO)?
            .success()
        {
            return Err(IO);
        }
    }
    Ok(())
}

pub(super) fn ensure(base: &Path, row: &Value) -> Reply<(Root, Value)> {
    let name = field(row, "name")?;
    let commit = field(row, "commit")?;
    if name.contains(['/', '\\', ':'])
        || matches!(name, "." | ".." | ".git" | "source.json")
        || !matches!(commit.len(), 40 | 64)
        || !commit.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return Err(BAD);
    }
    let original = source(row)?;
    if original != *row {
        return restore(row);
    }
    let src = Path::new(field(&original, "path")?);
    let base = Root::resolve(base)?;
    if base.path.starts_with(src) {
        return Err("STORE_INSIDE_REPOSITORY");
    }
    let parent = base.path.join(key(&original)?);
    let dest = parent.join(name);
    if parent.try_exists().map_err(|_| IO)? {
        let root = Root::resolve(&dest)?;
        let mut identity = row.clone();
        identity["device"] = json!(root.identity.0.to_string());
        identity["inode"] = json!(root.identity.1.to_string());
        identity["path"] = json!(root.path);
        if source(&identity)? != original {
            return Err(STALE);
        }
        let offered = refs::inspect(&root.path).map_err(|_| BAD)?;
        if offered["branches"].as_array().is_some_and(|branches| {
            branches
                .iter()
                .any(|b| b["name"] == row["branch"] && b["commit"] == row["commit"])
        }) {
            verify_commit(&root, commit)?;
            check(&root, &identity)?;
            return Ok((root, offered));
        }
        populate(&root, &original, row)?;
        check(&root, &identity)?;
    } else {
        let tmp = tempfile::Builder::new()
            .prefix(".import-")
            .tempdir_in(&base.path)
            .map_err(|_| IO)?;
        let path = tmp.path().join(name);
        fs::create_dir(&path).map_err(|_| IO)?;
        let root = Root::resolve(&path)?;
        let format = if commit.len() == 64 {
            "--object-format=sha256"
        } else {
            "--object-format=sha1"
        };
        if !git(&path)?
            .args([
                "init",
                "--quiet",
                "--template=",
                "--initial-branch=main",
                format,
            ])
            .status()
            .map_err(|_| IO)?
            .success()
        {
            return Err(IO);
        }
        populate(&root, &original, row)?;
        // Pin the approved network identity outside Git config. A later edit
        // to remote.origin.url must not redirect an automatic update.
        let marker = json!({
            "source": original,
            "device": root.identity.0.to_string(),
            "inode": root.identity.1.to_string(),
            "origin": read_origin(&root.path),
        });
        fs::write(
            tmp.path().join("source.json"),
            serde_json::to_vec(&marker).map_err(|_| IO)?,
        )
        .map_err(|_| IO)?;
        drop(root);
        if Root::resolve(&base.path)? != base {
            return Err(STALE);
        }
        fs::rename(tmp.path(), &parent).map_err(|_| IO)?;
    }
    let root = Root::resolve(&dest)?;
    let offered = refs::inspect(&dest).map_err(|_| BAD)?;
    super::pinned(&root, &offered, row)?;
    Ok((root, offered))
}
