// Endpoint definitions extracted from power-atomgit 0.2.0 (Apache-2.0, see LICENSE).
use super::{Command, Reply, Value, json, run, valid};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::Write;
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
fn fields(v: &Value) -> Reply<String> {
    let mut pairs = Vec::new();
    for (k, x) in v.as_object().ok_or("BAD_FRAME")? {
        for item in x
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(x))
        {
            let raw = item
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| item.to_string());
            pairs.push(format!("{}={}", encode(k), encode(&raw)))
        }
    }
    Ok(pairs.join("&"))
}
fn option(c: &mut String, k: &str, v: &str) -> Reply<()> {
    if v.contains('\0') {
        return Err("BAD_FRAME");
    }
    c.push_str(&format!(
        "{k} = \"{}\"\n",
        v.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
            .replace('\t', "\\t")
    ));
    Ok(())
}

fn check_field(schema: &Value, value: &Value, text: bool) -> Reply<()> {
    if value.is_null()
        && schema["enum"]
            .as_array()
            .is_some_and(|options| options.contains(value))
    {
        return Ok(());
    }
    let raw = value.as_str().unwrap_or_default();
    if schema["maxLength"]
        .as_u64()
        .is_some_and(|limit| raw.chars().count() as u64 > limit)
    {
        return Err("BAD_FRAME");
    }
    if let Some(number) = value.as_f64().or_else(|| raw.parse::<f64>().ok()) {
        if schema["minimum"].as_f64().is_some_and(|min| number < min)
            || schema["maximum"].as_f64().is_some_and(|max| number > max)
        {
            return Err("BAD_FRAME");
        }
    }
    let valid = match schema["type"].as_str() {
        Some("array") => {
            for item in value.as_array().ok_or("BAD_FRAME")? {
                check_field(&schema["items"], item, text)?;
            }
            true
        }
        Some("object") => {
            let obj = value.as_object().ok_or("BAD_FRAME")?;
            if let Some(required) = schema["required"].as_array() {
                for key in required {
                    let name = key.as_str().ok_or("FORMAT")?;
                    if !(name == "file" && schema["properties"][name]["format"] == "binary")
                        && obj.get(name).is_none_or(Value::is_null)
                    {
                        return Err("BAD_FRAME");
                    }
                }
            }
            for (name, v) in obj {
                if let Some(field) = schema["properties"].get(name) {
                    if !(v.is_null() && field["nullable"] == true) {
                        check_field(field, v, false)?;
                    }
                }
            }
            true
        }
        Some("integer") => {
            value.is_i64()
                || value.is_u64()
                || (text && (raw.parse::<i64>().is_ok() || raw.parse::<u64>().is_ok()))
        }
        Some("number") => {
            value.is_number() || (text && raw.parse::<f64>().is_ok_and(f64::is_finite))
        }
        Some("boolean") => value.is_boolean() || (text && matches!(raw, "true" | "false")),
        Some("string") => value.is_string(),
        _ => true,
    };
    if !valid
        || schema["enum"].as_array().is_some_and(|items| {
            !items
                .iter()
                .any(|item| item == value || (text && !item.is_string() && item.to_string() == raw))
        })
    {
        return Err("BAD_FRAME");
    }
    Ok(())
}

fn review(value: &Value) -> String {
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(name, v)| {
                let key = name.to_ascii_lowercase();
                let rendered = if [
                    "token",
                    "secret",
                    "password",
                    "authorization",
                    "key",
                    "code",
                    "content",
                    "cookie",
                    "url",
                    "body",
                    "credential",
                    "message",
                ]
                .iter()
                .any(|s| key.contains(*s))
                {
                    "•••".to_owned()
                } else {
                    review(v)
                };
                format!("{}: {}", json!(name), rendered)
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .take(5)
                .map(review)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => value.to_string().chars().take(100).collect(),
    }
}

