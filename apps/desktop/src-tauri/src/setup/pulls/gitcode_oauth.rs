// https://docs.gitcode.com/docs/apis/oauth/ — public desktop client, S256 only.
use super::{
    Reply,
    oauth::{open, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};
use tauri::Url;

const ADDRESS: &str = "127.0.0.1:51879";
const REDIRECT: &str = "http://127.0.0.1:51879/callback";

fn random() -> Reply<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "IO")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

// Ignore unrelated browser requests (preconnect, favicon) and reject ambiguity.
fn callback(stream: &mut TcpStream, state: &str) -> Option<Reply<String>> {
    let mut buffer = [0u8; 8192];
    let mut used = 0;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let n = stream.read(&mut buffer[used..]).ok()?;
        if n == 0 {
            return None;
        }
        used += n;
        if buffer[..used].windows(4).any(|s| s == b"\r\n\r\n") {
            break;
        }
    }
    let mut lines = std::str::from_utf8(&buffer[..used]).ok()?.split("\r\n");
    let target = lines
        .next()?
        .strip_prefix("GET /callback?")?
        .strip_suffix(" HTTP/1.1")?;
    if target.contains([' ', '#']) {
        return None;
    }
    let mut hosts = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"));
    if hosts.next()?.1.trim() != ADDRESS || hosts.next().is_some() {
        return None;
    }
    let mut url = Url::parse(REDIRECT).ok()?;
    url.set_query(Some(target));
    let mut states = url.query_pairs().filter(|(key, _)| key == "state");
    if states.next()?.1 != state || states.next().is_some() {
        return None;
    }
    if url.query_pairs().any(|(key, _)| key == "error") {
        return Some(Err("DENIED"));
    }
    let mut codes = url.query_pairs().filter(|(key, _)| key == "code");
    let code = codes.next()?.1;
    if code.is_empty() || codes.next().is_some() {
        return Some(Err("AUTH"));
    }
    Some(Ok(code.into_owned()))
}

fn receive(listener: TcpListener, state: &str) -> Reply<String> {
    let until = Instant::now() + Duration::from_secs(180);
    while Instant::now() < until {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(80));
                continue;
            }
            Err(_) => return Err("IO"),
        };
        stream.set_nonblocking(false).map_err(|_| "IO")?;
        stream
            .set_write_timeout(Some(Duration::from_secs(1)))
            .map_err(|_| "IO")?;
        let result = callback(&mut stream, state);
        let (status, text) = match &result {
            Some(Ok(_)) => ("200 OK", "请返回 TriAI 查看登录结果。"),
            Some(Err(_)) => ("400 Bad Request", "未授权，请返回 TriAI。"),
            None => ("400 Bad Request", "无效请求"),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        if let Some(code) = result {
            return code;
        }
    }
    Err("EXPIRED")
}

pub(super) fn login(client: &str) -> Reply<String> {
    // Bind before opening the browser so a conflicting listener cannot intercept delivery.
    let listener = TcpListener::bind(ADDRESS).map_err(|_| "PORT")?;
    listener.set_nonblocking(true).map_err(|_| "IO")?;
    let state = random()?;
    let verifier = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse("https://gitcode.com/oauth/authorize").map_err(|_| "FORMAT")?;
    url.query_pairs_mut()
        .append_pair("client_id", client)
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("response_type", "code")
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    open(url.as_str())?;
    let code = receive(listener, &state)?;
    let result = post(
        "https://gitcode.com/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client),
            ("code", &code),
            ("code_verifier", &verifier),
        ],
    )?;
    result["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or("AUTH")
}
