//! One remote workspace and immutable release per Streamable HTTP MCP session.
//! Response bodies are JSON only. No redirects, shell, or credentials in argv.
use super::{Reply, trusted_document};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

pub type Connection = Arc<Mutex<Option<Arc<Peer>>>>;
const HANDSHAKE: Duration = Duration::from_secs(20);
const QUERY: Duration = Duration::from_secs(60);
const MAX_ACTIVE: usize = 16;
const VERSION: &str = "2025-06-18";
const MAX_BODY: u64 = 32 * 1024 * 1024;

#[derive(Default)]
struct Request {
    child: Option<Child>,
    cancelled: bool,
}
impl Request {
    fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(c) = &mut self.child {
            let _ = c.kill();
        }
    }
}
type Job = Arc<Mutex<Request>>;
#[derive(Default)]
struct Live {
    closed: bool,
    pending: HashMap<String, Job>,
    session: Option<String>,
}
struct Http {
    endpoint: String,
    token: String,
}
pub struct Peer {
    live: Mutex<Live>,
    http: Arc<Http>,
    workspace: String,
    generation: String,
    attempt: String,
    release: OnceLock<String>,
}

impl Http {
    fn from(p: &Value) -> Reply<Self> {
        let input = p["endpoint"].as_str().ok_or("BAD_FRAME")?;
        let token = p["token"].as_str().ok_or("BAD_FRAME")?;
        if input.len() > 4096
            || input.contains('\\')
            || input.chars().any(|c| c.is_control() || c.is_whitespace())
            || token.len() > 4096
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~+/=-".contains(&b))
        {
            return Err("BAD_FRAME");
        }
        let mut url = tauri::Url::parse(input).map_err(|_| "BAD_FRAME")?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host_str().is_none()
            || url.port() == Some(0)
        {
            return Err("BAD_FRAME");
        }
        if url.scheme() == "http" && !token.is_empty() {
            match url.host_str() {
                Some("localhost") => url.set_host(Some("127.0.0.1")).map_err(|_| "BAD_FRAME")?,
                Some("[::1]") => {}
                Some(host)
                    if host
                        .parse::<std::net::Ipv4Addr>()
                        .is_ok_and(|ip| ip.is_loopback()) => {}
                _ => return Err("INSECURE"),
            }
        }
        Ok(Self {
            endpoint: url.to_string(),
            token: token.into(),
        })
    }
    fn request(
        &self,
        session: Option<&str>,
        body: Option<&Value>,
        deadline: Instant,
        job: &Job,
    ) -> Reply<(Option<String>, Value)> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("TIMEOUT");
        }
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new(r"C:\Windows\System32\curl.exe");
            c.creation_flags(0x08000000);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = Command::new("/usr/bin/curl");
        let mut config = String::new();
        if !self.token.is_empty() {
            config.push_str(&format!(
                "header = \"Authorization: Bearer {}\"\n",
                self.token
            ));
        }
        if let Some(id) = session {
            config.push_str(&format!("header = \"Mcp-Session-Id: {id}\"\n"));
        }
        if let Some(value) = body {
            let payload = value.to_string();
            if payload.len() > 4 * 1024 * 1024 {
                return Err("BAD_FRAME");
            }
            // The outer JSON quoting escapes quotes and backslashes for curl's config lexer.
            config.push_str(&format!("data-binary = {}\n", json!(payload)));
        }
        cmd.args([
            "-q",
            "--globoff",
            "--silent",
            "--http1.1",
            "--suppress-connect-headers",
            "--include",
            "--proto",
            "=https,http",
            "--connect-timeout",
            "10",
            "--max-time",
            &format!("{:.3}", remaining.as_secs_f64().max(0.001)),
            "--max-filesize",
            &MAX_BODY.to_string(),
            "--user-agent",
            "triAI-desktop",
            "-H",
            "Accept: application/json, text/event-stream",
            "-H",
            "Content-Type: application/json",
            "-H",
            "Expect:",
            "-H",
            &format!("MCP-Protocol-Version: {VERSION}"),
            "-X",
            if body.is_some() { "POST" } else { "DELETE" },
            "--config",
            "-",
            "--",
            &self.endpoint,
        ]);
        if self.endpoint.starts_with("http://") {
            cmd.env_remove("http_proxy")
                .env_remove("ALL_PROXY")
                .env_remove("all_proxy");
        }
        let (mut input, output) = {
            let mut lock = job.lock().map_err(|_| "CLOSED")?;
            if lock.cancelled {
                return Err("CANCELLED");
            }
            let mut child = cmd
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "MISSING_TOOL")?;
            let pair = (
                child.stdin.take().ok_or("HTTP")?,
                child.stdout.take().ok_or("HTTP")?,
            );
            lock.child = Some(child);
            pair
        };
        let sent = input.write_all(config.as_bytes());
        drop(input);
        let mut bytes = Vec::new();
        let limit = MAX_BODY + 65536;
        let read = output.take(limit + 1).read_to_end(&mut bytes);
        let mut lock = job.lock().map_err(|_| "CLOSED")?;
        let mut child = lock.child.take().ok_or("CLOSED")?;
        if read.is_err() || sent.is_err() || bytes.len() as u64 > limit {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|_| "HTTP")?;
        if lock.cancelled {
            return Err("CANCELLED");
        }
        drop(lock);
        if status.code() == Some(28) {
            return Err("TIMEOUT");
        }
        if !status.success() || read.is_err() || sent.is_err() {
            return Err("HTTP");
        }
        let sep = bytes
            .windows(4)
            .position(|b| b == b"\r\n\r\n")
            .filter(|n| *n <= 65536)
            .ok_or("BAD_PROTOCOL")?;
        let mut headers = std::str::from_utf8(&bytes[..sep])
            .map_err(|_| "BAD_PROTOCOL")?
            .lines();
        let status = headers
            .next()
            .and_then(|h| h.split_whitespace().nth(1))
            .ok_or("BAD_PROTOCOL")?;
        match status {
            "401" => return Err("AUTH"),
            "403" => return Err("FORBIDDEN"),
            "404" => {
                return Err(if session.is_some() {
                    "CLOSED"
                } else {
                    "NOT_FOUND"
                });
            }
            "429" => return Err("RATE"),
            "200" | "202" | "204" if body.is_none() => return Ok((None, Value::Null)),
            "202" if body.is_some_and(|b| b.get("id").is_none()) => return Ok((None, Value::Null)),
            "200" => {}
            _ => return Err("HTTP"),
        }
        let mut sid = None;
        let mut json_type = false;
        for (key, value) in headers.filter_map(|s| s.split_once(':')) {
            let v = value.trim();
            if key.eq_ignore_ascii_case("mcp-session-id") {
                if sid.is_some()
                    || v.is_empty()
                    || v.len() > 256
                    || !v
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                    || session.is_some_and(|s| s != v)
                {
                    return Err("BAD_PROTOCOL");
                }
                sid = Some(v.to_owned());
            }
            if key.eq_ignore_ascii_case("content-type") {
                json_type = v
                    .split(';')
                    .next()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"));
            }
        }
        if !json_type {
            return Err("BAD_PROTOCOL");
        }
        let message = serde_json::from_slice(&bytes[sep + 4..]).map_err(|_| "BAD_PROTOCOL")?;
        Ok((sid, message))
    }
    fn end(self: &Arc<Self>, session: String) {
        let http = Arc::clone(self);
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = http.request(
                Some(&session),
                None,
                Instant::now() + Duration::from_secs(5),
                &Job::default(),
            );
        });
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.close()
    }
}
impl Peer {
    fn close(&self) {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        live.closed = true;
        for job in live.pending.values() {
            if let Ok(mut request) = job.lock() {
                request.cancel()
            }
        }
        if let Some(id) = live.session.take() {
            self.http.end(id);
        }
    }
    fn check(&self) -> Reply<()> {
        if self.live.lock().map_err(|_| "CLOSED")?.closed {
            Err("CLOSED")
        } else {
            Ok(())
        }
    }
    fn cancel(&self, id: &str) {
        let Ok(live) = self.live.lock() else { return };
        let Some(job) = live.pending.get(id) else {
            return;
        };
        if let Ok(mut request) = job.lock() {
            request.cancel()
        }
        let Some(sid) = live.session.clone() else {
            return;
        };
        drop(live);
        let _=self.http.request(Some(&sid),Some(&json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}})),Instant::now()+Duration::from_secs(5),&Job::default());
    }
    fn exchange(&self, id: &str, data: Value, deadline: Instant) -> Reply<Value> {
        let job = Job::default();
        let session = {
            let mut live = self.live.lock().map_err(|_| "CLOSED")?;
            if live.closed || (id != "hello" && live.session.is_none()) {
                return Err("CLOSED");
            }
            if live.pending.len() >= MAX_ACTIVE {
                return Err("BUSY");
            }
            if live.pending.contains_key(id) {
                return Err("DUPLICATE_REQUEST");
            }
            live.pending.insert(id.into(), job.clone());
            live.session.clone()
        };
        let result = self
            .http
            .request(session.as_deref(), Some(&data), deadline, &job);
        let mut live = self.live.lock().map_err(|_| "CLOSED")?;
        live.pending.remove(id);
        let (sid, msg) = result?;
        if id == "hello" {
            let sid = sid.ok_or("BAD_PROTOCOL")?;
            if live.closed {
                self.http.end(sid);
                return Err("CLOSED");
            }
            live.session = Some(sid);
        }
        if live.closed {
            return Err("CLOSED");
        }
        if job.lock().map_err(|_| "CLOSED")?.cancelled {
            return Err("CANCELLED");
        }
        if data.get("id").is_none() && msg.is_null() {
            return Ok(Value::Null);
        }
        if msg["jsonrpc"] != "2.0" || msg["id"] != id || msg.get("error").is_some() {
            return Err("BAD_PROTOCOL");
        }
        msg.get("result").cloned().ok_or("BAD_FRAME")
    }
    fn tool(&self, id: &str, op: &str, args: Value, deadline: Instant) -> Reply<Value> {
        let data = self.exchange(
            id,
            json!({"id":id,"jsonrpc":"2.0","method":"tools/call",
            "params":{"name":format!("triai_{op}"),"arguments":args}}),
            deadline,
        )?;
        if data["isError"] == true {
            return Ok(
                json!({"id":id,"error":data["content"][0]["text"].as_str().ok_or("BAD_FRAME")?}),
            );
        }
        let value = &data["structuredContent"];
        if value["workspace"] != self.workspace
            || self
                .release
                .get()
                .is_some_and(|r| value["release"].as_str() != Some(r.as_str()))
        {
            return Err("STALE");
        }
        Ok(json!({"id":id,"result":value}))
    }
    fn handshake(&self) -> Reply<Value> {
        let deadline = Instant::now() + HANDSHAKE;
        let hello=self.exchange("hello",json!({"jsonrpc":"2.0","id":"hello","method":"initialize",
            "params":{"protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"triai-desktop","version":"0.1.0"}}}),deadline)?;
        if hello["protocolVersion"] != VERSION
            || !hello["capabilities"]["tools"].is_object()
            || hello["serverInfo"]["name"] != "triai"
        {
            return Err("BAD_PROTOCOL");
        }
        self.exchange(
            "initialized",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            deadline,
        )?;
        let reply = self.tool(
            "probe",
            "context",
            json!({"workspace":self.workspace}),
            deadline,
        )?;
        if let Some(error) = reply["error"].as_str() {
            return Err(match error {
                "NO_RELEASE" => "NO_RELEASE",
                "FORBIDDEN" | "UNAUTHORIZED" => "FORBIDDEN",
                _ => "UNAVAILABLE",
            });
        }
        let ctx = &reply["result"];
        if ctx["rule_version"] != "triai/1" {
            return Err("BAD_PROTOCOL");
        }
        let release = ctx["release"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
            .ok_or("NO_RELEASE")?;
        self.release.set(release.to_owned()).map_err(|_| "STALE")?;
        Ok(json!({"generation":self.generation,"workspace":self.workspace,"release":release}))
    }
    fn call(&self, frame: &Value) -> Reply<Value> {
        let op = frame["op"].as_str().ok_or("BAD_FRAME")?;
        let id = frame["id"]
            .as_str()
            .filter(|s| valid_id(s))
            .ok_or("BAD_FRAME")?;
        let mut args = frame["args"].clone();
        if !matches!(
            op,
            "context"
                | "query"
                | "search"
                | "calls"
                | "references"
                | "impact"
                | "trace"
                | "explain"
        ) || args["workspace"] != self.workspace
        {
            return Err("FORBIDDEN");
        }
        let release = self.release.get().ok_or("CLOSED")?;
        if op == "context" && args.get("release").is_none() {
            args["release"] = json!(release);
        }
        if args["release"].as_str() != Some(release.as_str()) {
            return Err("STALE");
        }
        self.tool(id, op, args, Instant::now() + QUERY)
    }
}
fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|c| c.is_ascii_digit())
}

fn start(p: &Value) -> Reply<Arc<Peer>> {
    let http = Arc::new(Http::from(p)?);
    let workspace = p["workspace"].as_str().ok_or("BAD_FRAME")?;
    let attempt = p["attempt"].as_str().ok_or("BAD_FRAME")?;
    if workspace.is_empty()
        || workspace.len() > 128
        || !workspace
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        || attempt.is_empty()
        || attempt.len() > 128
    {
        return Err("BAD_FRAME");
    }
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| "UNAVAILABLE")?;
    Ok(Arc::new(Peer {
        live: Mutex::default(),
        http,
        workspace: workspace.into(),
        attempt: attempt.into(),
        generation: nonce.iter().map(|b| format!("{b:02x}")).collect(),
        release: OnceLock::new(),
    }))
}
fn retire(handle: &Connection, peer: &Arc<Peer>) {
    if let Ok(mut slot) = handle.lock() {
        if slot.as_ref().is_some_and(|p| Arc::ptr_eq(p, peer)) {
            *slot = None
        }
    }
    peer.close()
}
#[tauri::command]
pub async fn triai_remote(
    webview: tauri::Webview,
    connection: tauri::State<'_, Connection>,
    op: String,
    params: Value,
) -> Reply<Value> {
    trusted_document(&webview)?;
    let handle = connection.inner().clone();
    let connecting = op == "connect";
    let peer = {
        let mut slot = handle.lock().map_err(|_| "CLOSED")?;
        if connecting {
            let peer = start(&params)?;
            if let Some(old) = slot.replace(peer.clone()) {
                old.close()
            }
            peer
        } else {
            slot.as_ref()
                .filter(|peer| {
                    peer.generation == params["generation"]
                        || (op == "abort"
                            && !peer.attempt.is_empty()
                            && peer.attempt == params["attempt"])
                })
                .cloned()
                .ok_or("CLOSED")?
        }
    };
    let transport = peer.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        if matches!(op.as_str(), "disconnect" | "abort") {
            transport.close();
            return Ok(Value::Null);
        }
        transport.check()?;
        match op.as_str() {
            "connect" => transport.handshake(),
            "status" => Ok(Value::Null),
            "cancel" => {
                let id = params["id"]
                    .as_str()
                    .filter(|id| valid_id(id))
                    .ok_or("BAD_FRAME")?;
                transport.cancel(id);
                Ok(Value::Null)
            }
            "send" => transport.call(&params["frame"]),
            _ => Err("BAD_FRAME"),
        }
    })
    .await
    .map_err(|_| "UNAVAILABLE")
    .and_then(|v| v);
    if let Err(e) = trusted_document(&webview) {
        retire(&handle, &peer);
        return Err(e);
    }
    if connecting && result.is_err() || peer.check().is_err() {
        retire(&handle, &peer);
        return result.and_then(|v| if v.is_null() { Ok(v) } else { Err("CLOSED") });
    }
    result
}
