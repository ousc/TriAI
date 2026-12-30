//! Optional local catalog. Only CLI startup can select the frozen snapshot.
//! No request supplies a command, database filename or policy location.
use rmcp::model::{CallToolResult, Tool};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
};

const MODULE: &str = include_str!("../../../../tools/analysis/shard_mcp.py");
const NAMES: [&str; 4] = [
    "triai_catalog",
    "triai_sites",
    "triai_evidence",
    "triai_source",
];

struct Channel {
    process: Child,
    reader: BufReader<ChildStdout>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Channel {
    fn exchange(&mut self, method: &str, params: Value, notify: bool) -> Result<Value, ()> {
        let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
        if !notify {
            message["id"] = json!(1);
        }
        let bytes = serde_json::to_vec(&message).map_err(|_| ())?;
        if bytes.len() >= 1024 * 1024 {
            return Err(());
        }
        let input = self.process.stdin.as_mut().ok_or(())?;
        input
            .write_all(&bytes)
            .and_then(|_| input.write_all(b"\n"))
            .map_err(|_| ())?;
        if notify {
            return Ok(Value::Null);
        }
        let mut frame = Vec::new();
        (&mut self.reader)
            .take(8 * 1024 * 1024)
            .read_until(b'\n', &mut frame)
            .map_err(|_| ())?;
        if frame.last() != Some(&b'\n') {
            return Err(());
        }
        let mut reply: Value = serde_json::from_slice(&frame).map_err(|_| ())?;
        if reply["jsonrpc"] != "2.0" || reply["id"] != 1 || !reply["result"].is_object() {
            return Err(());
        }
        Ok(reply["result"].take())
    }
}

pub(super) struct Catalog(Arc<Mutex<Channel>>);

impl Catalog {
    pub(super) fn open(policy: &Path, tools: &mut Vec<Tool>) -> Result<Self, ()> {
        let dir = policy.parent().ok_or(())?;
        let db = dir.join("view.db");
        if !policy.is_absolute() || !policy.is_file() || !db.is_file() {
            return Err(());
        }
        // Never search PATH, the working repository or Python user packages.
        let python = std::env::var_os("TRIAI_CATALOG_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/bin/python3"));
        if !python.is_absolute() {
            return Err(());
        }
        let mut command = Command::new(python);
        command.env_clear();
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        let mut process = command
            .args(["-I", "-S", "-B", "-X", "utf8", "-c", MODULE])
            .arg(policy)
            .arg(db)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ())?;
        let reader = BufReader::new(process.stdout.take().ok_or(())?);
        let mut channel = Channel { process, reader };
        channel.exchange(
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"triai","version":env!("CARGO_PKG_VERSION")}}),
            false,
        )?;
        channel.exchange("notifications/initialized", json!({}), true)?;
        let mut list = channel.exchange("tools/list", json!({}), false)?;
        let extra: Vec<Tool> = serde_json::from_value(list["tools"].take()).map_err(|_| ())?;
        if !extra.iter().map(|t| t.name.as_ref()).eq(NAMES) {
            return Err(());
        }
        tools.extend(extra);
        Ok(Self(Arc::new(Mutex::new(channel))))
    }

    pub(super) fn accepts(&self, name: &str) -> bool {
        NAMES.contains(&name)
    }

    pub(super) async fn call(
        &self,
        name: String,
        args: Value,
    ) -> Result<CallToolResult, &'static str> {
        let channel = self.0.clone();
        // One in-flight exchange per connection. A cancelled reader still
        // consumes its reply under the lock before the next call can enter.
        tokio::task::spawn_blocking(move || {
            let mut io = channel.try_lock().map_err(|_| "BUSY")?;
            let response = io
                .exchange("tools/call", json!({"name":name,"arguments":args}), false)
                .map_err(|_| "UNAVAILABLE")?;
            serde_json::from_value(response).map_err(|_| "BAD_FRAME")
        })
        .await
        .map_err(|_| "UNAVAILABLE")?
    }
}
