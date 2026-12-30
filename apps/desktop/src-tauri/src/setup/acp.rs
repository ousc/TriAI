// ACP framing only. The webview owns JSON-RPC ids, permissions and cancellation.
use super::{Reply, trusted_document};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tauri::Manager;

const FRAME: usize = 4 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(120);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

type Sessions = Arc<Mutex<HashMap<String, Arc<Peer>>>>;
#[derive(Default)]
pub struct Connections(Sessions);

impl Connections {
    pub fn shutdown(&self) {
        let sessions = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        for peer in sessions.into_values() {
            peer.close();
        }
    }
}
impl Drop for Connections {
    fn drop(&mut self) {
        self.shutdown()
    }
}

fn paths() -> Vec<PathBuf> {
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .collect();
    if let Some(home) = env::home_dir() {
        dirs.extend(
            [
                ".local/bin",
                ".npm-global/bin",
                ".volta/bin",
                ".cargo/bin",
                ".bun/bin",
            ]
            .map(|dir| home.join(dir)),
        );
        let nvm = env::var_os("NVM_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.join(".nvm"));
        dirs.push(nvm.join("current/bin"));
        let mut versions = Vec::new();
        if let Ok(entries) = fs::read_dir(nvm.join("versions/node")) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(v) = name.to_str().and_then(|s| s.strip_prefix('v')) else {
                    continue;
                };
                if let Ok(parts) = v
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                {
                    versions.push((parts, entry.path().join("bin")));
                }
            }
        }
        versions.sort_unstable();
        dirs.extend(versions.into_iter().rev().map(|(_, path)| path));
    }
    #[cfg(unix)]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    #[cfg(windows)]
    for (key, dir) in [
        ("APPDATA", "npm"),
        ("ProgramFiles", "nodejs"),
        ("NVM_SYMLINK", ""),
    ] {
        if let Some(base) = env::var_os(key) {
            dirs.push(PathBuf::from(base).join(dir));
        }
    }
    // The application-local npm install is a fallback, never a replacement
    // for the user's own adapter or Node installation.
    if let Some(home) = env::home_dir() {
        dirs.push(home.join(".local/share/triai/acp/node_modules/.bin"));
    }
    dirs.retain(|dir| dir.is_absolute() && env::join_paths([dir]).is_ok());
    dirs
}

fn adapter(provider: &str, dirs: &[PathBuf]) -> Option<Command> {
    let name = match provider {
        "codex" => "codex-acp",
        "claude" => "claude-agent-acp",
        _ => return None,
    };
    for dir in dirs {
        let private = dir.ends_with(".local/share/triai/acp/node_modules/.bin");
        #[cfg(unix)]
        let command = {
            use std::os::unix::fs::PermissionsExt;
            let exe = dir.join(name);
            if !fs::metadata(&exe).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            {
                continue;
            }
            if private {
                // Both official npm bins use /usr/bin/env node. Resolve Node
                // from the GUI's augmented PATH even when no shell was started.
                let node = dirs
                    .iter()
                    .filter(|d| *d != dir)
                    .map(|d| d.join("node"))
                    .find(|p| {
                        fs::metadata(p)
                            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                    })?;
                let mut cmd = Command::new(node);
                cmd.arg(exe);
                cmd
            } else {
                Command::new(exe)
            }
        };
        // npm shims are shell scripts. Invoke the known package's JS entry
        // directly. Never interpret .cmd, .ps1 or a user-supplied command.
        #[cfg(windows)]
        let command = {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                Command::new(exe)
            } else {
                let modules = if private {
                    dir.parent()?.to_path_buf()
                } else {
                    dir.join("node_modules")
                };
                let Some(script) = ["@agentclientprotocol", "@zed-industries"]
                    .iter()
                    .map(|scope| modules.join(scope).join(name).join("dist/index.js"))
                    .find(|p| p.is_file())
                else {
                    continue;
                };
                let Some(node) = std::iter::once(dir)
                    .filter(|_| !private)
                    .chain(dirs.iter())
                    .map(|d| d.join("node.exe"))
                    .find(|p| p.is_file())
                else {
                    continue;
                };
                let mut cmd = Command::new(node);
                cmd.arg(script);
                cmd
            }
        };
        let mut command = command;
        let path =
            env::join_paths(std::iter::once(dir).filter(|_| !private).chain(dirs.iter())).ok()?;
        command
            .env("PATH", path)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH");
        return Some(command);
    }
    None
}

