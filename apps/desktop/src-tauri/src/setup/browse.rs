// A native selection grants a tree, never an arbitrary filesystem path or Git expression.
pub mod atlas;
pub mod bundle;
pub mod usages;
use super::{Reply, Root, Session, import, refs, trusted_document};
use crate::{boundary, repositories::Repositories, service::Bridge};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, process::Stdio, sync::Arc};

#[derive(Clone, PartialEq, Eq)]
struct Managed {
    workspace: String,
    repository: String,
    generation: String,
}

fn managed(
    webview: &tauri::Webview,
    bridge: &Bridge,
    repositories: &Repositories,
    workspace: Option<&str>,
    repository: Option<&str>,
    name: &str,
) -> Reply<Option<Managed>> {
    match (workspace, repository) {
        (None, None) => Ok(None),
        (Some(w), Some(r)) if name == r => {
            let grant = bridge.grant().ok_or("FORBIDDEN")?;
            if boundary::authorize(webview, bridge)? != w
                || grant.0 != w
                || repositories.granted(Some(grant)) != Some(r)
            {
                return Err("FORBIDDEN");
            }
            Ok(Some(Managed {
                workspace: w.to_owned(),
                repository: r.to_owned(),
                generation: grant.1.to_owned(),
            }))
        }
        _ => Err("BAD_FRAME"),
    }
}

// Mirror the canonical syntax identity in setup/bootstrap.rs and the slot
// assignment in bootstrap/selection{,_windows}.rs. The session and the
// on-disk record must agree before this mapping can be used.
fn selection<'a>(profile: &'a Value, scope: &Managed) -> Option<(usize, &'a Value)> {
    let rows = profile["repositories"].as_array()?;
    let mut hash = Sha256::new();
    hash.update(b"triai/installed/1\0");
    let scoped=rows.iter().any(|r| r.get("includeDirs").is_some());
    if scoped { hash.update(b"directory-scope/1\0"); }
    for row in rows {
        if scoped {
            let dirs = serde_json::to_vec(&row["includeDirs"]).ok()?;
            hash.update((dirs.len() as u64).to_be_bytes());
            hash.update(dirs);
        }
        for field in ["path", "device", "inode", "name", "branch", "commit"] {
            let value = row[field].as_str().filter(|s| !s.is_empty())?;
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value.as_bytes());
        }
    }
    if format!("local-{:x}", hash.finalize()) != scope.workspace {
        return None;
    }
    let index = match scope.repository.as_str() {
        "root" => 0,
        "dependency" => 1,
        other => {
            let index = other.strip_prefix("dependency")?.parse::<usize>().ok()?;
            if index < 2 || format!("dependency{index}") != other {
                return None;
            }
            index
        }
    };
    Some((index, rows.get(index)?))
}

#[cfg(any(unix, windows))]
fn same_root(root: &Root, row: &Value) -> bool {
    root.path.to_str() == row["path"].as_str()
        && row["device"] == root.identity.0.to_string()
        && row["inode"] == root.identity.1.to_string()
}
#[cfg(not(any(unix, windows)))]
fn same_root(_: &Root, _: &Value) -> bool {
    false
}

// A reload discards native picker handles. For read-only browsing, accept
// only the private profile verified on publication or retained by the active
// reader, or a save with live native picks. A draft on disk alone is not a grant.
fn authorized_profile(state: &super::State) -> Reply<&Value> {
    #[cfg(installed_bootstrap)]
    if state.reader_ready {
        return state
            .extension
            .as_ref()
            .map(|(profile, _)| profile)
            .ok_or("FORBIDDEN");
    }
    state
        .expected
        .as_ref()
        .filter(|receipt| {
            state.document.is_some() && (state.published_only || !receipt.picks.is_empty())
        })
        .map(|receipt| &receipt.profile)
        .ok_or("FORBIDDEN")
}

