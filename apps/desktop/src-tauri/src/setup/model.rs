use super::{Reply, trusted_document};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write},
    process::{Command, Stdio},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

type Cancel = Arc<AtomicBool>;
static ACTIVE: LazyLock<Mutex<HashMap<String, Cancel>>> = LazyLock::new(Default::default);
const LIMIT: usize = 4 * 1024 * 1024;

#[tauri::command]
pub async fn triai_model(
    webview: tauri::Webview,
    op: String,
    id: String,
    params: Value,
) -> Reply<Value> {
    trusted_document(&webview)?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("BAD_FRAME");
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = ACTIVE.lock().map_err(|_| "CLOSED")?;
        match op.as_str() {
            "cancel" => {
                if let Some(flag) = jobs.get(&id) {
                    flag.store(true, Ordering::Release);
                }
                return Ok(Value::Null);
            }
            "chat" if jobs.len() < 4 && !jobs.contains_key(&id) => {
                jobs.insert(id.clone(), cancel.clone());
            }
            "chat" => return Err("BUSY"),
            _ => return Err("BAD_FRAME"),
        }
    }
    let result = tauri::async_runtime::spawn_blocking(move || chat(params, cancel)).await;
    ACTIVE.lock().map_err(|_| "CLOSED")?.remove(&id);
    trusted_document(&webview)?;
    result.map_err(|_| "IO")?
}

// Send only normalized URLs to curl. External providers must use HTTPS.
// Use numeric loopback for plaintext requests even on a custom DNS setup.
fn provider_url(input: &str) -> Reply<tauri::Url> {
    if input
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err("BAD_FRAME");
    }
    let mut url = tauri::Url::parse(input).map_err(|_| "BAD_FRAME")?;
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err("BAD_FRAME");
    }
    match (url.scheme(), url.host_str()) {
        ("https", Some(_)) | ("http", Some("127.0.0.1" | "[::1]")) => {}
        ("http", Some("localhost")) => url.set_host(Some("127.0.0.1")).map_err(|_| "BAD_FRAME")?,
        _ => return Err("BAD_FRAME"),
    }
    Ok(url)
}

fn local_request(params: &mut Value) -> Reply<tauri::Url> {
    let port = params["port"]
        .as_u64()
        .filter(|v| (1..=65535).contains(v))
        .ok_or("BAD_FRAME")?;
    let model = params["model"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
        .ok_or("BAD_FRAME")?
        .to_owned();
    let body = params["payload"].as_object_mut().ok_or("BAD_FRAME")?;
    if !body.get("messages").is_some_and(Value::is_array) {
        return Err("BAD_FRAME");
    }
    body.insert("model".into(), json!(model));
    body.insert("stream".into(), json!(false));
    provider_url(&format!("http://127.0.0.1:{port}/v1/chat/completions"))
}

// curl reads its configuration from an anonymous pipe, never from a disk
// file. Quote both headers and JSON as single directives; neither the API
// token nor user messages appear in process arguments.
fn request_config(params: &Value) -> Reply<String> {
    let mut config = String::new();
    if let Some(headers) = params.get("headers") {
        let mut used = HashSet::new();
        for (name, value) in headers.as_object().ok_or("BAD_FRAME")? {
            let name = name.to_ascii_lowercase();
            let value = value.as_str().ok_or("BAD_FRAME")?;
            if !matches!(
                name.as_str(),
                "x-api-key" | "authorization" | "x-goog-api-key" | "anthropic-version"
            ) || value.trim().is_empty()
                || value.len() > 16384
                || !value.bytes().all(|b| (32..127).contains(&b))
                || !used.insert(name.clone())
            {
                return Err("BAD_FRAME");
            }
            let line =
                serde_json::to_string(&format!("{name}: {value}")).map_err(|_| "BAD_FRAME")?;
            config.push_str(&format!("header = {line}\n"));
        }
    }
    let body = params["payload"].as_object().ok_or("BAD_FRAME")?;
    let encoded = serde_json::to_string(body).map_err(|_| "BAD_FRAME")?;
    if encoded.len() > LIMIT {
        return Err("LIMIT");
    }
    config.push_str("data-binary = ");
    config.push_str(&serde_json::to_string(&encoded).map_err(|_| "BAD_FRAME")?);
    config.push('\n');
    Ok(config)
}

fn chat(mut params: Value, cancel: Cancel) -> Reply<Value> {
    let legacy = params.get("endpoint").is_none();
    let url = if legacy {
        if params.get("headers").is_some() {
            return Err("BAD_FRAME");
        }
        local_request(&mut params)?
    } else {
        provider_url(params["endpoint"].as_str().ok_or("BAD_FRAME")?)?
    };
    let bytes = request_config(&params)?.into_bytes();
    if cancel.load(Ordering::Acquire) {
        return Err("CANCELLED");
    }
    #[cfg(not(windows))]
    let mut cmd = Command::new("/usr/bin/curl");
    #[cfg(windows)]
    let mut cmd = Command::new(r"C:\Windows\System32\curl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // Ignore curlrc, bypass proxies and never follow a redirect. Keep prompts off argv.
    let mut child = cmd
        .args([
            "-q",
            "--silent",
            "--proto",
            if url.scheme() == "https" {
                "=https"
            } else {
                "=http"
            },
            "--globoff",
            "--noproxy",
            "*",
            "--proxy",
            "",
            "--no-location",
            "--max-redirs",
            "0",
            "--connect-timeout",
            "4",
            "--max-time",
            "120",
            "--max-filesize",
            "4194304",
            "-H",
            "Content-Type: application/json",
            "--config",
            "-",
            "-w",
            "\n%{http_code}",
            "--",
        ])
        .arg(url.as_str())
        .env_remove("SSLKEYLOGFILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "MISSING_TOOL")?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let writer = std::thread::spawn(move || input.write_all(&bytes));
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        output
            .take((LIMIT + 5) as u64)
            .read_to_end(&mut data)
            .map_err(|_| "IO")?;
        Ok::<_, &'static str>(data)
    });
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("CANCELLED");
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(75)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("IO");
            }
        }
    };
    let written = writer.join().map_err(|_| "IO")?;
    let data = reader.join().map_err(|_| "IO")??;
    if data.len() > LIMIT + 4 || status.code() == Some(63) {
        return Err("LIMIT");
    }
    if status.code() == Some(28) {
        return Err("TIMEOUT");
    }
    if !status.success() || written.is_err() {
        return Err("UNAVAILABLE");
    }
    let split = data.iter().rposition(|b| *b == b'\n').ok_or("MODEL_HTTP")?;
    match &data[split + 1..] {
        b"200" => {}
        b"401" | b"403" => return Err("AUTH"),
        b"429" => return Err("RATE"),
        _ => return Err("MODEL_HTTP"),
    }
    let raw = &data[..split];
    let response: Value = serde_json::from_slice(raw).map_err(|_| "FORMAT")?;
    if !response.is_object() || (legacy && !response["choices"][0]["message"].is_object()) {
        return Err("FORMAT");
    }
    Ok(response)
}