pub(super) fn execute(params: &Value, token: &str) -> Reply<Value> {
    let all: Vec<Value> =
        serde_json::from_str(include_str!("catalog.json")).map_err(|_| "FORMAT")?;
    let d = all
        .iter()
        .find(|d| d["key"] == params["key"])
        .ok_or("BAD_FRAME")?;
    let method = d["method"].as_str().ok_or("BAD_FRAME")?;
    let mut path = d["path"].as_str().ok_or("BAD_FRAME")?.to_owned();
    let oauth = path == "/oauth/token";

    for group in ["params", "query"] {
        let values = params[group].as_object().ok_or("BAD_FRAME")?;
        for (key, v) in values {
            let schema = d[group].get(key).ok_or("BAD_FRAME")?;
            check_field(schema, v, true)?;
            if v.as_str().is_some_and(|s| s.trim().is_empty()) {
                return Err("BAD_FRAME");
            }
        }
        if d[group].as_object().is_some_and(|fields| {
            fields
                .iter()
                .any(|(key, s)| s["required"] == true && !values.contains_key(key))
        }) {
            return Err("BAD_FRAME");
        }
    }
    if oauth {
        let q = &params["query"];
        let refresh = q["grant_type"] == "refresh_token";
        if (!refresh && !q["client_id"].is_string())
            || refresh != q["refresh_token"].is_string()
            || refresh == q["code"].is_string()
        {
            return Err("BAD_FRAME");
        }
    }
    while let Some((_, rest)) = path.split_once('{') {
        let key = rest.split_once('}').ok_or("FORMAT")?.0;
        let val = params["params"][key].as_str().ok_or("BAD_FRAME")?;
        if matches!(val, "" | "." | "..") || val.chars().any(char::is_control) {
            return Err("BAD_FRAME");
        }
        let encoded = if key == "path" {
            let mut parts = Vec::new();
            for part in val.split('/') {
                if matches!(part, "" | "." | "..") {
                    return Err("BAD_FRAME");
                }
                parts.push(encode(part));
            }
            parts.join("/")
        } else {
            encode(val)
        };
        path = path.replace(&format!("{{{key}}}"), &encoded)
    }
    let mut c = String::new();
    let anonymous = params["anonymous"] == true;
    if anonymous && method != "GET" {
        return Err("BAD_FRAME");
    }
    let atomgit = !oauth && params["atomgit"] == true;
    let token = if anonymous || oauth {
        ""
    } else if atomgit {
        params["atomgitToken"].as_str().ok_or("AUTH")?
    } else {
        token
    };
    let host = if oauth {
        "https://atomgit.com"
    } else if atomgit {
        "https://api.atomgit.com"
    } else {
        "https://api.gitcode.com"
    };
    let query = fields(&params["query"])?;
    let url = format!(
        "{host}{path}{}{}",
        if query.is_empty() { "" } else { "?" },
        query
    );
    option(&mut c, "url", &url)?;
    option(&mut c, "request", method)?;
    if !oauth && !anonymous {
        if !valid(token) {
            return Err("AUTH");
        }
        option(&mut c, "header", &format!("Authorization: Bearer {token}"))?;
    }
    let mut upload = None;
    let body = &params["body"];
    if body.is_null() {
        if d["body_required"] == true || d["content_type"] == "multipart/form-data" {
            return Err("BAD_FRAME");
        }
    } else {
        if d["body"].is_null() || method == "GET" {
            return Err("BAD_FRAME");
        }
        check_field(&d["body"], body, false)?;
        if d["key"] == "pr merge"
            && body["squash"] == true
            && body["merge_method"].as_str().is_some_and(|m| m != "squash")
        {
            return Err("BAD_FRAME");
        }
        match d["content_type"].as_str() {
            Some("multipart/form-data") => {
                if body
                    .as_object()
                    .ok_or("BAD_FRAME")?
                    .keys()
                    .any(|k| k == "file" || d["body"]["properties"].get(k).is_none())
                {
                    return Err("BAD_FRAME");
                }
                let file = rfd::FileDialog::new()
                    .set_title("选择上传文件")
                    .pick_file()
                    .ok_or("CANCELLED")?;
                if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    return Err("BAD_FRAME");
                }
                upload = Some(file.clone());
                let path = file
                    .to_str()
                    .filter(|s| !s.chars().any(char::is_control))
                    .ok_or("BAD_FRAME")?;
                option(
                    &mut c,
                    "form",
                    &format!(
                        "file=@\"{}\"",
                        path.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                )?;
                for (k, v) in body.as_object().ok_or("BAD_FRAME")? {
                    if k != "file" && d["body"]["properties"].get(k).is_some() {
                        option(
                            &mut c,
                            "form-string",
                            &format!("{k}={}", v.as_str().ok_or("BAD_FRAME")?),
                        )?
                    }
                }
            }
            Some("application/x-www-form-urlencoded") => {
                option(&mut c, "data-raw", &fields(body)?)?
            }
            _ => {
                option(&mut c, "header", "Content-Type: application/json")?;
                option(&mut c, "data-raw", &body.to_string())?;
            }
        }
    }
    if method != "GET" {
        let title = d["title"].as_str().ok_or("FORMAT")?;
        let mut prompt = format!("{title}\n{method} {host}{path}");
        if let Some(file) = upload {
            prompt.push_str(&format!("\n上传文件 · {}", file.display()));
        }
        for (label, value) in [("参数", &params["query"]), ("请求体", body)] {
            if !value.is_null() && !value.as_object().is_some_and(|v| v.is_empty()) {
                let summary = review(value);
                prompt.push_str(&format!(
                    "\n{label} · {}",
                    summary.chars().take(420).collect::<String>()
                ));
                if summary.chars().count() > 420 {
                    prompt.push('…')
                }
            }
        }
        let ok = rfd::MessageDialog::new()
            .set_title(if atomgit || oauth {
                "TriAI · AtomGit"
            } else {
                "TriAI · GitCode"
            })
            .set_description(prompt)
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if ok != rfd::MessageDialogResult::Ok {
            return Err("CANCELLED");
        }
    }
    // Select and reserve a new file before exchanging a single-use authorization code.
    let mut destination = if oauth || params["save"] == true {
        let out = rfd::FileDialog::new()
            .set_title(if oauth {
                "保存 OAuth 凭据"
            } else {
                "保存响应"
            })
            .save_file()
            .ok_or("CANCELLED")?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&out).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "EXISTS"
            } else {
                "IO"
            }
        })?;
        Some(file)
    } else {
        None
    };
    fetch(c, method, token, oauth, &mut destination)
}