fn selected_row<'a>(
    profile: &'a Value,
    scope: Option<&Managed>,
    name: &str,
    commit: &str,
    branch: Option<&str>,
) -> Reply<&'a Value> {
    if let Some(scope) = scope {
        let (_, row) = selection(profile, scope).ok_or("FORBIDDEN")?;
        return (row["commit"] == commit && branch.is_none_or(|b| row["branch"] == b))
            .then_some(row)
            .ok_or("STALE");
    }
    let mut matches = profile["repositories"]
        .as_array()
        .ok_or("STALE")?
        .iter()
        .filter(|row| {
            row["name"] == name
                && row["commit"] == commit
                && branch.is_none_or(|b| row["branch"] == b)
        });
    let row = matches.next().ok_or("STALE")?;
    if matches.next().is_some() {
        return Err("FORBIDDEN");
    }
    Ok(row)
}

// Call only after checking the live grant and the saved selection. Older
// profiles keep the original picker path. Never run history queries against
// that checkout: use the same identity-checked, pinned mirror as the tree.
fn browse_root(row: &Value) -> Reply<Root> {
    resolve_snapshot(row, super::storage::base)
}

fn resolve_snapshot(row: &Value, base: impl FnOnce() -> Reply<std::path::PathBuf>) -> Reply<Root> {
    let name = row["name"].as_str().ok_or("STALE")?;
    let root = if super::mirror::source(row)? != *row {
        let root = Root::resolve(std::path::Path::new(row["path"].as_str().ok_or("STALE")?))?;
        if !same_root(&root, row) {
            return Err("STALE");
        }
        root
    } else {
        super::mirror::ensure(&base()?, row)?.0
    };
    if refs::inspect(&root.path)?["name"] != name {
        return Err("STALE");
    }
    Ok(root)
}

fn directory_scope(row: &Value) -> Reply<Vec<String>> {
    row.get("includeDirs").map_or_else(|| Ok(vec![]), super::allowed_dirs)
}

pub(super) struct Tree {
    selection: Value,
    scope: Option<Managed>,
    root: Root,
    name: String,
    commit: String,
    blobs: BTreeMap<String, String>,
    projection: usages::Projection,
    previews: std::sync::Mutex<std::collections::VecDeque<(String, Vec<u8>)>>,
}

impl Tree {
    // Only immutable Git contents are reusable. Selection, grant and index
    // checks stay on the request path, including when the blob is cached.
    fn preview(&self, oid: &str) -> Reply<Vec<u8>> {
        if Root::resolve(&self.root.path)? != self.root {
            return Err("STALE");
        }
        {
            let mut cache = self.previews.lock().map_err(|_| "UNAVAILABLE")?;
            if let Some(index) = cache.iter().position(|(key, _)| key == oid) {
                let hit = cache.remove(index).ok_or("STALE")?;
                let bytes = hit.1.clone();
                cache.push_back(hit);
                return Ok(bytes);
            }
        }
        let bytes = git(&self.root, &["cat-file", "blob", oid], 8 * 1024 * 1024)?;
        let mut cache = self.previews.lock().map_err(|_| "UNAVAILABLE")?;
        if !cache.iter().any(|(key, _)| key == oid) {
            let mut size = cache.iter().map(|(_, data)| data.len()).sum::<usize>() + bytes.len();
            while cache.len() >= 64 || size > 16 * 1024 * 1024 {
                let Some((_, old)) = cache.pop_front() else { break };
                size -= old.len();
            }
            cache.push_back((oid.to_owned(), bytes.clone()));
        }
        Ok(bytes)
    }
}
fn git(root: &Root, args: &[&str], max: u64) -> Reply<Vec<u8>> {
    if Root::resolve(&root.path)? != *root {
        return Err("STALE");
    }
    let mut child = import::fetch::command(&root.path)?
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "UNAVAILABLE")?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .ok_or("UNAVAILABLE")?
        .take(max + 1)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() as u64 > max {
        let _ = child.kill();
        let _ = child.wait();
        return Err("LIMIT");
    }
    if !child.wait().map_err(|_| "UNAVAILABLE")?.success() || Root::resolve(&root.path)? != *root {
        return Err("STALE");
    }
    Ok(bytes)
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn list(
    selection: Value,
    root: Root,
    name: String,
    commit: String,
    scope: Option<Managed>,
) -> Reply<Tree> {
    // ls-tree accepts tags and tree IDs. Require the exact, full commit first.
    let spec = format!("{commit}^{{commit}}");
    let resolved = git(
        &root,
        &["rev-parse", "--verify", "--end-of-options", &spec],
        128,
    )?;
    if std::str::from_utf8(&resolved)
        .map_err(|_| "STALE")?
        .trim_end()
        != commit
    {
        return Err("STALE");
    }
    let output = git(
        &root,
        &["ls-tree", "-rz", "--full-tree", &commit],
        64 * 1024 * 1024,
    )?;
    let dirs = directory_scope(&selection)?;
    let mut blobs = BTreeMap::new();
    for record in output.split(|&b| b == 0) {
        let Ok(row) = std::str::from_utf8(record) else {
            continue;
        };
        let Some((head, path)) = row.split_once('\t') else {
            continue;
        };
        let Some(id) = head
            .strip_prefix("100644 blob ")
            .or_else(|| head.strip_prefix("100755 blob "))
        else {
            continue;
        };
        if oid(id)
            && !path.chars().any(char::is_control)
            && triai_core::workspace::directories::includes(&dirs, path.as_bytes())
        {
            blobs.insert(path.to_owned(), id.to_owned());
        }
    }
    Ok(Tree {
        selection,
        scope,
        root,
        name,
        commit,
        blobs,
        projection: usages::Projection::default(),
        previews: Default::default(),
    })
}

