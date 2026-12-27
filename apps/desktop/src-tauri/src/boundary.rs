//! Tauri ACL restricts command names. Recheck the actual native window,
//! document and grant for every invocation, including direct IPC calls.
use crate::{origin, policy, service::Bridge};
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::ipc::{InvokeBody, Request};
use tauri::Manager;
use triai_daemon::protocol::{CATALOG, VERSION};

type Reply<T> = Result<T, &'static str>;

pub fn initialization(
    grant: Option<(&str, &str)>, repository: Option<&str>, source: bool, directory: bool,
    publications: bool,
) -> Option<String> {
    initializer(grant, repository, source, directory, publications, PositionAcl::None, false)
}

fn initializer(
    grant: Option<(&str, &str)>, repository: Option<&str>, source: bool, directory: bool,
    publications: bool, position: PositionAcl, desktop_store: bool,
) -> Option<String> {
    let (workspace, generation) = grant?;
    if workspace.trim().is_empty() || generation.trim().is_empty() {
        return None;
    }
    let metadata = json!({
        "protocol": VERSION, "workspace": workspace, "generation": generation,
        "desktopStore": desktop_store,
        "packaged": cfg!(feature = "custom-protocol"), "repository": repository,
        "sourceEnabled": repository.is_some() && source,
        "directoryEnabled": repository.is_some() && directory,
        "publications": repository.is_some() && publications,
        "positionEnabled": repository.is_none() && position == PositionAcl::Position,
        "callEnabled": repository.is_none() && position == PositionAcl::Call,
    }).to_string().replace('<', "\\u003c").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    Some(format!("({})({metadata});", include_str!("bridge.js")))
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PositionAcl {
    #[default]
    None,
    Position,
    Call,
}

impl PositionAcl {
    pub(crate) fn new(enabled: bool, call: bool) -> Self {
        if !enabled { Self::None } else if call { Self::Call } else { Self::Position }
    }

    fn accepts(self, subject: &Value) -> bool {
        match self {
            Self::None => false,
            Self::Position => subject.get("file").is_some() && subject.get("target").is_none(),
            Self::Call => subject.get("target").is_some() && subject.get("file").is_none(),
        }
    }
}

pub(crate) fn position_allowed(acl: PositionAcl, bridge: &Bridge) -> PositionAcl {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    { if bridge.position_enabled() { acl } else { PositionAcl::None } }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    { let _ = (acl, bridge); PositionAcl::None }
}

pub(crate) fn reader_script(grant: Option<(&str, &str)>, position: PositionAcl) -> Option<String> {
    // Only the bundled initializer and its JSON-escaped grant enter the script.
    // Build completion and a reload can both reach the same document.
    let installed = cfg!(all(installed_bootstrap, target_os = "linux"))
        && std::env::var_os("TRIAI_INITIAL_HOST").is_none()
        && std::env::var_os("TRIAI_STORE").is_none();
    let init = initializer(grant, None, false, false, false, position, installed)?;
    Some(format!(
        "(() => {{
            if (window.top !== window || 'triAI' in window || 'triAIRepositories' in window) return;
            {init}
            if (window.triAI) window.dispatchEvent(new Event('triai:reader-ready'));
        }})();"
    ))
}

pub(crate) fn promote(webview: &tauri::Webview, bridge: &Bridge) -> Reply<()> {
    authorize(webview, bridge)?;
    let acl = webview.try_state::<PositionAcl>().map(|acl| *acl.inner()).unwrap_or_default();
    let script = reader_script(bridge.grant(), position_allowed(acl, bridge)).ok_or("UNAUTHORIZED")?;
    webview.eval(&script).map_err(|_| "UNAVAILABLE")
}

pub(crate) fn authorize<'a>(webview: &tauri::Webview, bridge: &'a Bridge) -> Reply<&'a str> {
    let url = webview.url().map_err(|_| "FORBIDDEN")?;
    if !origin::page(&url).allows(
        cfg!(feature = "custom-protocol"),
        webview.window().label(),
        webview.label(),
    ) {
        return Err("FORBIDDEN");
    }
    bridge.grant().map(|(workspace, _)| workspace).ok_or("UNAUTHORIZED")
}

pub(crate) fn payload<'a>(body: &'a InvokeBody, key: &str) -> Reply<&'a Value> {
    let InvokeBody::Json(body) = body else { return Err("BAD_FRAME") };
    body.as_object().filter(|obj| obj.len() == 1)
        .and_then(|obj| obj.get(key)).ok_or("BAD_FRAME")
}

fn id(value: &Value) -> Reply<&str> {
    value.as_str().filter(|v| policy::request_id(v)).ok_or("BAD_FRAME")
}

fn validate(frame: &Value, workspace: &str) -> Reply<()> {
    let obj = frame.as_object().filter(|obj| obj.len() == 3).ok_or("BAD_FRAME")?;
    id(obj.get("id").ok_or("BAD_FRAME")?)?;
    let op = frame["op"].as_str().filter(|v| policy::allows_operation(v)).ok_or("FORBIDDEN")?;
    let args = frame["args"].as_object().ok_or("BAD_FRAME")?;
    if args.get("workspace").and_then(Value::as_str) != Some(workspace) {
        return Err("FORBIDDEN");
    }
    let shape = CATALOG.operations.get(op).ok_or("FORBIDDEN")?;
    if args.keys().any(|key| !shape.input.contains(key))
        || shape.required.iter().any(|key| !args.contains_key(key))
        || ((op != "context" || args.contains_key("release"))
            && args.get("release").and_then(Value::as_str).is_none_or(|v| v.is_empty()))
    {
        return Err("BAD_FRAME");
    }
    Ok(())
}