fn fetch(
    mut config: String,
    method: &str,
    token: &str,
    oauth: bool,
    destination: &mut Option<std::fs::File>,
) -> Reply<Value> {
    for hop in 0..=5 {
        #[cfg(not(windows))]
        let mut cmd = Command::new("/usr/bin/curl");
        #[cfg(windows)]
        let mut cmd = Command::new(r"C:\Windows\System32\curl.exe");
        cmd.args([
            "-q",
            "--silent",
            "--proto",
            "=https",
            "--globoff",
            "--connect-timeout",
            "10",
            "--max-time",
            "90",
            "--max-filesize",
            "33554432",
            "--user-agent",
            "triAI-desktop",
            "-w",
            "\n%{redirect_url}\n%{http_code}",
            "--config",
            "-",
        ]);
        let data = run(cmd, &config)?;
        let i = data.iter().rposition(|b| *b == 10).ok_or("IO")?;
        let status = std::str::from_utf8(&data[i + 1..]).map_err(|_| "IO")?;
        if status == "429" {
            return Err("RATE");
        }
        let split = data[..i].iter().rposition(|b| *b == 10).ok_or("IO")?;
        let raw = &data[..split];
        if method == "GET" && matches!(status, "301" | "302" | "303" | "307" | "308") {
            if hop == 5 {
                return Err("DENIED");
            }
            let location = std::str::from_utf8(&data[split + 1..i]).map_err(|_| "FORMAT")?;
            let target = tauri::Url::parse(location).map_err(|_| "FORMAT")?;
            if (!token.is_empty() && location.contains(token))
                || target.scheme() != "https"
                || !target.username().is_empty()
                || target.password().is_some()
                || target.port().is_some()
            {
                return Err("DENIED");
            }
            let domain = target.domain().ok_or("DENIED")?;
            if !["gitcode.com", "atomgit.com"]
                .iter()
                .any(|root| domain == *root || domain.ends_with(&format!(".{root}")))
            {
                let ok = rfd::MessageDialog::new()
                    .set_title("TriAI · 下载")
                    .set_description(format!("继续访问 https://{domain} ？"))
                    .set_buttons(rfd::MessageButtons::OkCancel)
                    .show();
                if ok != rfd::MessageDialogResult::Ok {
                    return Err("CANCELLED");
                }
            }
            // Never forward the provider credential, even on a same-host redirect.
            config.clear();
            option(&mut config, "url", target.as_str())?;
            continue;
        }
        if !token.is_empty() && raw.windows(token.len()).any(|w| w == token.as_bytes()) {
            return Err("DENIED");
        }

        if status.starts_with('2') {
            if oauth {
                let payload: Value = serde_json::from_slice(raw).map_err(|_| "FORMAT")?;
                if !payload["access_token"]
                    .as_str()
                    .is_some_and(|token| !token.is_empty())
                {
                    return Ok(json!({"status":status,"result":"OAuth 授权失败"}));
                }
            }
            if let Some(file) = destination {
                file.write_all(raw)
                    .and_then(|()| file.sync_all())
                    .map_err(|_| "IO")?;
                return Ok(json!({"status":status,"saved":true,"bytes":raw.len()}));
            }
        }
        if oauth {
            return Ok(json!({"status":status,"result":"OAuth 授权失败"}));
        }
        let result = serde_json::from_slice::<Value>(raw).unwrap_or_else(|_| {
            match std::str::from_utf8(raw) {
                Ok(s) => json!(s),
                Err(_) => json!({"base64":STANDARD.encode(raw)}),
            }
        });
        return Ok(json!({"status":status,"result":result}));
    }
    Err("DENIED")
}