fn svg_document(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut source = text.trim_start_matches('\u{feff}').trim_start();
    // Match the document element only. Do not parse or expand XML entities.
    loop {
        let end = if source.starts_with("<?xml") {
            "?>"
        } else if source.starts_with("<!--") {
            "-->"
        } else if source.starts_with("<!DOCTYPE svg") {
            ">"
        } else {
            break;
        };
        let Some((_, rest)) = source.split_once(end) else {
            return false;
        };
        source = rest.trim_start();
    }
    source.strip_prefix("<svg").is_some_and(|tail| {
        tail.starts_with([' ', '\n', '\r', '\t', '/', '>'])
            && (tail.trim_end().ends_with("</svg>") || tail.trim_end().ends_with("/>"))
    })
}

// Only verified image signatures go to the image element. Never return SVG
// markup as HTML, or send a mislabeled image to the shell.
fn image_type(path: &str, data: &[u8]) -> Reply<Option<(&'static str, &'static str)>> {
    let suffix = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let image = match suffix.as_str() {
        "png" if data.starts_with(b"\x89PNG\r\n\x1a\n") && data.get(12..16) == Some(b"IHDR") => {
            ("image/png", "png")
        }
        "jpg" | "jpeg" | "jpe" if data.starts_with(b"\xff\xd8\xff") => ("image/jpeg", "jpg"),
        "gif" if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") => ("image/gif", "gif"),
        "webp" if data.starts_with(b"RIFF") && data.get(8..15) == Some(b"WEBPVP8") => {
            ("image/webp", "webp")
        }
        "avif"
            if data.get(4..8) == Some(b"ftyp")
                && data
                    .get(8..12)
                    .is_some_and(|b| b == b"avif" || b == b"avis") =>
        {
            ("image/avif", "avif")
        }
        "bmp" if data.len() >= 26 && data.starts_with(b"BM") => ("image/bmp", "bmp"),
        "ico" if data.len() >= 22 && data.starts_with(b"\0\0\x01\0") && data[4..6] != [0, 0] => {
            ("image/x-icon", "ico")
        }
        "svg" if !data.contains(&0) && svg_document(data) => ("image/svg+xml", "svg"),
        "png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "avif" | "bmp" | "ico" | "svg" => {
            return Err("BINARY");
        }
        _ => return Ok(None),
    };
    Ok(Some(image))
}

