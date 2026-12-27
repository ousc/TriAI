//! Private, optional pipe of the authenticated child. It never shares the
//! public read socket, and a broken exchange cannot be retried on a stale line.
use super::{Bridge, DENIED, OFFLINE, Reply};
use base64::{Engine, engine::general_purpose::STANDARD};
use rustix::fs::{FileType, OFlags, fcntl_getfl, fcntl_setfl, fstat};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    os::fd::OwnedFd,
    process::Child,
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    thread,
    time::{Duration, Instant},
};

const BAD: &str = "BAD_SOURCE";
const MAX_RESPONSE: usize = 98_304;
const MAX_CHUNK: usize = 64 * 1024;
const MAX_SAFE: u64 = (1 << 53) - 1;

pub(super) struct Pipe {
    release: String,
    closed: AtomicBool,
    io: Mutex<Option<(File, File)>>,
}

fn nonblocking(fd: impl Into<OwnedFd>) -> Reply<File> {
    let fd: OwnedFd = fd.into();
    let flags = fcntl_getfl(&fd).map_err(|_| OFFLINE)?;
    fcntl_setfl(&fd, flags | OFlags::NONBLOCK).map_err(|_| OFFLINE)?;
    Ok(File::from(fd))
}

impl Pipe {
    pub(super) fn take(child: &mut Child, release: &str) -> Reply<Option<Self>> {
        match (child.stdin.take(), child.stdout.take()) {
            (None, None) => Ok(None),
            (Some(input), Some(output)) => {
                let a = fstat(&input).map_err(|_| DENIED)?;
                let b = fstat(&output).map_err(|_| DENIED)?;
                if FileType::from_raw_mode(a.st_mode) != FileType::Fifo
                    || FileType::from_raw_mode(b.st_mode) != FileType::Fifo
                    || (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino)
                { return Err(DENIED); }
                Ok(Some(Self {
                    release: release.into(),
                    closed: AtomicBool::new(false),
                    io: Mutex::new(Some((nonblocking(input)?, nonblocking(output)?))),
                }))
            }
            _ => Err(DENIED),
        }
    }

    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        if let Ok(mut io) = self.io.lock() {
            io.take();
        }
    }

    fn exchange(&self, request: &Value, timeout: Duration) -> Reply<Value> {
        let mut bytes = serde_json::to_vec(request).map_err(|_| BAD)?;
        bytes.push(b'\n');
        if bytes.len() > 4096 { return Err(BAD); }
        // Take both descriptors out for a single exchange. Teardown never
        // waits behind I/O; failures drop both descriptors without reuse.
        let (mut input, mut output) = self.io.lock().map_err(|_| OFFLINE)?.take().ok_or(OFFLINE)?;
        let active = || !self.closed.load(Ordering::Acquire);
        let response = line(&mut input, &mut output, &bytes, timeout, active)
            .and_then(|line| decode(request, &line));
        let Ok(outcome) = response else {
            self.close();
            return Err(OFFLINE);
        };
        let mut io = self.io.lock().map_err(|_| OFFLINE)?;
        if !active() { return Err(DENIED); }
        *io = Some((input, output));
        outcome
    }
}

fn idle(output: &mut File) -> Reply<()> {
    match output.read(&mut [0]) {
        Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
        _ => Err(OFFLINE),
    }
}

