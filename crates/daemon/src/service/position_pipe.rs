//! One inherited desktop pipe, deliberately absent from the public socket
//! dispatcher. Its allowlist comes only from the process that spawned us.
use super::{Arc, BTreeSet, Error, Nat, Policy, Service, wire};
use super::position_source::ArchiveGrant;
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(unix)]
use rustix::{
    fs::{FileType, fstat},
    process::{Pid, getppid},
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, value::RawValue};
use std::io::{self, BufRead, Read, Write};

const REQUEST: usize = 4096;
const RESPONSE: usize = 98304;
const DENIED: &[u8] = b"{\"error\":\"FORBIDDEN\"}\n";
const UNAVAILABLE: &[u8] = b"{\"error\":\"UNAVAILABLE\"}\n";
const BAD_SOURCE: &[u8] = b"{\"error\":\"BAD_SOURCE\"}\n";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings<'a> {
    workspace: String,
    release: String,
    #[serde(default, borrow, deserialize_with = "present")]
    approved: Option<Vec<&'a RawValue>>,
    #[serde(default, borrow, deserialize_with = "present")]
    calls: Option<Vec<&'a RawValue>>,
    #[serde(default, borrow, deserialize_with = "present")]
    archives: Option<Vec<&'a RawValue>>,
}

