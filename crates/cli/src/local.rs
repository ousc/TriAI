//! The server resolves omitted workspace and Head once. The routing check
//! here validates shape only. The peer's grant is always checked by the daemon.
use crate::{
    client::ClientError,
    tools::{Exchange, Tools},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use triai_daemon::protocol::{Error, Permission};

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub type Connection = crate::client::Client<std::os::unix::net::UnixStream>;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn connect() -> Result<Connection, ClientError> {
    let path = std::env::var_os("TRIAI_STORE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(ClientError::Offline)?;
    connect_path(&path)
}

#[cfg(target_os = "linux")]
pub fn desktop_workspace(workspace: &str) -> bool {
    workspace.strip_prefix("local-").is_some_and(|id| {
        id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Desktop discovery must not silently select an explicitly configured store.
/// Check the daemon's own default workspace on the authenticated stream that
/// will carry the subsequent requests.
#[cfg(target_os = "linux")]
pub fn connect_desktop(workspace: &str) -> Result<Connection, ClientError> {
    use std::{env::var_os, path::PathBuf};
    if !desktop_workspace(workspace) {
        return Err(ClientError::Tool(Error::BadQuery));
    }
    if var_os("TRIAI_STORE").is_some() {
        return Err(ClientError::Tool(Error::Forbidden));
    }
    let data = match var_os("XDG_DATA_HOME") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(var_os("HOME").ok_or(ClientError::Offline)?).join(".local/share"),
    };
    if !data.is_absolute() {
        return Err(ClientError::Offline);
    }
    let mut connection = connect_path(&data.join("com.ousc.triai/initial/knowledge"))?;
    let context = Tools::resolve(&mut connection, serde_json::json!({}))?;
    if context["workspace"].as_str() != Some(workspace) {
        return Err(ClientError::Tool(Error::Forbidden));
    }
    Ok(connection)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn connect_path(path: &std::path::Path) -> Result<Connection, ClientError> {
    use std::time::Duration;
    let socket = triai_daemon::instance::Instance::connect(path)
        .map_err(|_| ClientError::Offline)?
        .into_stream();
    let timeout = Some(Duration::from_secs(30));
    socket
        .set_read_timeout(timeout)
        .and_then(|_| socket.set_write_timeout(timeout))
        .map_err(|_| ClientError::Offline)?;
    Connection::handshake(socket)
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Connection, connect};

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub struct Connection;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
impl Exchange for Connection {
    fn send(&mut self, _: &str, _: Value) -> Result<Value, ClientError> {
        Err(ClientError::Offline)
    }
}
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn connect() -> Result<Connection, ClientError> {
    Err(ClientError::Offline)
}

/// Defer opening the transport until argument validation has succeeded.
#[derive(Default)]
pub struct Local(pub Option<Connection>);
impl Exchange for Local {
    fn send(&mut self, op: &str, args: Value) -> Result<Value, ClientError> {
        if self.0.is_none() {
            self.0 = Some(connect()?);
        }
        self.0.as_mut().ok_or(ClientError::Offline)?.send(op, args)
    }
}
pub fn dispatch(io: &mut impl Exchange, op: &str, args: Value) -> Result<Value, ClientError> {
    if op == "context" && args.get("workspace").is_none() {
        return Tools::resolve(io, args);
    }
    let workspace = args["workspace"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or(ClientError::Tool(Error::BadQuery))?;
    let routes = BTreeMap::from([(
        workspace.to_owned(),
        BTreeSet::from([Permission::Read, Permission::Replay]),
    )]);
    Tools::new(routes)?.call(io, op, args)
}