struct Directory(PathBuf);
impl Directory {
    fn new(base: &Path) -> Reply<Self> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| "UNAVAILABLE")?;
        let base = base.join("acp");
        fs::create_dir_all(&base).map_err(|_| "UNAVAILABLE")?;
        let path = base.join(format!("{:032x}", u128::from_ne_bytes(random)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .map_err(|_| "UNAVAILABLE")?;
        }
        #[cfg(windows)]
        fs::create_dir(&path).map_err(|_| "UNAVAILABLE")?;
        Ok(Self(path))
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        // Never recursively delete files an agent may have created.
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(windows)]
fn job(child: &Child) -> Reply<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: private unnamed job, owned immediately; the child handle remains
    // live throughout assignment and limits match the information class.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err("UNAVAILABLE");
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err("UNAVAILABLE");
        }
        Ok(job)
    }
}

struct Process {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    _cwd: Directory,
}
impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal, kill_process_group};
            let _ = kill_process_group(Pid::from_child(&self.child), Signal::KILL);
        }
        #[cfg(windows)]
        drop(self.job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Only expose the settings used by the model and permission controls. Some
// adapters include account details in descriptions, plugin data or _meta.
fn config_text(value: &Value) -> Reply<&str> {
    value
        .as_str()
        .filter(|s| {
            !s.trim().is_empty()
                && !s.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        })
        .ok_or("BAD_FRAME")
}

fn config_options(input: &Value) -> Reply<Value> {
    let mut projected = Vec::new();
    for option in input.as_array().ok_or("BAD_FRAME")? {
        let Some(category @ ("model" | "thought_level" | "mode" | "speed")) =
            option["category"].as_str()
        else {
            continue;
        };
        let id = config_text(&option["id"])?;
        let name = config_text(&option["name"])?;
        let current = &option["currentValue"];
        match option["type"].as_str() {
            Some("select") => {
                let mut options = Vec::new();
                for entry in option["options"].as_array().ok_or("BAD_FRAME")? {
                    // v1 allows either a flat set or named groups. All selection
                    // requests use the original value id, never the display label.
                    let choices = match entry.get("options") {
                        Some(group) => group.as_array().ok_or("BAD_FRAME")?.as_slice(),
                        None => std::slice::from_ref(entry),
                    };
                    for choice in choices {
                        options.push(json!({
                            "value":config_text(&choice["value"])?,
                            "name":config_text(&choice["name"])?
                        }));
                    }
                }
                projected.push(json!({"id":id,"name":name,"category":category,
                    "type":"select","currentValue":config_text(current)?,"options":options}));
            }
            Some("boolean") if current.is_boolean() => {
                projected.push(json!({"id":id,"name":name,"category":category,
                    "type":"boolean","currentValue":current}));
            }
            _ => continue,
        }
    }
    Ok(Value::Array(projected))
}

fn session_config(result: &Value, public: &mut Value) -> Reply<()> {
    if !result["configOptions"].is_null() {
        public["configOptions"] = config_options(&result["configOptions"])?;
    }
    if let Some(capabilities) = result["agentCapabilities"]["promptCapabilities"].as_object() {
        let mut prompts = json!({});
        for key in ["image", "audio", "embeddedContext"] {
            prompts[key] = json!(
                capabilities
                    .get(key)
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            );
        }
        public["agentCapabilities"] = json!({"promptCapabilities": prompts});
    }
    // Preserve capability presence and the finite state only. auth/status can
    // include account identifiers, provider metadata and credential labels.
    if result["agentCapabilities"]["auth"]["status"].is_object() {
        public["agentCapabilities"]["auth"] = json!({"status": {}});
    }
    if let Some(state @ ("unauthenticated" | "authenticated" | "unknown")) = result["state"].as_str() {
        public["state"] = json!(state);
    }
    // Legacy adapters can advertise models and modes before configOptions.
    for (field, current, available, id) in [
        ("models", "currentModelId", "availableModels", "modelId"),
        ("modes", "currentModeId", "availableModes", "id"),
    ] {
        let state = &result[field];
        if let Some(items) = state[available].as_array() {
            let mut options = Vec::new();
            for item in items {
                let mut choice = json!({"name":config_text(&item["name"])?});
                choice[id] = json!(config_text(&item[id])?);
                options.push(choice);
            }
            public[field] = json!({});
            public[field][current] = json!(config_text(&state[current])?);
            public[field][available] = Value::Array(options);
        }
    }
    Ok(())
}

// Project only the ACP fields consumed by the desktop. In particular the
// adapter's error.message, arbitrary data, raw tool output and stderr can contain
// local paths, provider responses or credentials and must stay native.
fn public_frame(msg: Value) -> Reply<Value> {
    if msg["jsonrpc"] != "2.0" {
        return Err("BAD_FRAME");
    }
    let id = &msg["id"];
    if msg.get("error").is_some() {
        // Only numeric ids originate from our client. Do not echo arbitrary
        // data disguised as an error id back to the webview.
        let id = id.as_u64().ok_or("BAD_FRAME")?;
        let code = msg["error"]["code"].as_i64().unwrap_or(-32603);
        let raw = &msg["error"]["data"];
        let mut data = json!({});
        if raw["reason"] == "claude_subscription_not_supported" {
            data["reason"] = json!("claude_subscription_not_supported");
        }
        if let Some(
            reason @ ("org_pin_mismatch" | "org_config_refused" | "cwd_unavailable"
            | "proxy_invalid"),
        ) = raw["startupFailureReason"].as_str()
        {
            data["startupFailureReason"] = json!(reason);
        }
        // Preserve the error class, never any of the settings or file paths.
        if raw["settingsErrors"].is_array() {
            data["settingsErrors"] = json!([]);
        }
        for key in ["codexErrorInfo", "errorKind"] {
            if let Some(
                kind @ ("rate_limit"
                | "rateLimitExceeded"
                | "contextWindowExceeded"
                | "context_length_exceeded"
                | "modelNotFound"
                | "serverOverloaded"
                | "overloaded"
                | "transport_lost"
                | "worker_shutdown"),
            ) = raw[key].as_str()
            {
                data[key] = json!(kind);
            }
        }
        return Ok(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"data":data}}));
    }
    if let Some(method) = msg["method"].as_str() {
        let params = &msg["params"];
        let session = params["sessionId"].as_str();
        let mut frame = json!({"jsonrpc":"2.0","method":"unsupported"});
        if let Some(id) = msg.get("id") {
            if !(id.is_string() || id.is_number()) {
                return Err("BAD_FRAME");
            }
            frame["id"] = id.clone();
        }
        match method {
            "session/update" => {
                let update = &params["update"];
                let title = update["title"].as_str();
                let data = match update["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") if update["content"]["type"] == "text" => {
                        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":update["content"]["text"].as_str()}})
                    }
                    Some("config_option_update") => json!({
                        "sessionUpdate":"config_option_update",
                        "configOptions":config_options(&update["configOptions"])?
                    }),
                    Some("current_mode_update") => json!({
                        "sessionUpdate":"current_mode_update",
                        "currentModeId":config_text(&update["currentModeId"])?
                    }),
                    Some("tool_call") => json!({"sessionUpdate":"tool_call","title":title}),
                    Some("tool_call_update") if update["status"] == "failed" => {
                        json!({"sessionUpdate":"tool_call_update","status":"failed","title":title})
                    }
                    _ => return Ok(frame),
                };
                frame["method"] = json!(method);
                frame["params"] = json!({"sessionId":session,"update":data});
            }
            "session/request_permission" => {
                // Preserve duplicate option ids so the client can reject ambiguous choices.
                if params["options"].as_array().is_some_and(|v| v.len() > 128) {
                    return Err("BAD_FRAME");
                }
                let options: Vec<_> = params["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|option| {
                        let kind = match option["kind"].as_str() {
                            Some(
                                k @ ("allow_once" | "allow_always" | "reject_once"
                                | "reject_always"),
                            ) => Some(k),
                            _ => None,
                        };
                        json!({"kind":kind,"optionId":option["optionId"].as_str()})
                    })
                    .collect();
                frame["method"] = json!(method);
                let kind = params["toolCall"]["kind"]
                    .as_str()
                    .filter(|k| matches!(*k, "read" | "search" | "think"));
                frame["params"] = json!({"sessionId":session,"toolCall":{"kind":kind,"title":params["toolCall"]["title"].as_str()},"options":options});
            }
            _ => {}
        }
        return Ok(frame);
    }
    let id = id.as_u64().ok_or("BAD_FRAME")?;
    let result = &msg["result"];
    if !result.is_object() {
        return Err("BAD_FRAME");
    }
    let stop = match result["stopReason"].as_str() {
        Some(k @ ("end_turn" | "max_tokens" | "max_turn_requests" | "refusal" | "cancelled")) => {
            Some(k)
        }
        _ => None,
    };
    let mut public = json!({
        "protocolVersion":result["protocolVersion"].as_u64(),
        "sessionId":result["sessionId"].as_str(),"stopReason":stop
    });
    session_config(result, &mut public)?;
    Ok(json!({"jsonrpc":"2.0","id":id,"result":public}))
}