// Omission is allowed, explicit null is not a second spelling of omission.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(de: D) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    file: String,
    entity: String,
    honey_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallApproval {
    target: String,
    site: String,
    callee: String,
    honey_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Position {
    workspace: String,
    release: String,
    file: String,
    entity: String,
    honey_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Call {
    workspace: String,
    release: String,
    target: String,
    site: String,
    callee: String,
    honey_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WindowRequest {
    workspace: String,
    release: String,
    relation: String,
    args: Vec<String>,
    honey_id: String,
    context_pages: u8,
}

enum Allowlist {
    Archives(Vec<ArchiveGrant>),
    Positions(BTreeSet<[String; 2]>),
    Calls(BTreeSet<[String; 3]>),
}

// Keep each decoded subject bound to the exact permission that checked it.
enum Subject<'a> {
    Window(WindowRequest, &'a ArchiveGrant),
    Position(Position, &'a BTreeSet<[String; 2]>),
    Call(Call, &'a BTreeSet<[String; 3]>),
}

struct Access {
    workspace: String,
    release: String,
    approved: Allowlist,
}

pub(super) struct Pipe {
    parent: Parent,
    access: Access,
}

fn decimal(raw: &str) -> Result<Nat, Error> {
    if !(1..=128).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_digit())
        || (raw.len() > 1 && raw.starts_with('0'))
    { return Err(Error::Forbidden); }
    serde_json::from_str(raw).map_err(|_| Error::Forbidden)
}

fn matches_handle(workspace: &str, release: &str, raw: &[&str], id: &str) -> Result<(), Error> {
    let relation = match raw.len() {
        2 => "R04",
        3 => "R18",
        _ => return Err(Error::Forbidden),
    };
    let args = raw.iter().map(|arg| decimal(arg)).collect::<Result<Vec<_>, _>>()?;
    if wire::handle(workspace, release, relation, &args)? != id { return Err(Error::Forbidden); }
    Ok(())
}

fn allow<const N: usize>(
    workspace: &str,
    release: &str,
    entries: Vec<&RawValue>,
    parse: impl Fn(&str) -> Result<([String; N], String), serde_json::Error>,
) -> Result<BTreeSet<[String; N]>, Error> {
    if !(1..=64).contains(&entries.len()) { return Err(Error::Forbidden); }
    let mut approved = BTreeSet::new();
    let mut handles = BTreeSet::new();
    for entry in entries {
        if !entry.get().starts_with('{') { return Err(Error::Forbidden); }
        let (raw, handle) = parse(entry.get()).map_err(|_| Error::Forbidden)?;
        matches_handle(workspace, release, &raw.each_ref().map(String::as_str), &handle)?;
        if !approved.insert(raw) || !handles.insert(handle) { return Err(Error::Forbidden); }
    }
    Ok(approved)
}

impl Access {
    fn parse(raw: &str, policy: &Policy) -> Result<Self, Error> {
        if raw.len() > 64 * 1024 || !raw.trim_start().starts_with('{') { return Err(Error::Forbidden); }
        let settings: Settings<'_> = serde_json::from_str(raw).map_err(|_| Error::Forbidden)?;
        if settings.workspace != policy.workspace || !policy.approved.contains_key(&settings.release)
        { return Err(Error::Forbidden); }
        let approved = match (settings.approved, settings.calls, settings.archives) {
            (None,None,Some(entries)) if (1..=64).contains(&entries.len()) => {
                let mut handles = BTreeSet::new();
                let mut grants = Vec::new();
                for entry in entries {
                    if !entry.get().starts_with('{') { return Err(Error::Forbidden); }
                    let item: ArchiveGrant = serde_json::from_str(entry.get()).map_err(|_|Error::Forbidden)?;
                    item.validate(&settings.workspace,&settings.release)?;
                    if !handles.insert(item.honey_id.clone()) { return Err(Error::Forbidden); }
                    grants.push(item);
                }
                Allowlist::Archives(grants)
            }
            (Some(entries), None, None) => Allowlist::Positions(allow(
                &settings.workspace, &settings.release, entries, |raw| {
                    let item: Approval = serde_json::from_str(raw)?;
                    Ok(([item.file, item.entity], item.honey_id))
                },
            )?),
            (None, Some(entries), None) => Allowlist::Calls(allow(
                &settings.workspace, &settings.release, entries, |raw| {
                    let item: CallApproval = serde_json::from_str(raw)?;
                    Ok(([item.target, item.site, item.callee], item.honey_id))
                },
            )?),
            _ => return Err(Error::Forbidden),
        };
        Ok(Self { workspace: settings.workspace, release: settings.release, approved })
    }

    fn subject(&self, line: &[u8]) -> Result<Subject<'_>, Error> {
        let body = line.strip_suffix(b"\n").ok_or(Error::Forbidden)?;
        if line.len() > REQUEST || body.contains(&b'\n') || body.contains(&b'\r')
            || !body.starts_with(b"{") || !body.ends_with(b"}")
        { return Err(Error::Forbidden); }
        match &self.approved {
            Allowlist::Archives(grants) => {
                let s: WindowRequest = serde_json::from_slice(body).map_err(|_|Error::Forbidden)?;
                if s.workspace!=self.workspace || s.release!=self.release || s.context_pages>64 {
                    return Err(Error::Forbidden);
                }
                let grant = grants.iter().find(|g| g.relation==s.relation && g.args==s.args
                    && g.honey_id==s.honey_id).ok_or(Error::Forbidden)?;
                Ok(Subject::Window(s,grant))
            }
            Allowlist::Positions(approved) => {
                let s: Position = serde_json::from_slice(body).map_err(|_| Error::Forbidden)?;
                if s.workspace != self.workspace || s.release != self.release
                    || !approved.iter().any(|[file, entity]| file == &s.file && entity == &s.entity)
                { return Err(Error::Forbidden); }
                matches_handle(&s.workspace, &s.release, &[&s.file, &s.entity], &s.honey_id)?;
                Ok(Subject::Position(s, approved))
            }
            Allowlist::Calls(approved) => {
                let s: Call = serde_json::from_slice(body).map_err(|_| Error::Forbidden)?;
                if s.workspace != self.workspace || s.release != self.release
                    || !approved.iter().any(|[target, site, callee]|
                        target == &s.target && site == &s.site && callee == &s.callee)
                { return Err(Error::Forbidden); }
                matches_handle(&s.workspace, &s.release, &[&s.target, &s.site, &s.callee], &s.honey_id)?;
                Ok(Subject::Call(s, approved))
            }
        }
    }

    fn respond(&self, service: &Service<Policy>, line: &[u8]) -> Result<Vec<u8>, Error> {
        let (mut reply, excerpt) = match self.subject(line)? {
            Subject::Window(s,grant) => {
                let window = service.archive_window(&self.release,grant,s.context_pages)?;
                let mut fields = json!(s);
                fields["kind"] = json!(window.kind);
                fields["object"] = json!(window.object);
                fields["revision"] = json!(window.revision);
                fields["location"] = json!(window.location);
                fields["start"] = json!(window.start.to_string());
                fields["end"] = json!(window.end.to_string());
                fields["size"] = json!(window.size.to_string());
                fields["more"] = json!(window.more);
                (fields,window.excerpt)
            }
            Subject::Position(s, approved) => {
                let excerpt = service.position_source(&self.release, [&s.file, &s.entity], &s.honey_id, approved)?;
                (json!(s), excerpt)
            }
            Subject::Call(s, approved) => {
                let excerpt = service.call_excerpt(&self.release, [&s.target, &s.site, &s.callee], &s.honey_id, approved)?;
                (json!(s), excerpt)
            }
        };
        reply["offset"] = json!(excerpt.start.to_string());
        reply["chunk"] = json!(STANDARD.encode(excerpt.bytes));
        let mut out = serde_json::to_vec(&reply).map_err(|_| Error::Internal)?;
        out.push(b'\n');
        if out.len() > RESPONSE { return Err(Error::BadSource); }
        Ok(out)
    }
}

pub(super) fn configured(policy: &Policy) -> Result<Option<Pipe>, Error> {
    let Some(raw) = std::env::var_os("TRIAI_POSITION_GRANT") else { return Ok(None) };
    let expected = std::env::var("TRIAI_OWNER_PID").map_err(|_| Error::Forbidden)?;
    let parent = parent(&expected)?;
    let access = Access::parse(raw.to_str().ok_or(Error::Forbidden)?, policy)?;
    Ok(Some(Pipe { parent, access }))
}

#[cfg(unix)]
type Parent = Pid;

#[cfg(unix)]
fn alive(parent: &Parent) -> bool { getppid() == Some(*parent) }

#[cfg(unix)]
fn parent(expected: &str) -> Result<Parent, Error> {
    let parent = getppid().ok_or(Error::Forbidden)?;
    if parent.as_raw_nonzero().get() <= 1 || parent.to_string() != expected {
        return Err(Error::Forbidden);
    }
    let input = fstat(io::stdin()).map_err(|_| Error::Forbidden)?;
    let output = fstat(io::stdout()).map_err(|_| Error::Forbidden)?;
    if FileType::from_raw_mode(input.st_mode) != FileType::Fifo
        || FileType::from_raw_mode(output.st_mode) != FileType::Fifo
    { return Err(Error::Forbidden); }
    let same = (input.st_dev, input.st_ino) == (output.st_dev, output.st_ino);
    #[cfg(not(target_os="macos"))]
    if same { return Err(Error::Forbidden); }
    #[cfg(target_os="macos")]
    {
        // Darwin anonymous pipes may have no inode. Require distinct,
        // one-way descriptors in addition to the supervised parent.
        if same && input.st_ino != 0 { return Err(Error::Forbidden); }
        for (fd, direction) in [(libc::STDIN_FILENO, libc::O_RDONLY), (libc::STDOUT_FILENO, libc::O_WRONLY)] {
            // SAFETY: F_GETFL only inspects the inherited standard descriptor.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags < 0 || flags & libc::O_ACCMODE != direction { return Err(Error::Forbidden); }
        }
    }
    Ok(parent)
}

#[cfg(windows)]
type Parent = std::os::windows::io::OwnedHandle;

#[cfg(windows)]
fn alive(parent: &Parent) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject};
    // SAFETY: the retained process handle prevents PID reuse from reviving this grant.
    unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) == WAIT_TIMEOUT }
}

