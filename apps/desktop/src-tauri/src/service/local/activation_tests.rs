//! A Linux child must own the listener: a UnixStream pair created before
//! spawning would report the test parent as its peer, even after inheritance.
use super::{Bridge, Hello, Instance, MAX_FRAME, Request, Response, VERSION, read_frame, write_frame};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Read,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MODE: &str = "TRIAI_TEST_ACTIVATION_PEER";
const WAIT: Duration = Duration::from_secs(8);

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ready() {
        assert!(Instant::now() < deadline, "activation fixture timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn frame(id: &str) -> Value {
    json!({"id":id,"op":"context","args":{"workspace":"w","release":"a"}})
}

fn result() -> Value {
    json!({"workspace":"w","release":"a","rule_version":"triai/1",
        "targets":[],"snapshots":[],"changes":[]})
}

// Run only as a subprocess of a fixture below, using its private working
// directory. The normal test harness has no activation peer to serve.
#[test]
#[ignore = "subprocess peer for the activation tests"]
fn peer_process() {
    let Ok(mode) = env::var(MODE) else { return };
    assert_eq!(fs::read_to_string("mode").unwrap(), mode);
    let listener = Instance::acquire(env::current_dir().unwrap()).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write("ready", []).unwrap();
    let mut incoming = None;
    until(|| {
        match listener.accept() {
            Ok(peer) => incoming = Some(peer.into_stream()),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return false,
            Err(e) => panic!("fixture accept: {e}"),
        }
        true
    });
    let mut socket = incoming.unwrap();
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    if mode == "unrelated" {
        let mut byte = [0u8];
        if let Ok(0) = socket.read(&mut byte) {
            fs::write("untouched", []).unwrap();
        }
        return;
    }
    let hello: Hello = read_frame(&mut socket, 256).unwrap();
    assert_eq!(hello.protocol, VERSION);
    write_frame(&mut socket, &Hello {protocol: VERSION, max_frame: MAX_FRAME}, 256).unwrap();
    let request: Request = read_frame(&mut socket, MAX_FRAME).unwrap();
    assert_eq!(request.op, "context");
    assert_eq!(request.args, frame("1")["args"]);
    fs::write("pending", []).unwrap();
    if mode == "stall" {
        thread::sleep(WAIT);
        return;
    }
    let mut context = result();
    match mode.as_str() {
        "workspace" | "release" | "rule_version" | "snapshots" => context[mode.as_str()] = json!("wrong"),
        "ok" => {}
        _ => panic!("unknown activation test mode"),
    }
    let reply = Response::Success { id: request.id, result: context };
    write_frame(&mut socket, &reply, MAX_FRAME).unwrap();
    // Accept exactly one connection. A fresh connection for the first read
    // would lose the grant, so close the listening endpoint after the probe.
    drop(listener);
    while let Ok(request) = read_frame::<Request>(&mut socket, MAX_FRAME) {
        assert_eq!(request.op, "context");
        let reply = Response::Success {id: request.id, result: result()};
        write_frame(&mut socket, &reply, MAX_FRAME).unwrap();
    }
    // EOF alone must not be mistaken for reaping the process.
    thread::sleep(WAIT);
}

struct Peer {
    dir: tempfile::TempDir,
    process: Option<Child>,
    pid: u32,
}
impl Peer {
    fn start(mode: &str) -> Self {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.path().join("mode"), mode).unwrap();
        let module = module_path!().split_once("::").unwrap().1;
        let mut command = Command::new(env::current_exe().unwrap());
        command.current_dir(dir.path()).env_clear().env(MODE, mode)
            .args(["--ignored", "--exact", &format!("{module}::peer_process"), "--test-threads=1"])
            .process_group(0).stdin(Stdio::null()).stdout(Stdio::null());
        if let Some(libs) = env::var_os("LD_LIBRARY_PATH") {
            command.env("LD_LIBRARY_PATH", libs);
        }
        let child = command.spawn().unwrap();
        let mut peer = Self {dir, pid:child.id(), process:Some(child)};
        until(|| {
            assert!(peer.process.as_mut().unwrap().try_wait().unwrap().is_none());
            peer.path().join("ready").exists()
        });
        peer
    }

    fn path(&self) -> &Path { self.dir.path() }

    fn activate(&mut self, bridge: &Bridge) -> Result<(), &'static str> {
        bridge.activate(self.path().to_owned(), "w".into(), "a", self.process.take().unwrap())
    }

    fn reaped(&self) {
        let child = std::path::PathBuf::from(format!("/proc/{}", self.pid));
        until(|| !child.try_exists().unwrap());
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(child) = &mut self.process {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn grants_only_after_validation_reuses_socket_and_reaps_on_disconnect() {
    let bridge = Bridge::configured(None, None);
    let mut owner = Peer::start("ok");
    assert!(bridge.grant().is_none());
    owner.activate(&bridge).unwrap();
    let (workspace, generation) = bridge.grant().unwrap();
    assert_eq!(workspace, "w");
    let mut other = Peer::start("ok");
    assert!(other.activate(&bridge).is_err());
    other.reaped();
    assert_eq!(bridge.grant(), Some(("w", generation)));
    let read = bridge.prepare_read(frame("1")).unwrap();
    assert_eq!(read().unwrap(), json!({"id":"1","result":result()}));
    let queued = bridge.prepare_read(frame("2")).unwrap();
    bridge.disconnect();
    owner.reaped();
    assert!(queued().is_err());
    assert!(bridge.grant().is_none());
    assert!(bridge.prepare_read(frame("3")).is_err());
    let mut late = Peer::start("ok");
    assert!(late.activate(&bridge).is_err());
    late.reaped();
}

#[test]
fn drop_reaps_even_when_a_reserved_read_holds_the_session() {
    let bridge = Bridge::configured(None, None);
    let mut peer = Peer::start("ok");
    peer.activate(&bridge).unwrap();
    let queued = bridge.prepare_read(frame("4")).unwrap();
    drop(bridge);
    peer.reaped();
    assert!(queued().is_err());
}

#[test]
fn mismatched_context_never_grants_or_leaves_a_child() {
    for field in ["workspace", "release", "rule_version", "snapshots"] {
        let bridge = Bridge::configured(None, None);
        let mut peer = Peer::start(field);
        assert!(peer.activate(&bridge).is_err());
        assert!(peer.path().join("pending").exists());
        assert!(bridge.grant().is_none());
        assert!(bridge.prepare_read(frame("1")).is_err());
        peer.reaped();
    }
}

#[test]
fn a_same_account_listener_is_not_the_launched_child() {
    let bridge = Bridge::configured(None, None);
    let mut listener = Peer::start("unrelated");
    let mut owned = Peer::start("ok");
    let child = owned.process.take().unwrap();
    assert!(bridge.activate(listener.path().to_owned(), "w".into(), "a", child).is_err());
    assert!(bridge.grant().is_none());
    owned.reaped();
    // The unrelated service received no hello or workspace data and was
    // not killed by Bridge. Its clean exit is still ours to collect.
    assert!(listener.process.take().unwrap().wait().unwrap().success());
    assert!(listener.path().join("untouched").exists());
}

#[test]
fn configured_service_keeps_its_grant_and_is_not_owned_by_the_window() {
    let mut independent = Peer::start("ok");
    let bridge = Bridge::configured(Some(independent.path().to_owned()), Some("w".into()));
    let original = bridge.grant().unwrap();
    let mut candidate = Peer::start("ok");
    assert!(candidate.activate(&bridge).is_err());
    candidate.reaped();
    assert_eq!(bridge.grant(), Some(original));
    let read = bridge.prepare_read(frame("3")).unwrap();
    assert_eq!(read().unwrap(), json!({"id":"3","result":result()}));
    bridge.disconnect();
    assert!(independent.process.as_mut().unwrap().try_wait().unwrap().is_none());
}

#[test]
fn disconnect_during_context_probe_does_not_wait_for_an_io_timeout() {
    let bridge = Bridge::configured(None, None);
    let mut owner = Peer::start("stall");
    let mut competing = Peer::start("ok");
    let pending = owner.path().join("pending");
    thread::scope(|scope| {
        let worker = scope.spawn(|| owner.activate(&bridge));
        until(|| pending.exists());
        assert!(bridge.grant().is_none());
        assert!(bridge.prepare_read(frame("1")).is_err());
        assert!(competing.activate(&bridge).is_err());
        competing.reaped();
        let start = Instant::now();
        bridge.disconnect();
        assert!(worker.join().unwrap().is_err());
        assert!(start.elapsed() < WAIT / 2);
    });
    assert!(bridge.grant().is_none());
    owner.reaped();
}