struct Live {
    process: Option<Process>,
    queue: VecDeque<Vec<u8>>,
    bytes: usize,
    touched: Instant,
    writing: Option<Instant>,
}
struct Peer {
    live: Mutex<Live>,
    tx: mpsc::SyncSender<Vec<u8>>,
}
impl Peer {
    fn close(&self) {
        let process = self
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .process
            .take();
        drop(process);
    }
    fn push(&self, line: Vec<u8>) -> bool {
        let Ok(mut live) = self.live.lock() else {
            return false;
        };
        if live.process.is_none() || live.queue.len() >= 4096 || live.bytes + line.len() > 4 * FRAME
        {
            return false;
        }
        live.bytes += line.len();
        live.queue.push_back(line);
        true
    }
    fn poll(&self) -> Reply<Value> {
        let mut live = self.live.lock().map_err(|_| "CLOSED")?;
        live.touched = Instant::now();
        let mut messages = Vec::new();
        let mut bytes = 0;
        while messages.len() < 256 && bytes < FRAME {
            let Some(line) = live.queue.pop_front() else {
                break;
            };
            live.bytes -= line.len();
            bytes += line.len();
            let Ok(value) = serde_json::from_slice::<Value>(&line)
                .map_err(|_| "BAD_FRAME")
                .and_then(public_frame)
            else {
                drop(live);
                self.close();
                return Err("BAD_FRAME");
            };
            messages.push(value);
        }
        let closed = live.process.is_none() && live.queue.is_empty();
        let mut reply = json!({"closed":closed});
        reply["messages"] = Value::Array(messages);
        Ok(reply)
    }
    fn send(&self, params: Value) -> Reply<Value> {
        if !params.is_object() {
            return Err("BAD_FRAME");
        }
        let mut line = serde_json::to_vec(&params).map_err(|_| "BAD_FRAME")?;
        if line.len() >= FRAME {
            return Err("BAD_FRAME");
        }
        line.push(b'\n');
        let mut live = self.live.lock().map_err(|_| "CLOSED")?;
        if live.process.is_none() {
            return Err("CLOSED");
        }
        live.touched = Instant::now();
        self.tx.try_send(line).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => "BUSY",
            mpsc::TrySendError::Disconnected(_) => "CLOSED",
        })?;
        Ok(Value::Null)
    }
}

