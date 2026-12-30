//! Best-effort, process-local queue. No arguments, request IDs, paths, error
//! text or results cross this boundary. A missing desktop costs no RPC retries.
use std::{
    collections::VecDeque,
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::Instant,
};
use triai_cli::{client::ClientError, local};
use triai_daemon::{instance::Instance, protocol::Error};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A display hint only. Never use the client-provided name to grant access.
pub(super) fn label(name: &str) -> &'static str {
    if name.len() > 64 {
        return "mcp";
    }
    match name.trim().to_ascii_lowercase().as_str() {
        "codex" | "codex-cli" | "codex_cli_rs" | "codex-mcp-client" | "codex_desktop" => "codex",
        "claude" | "claude code" | "claude-code" | "claude-ai" => "claude",
        "cursor" | "cursor-ide" | "cursor-vscode" => "cursor",
        _ => "mcp",
    }
}

struct Call {
    workspace: Arc<str>,
    release: String,
    client: &'static str,
    op: &'static str,
    id: u64,
    started: Instant,
}

struct Event {
    call: Arc<Call>,
    phase: &'static str,
    ms: u128,
}

impl Event {
    fn line(&self) -> Vec<u8> {
        let call = &self.call;
        let value = serde_json::json!({
            "workspace": call.workspace.as_ref(),
            "release": call.release,
            "session": std::process::id().to_string(),
            "id": call.id.to_string(),
            "op": call.op,
            "phase": self.phase,
            "ms": self.ms,
            "client": call.client,
        });
        let mut line = value.to_string().into_bytes();
        line.push(b'\n');
        line
    }
}

#[derive(Clone)]
pub(super) struct Sender(SyncSender<Event>, Arc<Mutex<VecDeque<String>>>);

impl Sender {
    pub(super) fn spawn() -> Option<Self> {
        let (tx, rx) = sync_channel::<Event>(64);
        std::thread::Builder::new()
            .name("triai-live".into())
            .spawn(move || {
                let Ok(data) = local::desktop_data() else { return };
                let root = data.join("live");
                for event in rx {
                    // Do not replay stale activity after a blocked pipe reopens.
                    if event.call.started.elapsed().as_millis().saturating_sub(event.ms) > 2000 {
                        continue;
                    }
                    let Ok(peer) = Instance::connect(&root) else { continue };
                    let mut stream = peer.into_stream();
                    #[cfg(unix)]
                    if stream.set_write_timeout(Some(std::time::Duration::from_millis(100))).is_err() {
                        continue;
                    }
                    let _ = stream.write_all(&event.line());
                }
            })
            .ok()?;
        Some(Self(tx, Arc::default()))
    }

    // Only successful daemon responses populate these names. This cache is
    // exclusively a telemetry filter; every query still requires authorization.
    pub(super) fn remember(&self, release: &str) {
        if release.is_empty() || release.len() > 256 || release.chars().any(char::is_control) {
            return;
        }
        if let Ok(mut seen) = self.1.try_lock() {
            seen.retain(|id| id != release);
            seen.push_front(release.to_owned());
            seen.truncate(8);
        }
    }

    pub(super) fn known(&self, release: &str) -> bool {
        self.1.try_lock().is_ok_and(|seen| seen.iter().any(|id| id == release))
    }

    pub(super) fn start(
        &self,
        workspace: &Arc<str>,
        release: &str,
        op: &str,
        client: &'static str,
        completed_since: Option<Instant>,
    ) -> Option<Running> {
        let op = triai_cli::client::TOOLS.into_iter().find(|&name| name == op && name != "context")?;
        if release.is_empty() || release.len() > 256 || release.chars().any(char::is_control) {
            return None;
        }
        let call = Arc::new(Call {
            workspace: workspace.clone(),
            release: release.to_owned(),
            client,
            op,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            started: completed_since.unwrap_or_else(Instant::now),
        });
        if completed_since.is_none() {
            self.0.try_send(Event { call: call.clone(), phase: "start", ms: 0 }).ok()?;
        }
        Some(Running { sender: self.clone(), call })
    }
}

pub(super) struct Running {
    sender: Sender,
    call: Arc<Call>,
}

impl Running {
    pub(super) fn finish(self, result: Result<(), ClientError>) {
        let phase = match result {
            Ok(()) => "done",
            Err(ClientError::Tool(Error::Cancelled)) => "cancelled",
            Err(_) => "failed",
        };
        let ms = self.call.started.elapsed().as_millis().min(3_600_000);
        let _ = self.sender.0.try_send(Event { call: self.call, phase, ms });
    }
}
