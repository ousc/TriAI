//! Best-effort display only. The local account can report activity; it cannot
//! add facts, authorize a query, select the window, or supply display text.
use crate::{origin, service::Bridge};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{Emitter, EventTarget, WebviewWindow};
use triai_daemon::instance::Instance;

#[cfg(unix)]
use std::os::unix::{fs::DirBuilderExt, net::UnixStream as Stream};
#[cfg(windows)]
use triai_daemon::instance::ServerPipe as Stream;

const FRAME_LIMIT: usize = 2048;
const DEADLINE: Duration = Duration::from_millis(150);
const RETRY: Duration = Duration::from_millis(500);

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Activity {
    #[serde(skip_serializing)]
    workspace: String,
    release: String,
    session: String,
    id: String,
    op: String,
    phase: String,
    ms: u32,
    client: String,
}

fn decode(bytes: &[u8], workspace: &str) -> Option<Activity> {
    let bytes = bytes.strip_suffix(b"\n")?;
    if !bytes.starts_with(b"{") || bytes.contains(&b'\n') || bytes.contains(&b'\r') {
        return None;
    }
    let item: Activity = serde_json::from_slice(bytes).ok()?;
    let decimal = |s: &str| (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    (item.workspace == workspace
        && (1..=256).contains(&item.release.len())
        && item.release.trim() == item.release
        && !item.release.chars().any(char::is_control)
        && decimal(&item.session)
        && decimal(&item.id)
        && matches!(
            item.op.as_str(),
            "search" | "references" | "calls" | "trace" | "impact" | "query" | "explain"
        )
        && matches!(
            item.phase.as_str(),
            "start" | "done" | "failed" | "cancelled"
        )
        && item.ms <= 3_600_000
        && matches!(item.client.as_str(), "codex" | "claude" | "cursor" | "mcp"))
    .then_some(item)
}

// One short connection per frame. One absolute budget also bounds senders
// that dribble bytes forever. Never spawn a thread or grow a buffer per peer.
fn receive(mut stream: Stream, workspace: &str) -> Option<Activity> {
    #[cfg(unix)]
    stream.set_nonblocking(false).ok()?;
    let deadline = Instant::now() + DEADLINE;
    let mut bytes = [0u8; FRAME_LIMIT];
    let mut used = 0;
    while used < bytes.len() {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        stream.set_read_timeout(Some(remaining)).ok()?;
        let n = stream.read(&mut bytes[used..]).ok()?;
        if n == 0 || Instant::now() > deadline {
            return None;
        }
        if bytes[used..used + n].contains(&b'\n') {
            return decode(&bytes[..used + n], workspace);
        }
        used += n;
    }
    None
}

fn prepare(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    match builder.create(path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        other => other?,
    }
    // Instance checks owner, directory permissions and peer credentials.
    // Reject a pre-existing link before the Unix implementation canonicalizes.
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn listen(
    path: &Path,
    window: &WebviewWindow,
    bridge: &Bridge,
    grant: (&str, &str),
    stopped: &AtomicBool,
) -> io::Result<()> {
    prepare(path)?;
    #[cfg(unix)]
    let listener = {
        let listener = Instance::acquire(path)?;
        listener.set_nonblocking(true)?;
        listener
    };
    // Same named pipe, owner lock and SID checks, with cancellable reads.
    #[cfg(windows)]
    let listener = Instance::acquire_overlapped(path)?;
    let current = || !stopped.load(Ordering::Acquire) && bridge.grant() == Some(grant);
    let mut budget = 0u32;
    let mut interval = Instant::now();
    while current() {
        #[cfg(unix)]
        let incoming = listener.accept();
        #[cfg(windows)]
        let incoming = listener.accept_timeout(DEADLINE);
        let peer = match incoming {
            Ok(peer) => peer,
            Err(e) if e.kind() == ErrorKind::TimedOut => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock
                        | ErrorKind::Interrupted
                        | ErrorKind::PermissionDenied
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::BrokenPipe
                ) =>
            {
                thread::sleep(Duration::from_millis(25));
                continue;
            }
            Err(e) => return Err(e),
        };
        // Bound both parsing and main-window notifications during a flood.
        if interval.elapsed() >= Duration::from_secs(1) {
            interval = Instant::now();
            budget = 0;
        }
        if budget >= 256 {
            drop(peer);
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        budget += 1;
        let Some(event) = receive(peer.into_stream(), grant.0) else {
            continue;
        };
        if !current() {
            break;
        }
        if window
            .url()
            .is_ok_and(|url| origin::allows(window.label(), &url))
            && current()
        {
            let _ = window.emit_to(
                EventTarget::webview_window(origin::MAIN),
                "triai-mcp-activity",
                event,
            );
        }
    }
    Ok(())
}

pub(crate) fn attach(window: &WebviewWindow, bridge: Arc<Bridge>, app_data_dir: PathBuf) {
    if window.label() != origin::MAIN
        || !cfg!(feature = "custom-protocol")
        || cfg!(feature = "offline-smoke")
    {
        return;
    }
    let stopped = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            stop.store(true, Ordering::Release);
        }
    });
    let window = window.clone();
    let _ = thread::Builder::new()
        .name("triai-mcp-activity".into())
        .spawn(move || {
            let path = app_data_dir.join("live");
            while !stopped.load(Ordering::Acquire) {
                // Installation can start without a grant and promote the same
                // window later. A changed grant drops the old listener and peers.
                if let Some(grant) = bridge.grant() {
                    let _ = listen(&path, &window, &bridge, grant, &stopped);
                }
                thread::sleep(RETRY);
            }
        });
}
