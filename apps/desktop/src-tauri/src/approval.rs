//! Single-use workspace decisions. Only the blocking launcher can create a
//! challenge. The UI cannot supply a store name, workspace or receipt body.
use crate::origin;
use std::{
    sync::{Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow, ipc::Request};

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static KEY: OnceLock<String> = OnceLock::new();
static WAITING: Mutex<Option<Challenge>> = Mutex::new(None);
const TIME_LIMIT: Duration = Duration::from_secs(120);

struct Challenge {
    id: String,
    workspace: String,
    since: Instant,
    answer: mpsc::SyncSender<Option<&'static str>>,
}

fn nonce() -> Option<String> {
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn initializer() -> String {
    if !cfg!(all(
        installed_bootstrap,
        feature = "custom-protocol",
        not(feature = "offline-smoke")
    )) {
        return String::new();
    }
    let Some(key) = nonce() else {
        return String::new();
    };
    if KEY.set(key.clone()).is_err() {
        return String::new();
    }
    include_str!("approval.js").replace("__QUERY_DECISION_KEY__", &key)
}

pub(crate) fn attach(window: &WebviewWindow) {
    if KEY.get().is_none() || APP.set(window.app_handle().clone()).is_err() {
        return;
    }
    window.on_window_event(|event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if let Ok(mut pending) = WAITING.lock() {
                pending.take();
            }
        }
    });
}

#[cfg(installed_bootstrap)]
pub(crate) fn choose(workspace: &str) -> Option<&'static str> {
    let window = APP.get()?.get_webview_window(origin::MAIN)?;
    if !origin::allows(window.label(), &window.url().ok()?) {
        return None;
    }
    let id = nonce()?;
    let (answer, response) = mpsc::sync_channel(1);
    {
        let mut pending = WAITING.lock().ok()?;
        if pending.is_some() {
            return None;
        }
        *pending = Some(Challenge {
            id: id.clone(),
            workspace: workspace.to_owned(),
            answer,
            since: Instant::now(),
        });
    }
    let payload = serde_json::json!({"id":id,"workspace":workspace});
    let choice = if window
        .eval(format!("window.triAIApproval?.show({payload})"))
        .is_ok()
    {
        response.recv_timeout(TIME_LIMIT).ok().flatten()
    } else {
        None
    };
    {
        let mut pending = WAITING.lock().ok()?;
        if pending.as_ref().is_some_and(|item| item.id == id) {
            pending.take();
        }
    }
    let _ = window.eval(format!("window.triAIApproval?.hide('{id}')"));
    choice
}

// The initialization closure is the only holder of the window key. It
// accepts real button input, not dispatchEvent or element.click(). Recheck
// window identity, document and the live challenge even for direct IPC.
#[tauri::command]
pub(crate) async fn triai_query_approval(
    webview: tauri::Webview,
    request: Request<'_>,
) -> Result<(), &'static str> {
    let url = webview.url().map_err(|_| "FORBIDDEN")?;
    if !origin::page(&url).allows(true, webview.window().label(), webview.label()) {
        return Err("FORBIDDEN");
    }
    let value = crate::boundary::payload(request.body(), "decision")?;
    value
        .as_object()
        .filter(|map| map.len() == 4)
        .ok_or("BAD_FRAME")?;
    if KEY
        .get()
        .is_none_or(|key| value["key"].as_str() != Some(key.as_str()))
    {
        return Err("FORBIDDEN");
    }
    let mode = match value["mode"].as_str() {
        Some("local") => Some("local"),
        Some("isolated") => Some("isolated"),
        Some("once") => None,
        _ => return Err("BAD_FRAME"),
    };
    if mode.is_some() && !webview.window().is_focused().unwrap_or(false) {
        return Err("FORBIDDEN");
    }
    let mut pending = WAITING.lock().map_err(|_| "FORBIDDEN")?;
    let item = pending.as_ref().ok_or("STALE")?;
    if value["id"].as_str() != Some(item.id.as_str())
        || value["workspace"].as_str() != Some(item.workspace.as_str())
        || item.since.elapsed() >= TIME_LIMIT
    {
        return Err("STALE");
    }
    let current = pending.take().ok_or("STALE")?;
    current.answer.try_send(mode).map_err(|_| "STALE")
}
