// A running reader owns an immutable root. Publish a successor privately;
// it becomes discoverable on a subsequent launch, never by replacing its store.
use super::*;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

pub(super) struct Active {
    pub(super) base: PathBuf,
    pub(super) data: PathBuf,
    pub(super) selection: PathBuf,
}
static ACTIVE: OnceLock<Active> = OnceLock::new();
pub(super) fn active() -> Option<&'static Active> {
    ACTIVE.get()
}

// A successor rebuilds, appends rows or removes exactly one without changing
// the identity, order or branch pin of any surviving repository.
fn transition(old: &[Value], new: &[Value]) -> Reply<bool> {
    if !new.is_empty() && new == old {
        return Ok(true);
    }
    if !old.is_empty() && old.len()==new.len() && old.iter().zip(new).all(|(a,b)| {
        let mut row=a.clone();
        let Some(fields)=row.as_object_mut() else{return false};
        fields.remove("includeDirs");
        if let Some(dirs)=b.get("includeDirs") {
            if allowed_dirs(dirs).is_err(){return false}
            fields.insert("includeDirs".into(),dirs.clone());
        }
        &row==b
    }) { return Ok(true); }
    if new.len() > old.len() && new.starts_with(old) {
        return Ok(false);
    }
    if !new.is_empty() && old.len() == new.len() + 1 {
        let at = old
            .iter()
            .zip(new)
            .position(|(a, b)| a != b)
            .unwrap_or(new.len());
        if old[at + 1..] == new[at..] {
            return Ok(true);
        }
    }
    Err("STALE")
}

fn destination(base: &Path, parent: &Path, parent_bound: bool, profile: &Value) -> Reply<PathBuf> {
    // Pure append chains retain their original buckets. After removal or rebuild,
    // salt every later bucket with its parent so an identical set can recur
    // without relinking an ancestor. A short name fits Unix-domain sockets.
    let parent = if parent == base {
        "root"
    } else {
        parent.file_name().and_then(|s| s.to_str()).ok_or("STALE")?
    };
    let mut hash = Sha256::new();
    let prefix = if parent_bound || parent.starts_with('d') {
        hash.update(parent.as_bytes());
        hash.update([0u8]);
        'd'
    } else {
        'c'
    };
    hash.update(serde_json::to_vec(profile).map_err(|_| "BAD_PROFILE")?);
    let key = format!("{:x}", hash.finalize());
    let data = base.join(format!("{prefix}{}", &key[..8]));
    #[cfg(unix)]
    {
        let run = data.join("initial/knowledge/.triai-ipc");
        let name = if cfg!(target_os = "macos") {
            "s"
        } else {
            "local.sock"
        };
        std::os::unix::net::SocketAddr::from_pathname(run.join(name)).map_err(|_| "STORE_PATH")?;
    }
    Ok(data)
}

fn rows(profile: &Value) -> Reply<&Vec<Value>> {
    profile["repositories"].as_array().ok_or("BAD_PROFILE")
}

fn discover(base: PathBuf, config: PathBuf) -> Reply<Active> {
    let mut data = base.clone();
    let mut selection = config.join("selection");
    let mut seen = HashSet::from([base.clone()]);
    while let Some(next) = record::load(&data.join("next"))? {
        let before = record::load(&selection)?.ok_or("STALE")?;
        let parent_bound = transition(rows(&before)?, rows(&next)?)?;
        data = destination(&base, &data, parent_bound, &next)?;
        if !seen.insert(data.clone()) {
            return Err("STALE");
        }
        selection = data.join("selection");
        if record::load(&selection)?.as_ref() != Some(&next) || unpublished(&data) != Err("STALE") {
            return Err("STALE");
        }
    }
    Ok(Active {
        base,
        data,
        selection,
    })
}

pub(crate) fn install_roots(resources: PathBuf, data: PathBuf, config: Option<PathBuf>) {
    // A malformed or locked link must never turn a published chain into a
    // fresh setup. No native roots means startup reports an installation error.
    let Some(config) = config else { return };
    let Ok(current) = discover(data, config) else {
        return;
    };
    let root = current.data.clone();
    if ACTIVE.set(current).is_ok() {
        bootstrap::install_roots(resources, root)
    }
}

fn verified(active: &Active, original: &Value) -> Reply<()> {
    if record::load(&active.selection)?.as_ref() != Some(original)
        || !bootstrap::open_enabled(original)
    {
        return Err("STALE");
    }
    Ok(())
}

