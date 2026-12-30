//! Location for new managed copies. Published profiles retain their own paths.
use super::{Reply, Root, record, trusted_document};
use serde_json::{Value, json};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

static APP_DATA: OnceLock<PathBuf> = OnceLock::new();
const IO: &str = "STORAGE_UNAVAILABLE";
const LEAF: &str = "triAI Repositories";

pub fn init(app_data: &Path) {
    if app_data.is_absolute() {
        let _ = APP_DATA.set(app_data.to_owned());
    }
}

fn app_data() -> Reply<&'static Path> {
    APP_DATA.get().map(PathBuf::as_path).ok_or(IO)
}

fn preference(change: Option<Option<&Path>>) -> Reply<Option<PathBuf>> {
    let dir = app_data()?.join("storage-preferences");
    record::with_imports(&dir, || {
        let file = dir.join("repositories.json");
        if let Some(parent) = change {
            let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| IO)?;
            let bytes = serde_json::to_vec(&parent).map_err(|_| IO)?;
            temp.write_all(&bytes).map_err(|_| IO)?;
            temp.as_file().sync_all().map_err(|_| IO)?;
            temp.persist(&file).map_err(|_| IO)?;
            return Ok(parent.map(Path::to_owned));
        }
        match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Ok(meta) if meta.is_file() && meta.len() <= 32768 => {
                serde_json::from_slice(&fs::read(&file).map_err(|_| IO)?).map_err(|_| IO)
            }
            _ => Err(IO),
        }
    })
}

fn location(parent: Option<&Path>) -> Reply<PathBuf> {
    if let Some(parent) = parent {
        if !parent.is_absolute() { return Err(IO); }
        Ok(parent.join(LEAF))
    } else {
        Ok(app_data()?.join("repositories"))
    }
}

fn prepare(parent: Option<&Path>) -> Reply<PathBuf> {
    let path = location(parent)?;
    // Never recreate the mount point of a disconnected external disk.
    let selected = parent.map(Root::resolve).transpose().map_err(|_| IO)?;
    if let Some(root) = &selected {
        if root.path.ancestors().any(|p| p.join(".git").try_exists().unwrap_or(true)) {
            return Err("INSIDE_REPOSITORY");
        }
    }
    record::with_imports(&path, || {
        if let Some(root) = &selected {
            if Root::resolve(&root.path)? != *root { return Err(IO); }
        }
        if path.join(".git").try_exists().unwrap_or(true) { return Err("INSIDE_REPOSITORY"); }
        Ok(path.clone())
    })
}

pub(super) fn base() -> Reply<PathBuf> {
    prepare(preference(None)?.as_deref())
}

#[tauri::command]
pub async fn triai_storage(webview: tauri::Webview, op: String) -> Reply<Value> {
    trusted_document(&webview)?;
    let change = match op.as_str() {
        "status" => None,
        "reset" => Some(None),
        "choose" => rfd::AsyncFileDialog::new()
            .set_title("选择仓库副本存放位置")
            .set_parent(&webview.window())
            .pick_folder()
            .await
            .map(|folder| {
                let mut parent = folder.path().to_owned();
                if parent.file_name().is_some_and(|name| name == LEAF) { parent.pop(); }
                Some(parent)
            }),
        _ => return Err("BAD_FRAME"),
    };
    trusted_document(&webview)?;
    tauri::async_runtime::spawn_blocking(move || {
        let parent = if let Some(next) = change {
            prepare(next.as_deref())?;
            preference(Some(next.as_deref()))?
        } else {
            preference(None)?
        };
        let path = location(parent.as_deref())?;
        Ok(json!({"path": path.to_str().ok_or(IO)?, "custom": parent.is_some()}))
    })
    .await
    .map_err(|_| IO)?
}