fn start(
    mut cmd: Command,
    base: &Path,
    sessions: &Sessions,
    id: String,
) -> Reply<(Arc<Peer>, Value)> {
    let cwd = Directory::new(base)?;
    let reply = json!({"cwd":cwd.0.to_str().ok_or("BAD_PATH")?});
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let child = cmd
        .current_dir(&cwd.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => "MISSING_TOOL",
            _ => "UNAVAILABLE",
        })?;
    let mut process = Process {
        child,
        _cwd: cwd,
        #[cfg(windows)]
        job: None,
    };
    #[cfg(windows)]
    {
        process.job = Some(job(&process.child)?);
    }
    let mut input = process.child.stdin.take().ok_or("UNAVAILABLE")?;
    let mut output = BufReader::new(process.child.stdout.take().ok_or("UNAVAILABLE")?);
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(8);
    let peer = Arc::new(Peer {
        tx,
        live: Mutex::new(Live {
            process: Some(process),
            queue: VecDeque::new(),
            bytes: 0,
            touched: Instant::now(),
            writing: None,
        }),
    });
    let reader = Arc::downgrade(&peer);
    thread::Builder::new()
        .spawn(move || {
            loop {
                let mut line = Vec::new();
                if (&mut output)
                    .take(FRAME as u64)
                    .read_until(b'\n', &mut line)
                    .is_err()
                    || line.last() != Some(&b'\n')
                {
                    break;
                }
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let Some(peer) = reader.upgrade() else { return };
                if !peer.push(line) {
                    break;
                }
            }
            if let Some(peer) = reader.upgrade() {
                peer.close()
            }
        })
        .map_err(|_| "UNAVAILABLE")?;
    let writer = Arc::downgrade(&peer);
    thread::Builder::new()
        .spawn(move || {
            while let Ok(line) = rx.recv() {
                {
                    let Some(peer) = writer.upgrade() else { return };
                    let Ok(mut state) = peer.live.lock() else {
                        return;
                    };
                    if state.process.is_none() {
                        return;
                    }
                    state.writing = Some(Instant::now());
                }
                let result = input.write_all(&line).and_then(|_| input.flush());
                let Some(peer) = writer.upgrade() else { return };
                if result.is_err() {
                    peer.close();
                    return;
                }
                if let Ok(mut state) = peer.live.lock() {
                    state.writing = None
                }
            }
        })
        .map_err(|_| "UNAVAILABLE")?;
    let owner = Arc::downgrade(sessions);
    let watch = Arc::downgrade(&peer);
    thread::Builder::new()
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_secs(2));
                let Some(peer) = watch.upgrade() else { return };
                let expired = {
                    let Ok(state) = peer.live.lock() else { return };
                    state.touched.elapsed() > IDLE
                        || state.writing.is_some_and(|at| at.elapsed() > WRITE_TIMEOUT)
                };
                if expired {
                    if let Some(owner) = owner.upgrade() {
                        retire(&owner, &id, &peer)
                    }
                    peer.close();
                    return;
                }
            }
        })
        .map_err(|_| "UNAVAILABLE")?;
    Ok((peer, reply))
}