fn check_new(original: &Value, items: &[(Root, Value)]) -> Reply<()> {
    let mut paths = HashSet::new();
    let mut ids = HashSet::new();
    let mut add = |path: &Path, dev: String, ino: String| {
        if !paths.insert(path.to_owned()) || !ids.insert((dev, ino)) {
            return Err("DUPLICATE");
        }
        Ok(())
    };
    for row in rows(original)? {
        add(
            Path::new(row["path"].as_str().ok_or("STALE")?),
            row["device"].as_str().ok_or("STALE")?.into(),
            row["inode"].as_str().ok_or("STALE")?.into(),
        )?;
    }
    for (root, _) in items {
        add(
            &root.path,
            root.identity.0.to_string(),
            root.identity.1.to_string(),
        )?;
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq)]
enum Change {
    Append,
    Remove(usize),
    Scope(usize,Vec<String>),
    Rebuild,
}

fn build(
    pending: Pending,
    reader: Arc<Bridge>,
    old: Value,
    active: &Active,
    change: Change,
) -> Reply<Value> {
    let live = || pending.current().is_ok() && reader.grant().is_some();
    verified(active, &old)?;
    vacant(&active.data.join("next"))?;
    let mut merged = old.clone();
    let new_paths = if change == Change::Rebuild {
        Vec::new()
    } else if let Change::Scope(index,ref dirs) = change {
        let row=merged["repositories"].get_mut(index).and_then(Value::as_object_mut).ok_or("STALE")?;
        if dirs.is_empty(){row.remove("includeDirs");}else{row.insert("includeDirs".into(),json!(dirs));}
        Vec::new()
    } else if let Change::Remove(index) = change {
        let rows = merged["repositories"].as_array_mut().ok_or("BAD_PROFILE")?;
        if rows.len() <= 1 || index >= rows.len() {
            return Err("STALE");
        }
        rows.remove(index);
        Vec::new()
    } else {
        let draft = pending
            .current()?
            .expected
            .as_ref()
            .ok_or("STALE")?
            .profile
            .clone();
        let paths = pending.confirmed_roots(&draft)?;
        merged["repositories"]
            .as_array_mut()
            .ok_or("BAD_PROFILE")?
            .extend(rows(&draft)?.iter().cloned());
        paths
    };
    let parent_bound = transition(rows(&old)?, rows(&merged)?)?;
    // Only after native consent. Preserve the exact old identities and commits,
    // including row order. Keep directory grants alive through publication.
    let mut grants = Vec::new();
    let mut paths = Vec::new();
    for (index, row) in rows(&old)?.iter().enumerate() {
        if change == Change::Remove(index) {
            continue;
        }
        if !live() {
            return Err("STALE");
        }
        let root =
            Root::resolve(Path::new(row["path"].as_str().ok_or("STALE")?)).map_err(|_| "STALE")?;
        if row["device"] != root.identity.0.to_string()
            || row["inode"] != root.identity.1.to_string()
        {
            return Err("STALE");
        }
        let offered = refs::inspect(&root.path).map_err(|_| "STALE")?;
        if pinned(&root, &offered, row)? != *row {
            return Err("STALE");
        }
        paths.push(root.path.clone());
        grants.push(root);
    }
    paths.extend(new_paths);
    check_payload(&merged)?;
    let data = destination(&active.base, &active.data, parent_bound, &merged)?;
    vacant(&data.join("next"))?;
    let selection = data.join("selection");
    if unpublished(&data).is_err() {
        return Err("STORE_EXISTS");
    }
    match record::load(&selection)? {
        Some(existing) if existing != merged => return Err("STORE_EXISTS"),
        Some(_) => {}
        None => record::create_checked(&selection, &merged, || {
            if live() { Ok(()) } else { Err("STALE") }
        })?,
    }
    let receipt = bootstrap::extend(&data, &merged, &paths, live).map_err(bootstrap::safe_error)?;
    let reply = build_receipt(receipt)?;
    verified(active, &old)?;
    if record::load(&selection)?.as_ref() != Some(&merged) {
        return Err("STALE");
    }
    // Serialize with reload/close. The only visible change is a private
    // no-replace publication of the exact successor profile.
    let mut state = pending.current()?;
    record::create_checked(&active.data.join("next"), &merged, || {
        if reader.grant().is_none() || record::load(&active.selection)?.as_ref() != Some(&old) {
            return Err("STALE");
        }
        Ok(())
    })?;
    state.expected = None;
    state.clear_roots();
    Ok(reply)
}