#[tauri::command]
pub async fn triai_position_source(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<crate::setup::Session>>,
    request: Request<'_>,
) -> Reply<Value> {
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = (webview, bridge, session, request);
        Err("FORBIDDEN")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        let subject = payload(request.body(), "subject")?;
        let check = || {
            let workspace = authorize(&webview, &bridge)?;
            let acl = webview.try_state::<PositionAcl>().map(|acl| *acl.inner()).unwrap_or_default();
            if !session.reader_ready() || !position_allowed(acl, &bridge).accepts(subject) {
                return Err("FORBIDDEN");
            }
            Ok(workspace)
        };
        let workspace = check()?;
        if subject["workspace"] != workspace { return Err("FORBIDDEN"); }
        let subject = subject.clone();
        let reader = Arc::clone(bridge.inner());
        let result = tauri::async_runtime::spawn_blocking(move || reader.position_source(subject))
            .await.map_err(|_| "UNAVAILABLE")?;
        check()?;
        result
    }
}

#[tauri::command]
pub async fn triai_read(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<crate::repositories::Repositories>>,
    request: Request<'_>,
) -> Reply<Value> {
    let workspace = authorize(&webview, &bridge)?;
    let frame = payload(request.body(), "frame")?;
    validate(frame, workspace)?;
    let result = bridge.read(frame.clone()).await;
    if bridge.grant().is_none() { repositories.disconnect(); }
    let reply = result?;
    authorize(&webview, &bridge)?;
    Ok(reply)
}

#[tauri::command]
pub async fn triai_cancel(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    request: Request<'_>,
) -> Reply<()> {
    authorize(&webview, &bridge)?;
    bridge.cancel(id(payload(request.body(), "id")?)?.to_owned()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotion_is_read_only_and_notifies_only_after_installation() {
        assert!(reader_script(None, PositionAcl::Position).is_none());
        let script = reader_script(Some(("w\"</script>\u{2028}", "g")), PositionAcl::None).unwrap();
        assert!(script.contains(r#""positionEnabled":false"#));
        let position = reader_script(Some(("w", "g")), PositionAcl::Position).unwrap();
        let call = reader_script(Some(("w", "g")), PositionAcl::Call).unwrap();
        assert!(call.contains(r#""callEnabled":true"#) && call.contains(r#""positionEnabled":false"#));
        assert!(position.contains(r#""callEnabled":false"#));
        let mixed = json!({"target":"0","file":"1"});
        assert!(!PositionAcl::Position.accepts(&mixed) && !PositionAcl::Call.accepts(&mixed));
        assert!(!PositionAcl::new(false, true).accepts(&json!({"target":"0"})));
        assert!(position.contains(r#""positionEnabled":true"#));
        assert!(!script.contains("</script>"));
        assert!(!script.contains('\u{2028}'));
        assert!(script.contains(r#""repository":null"#));
        assert!(script.contains(r#""sourceEnabled":false"#));
        assert!(script.contains(r#""directoryEnabled":false"#));
        let guard = script.find("'triAI' in window").unwrap();
        let install = script.find("Object.defineProperty(window, 'triAI'").unwrap();
        let ready = script.find("if (window.triAI) window.dispatchEvent(new Event('triai:reader-ready'))").unwrap();
        assert!(guard < install && install < ready);
    }

    #[test]
    fn closed_envelope_and_args() {
        let frame = json!({"id":"1", "op":"context", "args":{"workspace":"w"}});
        assert_eq!(validate(&frame, "w"), Ok(()));
        assert_eq!(validate(&frame, "other"), Err("FORBIDDEN"));
        for (key, value) in [("op",json!("init")), ("op",json!("list_directory")), ("window",json!("main")),
                             ("id",json!("file:///private"))] {
            let mut invalid = frame.clone();
            invalid[key] = value;
            assert!(validate(&invalid, "w").is_err());
        }
        for key in ["file", "path", "program", "command", "permission"] {
            let mut invalid = frame.clone();
            invalid["args"][key] = json!("/private");
            assert_eq!(validate(&invalid, "w"), Err("BAD_FRAME"));
        }
        assert!(payload(&InvokeBody::Raw(vec![1]), "frame").is_err());
        assert!(payload(&InvokeBody::Json(json!({"id":"1","window":"main"})), "id").is_err());
    }

    #[test]
    fn bootstrap_requires_a_grant_and_quotes_metadata() {
        assert!(initialization(None, Some("repository"), true, true, false).is_none());
        assert!(initialization(Some(("w", "")), None, false, true, false).is_none());
        let script = initialization(Some(("</script>", "g")), Some("</script>"), false, true, false).unwrap();
        assert!(!script.contains("</script>"));
        assert!(script.contains(r#""directoryEnabled":true"#));
        assert!(script.contains(r#""sourceEnabled":false"#));
        let unbound = initialization(Some(("w","g")), None, true, true, false).unwrap();
        assert!(unbound.contains(r#""sourceEnabled":false"#));
        assert!(unbound.contains(r#""directoryEnabled":false"#));
        let source_only = initialization(Some(("w","g")), Some("r"), true, false, false).unwrap();
        assert!(source_only.contains(r#""directoryEnabled":false"#));
        assert!(source_only.contains(r#""positionEnabled":false"#));
    }
}
