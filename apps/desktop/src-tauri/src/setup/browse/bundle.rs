//! Export exactly one approved publication, without copying the live store,
//! private selection, repository paths, locks, or credentials into the backup.
use super::{Bridge, Reply, Session, Value};
use std::sync::Arc;

#[tauri::command]
pub async fn triai_bundle(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: Value,
    pins: Value,
    links: Value,
) -> Reply<String> {
    super::trusted_document(&webview)?;
    #[cfg(installed_bootstrap)]
    {
        installed::export(
            webview,
            session.inner().clone(),
            bridge.inner().clone(),
            repositories,
            pins,
            links,
        )
        .await
    }
    #[cfg(not(installed_bootstrap))]
    {
        let _ = (session, bridge, repositories, pins, links);
        Err("NOT_PUBLISHED")
    }
}

#[cfg(installed_bootstrap)]
mod installed {
    use super::super::{authorized_profile, boundary, trusted_document, usages::projected};
    use super::*;
    use crate::setup::{active_data, check_payload, directory, import::safe_origin, record};
    use flate2::{Compression, write::GzEncoder};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::{
        io::{Read, Write},
        path::Path,
    };
    use tauri::Manager;

    // All entry names are constants or the checked hex digest. Never take
    // archive paths, sizes, owner metadata or executable bits from the UI.
    fn member(
        out: &mut impl Write,
        name: &str,
        size: u64,
        mut src: impl Read,
        sums: &mut String,
    ) -> Reply<String> {
        if name.len() > 100 || name.starts_with('/') || name.contains("..") {
            return Err("BAD_PATH");
        }
        let mut header = [0_u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000600\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        if size < (1u64 << 33) {
            header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        } else {
            // GNU/base-256 size extension for objects beyond the ustar octal range.
            header[124] = 0x80;
            header[128..136].copy_from_slice(&size.to_be_bytes());
        }
        header[136..148].copy_from_slice(b"00000000000\0");
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.write_all(&header).map_err(|_| "WRITE")?;
        let mut hash = Sha256::new();
        let mut left = size;
        let mut buffer = [0_u8; 65536];
        while left > 0 {
            let n = left.min(buffer.len() as u64) as usize;
            src.read_exact(&mut buffer[..n]).map_err(|_| "STALE")?;
            hash.update(&buffer[..n]);
            out.write_all(&buffer[..n]).map_err(|_| "WRITE")?;
            left -= n as u64;
        }
        if src.read(&mut buffer[..1]).map_err(|_| "STALE")? != 0 {
            return Err("STALE");
        }
        out.write_all(&[0; 512][..((512 - size % 512) % 512) as usize])
            .map_err(|_| "WRITE")?;
        let digest = format!("{:x}", hash.finalize());
        sums.push_str(&format!("{digest}  {name}\n"));
        Ok(digest)
    }

    fn only(object: &Value, keys: &[&str]) -> bool {
        object
            .as_object()
            .is_some_and(|obj| obj.keys().all(|key| keys.contains(&key.as_str())))
    }

    fn manifest(profile: &Value, repositories: &Value, links: &Value) -> Reply<(Value, Value)> {
        let authorized = profile["repositories"].as_array().ok_or("STALE")?;
        let requested = repositories.as_array().ok_or("BAD_FRAME")?;
        if authorized.is_empty() || requested.len() != authorized.len() {
            return Err("STALE");
        }
        let mut safe = Vec::new();
        let mut incomplete = 0usize;
        let mut pins = Vec::new();
        for (row, request) in authorized.iter().zip(requested) {
            let name = row["name"].as_str().ok_or("STALE")?;
            let branch = row["branch"].as_str().ok_or("STALE")?;
            if request["name"] != name || request["branches"][0] != branch {
                return Err("STALE");
            }
            let url = request["url"].as_str().and_then(safe_origin);
            // Extra tracked branches are portable metadata, not part of the published snapshot.
            let branches = request["branches"].as_array().ok_or("BAD_FRAME")?;
            for other in branches.iter().skip(1) {
                use triai_core::workspace::{Mount, Selection};
                let branch = other.as_str().ok_or("BAD_FRAME")?;
                Mount {
                    repository: "bundle".into(),
                    selection: Selection::Branch(branch.into()),
                }
                .validate()
                .map_err(|_| "BAD_FRAME")?;
                incomplete += 1;
            }
            // Export the scope of this immutable snapshot, never a draft supplied by the renderer.
            let mut repo = json!({"name":name,"url":url,"branches":branches});
            if let Some(dirs)=row.get("includeDirs") {
                repo["includeDirs"] = dirs.clone();
            }
            safe.push(repo);
            pins.push(
                json!({"name":name,"url":url,"branch":branch,"commit":row["commit"],
                "knowledge":"knowledge","navigation":null}),
            );
        }
        for link in links.as_array().ok_or("BAD_FRAME")? {
            if !only(
                link,
                &[
                    "from",
                    "to",
                    "origin",
                    "kind",
                    "provider",
                    "created",
                    "selections",
                ],
            ) || !matches!(link["kind"].as_str(), Some("引用" | "关联"))
                || !matches!(link["origin"].as_str(), Some("manual" | "agent"))
                || !(link["provider"].is_null()
                    || matches!(
                        link["provider"].as_str(),
                        Some("codex" | "claude" | "builtin")
                    ))
                || !link["created"].is_u64()
            {
                return Err("BAD_FRAME");
            }
            if !link["selections"].is_null() {
                for selection in link["selections"].as_array().ok_or("BAD_FRAME")? {
                    if !only(selection, &["from", "to"])
                        || !selection["from"].is_u64()
                        || !selection["to"].is_u64()
                    {
                        return Err("BAD_FRAME");
                    }
                }
            }
            for span in [&link["from"], &link["to"]] {
                let start = span["start"].as_u64().ok_or("BAD_FRAME")?;
                if !only(
                    span,
                    &[
                        "repo",
                        "commit",
                        "path",
                        "start",
                        "end",
                        "digest",
                        "excerptDigest",
                    ],
                ) || start == 0
                    || span["end"].as_u64().ok_or("BAD_FRAME")? < start
                    || ["digest", "excerptDigest"].iter().any(|&key| {
                        !span[key].as_str().is_some_and(|s| {
                            s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                    })
                {
                    return Err("BAD_FRAME");
                }
                let path = span["path"].as_str().ok_or("BAD_FRAME")?;
                if path.contains(['\\', ':'])
                    || path.split('/').any(|p| matches!(p, "" | "." | ".."))
                    || path.chars().any(char::is_control)
                    || !authorized
                        .iter()
                        .any(|r| r["name"] == span["repo"] && r["commit"] == span["commit"])
                {
                    return Err("STALE");
                }
            }
        }
        Ok((
            json!({"format":"triAI.repositories","version":1,"repositories":safe}),
            json!({"format":"triAI.bundle","version":1,"pins":pins,"incomplete":incomplete}),
        ))
    }

    fn stage(
        data: &Path,
        profile: &Value,
        grant: Option<&str>,
        parent: &Path,
        repositories: Value,
        links: Value,
    ) -> Reply<(tempfile::NamedTempFile, Vec<u8>)> {
        let (catalog, descriptor) = manifest(profile, &repositories, &links)?;
        let snapshot =
            projected::published::snapshot(data, profile, grant).ok_or("NOT_PUBLISHED")?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| "WRITE")?;
        let mut stream = GzEncoder::new(tmp.as_file_mut(), Compression::fast());
        let mut sums = String::new();
        for (name, json) in [
            ("bundle.json", descriptor),
            ("repositories.json", catalog),
            ("links.json", links),
        ] {
            let bytes = serde_json::to_vec(&json).map_err(|_| "BAD_FRAME")?;
            member(
                &mut stream,
                name,
                bytes.len() as u64,
                bytes.as_slice(),
                &mut sums,
            )?;
        }
        for (name, bytes) in [
            ("knowledge/policy.json", snapshot.policy.as_slice()),
            ("knowledge/workspace", snapshot.workspace.as_bytes()),
        ] {
            member(&mut stream, name, bytes.len() as u64, bytes, &mut sums)?;
        }
        let size = snapshot.object.metadata().map_err(|_| "STALE")?.len();
        let path = format!("knowledge/objects/{}", snapshot.digest);
        if member(&mut stream, &path, size, snapshot.object, &mut sums)? != snapshot.digest {
            return Err("STALE");
        }
        member(
            &mut stream,
            "checksums.sha256",
            sums.len() as u64,
            sums.as_bytes(),
            &mut String::new(),
        )?;
        stream.write_all(&[0; 1024]).map_err(|_| "WRITE")?;
        stream
            .finish()
            .and_then(|file| file.sync_all())
            .map_err(|_| "WRITE")?;
        Ok((tmp, snapshot.binding))
    }

    pub(super) async fn export(
        webview: tauri::Webview,
        session: Arc<Session>,
        bridge: Arc<Bridge>,
        repositories: Value,
        pins: Value,
        links: Value,
    ) -> Reply<String> {
        check_payload(&repositories)?;
        check_payload(&pins)?;
        check_payload(&links)?;
        let initial = bridge.grant();
        if initial.is_some() {
            boundary::authorize(&webview, &bridge)?;
        }
        let (profile, document) = {
            let state = session.0.lock().map_err(|_| "UNAVAILABLE")?;
            if state.pending || !state.published_only && !state.reader_ready {
                return Err("NOT_PUBLISHED");
            }
            if state.reader_ready && initial.is_none() {
                return Err("FORBIDDEN");
            }
            (authorized_profile(&state)?.clone(), state.document.clone())
        };
        let selected = profile["repositories"].as_array().ok_or("STALE")?;
        let pins = pins.as_array().ok_or("BAD_FRAME")?;
        if selected.len() != pins.len()
            || selected.iter().zip(pins).any(|(row, pin)| {
                ["name", "commit", "branch"]
                    .iter()
                    .any(|&key| row[key] != pin[key])
            })
        {
            return Err("STALE");
        }
        let dir = directory(&webview)?;
        let base = webview
            .app_handle()
            .path()
            .app_data_dir()
            .map_err(|_| "UNAVAILABLE")?;
        let data = active_data(base.clone());
        let downloads = webview
            .app_handle()
            .path()
            .download_dir()
            .map_err(|_| "BAD_PATH")?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "UNAVAILABLE")?;
        let path = downloads.join(format!("triAI-{}.tar.gz", now.as_millis()));
        let destination = path.to_str().ok_or("BAD_PATH")?.to_owned();
        let grant = initial.map(|(w, _)| w.to_owned());
        let expected = profile.clone();
        let root = data.clone();
        let (tmp, binding) = tauri::async_runtime::spawn_blocking(move || {
            if record::load(&dir)?.as_ref() != Some(&expected) {
                return Err("STALE");
            }
            let output = stage(
                &root,
                &expected,
                grant.as_deref(),
                &downloads,
                repositories,
                links,
            )?;
            if record::load(&dir)?.as_ref() != Some(&expected) {
                return Err("STALE");
            }
            Ok(output)
        })
        .await
        .map_err(|_| "WRITE")??;
        trusted_document(&webview)?;
        if initial != bridge.grant()
            || data != active_data(base)
            || projected::binding(&data).as_ref() != Some(&binding)
        {
            return Err("STALE");
        }
        let state = session.0.lock().map_err(|_| "UNAVAILABLE")?;
        let epoch_ok = match (&document, &state.document) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => state.reader_ready && initial.is_some(),
            _ => false,
        };
        if state.pending || !epoch_ok || authorized_profile(&state)? != &profile {
            return Err("STALE");
        }
        tmp.persist_noclobber(path).map_err(|_| "WRITE")?;
        Ok(destination)
    }
}