pub(super) async fn invoke(
    webview: tauri::Webview,
    bridge: Arc<Bridge>,
    session: Arc<Session>,
    op: String,
    params: Value,
) -> Reply<Value> {
    let active = active().ok_or("FORBIDDEN")?;
    let workspace = crate::boundary::authorize(&webview, &bridge)?;
    let (old, draft) = {
        let state = session.0.lock().map_err(|_| "UNAVAILABLE")?;
        if !state.reader_ready || !installed_host() {
            return Err("FORBIDDEN");
        }
        state.extension.clone().ok_or("FORBIDDEN")?
    };
    // A two-repository API slot has different semantics. Never convert it
    // to a syntax-only workspace or take over an explicit host's grant.
    if bootstrap::workspace(&old, None)? != workspace {
        return Err("FORBIDDEN");
    }
    if op == "published" {
        no_args(&InvokeBody::Json(params))?;
        return summary(&old);
    }
    if op == "contains" {
        let fields = params.as_object().filter(|m| m.len() == 3).ok_or("BAD_FRAME")?;
        let target = import::Pin::decode(fields)?;
        let url = params["url"].as_str().and_then(import::safe_origin).ok_or("BAD_FRAME")?.to_owned();
        let grant = bridge.grant().ok_or("FORBIDDEN")?;
        let found = tauri::async_runtime::spawn_blocking(move || {
            verified(active, &old)?;
            for row in rows(&old)? {
                if row["branch"] == target.branch && row["commit"] == target.commit
                    && mirror::origin(row)?.as_deref() == Some(url.as_str())
                {
                    return Ok::<_, &'static str>(true);
                }
            }
            Ok(false)
        }).await.map_err(|_| "UNAVAILABLE")??;
        trusted_document(&webview)?;
        crate::boundary::authorize(&webview, &bridge)?;
        if bridge.grant() != Some(grant) { return Err("STALE"); }
        return Ok(Value::Bool(found));
    }
    if op == "remove" || op == "rebuild" || op == "scope" {
        let (workspace, generation) = bridge.grant().ok_or("FORBIDDEN")?;
        let entries = rows(&old)?;
        let (change, title, detail) = if op == "rebuild" {
            if params != json!({"workspace":workspace,"generation":generation})
                || entries.is_empty()
            {
                return Err("STALE");
            }
            (
                Change::Rebuild,
                "全量重建索引？",
                format!(
                    "重新读取 {} 个仓库已选定的提交。保留原索引，重启后生效。",
                    entries.len()
                ),
            )
        } else if op == "scope" {
            let index=params["index"].as_u64().and_then(|n|usize::try_from(n).ok()).ok_or("BAD_FRAME")?;
            let row=entries.get(index).ok_or("STALE")?;
            let dirs=allowed_dirs(&params["includeDirs"])?;
            if params!=json!({"workspace":workspace,"generation":generation,"index":index,"row":selected_summary(row),"includeDirs":dirs}) {
                return Err("STALE")
            }
            let text=if dirs.is_empty(){"全部目录".to_owned()}else{dirs.join("、")};
            (Change::Scope(index,dirs),"更改索引范围？", format!("{} · {}\n{}\n保留原索引，重新构建后重启生效。",row["name"].as_str().ok_or("STALE")?,row["branch"].as_str().ok_or("STALE")?,text))
        } else {
            let index = params["index"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("BAD_FRAME")?;
            if entries.len() < 2 {
                return Err("LAST_REPOSITORY");
            }
            let entry = entries.get(index).ok_or("STALE")?;
            let expected = json!({"index":index,"workspace":workspace,"generation":generation,
            "row":selected_summary(entry)});
            if params != expected {
                return Err("STALE");
            }
            let replacement = if index == 0 {
                format!(
                    "\n新主仓库为 {}。",
                    entries[1]["name"].as_str().ok_or("STALE")?
                )
            } else {
                String::new()
            };
            let detail = format!(
                "{} · {}\n{}\n保留本地文件和原索引。{}\n重新读取其余 {} 个仓库并构建索引，重启后生效。",
                entry["name"].as_str().ok_or("STALE")?,
                entry["branch"].as_str().ok_or("STALE")?,
                entry["path"].as_str().ok_or("STALE")?,
                replacement,
                entries.len() - 1
            );
            (Change::Remove(index), "从工作区移出仓库？", detail)
        };
        let pending = draft.reserve()?;
        {
            let state = pending.current()?;
            if !state.roots.is_empty() || state.expected.is_some() {
                return Err("BUSY");
            }
        }
        if rfd::AsyncMessageDialog::new()
            .set_parent(&webview.window())
            .set_title(title)
            .set_description(detail)
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            .await
            != rfd::MessageDialogResult::Yes
        {
            return Err("CANCELLED");
        }
        trusted_document(&webview)?;
        if bridge.grant() != Some((workspace, generation)) {
            return Err("STALE");
        }
        let reader = bridge.clone();
        let reply = tauri::async_runtime::spawn_blocking(move || {
            build(pending, reader, old, active, change)
        })
        .await
        .map_err(|_| "UNAVAILABLE")??;
        trusted_document(&webview)?;
        if bridge.grant() != Some((workspace, generation)) {
            return Err("STALE");
        }
        return Ok(reply);
    }
    let body = InvokeBody::Json(params);
    let pending = draft.reserve()?;
    let result = match op.as_str() {
        "saved" => {
            no_args(&body)?;
            let state = pending.current()?;
            state
                .expected
                .as_ref()
                .map(|r| summary(&r.profile))
                .transpose()?
                .unwrap_or(Value::Null)
        }
        "clear" => {
            no_args(&body)?;
            let mut state = pending.current()?;
            state.clear_roots();
            state.expected = None;
            Value::Bool(true)
        }
        "pick" => {
            if pending.current()?.expected.is_some() {
                return Err("STALE");
            }
            let source = import::Source::decode(&body)?;
            let many = !matches!(&source, import::Source::Local(false));
            let Some(selection) = choose(&webview, source).await? else {
                return Ok(Value::Null);
            };
            crate::boundary::authorize(&webview, &bridge)?;
            tauri::async_runtime::spawn_blocking(move || {
                vacant(&active.data.join("next"))?;
                let (mut items, mut batch) = selection.inspect(&pending)?;
                if many && batch.is_none() {
                    let known: HashSet<_> = rows(&old)?
                        .iter()
                        .filter_map(|r| r["path"].as_str())
                        .map(Path::new)
                        .collect();
                    items.retain(|(root, _)| !known.contains(root.path.as_path()));
                    if items.is_empty() {
                        return Err("DUPLICATE");
                    }
                }
                check_new(&old, &items)?;
                let result = pending.accept_batch(items, many)?;
                if let Some(batch) = &mut batch {
                    batch.keep()
                }
                Ok::<_, &'static str>(result)
            })
            .await
            .map_err(|_| "UNAVAILABLE")??
        }
        "save" => {
            let choices = selections(&body)?;
            tauri::async_runtime::spawn_blocking(move || {
                let picks = pending.current()?.roots.clone();
                if picks.is_empty() || picks.len() != choices.len() {
                    return Err("STALE");
                }
                let (picks,repositories)=pending.materialize(picks,&choices)?;
                check_new(&old,&picks)?;
                // The same origin may have several independently pinned heads.
                // Only reject an exact URL, branch and commit already present.
                let mut targets = HashSet::new();
                for row in &repositories {
                    if let Some(origin) = mirror::origin(row)? {
                        let key = (origin, row["branch"].as_str().ok_or("STALE")?,
                            row["commit"].as_str().ok_or("STALE")?);
                        if !targets.insert(key) { return Err("DUPLICATE"); }
                    }
                }
                if !targets.is_empty() {
                    for row in rows(&old)? {
                        if let Some(origin) = mirror::origin(row)? {
                            let key = (origin, row["branch"].as_str().ok_or("STALE")?,
                                row["commit"].as_str().ok_or("STALE")?);
                            if targets.contains(&key) { return Err("DUPLICATE"); }
                        }
                    }
                }
                let profile = json!({"schema":"triai-selection/1","repositories":repositories});
                check_payload(&profile)?;
                let result = summary(&profile)?;
                let mut state = pending.current()?;
                if state.expected.is_some() {
                    return Err("STALE");
                }
                state.clear_roots();
                state.expected = Some(Receipt { profile, picks });
                Ok::<_, &'static str>(result)
            })
            .await
            .map_err(|_| "UNAVAILABLE")??
        }
        "build" => {
            no_args(&body)?;
            let count = pending
                .current()?
                .expected
                .as_ref()
                .map(|r| r.picks.len())
                .ok_or("STALE")?;
            let detail = format!(
                "保留原有 {} 个仓库，新增 {} 个。允许重新读取原仓库并创建新索引？\n重启后生效。",
                rows(&old)?.len(),
                count
            );
            if rfd::AsyncMessageDialog::new()
                .set_parent(&webview.window())
                .set_title("更新仓库集合")
                .set_description(detail)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                .await
                != rfd::MessageDialogResult::Yes
            {
                return Err("REVOKED");
            }
            crate::boundary::authorize(&webview, &bridge)?;
            let reader = bridge.clone();
            tauri::async_runtime::spawn_blocking(move || {
                build(pending, reader, old, active, Change::Append)
            })
            .await
            .map_err(|_| "UNAVAILABLE")??
        }
        _ => return Err("BAD_FRAME"),
    };
    trusted_document(&webview)?;
    crate::boundary::authorize(&webview, &bridge)?;
    Ok(result)
}