#[cfg(windows)]
fn parent(expected: &str) -> Result<Parent, Error> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType, SYNCHRONIZE},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW,
                Process32NextW, TH32CS_SNAPPROCESS},
            Pipes::{GetNamedPipeClientProcessId, GetNamedPipeInfo, GetNamedPipeServerProcessId},
            Threading::{GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    fn created(process: HANDLE) -> Result<u64, Error> {
        let [mut creation, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: all four outputs are disjoint, initialized FILETIME values.
        if unsafe { GetProcessTimes(process, &mut creation, &mut end, &mut kernel, &mut user) } == 0 {
            return Err(Error::Forbidden);
        }
        Ok((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
    }
    let pid = expected.parse::<u32>().map_err(|_| Error::Forbidden)?;
    if pid <= 1 || pid == std::process::id() || pid.to_string() != expected {
        return Err(Error::Forbidden);
    }
    // SAFETY: read-only process metadata and synchronization, no handle inheritance.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
    if raw.is_null() { return Err(Error::Forbidden); }
    // SAFETY: OpenProcess transferred ownership of the non-null handle.
    let owner = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: the current process pseudo-handle needs no cleanup.
    let this = unsafe { GetCurrentProcess() };
    if created(raw)? > created(this)?
        || crate::instance::user(raw).map_err(|_|Error::Forbidden)? != crate::windows_policy::security::current_sid()?
    { return Err(Error::Forbidden); }
    // SAFETY: snapshot of processes only; transfer the valid result exactly once.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE { return Err(Error::Forbidden); }
    // SAFETY: owned process snapshot, closed on every return.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot stays live throughout enumeration and dwSize matches the buffer.
    let mut next = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    while next != 0 && entry.th32ProcessID != std::process::id() {
        // SAFETY: same retained snapshot and sized output as above.
        next = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    if next == 0 || entry.th32ParentProcessID != pid { return Err(Error::Forbidden); }
    let input = io::stdin().as_raw_handle();
    let output = io::stdout().as_raw_handle();
    if input == output { return Err(Error::Forbidden); }
    for pipe in [input, output] {
        let (mut flags, mut peer) = (0, 0);
        // SAFETY: query the opposite endpoint of each borrowed standard pipe.
        // Rust's piped stdio may hand us either end, depending on direction.
        unsafe {
            let none = std::ptr::null_mut();
            if GetFileType(pipe) != FILE_TYPE_PIPE
                || GetNamedPipeInfo(pipe, &mut flags, none, none, none) == 0
            { return Err(Error::Forbidden); }
            const PIPE_SERVER_END: u32 = 1;
            let ok = if flags & PIPE_SERVER_END != 0 {
                GetNamedPipeClientProcessId(pipe, &mut peer)
            } else {
                GetNamedPipeServerProcessId(pipe, &mut peer)
            };
            if ok == 0 || peer != pid { return Err(Error::Forbidden); }
        }
    }
    if !alive(&owner) { return Err(Error::Forbidden); }
    Ok(owner)
}

fn failure(error: Error) -> &'static [u8] {
    match error {
        Error::Forbidden | Error::Unauthorized | Error::BadQuery | Error::NoRelease => DENIED,
        Error::BadSource | Error::ReplayMismatch => BAD_SOURCE,
        _ => UNAVAILABLE,
    }
}

impl Pipe {
    pub(super) fn start(self, service: Arc<Service<Policy>>) -> Result<(), Error> {
        std::thread::Builder::new().name("desktop-position".into()).spawn(move || {
            let mut input = io::stdin().lock();
            let mut line = Vec::new();
            // A policy mismatch retires this grant until the next handshake.
            // A denied subject alone must not retire other approved positions.
            let valid = || service.initial_policy().is_ok()
                && Policy::read(&service.root, &self.access.workspace).as_ref() == Ok(&service.policy);
            let mut retired = false;
            loop {
                line.clear();
                let mut limited = (&mut input).take(REQUEST as u64);
                match limited.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if !alive(&self.parent) { break; }
                retired = retired || !valid();
                let mut response = if retired { Err(Error::Forbidden) }
                    else { self.access.respond(&service, &line) };
                if !retired && !valid() {
                    retired = true;
                    response = Err(Error::Forbidden);
                }
                let bytes = match &response {
                    Ok(bytes) => bytes.as_slice(),
                    Err(error) => failure(*error),
                };
                if !alive(&self.parent) { break; }
                let mut output = io::stdout().lock();
                if output.write_all(bytes).and_then(|()| output.flush()).is_err() { break; }
                // Never interpret an oversized frame's tail as another request.
                if !line.ends_with(b"\n") { break; }
            }
        }).map_err(|_| Error::Internal)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn policy() -> Policy {
        serde_json::from_value(json!({
            "workspace":"w", "replay":false, "approved":{"a":"a".repeat(64)}
        })).unwrap()
    }

    fn item(file: &str, entity: &str) -> Value {
        let args = [decimal(file).unwrap(), decimal(entity).unwrap()];
        json!({"file":file,"entity":entity,"honey_id":wire::handle("w","a","R04",&args).unwrap()})
    }

    fn settings(items: Vec<Value>) -> Value {
        json!({"workspace":"w","release":"a","approved":items})
    }

    fn call(target: &str, site: &str, callee: &str) -> Value {
        let args = [target, site, callee].map(|raw| decimal(raw).unwrap());
        json!({"target":target, "site":site, "callee":callee,
            "honey_id":wire::handle("w","a","R18",&args).unwrap()})
    }

    #[test]
    fn call_grants_require_one_exclusive_mode_and_exact_r18_identity() {
        let parse = |raw: Value| Access::parse(&raw.to_string(), &policy());
        let calls = |rows: Vec<Value>| json!({"workspace":"w","release":"a","calls":rows});
        let ids = (0..65).map(|n| call("9", &n.to_string(), &"8".repeat(128))).collect::<Vec<_>>();
        assert!(matches!(parse(calls(ids[..64].to_vec())).unwrap().approved,
            Allowlist::Calls(entries) if entries.len() == 64));
        let row = call("9", "10", "11");
        let position = item("9","10");
        for invalid in [
            calls(vec![]), calls(ids), calls(vec![row.clone(),row.clone()]),
            calls(vec![position.clone()]), settings(vec![row.clone()]),
            json!({"workspace":"w","release":"a","approved":[position],"calls":[row]}),
            json!({"workspace":"w","release":"a","approved":null,"calls":[row]}),
            json!({"workspace":"w","release":"a","approved":[position],"calls":null}),
            json!({"workspace":"w","release":"a","approved":[],"calls":[row]}),
            json!({"workspace":"w","release":"a"}),
            calls(vec![json!(["9","10","11",row["honey_id"]])]),
        ] {
            assert!(parse(invalid).is_err());
        }
        for (key,value) in [
            ("target",json!("09")), ("site",json!(10)), ("callee",json!("8".repeat(129))),
            ("caller",json!("9")), ("entity",json!("10")), ("honey_id",position["honey_id"].clone()),
            ("target",json!("10")), ("callee",json!("12")),
        ] {
            let mut invalid = row.clone();
            invalid[key] = value;
            assert!(parse(calls(vec![invalid])).is_err());
        }
    }

    #[test]
    fn call_request_cannot_cross_subjects_or_reuse_a_position_permission() {
        let a = call("1","2","3");
        let b = call("4","5","6");
        let config = json!({"workspace":"w","release":"a","calls":[a,b]});
        let calls = Access::parse(&config.to_string(), &policy()).unwrap();
        let positions = Access::parse(&settings(vec![item("1","2")]).to_string(), &policy()).unwrap();
        let frame = |mut row: Value| {
            row["workspace"] = json!("w");
            row["release"] = json!("a");
            format!("{row}\n")
        };
        let good = frame(a);
        assert!(matches!(calls.subject(good.as_bytes()), Ok(Subject::Call(_, _))));
        assert!(positions.subject(good.as_bytes()).is_err());
        for bad in [
            frame(item("1","2")), frame(call("1","2","6")), frame(call("2","1","3")),
            good.replace("\"target\"", "\"caller\""), good.replace("\"1\"", "\"4\""),
            good.replace("\"w\"", "\"other\""), good.replace("\"a\"", "\"b\""),
            good.replacen('{', "{\"site\":\"2\",", 1),
            good.replacen('{', "{\"file\":\"1\",", 1),
            good.replacen('{', "{\"offset\":\"0\",", 1),
            good.trim_end().to_owned(),
        ] {
            assert!(calls.subject(bad.as_bytes()).is_err());
        }
        assert!(calls.subject(frame(b).as_bytes()).is_ok());
    }

    #[test]
    fn approvals_are_bounded_and_bound_to_the_actual_handle() {
        let items = (0..65).map(|n|item(&"9".repeat(128), &n.to_string())).collect::<Vec<_>>();
        let good = settings(items[..64].to_vec());
        assert!(matches!(Access::parse(&good.to_string(), &policy()).unwrap().approved,
            Allowlist::Positions(entries) if entries.len() == 64));
        for raw in ["", "01", "+1", "-1", " 1", "1.0", "1e2", "１", &"1".repeat(129)] {
            assert!(decimal(raw).is_err());
        }
        let row = item("1","2");
        for bad in [
            settings(vec![]), settings(items), settings(vec![row.clone(),row.clone()]),
            settings(vec![json!(["1","2",row["honey_id"]])]),
            settings(vec![json!({"file":"1","entity":"3","honey_id":row["honey_id"]})]),
            settings(vec![json!({"file":"1","entity":"2","honey_id":row["honey_id"],"source":"x"})]),
            json!({"workspace":"other","release":"a","approved":[row]}),
            json!({"workspace":"w","release":"b","approved":[row]}),
            json!(["w","a",[row]]),
        ] {
            assert!(Access::parse(&bad.to_string(), &policy()).is_err());
        }
        let duplicate = good.to_string().replacen('{', "{\"release\":\"a\",", 1);
        assert!(Access::parse(&duplicate, &policy()).is_err());
    }

    #[test]
    fn only_an_exact_single_line_subject_is_allowed() {
        let config = settings(vec![item("1","2"), item("3","4")]);
        let access = Access::parse(&config.to_string(), &policy()).unwrap();
        let frame = |mut row: Value| {
            row["workspace"] = json!("w");
            row["release"] = json!("a");
            format!("{row}\n")
        };
        let good = frame(item("1","2"));
        assert!(access.subject(good.as_bytes()).is_ok());
        for bad in [
            frame(item("1","4")), frame(item("2","1")), good.trim_end().to_owned(),
            format!("{good}{good}"), good.replace("\"w\"", "\"x\""),
            good.replace("\"a\"", "\"b\""), good.replace("\"1\"", "1"),
            good.replace("\"1\"", "\"01\""), good.replace("\"1\"", "\"3\""),
            good.replacen('{', "{\"file\":\"1\",", 1),
            good.replacen('{', "{\"path\":\"secret\",", 1),
            good.replacen('{', &format!("{{{}", " ".repeat(REQUEST)), 1),
        ] {
            assert!(access.subject(bad.as_bytes()).is_err());
        }
        assert_eq!(failure(Error::BadQuery), DENIED);
        assert_eq!(failure(Error::ReplayMismatch), BAD_SOURCE);
        assert_eq!(failure(Error::Timeout), UNAVAILABLE);
    }
}