fn retire(sessions: &Sessions, id: &str, peer: &Arc<Peer>) {
    if let Ok(mut all) = sessions.lock() {
        if all.get(id).is_some_and(|p| Arc::ptr_eq(p, peer)) {
            all.remove(id);
        }
    }
}

fn dispatch(sessions: &Sessions, base: &Path, op: &str, id: String, params: Value) -> Reply<Value> {
    if op == "detect" {
        let dirs = paths();
        return Ok(
            json!({"codex":adapter("codex",&dirs).is_some(),"claude":adapter("claude",&dirs).is_some()}),
        );
    }
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
    {
        return Err("BAD_FRAME");
    }
    if op == "open" {
        let provider = params["provider"].as_str().ok_or("BAD_FRAME")?;
        let mut all = sessions.lock().map_err(|_| "CLOSED")?;
        let cmd = adapter(provider, &paths()).ok_or("MISSING_TOOL")?;
        if all.len() >= 4 || all.contains_key(&id) {
            return Err("BUSY");
        }
        let (peer, reply) = start(cmd, base, sessions, id.clone())?;
        all.insert(id, peer);
        return Ok(reply);
    }
    if op == "close" {
        let peer = sessions.lock().map_err(|_| "CLOSED")?.remove(&id);
        if let Some(peer) = peer {
            peer.close()
        }
        return Ok(Value::Null);
    }
    let peer = sessions.lock().map_err(|_| "CLOSED")?.get(&id).cloned();
    match op {
        "send" => peer.ok_or("CLOSED")?.send(params),
        "poll" => {
            let Some(peer) = peer else {
                return Ok(json!({"messages":[],"closed":true}));
            };
            let result = peer.poll();
            if !result.as_ref().is_ok_and(|v| v["closed"] == false) {
                retire(sessions, &id, &peer)
            }
            result
        }
        _ => Err("BAD_FRAME"),
    }
}

#[tauri::command]
pub async fn triai_acp(
    webview: tauri::Webview,
    connections: tauri::State<'_, Connections>,
    op: String,
    id: String,
    params: Value,
) -> Result<Value, String> {
    trusted_document(&webview)?;
    let sessions = connections.inner().0.clone();
    let base = webview
        .path()
        .app_local_data_dir()
        .map_err(|_| "UNAVAILABLE")?;
    let opening = (op == "open").then(|| id.clone());
    let response =
        tauri::async_runtime::spawn_blocking(move || dispatch(&sessions, &base, &op, id, params))
            .await
            .map_err(|_| "UNAVAILABLE")??;
    if let Err(error) = trusted_document(&webview) {
        if let Some(id) = opening {
            let peer = connections
                .inner()
                .0
                .lock()
                .map_err(|_| "CLOSED")?
                .remove(&id);
            if let Some(peer) = peer {
                peer.close()
            }
        }
        return Err(error.into());
    }
    Ok(response)
}
