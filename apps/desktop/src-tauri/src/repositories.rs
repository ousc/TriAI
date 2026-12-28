//! A private management channel bound to a launcher or an authenticated service.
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
#[cfg(installed_bootstrap)]
mod portable;
mod source;

type Reply<T> = Result<T, &'static str>;

enum Operation {
    Sync(Request),
    Task { id: String, op: String, input: LocalInput },
    Source(Request),
    Directory(Request),
    Bindings(Request),
    Publication(Request),
}

#[cfg(any(test, target_os = "linux", target_os = "macos"))]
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
    bindings: bool,
    client: std::sync::Mutex<triai_daemon::repository_sync::port::Client>,
    shutdown: std::os::unix::net::UnixStream,
}

#[cfg(installed_bootstrap)]
struct Portable {
    binding: Binding,
    client: portable::Client,
}

pub struct Repositories {
    // A reader activated after first-run has no service root at app setup.
    // Bind exactly once when that route is ready, including a negative result.
    #[cfg(installed_bootstrap)]
    portable: std::sync::OnceLock<Option<Portable>>,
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
                            #[cfg(installed_bootstrap)]
                            portable: std::sync::OnceLock::from(None),
                            port: Some(Port { bindings: client.bindings_enabled(), client: std::sync::Mutex::new(client), shutdown }),
                        };
                    }
                }
            }
        }
        let _ = grant;
        Self {
            binding: None,
            #[cfg(installed_bootstrap)]
            portable: std::sync::OnceLock::new(),
            retired: AtomicBool::new(!cfg!(installed_bootstrap)
                || std::env::var_os("TRIAI_REPOSITORY_SYNC_FD").is_some()),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            port: None,
        }
    }

    #[cfg(installed_bootstrap)]
    pub(crate) fn bind(&self, reader: &Bridge, capability: impl FnOnce() -> bool) {
        if self.binding.is_some() || self.retired.load(Ordering::Acquire) { return; }
        let Some((root, workspace, generation)) = reader.management_root() else { return };
        let bound = self.portable.get_or_init(|| {
            let client = portable::Client::open(root, workspace)?;
            if client.repository().trim().is_empty()
                || !reader.management_ready(workspace, generation)
                || !client.current() || !capability()
            {
                client.disconnect();
                return None;
            }
            Some(Portable {
                binding: Binding {
                    workspace: workspace.into(), generation: generation.into(),
                    repository: client.repository().to_owned(),
                    source: false, directory: false, publications: false,
                },
                client,
            })
        });
        // Revocation may race initialization, before the OnceLock was visible.
        if let Some(portable) = bound {
            if self.retired.load(Ordering::Acquire) || reader.grant() != Some((workspace, generation)) {
                portable.client.disconnect();
                self.retired.store(true, Ordering::Release);
            }
        }
    }

    pub fn granted(&self, grant: Option<(&str, &str)>) -> Option<&str> {
        if self.retired.load(Ordering::Acquire) { return None; }
        #[cfg(installed_bootstrap)]
        if let Some(Some(portable)) = self.portable.get() {
            let repository = portable.binding.resolve(grant)?;
            if !portable.client.current() {
                self.disconnect();
                return None;
            }
            return (!self.retired.load(Ordering::Acquire)).then_some(repository);
        }
        self.binding.as_ref()?.resolve(grant)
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

    pub fn bindings_enabled(&self, grant: Option<(&str, &str)>) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return self.management_enabled(grant) && self.port.as_ref().is_some_and(|p|p.bindings);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        { let _ = grant; false }
    }

    pub fn publications_enabled(&self, grant: Option<(&str, &str)>) -> bool {
        self.management_enabled(grant) && self.binding.as_ref().is_some_and(|b| b.publications)
    }

    pub fn disconnect(&self) {
        if self.retired.swap(true, Ordering::AcqRel) { return }
        #[cfg(installed_bootstrap)]
        if let Some(Some(portable)) = self.portable.get() {
            portable.client.disconnect();
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(port) = &self.port {
            let _ = port.shutdown.shutdown(std::net::Shutdown::Both);
        }
    }

    fn exchange(&self, reader: &Bridge, request: Operation) -> Reply<Response> {
        #[cfg(installed_bootstrap)]
        if let Some(Some(portable)) = self.portable.get() {
            let repository = self.granted(reader.grant()).ok_or("FORBIDDEN")?;
            let req = match request {
                Operation::Sync(req) => req,
                Operation::Task { id, op, input } => {
                    let mut data = serde_json::to_value(input).map_err(|_| "BAD_FRAME")?;
                    if data["op"] != op || !data["data"].is_object() { return Err("BAD_FRAME"); }
                    let mut args = data["data"].take();
                    args["repository"] = Value::from(repository);
                    Request { id, op, args }
                }
                _ => return Err("FORBIDDEN"),
            };
            let grant = reader.grant();
            self.granted(grant).ok_or("FORBIDDEN")?;
            let response = portable.client.call(req);
            if reader.grant() != grant || self.granted(grant).is_none() {
                self.disconnect();
                return Err("FORBIDDEN");
            }
            if matches!(response, Err(Error::Busy)) { return Err("BUSY"); }
            return self.finish_exchange(response);
        }
        self.exchange_inherited(reader, request)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn exchange_inherited(&self, reader: &Bridge, request: Operation) -> Reply<Response> {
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
            Operation::Bindings(req) => {
                if !self.bindings_enabled(reader.grant()) || !client.bindings_enabled() {
                    return Err("FORBIDDEN");
                }
                match client.bindings(&req) {
                    Ok(result) => triai_daemon::repository_sync::bindings::validate_result(&req,&result)
                        .map(|()| Response::Success{id:req.id,result}),
                    Err(e @ (Error::StaleParent | Error::BadSource | Error::BadQuery | Error::Busy | Error::NoRelease))
                        => Ok(Response::Failure{id:req.id,error:e}),
                    Err(e) => Err(e),
                }
            }
            Operation::Publication(req) => {
                if !self.publications_enabled(reader.grant()) || !client.publications_enabled() {
                    return Err("FORBIDDEN");
                }
                let reply = publication::output(&req, client.publication(&req));
                if matches!(req.op.as_str(), "review_queue" | "publication_search") {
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

    #[cfg(any(installed_bootstrap, test, target_os = "linux", target_os = "macos"))]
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
    fn exchange_inherited(&self, _: &Bridge, _: Operation) -> Reply<Response> { Err("FORBIDDEN") }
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

// Mirror the private desktop port's event contract. Terminal-only outcome
// records, unknown phases and arbitrary nested JSON must not reach the WebView.
#[cfg(installed_bootstrap)]
fn validate_task_reply(op: &str, args: &Value, result: &Value) -> Result<(), Error> {
    use std::collections::BTreeSet;
    let tagged = serde_json::json!({"op":op, "data":result});
    let output: LocalOutput = serde_json::from_value(tagged.clone()).map_err(|_| Error::BadFrame)?;
    if serde_json::to_value(&output).map_err(|_| Error::BadFrame)? != tagged {
        return Err(Error::BadFrame);
    }
    match output {
        LocalOutput::Jobs { job_ids } if job_ids.iter().all(|id| job_id(id))
            && job_ids.iter().collect::<BTreeSet<_>>().len() == job_ids.len() => Ok(()),
        LocalOutput::JobRetry { job_id: id } if job_id(&id) && args["job_id"] != id => Ok(()),
        LocalOutput::JobCancel { .. } => Ok(()),
        LocalOutput::JobEvents { sequence, events, gap } => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Event { sequence: String, revision: String, phase: String, reset: bool }
            let after = args["after"].as_str().and_then(|v| v.parse::<u64>().ok()).ok_or(Error::BadFrame)?;
            let last = sequence.parse::<u64>().map_err(|_| Error::BadFrame)?;
            if !decimal(&sequence) || last < after || (gap && (last == after || events.len() != 1))
                || (!gap && last - after != events.len() as u64) { return Err(Error::BadFrame); }
            let mut phases = BTreeSet::new();
            let mut revision = None;
            for (offset, raw) in events.iter().enumerate() {
                if !raw.trim_start().starts_with('{') { return Err(Error::BadFrame); }
                let event: Event = serde_json::from_str(raw).map_err(|_| Error::BadFrame)?;
                let expected = if gap { last } else { after + offset as u64 + 1 };
                let current = event.revision.parse::<u64>().map_err(|_| Error::BadFrame)?;
                if event.reset != gap || event.sequence != expected.to_string()
                    || !decimal(&event.revision)
                    || revision.replace(current).is_some_and(|prior| prior != current)
                    || !matches!(event.phase.as_str(), "queued" | "capturing" | "analyzing"
                        | "merging" | "committing" | "indexing" | "completed" | "failed" | "cancelled")
                    || (expected != last && matches!(event.phase.as_str(), "completed" | "failed" | "cancelled"))
                    || !phases.insert(event.phase)
                { return Err(Error::BadFrame); }
            }
            Ok(())
        }
        _ => Err(Error::BadFrame),
    }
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
        Operation::Bindings(_) => Repositories::bindings_enabled,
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
pub async fn triai_repository_bindings(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Value> {
    dispatch(webview, bridge, repositories, request, |v,w,r| {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let req:Request=serde_json::from_value(v.clone()).map_err(|_|"BAD_FRAME")?;
            triai_daemon::repository_sync::bindings::validate(&req,w,r)
                .map_err(|e| if e==Error::Forbidden {"FORBIDDEN"} else {"BAD_FRAME"})?;
            Ok(Operation::Bindings(req))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        { let _=(v,w,r); Err("FORBIDDEN") }
    }).await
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