fn line(
    input: &mut File, output: &mut File, mut request: &[u8],
    timeout: Duration, active: impl Fn() -> bool,
) -> Reply<Vec<u8>> {
    let start = Instant::now();
    idle(output)?;
    let mut frame = Vec::new();
    let mut block = [0; 8192];
    loop {
        if !active() || start.elapsed() >= timeout { return Err(OFFLINE); }
        let writing = !request.is_empty();
        let result = if writing { input.write(request) } else { output.read(&mut block) };
        match result {
            Ok(0) => return Err(OFFLINE),
            Ok(n) if writing => request = &request[n..],
            Ok(n) => {
                if frame.len() + n > MAX_RESPONSE { return Err(OFFLINE); }
                frame.extend_from_slice(&block[..n]);
                if block[..n].contains(&b'\n') {
                    if frame.pop() != Some(b'\n') || frame.contains(&b'\n') { return Err(OFFLINE); }
                    idle(output)?;
                    return Ok(frame);
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(5)),
            Err(_) => return Err(OFFLINE),
        }
    }
}

fn decimal(s: &str) -> bool {
    s == "0" || ((1..=128).contains(&s.len()) && !s.starts_with('0')
        && s.bytes().all(|b| b.is_ascii_digit()))
}

fn valid(subject: &Value, workspace: &str, release: &str) -> bool {
    let Some(fields) = subject.as_object() else { return false };
    let keys: &[&str] = match fields.len() {
        5 => &["file", "entity"],
        6 => &["target", "site", "callee"],
        _ => return false,
    };
    subject["workspace"] == workspace && subject["release"] == release
        && keys.iter().all(|&key| subject[key].as_str().is_some_and(decimal))
        && subject["honey_id"].as_str().is_some_and(|s| s.len() == 64
            && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionSuccess {
    workspace: String,
    release: String,
    file: String,
    entity: String,
    honey_id: String,
    offset: String,
    chunk: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallSuccess {
    workspace: String,
    release: String,
    target: String,
    site: String,
    callee: String,
    honey_id: String,
    offset: String,
    chunk: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failure { error: String }

// Only authenticated, complete business errors leave the channel aligned.
fn decode(request: &Value, frame: &[u8]) -> Reply<Reply<Value>> {
    if !frame.starts_with(b"{") || !frame.ends_with(b"}") || frame.contains(&b'\r') {
        return Err(OFFLINE);
    }
    if let Ok(failure) = serde_json::from_slice::<Failure>(frame) {
        return match failure.error.as_str() {
            BAD => Ok(Err(BAD)),
            DENIED => Ok(Err(DENIED)),
            OFFLINE => Ok(Err(OFFLINE)),
            _ => Err(OFFLINE),
        };
    }
    // Decode only the shape selected by the already validated request.
    // Optional fields would also admit a mixed envelope with explicit nulls.
    let (start, chunk) = if request.get("target").is_some() {
        let data: CallSuccess = serde_json::from_slice(frame).map_err(|_| OFFLINE)?;
        if request["workspace"] != data.workspace || request["release"] != data.release
            || request["target"] != data.target || request["site"] != data.site
            || request["callee"] != data.callee || request["honey_id"] != data.honey_id
        { return Err(OFFLINE); }
        (data.offset, data.chunk)
    } else {
        let data: PositionSuccess = serde_json::from_slice(frame).map_err(|_| OFFLINE)?;
        if request["workspace"] != data.workspace || request["release"] != data.release
            || request["file"] != data.file || request["entity"] != data.entity
            || request["honey_id"] != data.honey_id
        { return Err(OFFLINE); }
        (data.offset, data.chunk)
    };
    if !decimal(&start) || chunk.len() > MAX_CHUNK.div_ceil(3) * 4 { return Err(OFFLINE); }
    let offset = start.parse::<u64>().map_err(|_| OFFLINE)?;
    let bytes = STANDARD.decode(&chunk).map_err(|_| OFFLINE)?;
    if bytes.is_empty() || bytes.len() > MAX_CHUNK || std::str::from_utf8(&bytes).is_err()
        || offset > MAX_SAFE - bytes.len() as u64
    { return Err(OFFLINE); }
    let mut result = request.clone();
    result["offset"] = Value::String(start);
    result["chunk"] = Value::String(chunk);
    Ok(Ok(result))
}

impl Bridge {
    pub(crate) fn position_enabled(&self) -> bool {
        self.active().is_some_and(|session| session.position.as_ref().is_some_and(|pipe|
            !pipe.closed.load(Ordering::Acquire) && session.live_pid().is_ok()))
            && self.grant().is_some()
    }

    pub(crate) fn position_source(&self, subject: Value) -> Reply<Value> {
        let session = self.active().ok_or(DENIED)?;
        let pipe = session.position.as_ref().ok_or(DENIED)?;
        if !self.position_enabled() || !valid(&subject, &session.workspace, &pipe.release) {
            return Err(DENIED);
        }
        let reply = pipe.exchange(&subject, Duration::from_secs(30))?;
        if !self.position_enabled() { return Err(DENIED); }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{io::{BufRead, BufReader}, os::unix::net::UnixStream};

    const WAIT: Duration = Duration::from_secs(4);

    fn subject() -> Value {
        json!({"workspace":"w","release":"a","file":"259","entity":"262","honey_id":"a".repeat(64)})
    }

    fn success() -> Value {
        let mut result = subject();
        result["offset"] = json!("8");
        result["chunk"] = json!(STANDARD.encode("蜜"));
        result
    }

    fn call() -> Value {
        json!({"workspace":"w","release":"a","target":"259","site":"262",
               "callee":"271","honey_id":"b".repeat(64)})
    }

    fn call_success() -> Value {
        let mut result = call();
        result["offset"] = json!("69");
        result["chunk"] = json!(STANDARD.encode("lookup"));
        result
    }

    fn fixture() -> (Pipe, UnixStream) {
        let (client, server) = UnixStream::pair().unwrap();
        server.set_read_timeout(Some(WAIT)).unwrap();
        let input = nonblocking(client.try_clone().unwrap()).unwrap();
        let output = nonblocking(client).unwrap();
        (Pipe {
            release: "a".into(),
            closed: AtomicBool::new(false),
            io: Mutex::new(Some((input, output))),
        }, server)
    }

    #[test]
    fn no_ambient_grant_and_exact_request_scope() {
        for bridge in [
            Bridge::configured(None, None),
            Bridge::configured(Some("/unused".into()), Some("w".into())),
        ] {
            assert!(!bridge.position_enabled());
            assert_eq!(bridge.position_source(subject()), Err(DENIED));
        }
        assert!(valid(&subject(), "w", "a"));
        for (key, value) in [
            ("workspace", json!("v")), ("release", json!("b")), ("file", json!("01")),
            ("entity", json!(17)), ("entity", json!("9".repeat(129))),
            ("honey_id", json!("A".repeat(64))), ("path", json!("private")),
        ] {
            let mut bad = subject();
            bad[key] = value;
            assert!(!valid(&bad, "w", "a"));
        }
    }

    #[test]
    fn call_and_position_envelopes_are_disjoint() {
        let request = call();
        assert!(valid(&request, "w", "a"));
        assert!(!valid(&request, "other", "a"));
        assert!(!valid(&request, "w", "other"));
        for key in ["target", "site", "callee"] {
            for value in [json!(null), json!(1), json!("01"), json!("1".repeat(129))] {
                let mut wrong = call();
                wrong[key] = value;
                assert!(!valid(&wrong, "w", "a"));
            }
        }
        for key in ["caller", "file", "entity"] {
            let mut wrong = call();
            wrong[key] = json!("259");
            assert!(!valid(&wrong, "w", "a"));
            wrong.as_object_mut().unwrap().remove("target");
            assert!(!valid(&wrong, "w", "a"));
        }
        let check = |value: Value| decode(&request, &serde_json::to_vec(&value).unwrap());
        assert_eq!(check(call_success()), Ok(Ok(call_success())));
        assert_eq!(check(success()), Err(OFFLINE));
        assert_eq!(decode(&subject(), &serde_json::to_vec(&call_success()).unwrap()), Err(OFFLINE));
        for key in ["workspace", "release", "target", "site", "callee", "honey_id"] {
            let mut wrong = call_success();
            wrong[key] = json!("0".repeat(64));
            assert_eq!(check(wrong), Err(OFFLINE));
        }
        for key in ["file", "entity", "caller", "path"] {
            let mut wrong = call_success();
            wrong[key] = Value::Null;
            assert_eq!(check(wrong), Err(OFFLINE));
        }
        let repeated = call_success().to_string().replacen('{', r#"{"target":"259","#, 1);
        assert_eq!(decode(&request, repeated.as_bytes()), Err(OFFLINE));
    }

    #[test]
    fn call_pipe_retries_a_missing_archive_but_disallows_a_position_response() {
        let (pipe, mut peer) = fixture();
        thread::scope(|scope| {
            let mut incoming = BufReader::new(peer.try_clone().unwrap());
            for (response, expected) in [
                (json!({"error":BAD}), Err(BAD)),
                (call_success(), Ok(call_success())),
                (success(), Err(OFFLINE)),
            ] {
                let worker = scope.spawn(|| pipe.exchange(&call(), WAIT));
                let mut line = String::new();
                incoming.read_line(&mut line).unwrap();
                assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), call());
                writeln!(peer, "{response}").unwrap();
                assert_eq!(worker.join().unwrap(), expected);
            }
        });
        assert!(pipe.closed.load(Ordering::Acquire));
    }

    #[test]
    fn exact_echo_canonical_bytes_and_safe_offsets() {
        let check = |value: Value| decode(&subject(), &serde_json::to_vec(&value).unwrap());
        assert_eq!(check(success()), Ok(Ok(success())));
        for key in ["workspace", "release", "file", "entity", "honey_id", "unexpected"] {
            let mut reply = success();
            reply[key] = json!("other");
            assert_eq!(check(reply), Err(OFFLINE));
        }
        for offset in ["-1", "00", "1.0", "9007199254740990", "18446744073709551616"] {
            let mut reply = success();
            reply["offset"] = json!(offset);
            assert_eq!(check(reply), Err(OFFLINE));
        }
        for chunk in ["", "YQ", "YR==", "/w==", "YQ== ", "_-=="] {
            let mut reply = success();
            reply["chunk"] = json!(chunk);
            assert_eq!(check(reply), Err(OFFLINE));
        }
        for size in [MAX_CHUNK, MAX_CHUNK + 1] {
            let mut reply = success();
            reply["chunk"] = json!(STANDARD.encode(vec![b'x'; size]));
            assert_eq!(check(reply).is_ok(), size == MAX_CHUNK);
        }
        assert_eq!(decode(&subject(), br#"{"error":"FORBIDDEN","error":"BAD_SOURCE"}"#), Err(OFFLINE));
        assert_eq!(check(json!({"error":"private diagnostic"})), Err(OFFLINE));
    }

    #[test]
    fn business_error_keeps_channel_and_only_one_request_can_be_in_flight() {
        let (pipe, mut peer) = fixture();
        thread::scope(|scope| {
            let mut incoming = BufReader::new(peer.try_clone().unwrap());
            for (response, expected) in [
                (json!({"error":BAD}), Err(BAD)),
                (json!({"error":DENIED}), Err(DENIED)),
                (success(), Ok(success())),
            ] {
                let worker = scope.spawn(|| pipe.exchange(&subject(), WAIT));
                let mut line = String::new();
                incoming.read_line(&mut line).unwrap();
                assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), subject());
                assert_eq!(pipe.exchange(&subject(), WAIT), Err(OFFLINE));
                writeln!(peer, "{response}").unwrap();
                assert_eq!(worker.join().unwrap(), expected);
            }
        });
    }

    #[test]
    fn revocation_timeout_and_extra_frames_prevent_reuse() {
        let (pipe, _peer) = fixture();
        assert_eq!(pipe.exchange(&subject(), Duration::ZERO), Err(OFFLINE));
        assert!(pipe.closed.load(Ordering::Acquire));
        for close in [false, true] {
            let (pipe, mut peer) = fixture();
            thread::scope(|scope| {
                let worker = scope.spawn(|| pipe.exchange(&subject(), WAIT));
                let mut line = String::new();
                BufReader::new(&peer).read_line(&mut line).unwrap();
                assert!(!line.is_empty());
                if close {
                    pipe.close();
                } else {
                    let lines = format!("{}\n{}\n", success(), success());
                    peer.write_all(lines.as_bytes()).unwrap();
                }
                assert!(worker.join().unwrap().is_err());
                assert!(pipe.closed.load(Ordering::Acquire));
                assert_eq!(pipe.exchange(&subject(), WAIT), Err(OFFLINE));
            });
        }
    }
}
