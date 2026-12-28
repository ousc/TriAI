//! One local, single-flight session per window. The process selects a route.
//! Only the authenticated daemon can grant access to a release.
use serde_json::Value;
type Reply<T> = Result<T, &'static str>;

#[cfg(not(any(target_os = "linux", target_os = "macos", all(windows,target_arch="x86_64"))))]
#[derive(Default)]
pub struct Bridge;
#[cfg(not(any(target_os = "linux", target_os = "macos", all(windows,target_arch="x86_64"))))]
impl Bridge {
    pub fn grant(&self) -> Option<(&str,&str)> { None }
    pub fn disconnect(&self) {}
    pub(crate) fn disconnect_if_current(&self, _: &str, _: &str) -> Reply<()> { Err("UNAUTHORIZED") }
    pub async fn read(&self, _: Value) -> Reply<Value> { Err("UNAVAILABLE") }
    pub async fn cancel(&self, _: String) -> Reply<()> { Err("UNAVAILABLE") }
}

#[cfg(any(target_os = "linux", target_os = "macos", all(windows,target_arch="x86_64")))]
pub use local::Bridge;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows,target_arch="x86_64")))]
mod local;

// The picker and explicit reader must agree on unsupported launch grants.
// Keep the Windows pipe allowlist in force even when no store is supplied.
pub(crate) fn unsupported_grant(configured: impl Fn(&str) -> bool) -> bool {
    #[cfg(windows)]
    if std::env::vars_os().any(|(key, _)| {
        let key = key.as_encoded_bytes();
        key.get(..6).is_some_and(|prefix|prefix.eq_ignore_ascii_case(b"TRIAI_"))
        && !key.eq_ignore_ascii_case(b"TRIAI_STORE")
        && !key.eq_ignore_ascii_case(b"TRIAI_WORKSPACE")
    }) {
        return true;
    }
    cfg!(any(target_os = "macos", windows))
        && [
            "TRIAI_INITIAL_HOST",
            "TRIAI_POSITION_GRANT",
            "TRIAI_OWNER_PID",
            "TRIAI_REPOSITORY_SYNC_FD",
            "TRIAI_TUI_FD",
        ]
        .into_iter()
        .any(configured)
}

#[cfg(any(target_os = "linux", target_os = "macos", all(windows,target_arch="x86_64")))]
impl Default for Bridge {
    fn default() -> Self {
        if cfg!(feature = "offline-smoke")
            || unsupported_grant(|key| std::env::var_os(key).is_some())
        {
            return Self::configured(None, None);
        }
        let bridge = Self::configured(
            std::env::var_os("TRIAI_STORE").map(std::path::PathBuf::from),
            std::env::var("TRIAI_WORKSPACE").ok(),
        );
        #[cfg(target_os = "macos")]
        if bridge
            .grant()
            .is_some_and(|(workspace, _)| bridge.verify_existing_service(workspace).is_err())
        {
            bridge.disconnect();
        }
        bridge
    }
}

#[cfg(any(target_os = "macos", all(target_os = "linux", installed_bootstrap)))]
impl Bridge {
    // An explicit route can only attach to an already-running read service.
    // Probe through the same authenticated channel the window will retain.
    // This never starts the bundled reader or activates a saved selection.
    pub(super) fn verify_existing_service(&self, workspace: &str) -> Reply<()> {
        let read = self.prepare_read(serde_json::json!({
            "id": "18446744073709551615", "op": "context",
            "args": { "workspace": workspace }
        }))?;
        // Bound startup independently of the per-frame transport timeouts.
        // On timeout disconnect retires even an unfinished handshake.
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("triai-read-probe".into())
            .spawn(move || {
                let _ = tx.send(read());
            })
            .map_err(|_| "UNAVAILABLE")?;
        let reply = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| "UNAVAILABLE")??;
        let result = &reply["result"];
        if result["workspace"] != workspace
            || result["rule_version"] != "triai/1"
            || result["release"].as_str().is_none_or(|release| {
                release.trim().is_empty()
                    || release.len() > 255
                    || release.chars().any(char::is_control)
            })
            || !["targets", "snapshots", "changes"]
                .iter()
                .all(|key| result[*key].is_array())
        {
            return Err("FORBIDDEN");
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", all(windows,target_arch="x86_64")))]
impl Bridge {
    pub async fn read(&self, frame: Value) -> Reply<Value> {
        tauri::async_runtime::spawn_blocking(self.prepare_read(frame)?)
            .await
            .map_err(|_| "UNAVAILABLE")?
    }

    pub async fn cancel(&self, id: String) -> Reply<()> {
        tauri::async_runtime::spawn_blocking(self.prepare_cancel(id)?)
            .await
            .map_err(|_| "UNAVAILABLE")?
    }
}
