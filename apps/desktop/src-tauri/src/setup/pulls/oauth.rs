use super::{Reply, run};
use serde_json::{Value, json};
use std::{
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};

pub(super) fn post(url: &str, fields: &[(&str, &str)]) -> Reply<Value> {
    let mut form = tauri::Url::parse(url).map_err(|_| "FORMAT")?;
    form.query_pairs_mut().extend_pairs(fields.iter().copied());
    #[cfg(windows)]
    let mut cmd = Command::new(r"C:\Windows\System32\curl.exe");
    #[cfg(not(windows))]
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args([
        "-q",
        "--silent",
        "--proto",
        "=https",
        "--max-time",
        "25",
        "--max-filesize",
        "65536",
        "--user-agent",
        "triAI-desktop",
        "-H",
        "Accept: application/json",
        "--data-binary",
        "@-",
        "--",
        url,
    ]);
    let v: Value =
        serde_json::from_slice(&run(cmd, form.query().ok_or("FORMAT")?)?).map_err(|_| "FORMAT")?;
    Ok(v)
}
pub(super) fn open(url: &str) -> Reply<()> {
    let target = tauri::Url::parse(url).map_err(|_| "FORMAT")?;
    if target.scheme() != "https"
        || !matches!(target.host_str(), Some("github.com" | "gitcode.com"))
    {
        return Err("FORMAT");
    }
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/open");
    #[cfg(target_os = "linux")]
    let mut cmd = Command::new("/usr/bin/xdg-open");
    #[cfg(windows)]
    let mut cmd = Command::new(r"C:\Windows\explorer.exe");
    cmd.arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd.spawn().map_err(|_| "MISSING_TOOL")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
struct Login {
    client: String,
    device: String,
    interval: u64,
    next: Instant,
    end: Instant,
}
static SESSION: Mutex<Option<Login>> = Mutex::new(None);
pub(super) fn start(client: &str) -> Reply<Value> {
    let mut slot = SESSION.lock().map_err(|_| "IO")?;
    let data = post(
        "https://github.com/login/device/code",
        &[("client_id", client)],
    )?;
    let code = data["user_code"].as_str().ok_or("CLIENT")?;
    let device = data["device_code"].as_str().ok_or("CLIENT")?.to_owned();
    let interval = data["interval"].as_u64().unwrap_or(5).clamp(5, 900);
    let expires = data["expires_in"].as_u64().unwrap_or(900).min(900);
    open("https://github.com/login/device")?;
    let now = Instant::now();
    *slot = Some(Login {
        client: client.to_owned(),
        device,
        interval,
        next: now + Duration::from_secs(interval),
        end: now + Duration::from_secs(expires),
    });
    Ok(json!({"code":code,"interval":interval,"expires":expires}))
}
pub(super) fn poll() -> Reply<Value> {
    let mut slot = SESSION.lock().map_err(|_| "IO")?;
    let mut s = slot.take().ok_or("EXPIRED")?;
    if Instant::now() >= s.end {
        return Err("EXPIRED");
    }
    if Instant::now() >= s.next {
        let data = post(
            "https://github.com/login/oauth/access_token",
            &[
                ("client_id", &s.client),
                ("device_code", &s.device),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        match data["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => s.interval += 5,
            Some("expired_token") => return Err("EXPIRED"),
            Some(_) => return Err("DENIED"),
            None => {
                return super::store_verified(
                    "github",
                    true,
                    data["access_token"].as_str().ok_or("AUTH")?,
                );
            }
        }
        s.next = Instant::now() + Duration::from_secs(s.interval);
    }
    let interval = s.interval;
    *slot = Some(s);
    Ok(json!({"pending":true,"interval":interval}))
}