#[tauri::command]
pub async fn triai_browse_source(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    workspace: Option<String>,
    repository: Option<String>,
    name: String,
    commit: String,
    branch: Option<String>,
    path: Option<String>,
) -> Reply<Value> {
    trusted_document(&webview)?;
    if !oid(&commit) || name.is_empty() || name.chars().any(char::is_control) {
        return Err("BAD_FRAME");
    }
    let expected = managed(
        &webview,
        &bridge,
        &repositories,
        workspace.as_deref(),
        repository.as_deref(),
        &name,
    )?;
    let dir = super::directory(&webview)?;
    let grant = bridge.grant();
    if grant.is_some() {
        boundary::authorize(&webview, &bridge)?;
    }
    use tauri::Manager;
    let app_data = webview
        .app_handle()
        .path()
        .app_data_dir()
        .ok()
        .map(crate::setup::active_data);
    let issued = grant.map(|(id, generation)| (id.to_owned(), generation.to_owned()));
    let grant_active = grant.is_some();
    let scope = expected.clone();
    let requested = name.clone();
    let handle = session.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
        let live = state.document.clone();
        if state.reader_ready && !grant_active {
            return Err("FORBIDDEN");
        }
        let published = state.published_only || state.reader_ready && grant_active;
        let profile = authorized_profile(&state)?.clone();
        let tree = state.source.clone();
        drop(state);
        let check_disk = || {
            if super::record::load(&dir)?.as_ref() != Some(&profile) {
                return Err("STALE");
            }
            Ok(())
        };
        check_disk()?;
        let row = selected_row(&profile, scope.as_ref(), &name, &commit, branch.as_deref())?;
        if let Some(path) = path {
            let tree = tree
                .filter(|t| {
                    t.name == name && t.commit == commit && t.scope == scope && &t.selection == row
                })
                .ok_or("STALE")?;
            let oid = tree.blobs.get(&path).ok_or("FORBIDDEN")?;
            let data = tree.preview(oid)?;
            let content = if let Some((mime, _)) = image_type(&path, &data)? {
                let uri = format!("data:{mime};base64,{}", STANDARD.encode(data));
                json!({"path":path,"commit":commit,"body":"","image":uri,"symbols":[]})
            } else {
                if data.contains(&0) {
                    return Err("BINARY");
                }
                let body = String::from_utf8(data).map_err(|_| "BINARY")?;
                let symbols = app_data
                    .as_deref()
                    .filter(|_| published)
                    .map(|data| usages::symbols(data, &profile, &tree, &issued, &path, &body))
                    .unwrap_or_default();
                json!({"path":path,"commit":commit,"body":body,"symbols":symbols})
            };
            check_disk()?;
            let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
            if authorized_profile(&state)? != &profile
                || (published && !(state.published_only || state.reader_ready && grant_active))
                || !state.source.as_ref().is_some_and(|t| Arc::ptr_eq(t, &tree))
            {
                return Err("STALE");
            }
            return Ok(content);
        }
        let root = browse_root(row)?;
        // The branch may have moved since selection. Verify the pinned commit
        // object and list its blobs, never the working tree or current HEAD.
        let tree = list(row.clone(), root, name, commit, scope)?;
        check_disk()?;
        let response = json!({"commit":tree.commit,"files":tree.blobs.keys().collect::<Vec<_>>()});
        let mut state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
        if authorized_profile(&state)? != &profile {
            return Err("STALE");
        }
        match (&live, &state.document) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => (),
            (None, None) => (),
            _ => return Err("STALE"),
        }
        state.source = Some(Arc::new(tree));
        Ok(response)
    })
    .await
    .map_err(|_| "UNAVAILABLE")??;
    trusted_document(&webview)?;
    if bridge.grant() != grant {
        return Err("STALE");
    }
    if managed(
        &webview,
        &bridge,
        &repositories,
        workspace.as_deref(),
        repository.as_deref(),
        &requested,
    )? != expected
    {
        return Err("STALE");
    }
    let mut result = result;
    if expected.is_some() {
        result["workspace"] = json!(workspace);
        result["repository"] = json!(repository);
    }
    Ok(result)
}

