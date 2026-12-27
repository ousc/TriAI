//! A private management channel passed by the trusted desktop launcher.
//! No repository name, URL or workspace option can create a management grant.
use crate::{boundary, policy, service::Bridge};
use serde_json::Value;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use triai_daemon::{
    protocol::{Error, Request, Response, local::{LocalInput, LocalOutput}},
    repository_sync::{Action, OP},
};

mod directory;
mod publication;
mod source;

type Reply<T> = Result<T, &'static str>;

enum Operation {
    Sync(Request),
    Task { id: String, op: String, input: LocalInput },
    Source(Request),
    Directory(Request),
    Publication(Request),
}

fn task_output(id: String, op: &str, reply: Result<LocalOutput, Error>) -> Result<Response, Error> {
    match reply {
        Ok(output) => {
            let mut value = serde_json::to_value(output).map_err(|_| Error::BadFrame)?;
            if value["op"] != op || !value["data"].is_object() {
                return Err(Error::BadFrame);
            }
            Ok(Response::Success { id, result: value["data"].take() })
        }
        Err(e @ (Error::BadFrame | Error::BadProtocol)) => Err(e),
        Err(error) => Ok(Response::Failure { id, error }),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
struct Port {
    client: std::sync::Mutex<triai_daemon::repository_sync::port::Client>,
    shutdown: std::os::unix::net::UnixStream,
}

pub struct Repositories {
    binding: Option<Binding>,
    retired: AtomicBool,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    port: Option<Port>,
}

struct Binding {
    workspace: String,
    generation: String,
    repository: String,
    source: bool,
    directory: bool,
    publications: bool,
}

impl Binding {
    fn resolve(&self, grant: Option<(&str, &str)>) -> Option<&str> {
        (grant == Some((self.workspace.as_str(), self.generation.as_str())))
            .then_some(self.repository.as_str())
    }
}

#[cfg(target_os = "linux")]
pub fn notify_retired(window: &tauri::WebviewWindow) {
    // A one-way signal with no grant data or script interpolation. The
    // native checks are authoritative, even before the document subscribes.
    let _ = window.eval("window.dispatchEvent(new Event('triai:repositories-retired'))");
}

impl Repositories {
    #[cfg(target_os = "linux")]
    pub fn watch(self: &Arc<Self>, window: &tauri::WebviewWindow) {
        let port = Arc::clone(self);
        let target = window.clone();
        if std::thread::Builder::new().name("triai-management-watch".into()).spawn(move || {
            let Some(connection) = &port.port else { return };
            if crate::management_fd::closed(&connection.shutdown, -1) {
                port.disconnect();
                notify_retired(&target);
            }
        }).is_err() {
            self.disconnect();
            notify_retired(window);
        }
    }

    pub fn inherited(grant: Option<(&str, &str)>) -> Self {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if cfg!(all(feature = "custom-protocol", not(feature = "offline-smoke"))) {
            use triai_daemon::repository_sync::port::Client;
            if let Some((workspace, generation)) = grant.filter(|(w,g)| !w.trim().is_empty() && !g.trim().is_empty()) {
                if let Ok(client) = Client::inherited(workspace) {
                    if let Ok(shutdown) = client.shutdown_handle() {
                        return Self {
                            binding: Some(Binding {
                                workspace: workspace.into(), generation: generation.into(),
                                repository: client.repository().to_owned(),
                                source: client.source_enabled(),
                                directory: client.directory_enabled(),
                                publications: client.publications_enabled(),
                            }),
                            retired: AtomicBool::new(false),
                            port: Some(Port { client: std::sync::Mutex::new(client), shutdown }),
                        };
                    }
                }
            }
        }
        let _ = grant;
        Self {
            binding: None,
            retired: AtomicBool::new(true),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            port: None,
        }
    }

    pub fn granted(&self, grant: Option<(&str, &str)>) -> Option<&str> {
        if self.retired.load(Ordering::Acquire) { None } else { self.binding.as_ref()?.resolve(grant) }
    }

    fn management_enabled(&self, grant: Option<(&str, &str)>) -> bool {
        self.granted(grant).is_some()
    }

    pub fn source_enabled(&self, grant: Option<(&str, &str)>) -> bool {
        self.management_enabled(grant) && self.binding.as_ref().is_some_and(|b| b.source)
    }

    pub fn directory_enabled(&self, grant: Option<(&str, &str)>) -> bool {
        self.management_enabled(grant) && self.binding.as_ref().is_some_and(|b| b.directory)
    }

    pub fn publications_enabled(&self, grant: Option<(&str, &str)>) -> bool {
        self.management_enabled(grant) && self.binding.as_ref().is_some_and(|b| b.publications)
    }

    pub fn disconnect(&self) {
        if self.retired.swap(true, Ordering::AcqRel) { return }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(port) = &self.port {
            let _ = port.shutdown.shutdown(std::net::Shutdown::Both);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn exchange(&self, reader: &Bridge, request: Operation) -> Reply<Response> {
        let port = self.port.as_ref().ok_or("FORBIDDEN")?;
        let mut client = port.client.try_lock().map_err(|err| match err {
            std::sync::TryLockError::WouldBlock => "BUSY",
            std::sync::TryLockError::Poisoned(_) => "UNAVAILABLE",
        })?;
        self.granted(reader.grant()).ok_or("FORBIDDEN")?;
        let response = match request {
            Operation::Sync(req) => client.call(req),
            Operation::Task { id, op, input } => task_output(id, &op, client.jobs(input)),
            Operation::Source(req) => {
                if !self.source_enabled(reader.grant()) || !client.source_enabled() {
                    return Err("FORBIDDEN");
                }
                let reply = source::output(&req, client.source(&req));
                // Only a live host can refuse one witness without retiring the port.
                #[cfg(target_os = "linux")]
                if matches!(&reply, Ok(Response::Failure { error: Error::NoRelease, .. }))
                    && crate::management_fd::closed(&port.shutdown, 0)
                {
                    self.disconnect();
                    return Err("FORBIDDEN");
                }
                reply
            }
            Operation::Directory(req) => {
                if !self.directory_enabled(reader.grant()) || !client.directory_enabled() {
                    return Err("FORBIDDEN");
                }
                return self.finish_directory(directory::output(&req, client.directory(&req)));
            }
            Operation::Publication(req) => {
                if !self.publications_enabled(reader.grant()) || !client.publications_enabled() {
                    return Err("FORBIDDEN");
                }
                let reply = publication::output(&req, client.publication(&req));
                if req.op == "review_queue" {
                    // An unconfigured queue can deny this read on an otherwise
                    // live publication session. Never mask a host shutdown.
                    #[cfg(target_os = "linux")]
                    if crate::management_fd::closed(&port.shutdown, 0) {
                        self.disconnect();
                        return Err("FORBIDDEN");
                    }
                    return self.finish_directory(reply);
                }
                reply
            }
        };
        self.finish_exchange(response)
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    fn finish_directory(&self, response: Result<Response, Error>) -> Reply<Response> {
        // A live launcher can deny a specific release, path or queue without
        // withdrawing management. Transport failures and revocation still
        // retire the port and dispatch rechecks the grant before delivery.
        match response {
            Ok(denied @ Response::Failure { error: Error::Forbidden, .. }) => Ok(denied),
            other => self.finish_exchange(other),
        }
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    fn finish_exchange(&self, response: Result<Response, Error>) -> Reply<Response> {
        // BAD_SOURCE is a reply about this witness. Preserve the grant for a retry.
        let response = response.map_err(|err| match err {
            triai_daemon::protocol::Error::Forbidden | triai_daemon::protocol::Error::Unauthorized =>
                "FORBIDDEN",
            _ => "UNAVAILABLE",
        });
        if matches!(&response, Err(_) | Ok(Response::Failure {
            error: triai_daemon::protocol::Error::Forbidden | triai_daemon::protocol::Error::Unauthorized,
            ..
        })) {
            self.disconnect();
        }
        response
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn exchange(&self, _: &Bridge, _: Operation) -> Reply<Response> { Err("FORBIDDEN") }
}

impl Drop for Repositories {
    fn drop(&mut self) { self.disconnect() }
}

fn parse(frame: &Value, workspace: &str, repository: &str) -> Reply<Request> {
    let req: Request = serde_json::from_value(frame.clone()).map_err(|_| "BAD_FRAME")?;
    if req.op != OP || !req.valid_id() ||
        !req.id.strip_prefix("sync-").is_some_and(policy::request_id) {
        return Err("BAD_FRAME");
    }
    if req.args["workspace"] != workspace || req.args["repository"] != repository {
        return Err("FORBIDDEN");
    }
    let mut fields = req.args.as_object().ok_or("BAD_FRAME")?.clone();
    fields.remove("workspace");
    fields.remove("repository");
    let revision = fields.remove("revision");
    let count = fields.len();
    let action: Action = serde_json::from_value(Value::Object(fields)).map_err(|_| "BAD_FRAME")?;
    // Tagged unit variants otherwise ignore unrecognized arguments.
    if matches!(action, Action::Status | Action::Sync | Action::Cancel) && count != 1 {
        return Err("BAD_FRAME");
    }
    match (action, revision) {
        (Action::Status, None) => (),
        (Action::Status, Some(_)) => return Err("BAD_FRAME"),
        (_, Some(Value::String(value))) if value.parse::<u64>().is_ok_and(|n| n.to_string()==value) => (),
        _ => return Err("BAD_FRAME"),
    }
    Ok(req)
}

fn decimal(text: &str) -> bool {
    text.parse::<u64>().is_ok_and(|n| n.to_string() == text)
}

fn job_id(text: &str) -> bool {
    let Some((hash, suffix)) = text.strip_prefix('j').and_then(|s| s.split_once('-')) else {
        return false;
    };
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        && suffix.split_once('-').is_some_and(|(epoch, seq)| decimal(epoch) && seq != "0" && decimal(seq))
}

fn parse_task(frame: &Value, workspace: &str, repository: &str) -> Reply<Operation> {
    let mut req: Request = serde_json::from_value(frame.clone()).map_err(|_| "BAD_FRAME")?;
    if !req.valid_id() || !req.id.strip_prefix("task-").is_some_and(policy::request_id)
        || !matches!(req.op.as_str(), "jobs" | "job_events" | "job_cancel" | "job_retry")
    {
        return Err("BAD_FRAME");
    }
    if req.args["workspace"] != workspace || req.args["repository"] != repository {
        return Err("FORBIDDEN");
    }
    req.args.as_object_mut().ok_or("BAD_FRAME")?.remove("repository");
    let tagged = serde_json::json!({"op": &req.op, "data": req.args});
    let input: LocalInput = serde_json::from_value(tagged.clone()).map_err(|_| "BAD_FRAME")?;
    if serde_json::to_value(&input).map_err(|_| "BAD_FRAME")? != tagged {
        return Err("BAD_FRAME");
    }
    match &input {
        LocalInput::Jobs { .. } => (),
        LocalInput::JobEvents { job_id: id, after, .. } if job_id(id) && decimal(after) => (),
        LocalInput::JobCancel { job_id: id, .. } | LocalInput::JobRetry { job_id: id, .. }
            if job_id(id) => (),
        _ => return Err("BAD_FRAME"),
    }
    Ok(Operation::Task { id: req.id, op: req.op, input })
}

async fn dispatch(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
    decode: fn(&Value, &str, &str) -> Reply<Operation>,
) -> Reply<Value> {
    let workspace = boundary::authorize(&webview, &bridge)?;
    let repository = repositories.granted(bridge.grant()).ok_or("FORBIDDEN")?;
    let frame = decode(boundary::payload(request.body(), "frame")?, workspace, repository)?;
    let check = match &frame {
        Operation::Source(_) => Repositories::source_enabled,
        Operation::Directory(_) => Repositories::directory_enabled,
        Operation::Publication(_) => Repositories::publications_enabled,
        Operation::Sync(_) | Operation::Task { .. } => Repositories::management_enabled,
    };
    if !check(&repositories, bridge.grant()) { return Err("FORBIDDEN") }
    let port = Arc::clone(repositories.inner());
    let reader = Arc::clone(bridge.inner());
    let reply = tauri::async_runtime::spawn_blocking(move || {
        port.exchange(&reader, frame)
    }).await.map_err(|_| "UNAVAILABLE")??;
    boundary::authorize(&webview, &bridge)?;
    if !check(&repositories, bridge.grant()) { return Err("FORBIDDEN") }
    serde_json::to_value(reply).map_err(|_| "BAD_FRAME")
}

#[tauri::command]
pub async fn triai_repository_sync(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Value> {
    dispatch(webview, bridge, repositories, request, |v, w, r| parse(v, w, r).map(Operation::Sync)).await
}

#[tauri::command]
pub async fn triai_repository_task(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Value> {
    dispatch(webview, bridge, repositories, request, parse_task).await
}

#[tauri::command]
pub async fn triai_repository_source(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Value> {
    dispatch(webview, bridge, repositories, request, source::parse).await
}

#[tauri::command]
pub async fn triai_repository_directory(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Value> {
    dispatch(webview, bridge, repositories, request, directory::parse).await
}

#[tauri::command]
pub async fn triai_publication(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Value> {
    dispatch(webview, bridge, repositories, request, publication::parse).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn repository_binding_never_crosses_reader_incarnations() {
        let b = Binding { workspace: "w".into(), generation: "g1".into(), repository: "a".into(), source: false, directory: false, publications: false };
        assert_eq!(b.resolve(Some(("w","g1"))), Some("a"));
        for other in [None, Some(("w","g2")), Some(("other","g1"))] {
            assert_eq!(b.resolve(other), None);
        }
    }

    #[test]
    fn tasks_require_the_exact_repository_and_a_closed_input_shape() {
        let handle = format!("j{}-0-7", "a".repeat(64));
        let mut list = json!({"id":"task-1","op":"jobs","args":{"workspace":"w","repository":"a"}});
        for op in ["jobs","job_cancel","job_retry","job_events"] {
            let mut frame = list.clone();
            frame["op"] = json!(op);
            if op != "jobs" { frame["args"]["job_id"] = json!(handle); }
            if op == "job_events" { frame["args"]["after"] = json!("0"); }
            assert!(parse_task(&frame,"w","a").is_ok());
            assert!(parse(&frame,"w","a").is_err());
            assert!(!policy::allows_operation(op));
            assert!(matches!(parse_task(&frame,"w","b"), Err("FORBIDDEN")));
            assert!(matches!(parse_task(&frame,"other","a"), Err("FORBIDDEN")));
            frame["args"]["path"] = json!("/private");
            assert!(parse_task(&frame,"w","a").is_err());
        }
        for op in ["build","cancel","repository_sync","workspace_get","query","job_remove"] {
            list["op"] = json!(op);
            assert!(parse_task(&list,"w","a").is_err());
        }
        list["op"] = json!("job_events");
        list["args"]["job_id"] = json!(handle);
        for bad in [json!(1),json!("00"),json!("+1"),json!("18446744073709551616")] {
            list["args"]["after"] = bad;
            assert!(parse_task(&list,"w","a").is_err());
        }
        list["args"]["after"] = json!("1");
        for bad in ["", "task-1", "../credentials", "j01-1-1"] {
            list["args"]["job_id"] = json!(bad);
            assert!(parse_task(&list,"w","a").is_err());
        }
    }

    #[test]
    fn task_results_do_not_cross_operation_boundaries() {
        let ok = || Ok(LocalOutput::Jobs { job_ids: Vec::new() });
        let reply = task_output("task-3".into(), "jobs", ok()).unwrap();
        assert_eq!(serde_json::to_value(reply).unwrap(),json!({"id":"task-3","result":{"job_ids":[]}}));
        assert!(matches!(task_output("task-4".into(),"job_retry",ok()),Err(Error::BadFrame)));
        assert!(matches!(task_output("task-5".into(),"jobs",Err(Error::BadProtocol)),Err(Error::BadProtocol)));
        assert!(matches!(task_output("task-6".into(),"job_events",Err(Error::BadCursor)),
            Ok(Response::Failure { error: Error::BadCursor, .. })));
    }

    #[test]
    fn repository_management_is_disjoint_from_read_commands() {
        let unavailable = Repositories::inherited(None);
        assert!(unavailable.granted(None).is_none());
        assert!(!policy::allows_operation(OP));
        let frame = json!({"op":OP,"id":"sync-1",
            "args":{"workspace":"w","repository":"a","action":"status"}});
        assert!(parse(&frame,"w","a").is_ok());
        assert!(parse(&frame,"w","b").is_err());
        assert!(parse(&frame,"other","a").is_err());
        for id in ["1","sync-0","sync-01","sync-","sync-+1"] {
            let mut other = frame.clone();
            other["id"] = json!(id);
            assert!(parse(&other,"w","a").is_err());
        }
        for field in ["revision","path","command","url","credentials","permissions"] {
            let mut other = frame.clone();
            other["args"][field] = json!("1");
            assert!(parse(&other,"w","a").is_err());
        }
        let mut write = frame;
        write["args"]["action"] = json!("sync");
        assert!(parse(&write,"w","a").is_err());
        write["args"]["revision"] = json!("02");
        assert!(parse(&write,"w","a").is_err());
        write["args"]["revision"] = json!("2");
        assert!(parse(&write,"w","a").is_ok());
    }
}
