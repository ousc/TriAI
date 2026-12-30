//! Short-lived diagnostic peer for the installed desktop endpoint.
//! No agent profiles, arbitrary methods, paths or transport replies cross IPC.
use crate::{service::Bridge, setup::Session};
#[cfg(unix)]
use rustix::fs::{Mode, OFlags, fcntl_setfl, open};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs::File,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    path::Path, process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Mutex, time::{Duration, Instant},
};

static ACTIVE: Mutex<()> = Mutex::new(());
const PIN: Option<&str> = option_env!("TRIAI_INSTALLED_CLI_SHA256");
const INVALID: &str = "BAD_FRAME";
const OFFLINE: &str = "UNAVAILABLE";
type Reply<T> = Result<T, &'static str>;

fn digest(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn enabled() -> bool {
    crate::setup::installed_host() && PIN.is_some_and(digest) && env::var_os("TRIAI_INITIAL_HOST").is_none()
        && env::var_os("TRIAI_STORE").is_none()
}

#[cfg(unix)]
fn verified(path: &Path, expected: &str, executable: bool) -> Reply<File> {
    let uid = rustix::process::geteuid().as_raw();
    let trusted = |owner| owner == uid || owner == 0;
    for dir in path.ancestors().skip(1) {
        let m = dir.symlink_metadata().map_err(|_| "INSTALLATION")?;
        if !m.is_dir() || !trusted(m.uid()) ||
            (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
        { return Err("INSTALLATION"); }
    }
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
    let mut file = File::from(open(path, flags, Mode::empty()).map_err(|_| "INSTALLATION")?);
    let m = file.metadata().map_err(|_| "INSTALLATION")?;
    let limit = if executable { 1 << 30 } else { 1 << 20 };
    if !m.is_file() || !trusted(m.uid()) || m.nlink() != 1 || m.mode() & 0o6022 != 0
        || executable && m.mode() & 0o111 == 0 || m.len() == 0 || m.len() > limit
    { return Err("INSTALLATION"); }
    let mut hasher = Sha256::new();
    let mut bytes = [0; 65536];
    let mut input = (&mut file).take(m.len()+1);
    let mut count = 0;
    loop {
        let n = input.read(&mut bytes).map_err(|_| "INSTALLATION")?;
        if n == 0 { break; }
        count += n as u64;
        hasher.update(&bytes[..n]);
    }
    let end = file.metadata().map_err(|_| "INSTALLATION")?;
    if count != m.len() || (m.ctime(),m.ctime_nsec()) != (end.ctime(),end.ctime_nsec())
        || format!("{:x}",hasher.finalize()) != expected
    { return Err("INSTALLATION"); }
    Ok(file)
}

#[cfg(windows)]
fn verified(path: &Path, expected: &str, executable: bool) -> Reply<Vec<File>> {
    // Hold every component, including the executable, without delete/write
    // sharing. The native policy checks local volume and rejects reparse points.
    let pins = triai_daemon::windows_policy::pin_resource(path).map_err(|_| "INSTALLATION")?;
    let file = pins.last().ok_or("INSTALLATION")?;
    let size = file.metadata().map_err(|_| "INSTALLATION")?.len();
    let limit = if executable { 1 << 30 } else { 1 << 20 };
    if size == 0 || size > limit { return Err("INSTALLATION"); }
    let mut hash = Sha256::new();
    let count = std::io::copy(&mut file.take(size + 1), &mut hash).map_err(|_| "INSTALLATION")?;
    if count != size || format!("{:x}", hash.finalize()) != expected { return Err("INSTALLATION"); }
    Ok(pins)
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Peer<'a> {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    deadline: Instant,
    live: &'a dyn Fn() -> bool,
}

impl Peer<'_> {
    fn guard(&self) -> Reply<()> {
        if !(self.live)() { return Err("UNAUTHORIZED"); }
        if Instant::now() >= self.deadline { return Err("TIMEOUT"); }
        Ok(())
    }
    fn send(&mut self, value: Value) -> Reply<()> {
        self.guard()?;
        writeln!(self.input,"{value}").map_err(|_| OFFLINE)
    }
    fn request(&mut self, id: u64, method: &str, params: Value) -> Reply<Value> {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        let mut line = Vec::new();
        loop {
            self.guard()?;
            match (&mut self.output).take(1048577 - line.len() as u64).read_until(b'\n', &mut line) {
                Ok(0) => return Err(OFFLINE),
                Ok(_) if line.len() > 1048576 || line.last() != Some(&b'\n') => return Err(INVALID),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => return Err(OFFLINE),
            }
        }
        let reply: Value = serde_json::from_slice(&line).map_err(|_| INVALID)?;
        if reply["jsonrpc"] != "2.0" || reply["id"] != id || reply.get("error").is_some()
            || !reply["result"].is_object() { return Err(INVALID); }
        Ok(reply["result"].clone())
    }
    fn handshake(&mut self, workspace: &str, release: &str) -> Reply<()> {
        let init = self.request(1,"initialize",json!({
            "protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"triai-desktop","version":env!("CARGO_PKG_VERSION")}
        }))?;
        if init["protocolVersion"] != "2025-06-18" || init["serverInfo"]["name"] != "triai"
            || !init["capabilities"]["tools"].is_object() { return Err(INVALID); }
        self.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        let list = self.request(2,"tools/list",json!({}))?;
        let tools = list["tools"].as_array().ok_or(INVALID)?;
        let required = ["triai_context","triai_search","triai_references","triai_calls",
            "triai_trace","triai_impact","triai_query","triai_explain"];
        if tools.len()!=required.len() || !list["nextCursor"].is_null()
            || required.iter().any(|name| !tools.iter().any(|tool| tool["name"] == *name
                && tool["annotations"]["readOnlyHint"] == true
                && tool["annotations"]["openWorldHint"] == false
                && tool["inputSchema"]["additionalProperties"] == false
                && tool["outputSchema"]["type"] == "object")) { return Err(INVALID); }
        let call = self.request(3,"tools/call",json!({
            "name":"triai_context","arguments":{"workspace":workspace,"release":release}
        }))?;
        if call["isError"] == true {
            return Err(match call["content"][0]["text"].as_str() {
                Some("FORBIDDEN" | "UNAUTHORIZED") => "FORBIDDEN",
                Some("NO_RELEASE") => "NO_RELEASE",
                Some("TIMEOUT") => "TIMEOUT",
                Some("BUSY") => "BUSY",
                _ => OFFLINE,
            });
        }
        let result = &call["structuredContent"];
        if result["workspace"] != workspace || result["release"] != release
            || result["rule_version"] != "triai/1" { return Err(INVALID); }
        self.guard()
    }
}

pub fn check(bridge: &Bridge, session: &Session, data: &Path,
             (workspace,generation,release): (String,String,String)) -> Reply<Value> {
    let _lock = ACTIVE.try_lock().map_err(|_| "BUSY")?;
    let live = || session.reader_ready() && bridge.grant() == Some((workspace.as_str(), generation.as_str()));
    if !live() || !enabled() || !workspace.strip_prefix("local-").is_some_and(digest)
        || !data.is_absolute() || !data.ends_with("com.ousc.triai") { return Err("FORBIDDEN"); }
    let exe = env::current_exe().map_err(|_| OFFLINE)?;
    let bin = exe.parent().filter(|p| p.is_absolute()).ok_or("INSTALLATION")?;
    let data_root = data.parent().ok_or("FORBIDDEN")?;
    #[cfg(target_os = "linux")]
    let skill = {
        if !exe.ends_with("bin/triai-desktop") { return Err("INSTALLATION"); }
        bin.parent().ok_or("INSTALLATION")?.join("share/triai/skills/triai")
    };
    #[cfg(target_os = "macos")]
    let skill = {
        if !exe.ends_with("triAI.app/Contents/MacOS/triai-desktop") { return Err("INSTALLATION"); }
        bin.parent().ok_or("INSTALLATION")?.join("Resources/staged/assets/integrations/skills/triai")
    };
    #[cfg(windows)]
    let skill = {
        if !exe.ends_with("triai-desktop.exe") { return Err("INSTALLATION"); }
        bin.join("staged/assets/integrations/skills/triai")
    };
    let files: [(&str, &[u8]);2] = [
        ("SKILL.md",include_bytes!("../../../../integrations/skills/triai/SKILL.md")),
        ("references/queries.json",include_bytes!("../../../../integrations/skills/triai/references/queries.json")),
    ];
    let bundled = files.iter().all(|(file,bytes)| {
        verified(&skill.join(file), &format!("{:x}",Sha256::digest(bytes)),false).is_ok()
    });
    if !live() { return Err("UNAUTHORIZED"); }
    // No PATH lookup, shell or inherited store/permission overrides.
    let program = bin.join(if cfg!(windows) { "triai.exe" } else { "triai" });
    let image = verified(&program, PIN.ok_or("INSTALLATION")?, true)?;
    #[cfg(target_os = "macos")]
    let held = image.metadata().map_err(|_| "INSTALLATION")?;
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut cmd = Command::new(format!("/proc/self/fd/{}", image.as_raw_fd()));
        cmd.env_clear().env("XDG_DATA_HOME", data_root).current_dir("/");
        if let Some(config)=std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from)
            .filter(|p|p.is_absolute()).or_else(|| std::env::home_dir().map(|h|h.join(".config"))) {
            cmd.env("XDG_CONFIG_HOME",config);
        }
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        if !data_root.ends_with("Library/Application Support") { return Err("FORBIDDEN"); }
        let home = data_root.parent().and_then(Path::parent).ok_or("FORBIDDEN")?;
        let mut cmd = Command::new(&program);
        cmd.env_clear().env("HOME", home).current_dir("/");
        cmd
    };
    #[cfg(windows)]
    let mut command = {
        use std::{ffi::OsString, os::windows::{ffi::OsStringExt, process::CommandExt}};
        use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
        let mut root = vec![0u16; 32768];
        // SAFETY: the buffer is writable and its size is in UTF-16 units.
        let len = unsafe { GetSystemWindowsDirectoryW(root.as_mut_ptr(), root.len() as u32) } as usize;
        if !(3..root.len()).contains(&len) || root[len] != 0 || root[..len].contains(&0)
            || !u8::try_from(root[0]).is_ok_and(|v| v.is_ascii_alphabetic())
            || root[1..3] != [58, 92]
        { return Err("INSTALLATION"); }
        let windows = OsString::from_wide(&root[..len]);
        let mut cmd = Command::new(&program);
        cmd.env_clear().env("SystemRoot", &windows).env("windir", &windows)
            .env("APPDATA", data_root).current_dir(bin)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        cmd
    };
    if !live() { return Err("UNAUTHORIZED"); }
    let mut child = Process(command.args(["mcp","--desktop",&workspace])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| OFFLINE)?);
    #[cfg(target_os = "macos")]
    {
        let current = program.symlink_metadata().map_err(|_| "INSTALLATION")?;
        let stamp = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec());
        if !current.is_file() || stamp(&held) != stamp(&current) { return Err("INSTALLATION"); }
    }
    let output = child.0.stdout.take().ok_or(OFFLINE)?;
    #[cfg(unix)]
    fcntl_setfl(&output,OFlags::NONBLOCK).map_err(|_| OFFLINE)?;
    let input = child.0.stdin.take().ok_or(OFFLINE)?;
    #[cfg(unix)]
    fcntl_setfl(&input,OFlags::NONBLOCK).map_err(|_| OFFLINE)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut peer = Peer { input, output: BufReader::new(output), live: &live, deadline };
    #[cfg(unix)]
    peer.handshake(&workspace, &release)?;
    #[cfg(windows)]
    {
        // Windows anonymous stdio pipes are blocking. Keep the kill handle on
        // a separate thread so revocation and deadline can interrupt either IO.
        std::thread::scope(|scope| -> Reply<()> {
            let (done, signal) = std::sync::mpsc::channel::<()>();
            let watch = std::thread::Builder::new().spawn_scoped(scope, move || -> Reply<()> {
                let _process = child;
                loop {
                    if !live() { return Err("UNAUTHORIZED"); }
                    if Instant::now() >= deadline { return Err("TIMEOUT"); }
                    match signal.recv_timeout(Duration::from_millis(20)) {
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        _ => return Ok(()),
                    }
                }
            }).map_err(|_| OFFLINE)?;
            let result = peer.handshake(&workspace, &release);
            drop(done);
            watch.join().map_err(|_| OFFLINE)??;
            result
        })?;
    }
    drop(image);
    Ok(json!({"workspace":workspace,"generation":generation,"release":release,"bundled":bundled}))
}
