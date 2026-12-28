//! Private, optional pipe of the authenticated child. It never shares the
//! public read socket, and a broken exchange cannot be retried on a stale line.
use super::{Bridge, DENIED, OFFLINE, Reply};
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(unix)]
use rustix::fs::{FileType, OFlags, fcntl_getfl, fcntl_setfl, fstat};
#[cfg(unix)]
use std::{fs::File, os::fd::OwnedFd};
#[cfg(unix)]
type Input = File;
#[cfg(unix)]
type Output = File;
#[cfg(windows)]
use std::process::{ChildStdin as Input, ChildStdout as Output};
use serde::Deserialize;
use serde_json::Value;
use std::{
    io::{ErrorKind, Read, Write},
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
    io: Mutex<Option<(Input, Output)>>,
}

#[cfg(unix)]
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
                #[cfg(unix)]
                let io = {
                    let a = fstat(&input).map_err(|_| DENIED)?;
                    let b = fstat(&output).map_err(|_| DENIED)?;
                    let same = (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino);
                    if FileType::from_raw_mode(a.st_mode) != FileType::Fifo
                        || FileType::from_raw_mode(b.st_mode) != FileType::Fifo
                        || (same && (!cfg!(target_os="macos") || a.st_ino != 0))
                    { return Err(DENIED); }
                    #[cfg(target_os="macos")]
                    if fcntl_getfl(&input).map_err(|_| DENIED)? & OFlags::ACCMODE != OFlags::WRONLY
                        || fcntl_getfl(&output).map_err(|_| DENIED)? & OFlags::ACCMODE != OFlags::RDONLY
                    { return Err(DENIED); }
                    (nonblocking(input)?, nonblocking(output)?)
                };
                #[cfg(windows)]
                let io = (input, output);
                Ok(Some(Self {
                    release: release.into(),
                    closed: AtomicBool::new(false),
                    io: Mutex::new(Some(io)),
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

#[cfg(windows)]
fn available(output: &Output) -> Reply<usize> {
    use std::{os::windows::io::AsRawHandle, ptr::null_mut};
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut count = 0;
    // SAFETY: the owned child stdout is live and this worker is its only reader.
    if unsafe {
        PeekNamedPipe(output.as_raw_handle(), null_mut(), 0, null_mut(), &mut count, null_mut())
    } == 0 { return Err(OFFLINE); }
    Ok(count as usize)
}

#[cfg(windows)]
fn idle(output: &mut Output) -> Reply<()> {
    if available(output)? == 0 { Ok(()) } else { Err(OFFLINE) }
}

#[cfg(unix)]
fn idle(output: &mut Output) -> Reply<()> {
    match output.read(&mut [0]) {
        Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
        _ => Err(OFFLINE),
    }
}

fn line(
    input: &mut Input, output: &mut Output, mut request: &[u8],
    timeout: Duration, active: impl Fn() -> bool,
) -> Reply<Vec<u8>> {
    let start = Instant::now();
    idle(output)?;
    let mut frame = Vec::new();
    let mut block = [0; 8192];
    loop {
        if !active() || start.elapsed() >= timeout { return Err(OFFLINE); }
        let writing = !request.is_empty();
        let result = if writing {
            input.write(request)
        } else {
            #[cfg(windows)]
            let n = available(output)?.min(block.len());
            #[cfg(windows)]
            if n == 0 {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            #[cfg(unix)]
            let n = block.len();
            output.read(&mut block[..n])
        };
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
        6 if fields.contains_key("relation") => {
            if !subject["context_pages"].as_u64().is_some_and(|n| n<=64)
                || !subject["args"].as_array().is_some_and(|ids| (2..=7).contains(&ids.len())
                    && ids.iter().all(|v|v.as_str().is_some_and(decimal)))
                || !crate::setup::archive_allowed(subject,None) {return false;}
            &[]
        }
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

#[derive(Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
struct ArchiveSuccess {
    workspace:String,release:String,relation:String,args:Vec<String>,honey_id:String,context_pages:u8,
    kind:String,object:String,revision:String,location:String,start:String,end:String,
    size:String,more:bool,offset:String,chunk:String,
}

fn window(request:&Value,frame:&[u8])->Reply<Reply<Value>> {
    let data:ArchiveSuccess=serde_json::from_slice(frame).map_err(|_|OFFLINE)?;
    let value=serde_json::to_value(&data).map_err(|_|OFFLINE)?;
    for key in ["workspace","release","relation","args","honey_id","context_pages"] {
        if request[key]!=value[key] {return Err(OFFLINE);}
    }
    let index=|s:&str| s.parse::<u64>().ok().filter(|n|n.to_string()==s).ok_or(OFFLINE);
    let (offset,start,end,size)=(index(&data.offset)?,index(&data.start)?,index(&data.end)?,index(&data.size)?);
    if data.location.trim().is_empty() || data.location.chars().any(char::is_control)
        || data.chunk.len()>MAX_CHUNK.div_ceil(3)*4 {return Err(OFFLINE);}
    let bytes=STANDARD.decode(&data.chunk).map_err(|_|OFFLINE)?;
    let text=std::str::from_utf8(&bytes).map_err(|_|OFFLINE)?;
    let limit=offset.checked_add(bytes.len() as u64).ok_or(OFFLINE)?;
    if bytes.len()>MAX_CHUNK || offset>start || start>=end || end>limit || limit>size
        || !text.is_char_boundary((start-offset) as usize) || !text.is_char_boundary((end-offset) as usize)
        || !crate::setup::archive_allowed(request,Some((&value,limit))) {return Err(OFFLINE);}
    Ok(Ok(value))
}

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
    if request.get("relation").is_some() {return window(request,frame);}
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
        #[cfg(any(target_os = "macos", windows))]
        if !crate::setup::approved_source(&subject) { return Err(DENIED); }
        let reply = pipe.exchange(&subject, Duration::from_secs(30))?;
        #[cfg(any(target_os = "macos", windows))]
        if !crate::setup::approved_source(&subject) { return Err(DENIED); }
        if !self.position_enabled() { return Err(DENIED); }
        Ok(reply)
    }
}

#[cfg(all(test, unix))]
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