#[tauri::command]
pub async fn triai_manifest(webview: tauri::Webview, json: String) -> Reply<bool> {
    trusted_document(&webview)?;
    if json.len() > 16 * 1024 * 1024
        || !matches!(
            serde_json::from_str::<Value>(&json),
            Ok(Value::Object(_) | Value::Array(_))
        )
    {
        return Err("BAD_FRAME");
    }
    let Some(file) = rfd::AsyncFileDialog::new()
        .add_filter("JSON", &["json"])
        .set_file_name("triai-repositories.json")
        .save_file()
        .await
    else {
        return Ok(false);
    };
    trusted_document(&webview)?;
    let path = file.path().to_owned();
    if path.extension().and_then(|e| e.to_str()) != Some("json") {
        return Err("BAD_PATH");
    }
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Write;
        let parent = path.parent().ok_or("BAD_PATH")?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| "WRITE")?;
        tmp.write_all(json.as_bytes())
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|_| "WRITE")?;
        tmp.persist(&path).map_err(|_| "WRITE")?;
        Ok(true)
    })
    .await
    .map_err(|_| "WRITE")?
}

#[cfg(target_os = "linux")]
fn system_open(path: &std::path::Path, mime: &str) -> Reply<()> {
    use gio::prelude::AppInfoExt;
    let app = gio::AppInfo::default_for_type(mime, false).ok_or("UNAVAILABLE")?;
    app.launch(&[gio::File::for_path(path)], None::<&gio::AppLaunchContext>)
        .map_err(|_| "UNAVAILABLE")
}

#[cfg(any(target_os = "macos", windows))]
fn system_open(path: &std::path::Path, _mime: &str) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("/usr/bin/open");
    #[cfg(windows)]
    let mut cmd = std::process::Command::new(r"C:\Windows\explorer.exe");
    let ok = cmd
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "UNAVAILABLE")?;
    if !ok.success() {
        return Err("UNAVAILABLE");
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn system_open(_: &std::path::Path, _: &str) -> Reply<()> {
    Err("UNAVAILABLE")
}

#[tauri::command]
pub async fn triai_open_source_file(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    workspace: Option<String>,
    repository: Option<String>,
    name: String,
    commit: String,
    branch: Option<String>,
    path: String,
) -> Reply<bool> {
    let dir = super::directory(&webview)?.with_file_name("source-previews");
    // Use the identical authorized blob lookup. The webview cannot supply
    // a local path, MIME type, extension, application or file contents.
    let content = triai_browse_source(
        webview,
        session,
        bridge,
        repositories,
        workspace,
        repository,
        name,
        commit.clone(),
        branch,
        Some(path.clone()),
    )
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Write;
        let bytes = if let Some(uri) = content["image"].as_str() {
            let (_, encoded) = uri.split_once(";base64,").ok_or("BINARY")?;
            STANDARD.decode(encoded).map_err(|_| "BINARY")?
        } else {
            content["body"]
                .as_str()
                .ok_or("BINARY")?
                .as_bytes()
                .to_vec()
        };
        // Never let a repository choose an executable file association. In
        // particular handle SVG, Markdown, scripts and web pages as text.
        let (mime, ext) = match image_type(&path, &bytes)? {
            Some((_, "svg")) | None => ("text/plain", "txt"),
            Some(image) => image,
        };
        let temp = super::record::with_imports(&dir, || {
            tempfile::Builder::new()
                .prefix("snapshot-")
                .tempdir_in(&dir)
                .map_err(|_| "WRITE")
        })?;
        let snapshot = temp.path().join(format!("triAI-{}.{}", &commit[..12], ext));
        let mut create = std::fs::OpenOptions::new();
        create.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            create.mode(0o600);
        }
        let mut out = create.open(&snapshot).map_err(|_| "WRITE")?;
        out.write_all(&bytes)
            .and_then(|_| out.sync_all())
            .map_err(|_| "WRITE")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(std::fs::Permissions::from_mode(0o400))
                .map_err(|_| "WRITE")?;
        }
        drop(out);
        let meta = snapshot.symlink_metadata().map_err(|_| "WRITE")?;
        if !meta.is_file() || meta.is_symlink() {
            return Err("FORBIDDEN");
        }
        system_open(&snapshot, mime)?;
        // Launchers can return before the selected application opens the file.
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(600));
            drop(temp);
        });
        Ok(true)
    })
    .await
    .map_err(|_| "UNAVAILABLE")?
}
