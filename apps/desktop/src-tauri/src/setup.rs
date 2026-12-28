//! First-run picker. Only native selections enter this session. Neither path
//! strings nor authority to read source files cross the WebView boundary.
use crate::{origin, service::Bridge};
use serde_json::{json, Value};
#[cfg(not(windows))]
use std::path::Component;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::ipc::{InvokeBody, Request};
use tauri::Manager;

mod refs;
mod record;
mod bootstrap;
#[cfg(windows)]
mod windows_root;
#[cfg(windows)]
use windows_root::Root;

#[cfg(installed_bootstrap)]
pub(crate) use bootstrap::install_roots;
#[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
pub(crate) use bootstrap::grant::approved_source;

type Reply<T> = Result<T, &'static str>;

pub fn build_enabled() -> bool {
    bootstrap::enabled()
}

#[derive(Default)]
pub struct Startup {
    pub build: bool,
    pub open: bool,
    pub published_only: bool,
    pub issue: Option<&'static str>,
}

#[cfg(installed_bootstrap)]
pub(crate) fn installed_host() -> bool {
    // A Windows installation never accepts a host override. Even a partial
    // set of pins must fail closed rather than enabling an unpinned picker.
    (cfg!(windows) || std::env::var_os("TRIAI_INITIAL_HOST").is_none())
        && (cfg!(feature = "local-grammar")
            || option_env!("TRIAI_INSTALLED_RESOURCES_SHA256").is_some()
            || option_env!("TRIAI_INSTALLED_BOOTSTRAP_SHA256").is_some()
            || (cfg!(windows) && (option_env!("TRIAI_INSTALLED_DAEMON_SHA256").is_some()
                || option_env!("TRIAI_INSTALLED_READER_SHA256").is_some())))
}

// An unpinned standalone host may intentionally support selection alone.
pub fn startup(config: impl FnOnce() -> Option<PathBuf>) -> Startup {
    let can_open = || config().is_some_and(|root| open_enabled(&root.join("selection")));
    #[cfg(installed_bootstrap)]
    if installed_host() {
        return match bootstrap::installed_build_available() {
            Err(_) => Startup { issue: Some("installation"), ..Startup::default() },
            Ok(true) => Startup { build: true, ..Startup::default() },
            Ok(false) => {
                let open = can_open();
                Startup { open, issue: (!open).then_some("selection"), ..Startup::default() }
            }
        };
    }
    let build = build_enabled();
    Startup { build, open: !build && can_open(), ..Startup::default() }
}

pub fn api_binding_enabled() -> bool {
    cfg!(installed_bootstrap) && std::env::var_os("TRIAI_INITIAL_HOST").is_none()
}

#[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn archive_allowed(request:&Value,response:Option<(&Value,u64)>)->bool {
    bootstrap::archive_allowed(request,response)
}

pub fn archive_enabled() -> bool {
    bootstrap::archive_enabled()
}

pub fn call_enabled() -> bool {
    bootstrap::call_enabled()
}

pub fn source_enabled() -> bool {
    bootstrap::source_enabled()
}

pub fn open_enabled(dir: &Path) -> bool {
    record::load(dir).is_ok_and(|profile| profile.as_ref().is_some_and(bootstrap::open_enabled))
}

#[cfg(all(installed_bootstrap, windows))]
use record::unpublished;

#[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
fn initial_available(data: &Path) -> Reply<bool> {
    match unpublished(data) {
        Ok(()) => Ok(true),
        Err("STALE") => Ok(false),
        Err(code) => Err(code),
    }
}

// The producer publishes the complete store by a no-replace rename. A failed
// build may leave its parent and a temporary sibling, neither is a publication.
#[cfg(all(installed_bootstrap, unix))]
fn unpublished(data: &Path) -> Reply<()> {
    use rustix::{
        fs::{Mode, OFlags, open, openat},
        io::Errno,
    };
    if !data.is_absolute() { return Err("UNAVAILABLE"); }
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    #[cfg(target_os = "linux")]
    let flags = flags | OFlags::PATH;
    #[cfg(target_os = "macos")]
    let flags = flags | OFlags::RDONLY;
    let mut current = open("/", flags, Mode::empty()).map_err(|_| "UNAVAILABLE")?;
    for component in data.join("initial/knowledge").components().skip(1) {
        let Component::Normal(name) = component else { return Err("UNAVAILABLE") };
        match openat(&current, name, flags, Mode::empty()) {
            Ok(next) => current = next,
            Err(Errno::NOENT) => return Ok(()),
            Err(_) => return Err("UNAVAILABLE"),
        }
    }
    Err("STALE")
}

// Capture only the native data root. The final check runs under the selection
// lock, never on a WebView-supplied path or on a cached capability flag.
fn selection_check(webview: &tauri::Webview) -> impl FnOnce(&Value) -> Reply<()> + Send + 'static + use<> {
    #[cfg(all(installed_bootstrap, target_os = "linux"))]
    {
        let data = webview.app_handle().path().app_data_dir().map_err(|_| "UNAVAILABLE");
        move |profile: &Value| {
            unpublished(&data?)?;
            if std::env::var_os("TRIAI_INITIAL_HOST").is_some() && bootstrap::open_enabled(profile) {
                return Err("STALE");
            }
            Ok(())
        }
    }
    #[cfg(windows)]
    {
        let data = webview.app_handle().path().app_data_dir().map_err(|_| "UNAVAILABLE");
        move |_: &Value| {
            let data = data?;
            #[cfg(installed_bootstrap)]
            if installed_host() { bootstrap::verify_edit_assets(&data)?; }
            record::unpublished(&data)
        }
    }
    #[cfg(all(installed_bootstrap, target_os = "macos"))]
    {
        let data = webview.app_handle().path().app_data_dir().map_err(|_| "UNAVAILABLE");
        move |_: &Value| if installed_host() { unpublished(&data?) } else { Ok(()) }
    }
    #[cfg(not(any(windows, all(installed_bootstrap, unix))))]
    { let _ = webview; |_: &Value| Ok(()) }
}

#[cfg(not(windows))]
#[derive(Clone, PartialEq, Eq)]
struct Root {
    path: PathBuf,
    #[cfg(unix)]
    identity: (u64, u64),
}

#[cfg(not(windows))]
impl Root {
    fn resolve(path: &Path) -> Reply<Self> {
        // Path::components normalizes embedded "." components. Check the
        // original spelling before following any filesystem path.
        let text = path.to_str().ok_or("BAD_REPOSITORY")?;
        if !path.is_absolute() || text.split(std::path::is_separator).any(|p| matches!(p, "." | "..")) {
            return Err("BAD_REPOSITORY");
        }
        let mut prefix = PathBuf::new();
        for part in path.components() {
            prefix.push(part);
            if matches!(part, Component::Prefix(_) | Component::RootDir) { continue; }
            let info = prefix.symlink_metadata().map_err(|_| "BAD_REPOSITORY")?;
            if !info.is_dir() || info.is_symlink() {
                return Err("BAD_REPOSITORY");
            }
        }
        let canonical = path.canonicalize().map_err(|_| "BAD_REPOSITORY")?;
        // Never change the user-selected path into a different tree if a
        // component was swapped between the checks above and canonicalize.
        #[cfg(unix)]
        if canonical != path { return Err("BAD_REPOSITORY"); }
        let path = canonical;
        if path.file_name().is_none() { return Err("BAD_REPOSITORY"); }
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            let info = path.symlink_metadata().map_err(|_| "BAD_REPOSITORY")?;
            if !info.is_dir() { return Err("BAD_REPOSITORY"); }
            (info.dev(), info.ino())
        };
        Ok(Self {
            path,
            #[cfg(unix)]
            identity,
        })
    }

    fn same(&self, other: &Self) -> bool {
        #[cfg(unix)]
        if self.identity == other.identity { return true; }
        self.path == other.path
    }
}

// A reloaded record can identify a publication. Only a successful save in
// this document can carry native picker authority.
struct Receipt {
    profile: Value,
    picks: Vec<(Root, Value)>,
}

struct State {
    document: Option<Arc<()>>,
    pending: bool,
    reader_ready: bool,
    published_only: bool,
    roots: Vec<(Root, Value)>,
    // Full private profile behind the last receipt, never the WebView summary.
    expected: Option<Receipt>,
}

pub struct Session(Mutex<State>);

impl Session {
    pub fn new(allowed: bool) -> Self {
        Self(Mutex::new(State {
            document: allowed.then(|| Arc::new(())),
            pending: false,
            reader_ready: false,
            published_only: false,
            roots: Vec::new(),
            expected: None,
        }))
    }

    // Set by the native launcher before the first document loads. Losing the
    // store or reloading the page cannot turn its summary back into a draft.
    pub fn require_publication(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).published_only = true;
    }

    pub fn reset(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.roots.clear();
        state.expected = None;
        if state.document.is_some() { state.document = Some(Arc::new(())); }
    }

    pub fn close(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.document = None;
        state.reader_ready = false;
        state.roots.clear();
        state.expected = None;
    }

    // A bridge grant may be visible briefly during activation even if the
    // originating document has since reloaded. Wait for its epoch check.
    pub fn reader_ready(&self) -> bool {
        self.0.lock().is_ok_and(|state| state.reader_ready)
    }

    fn reserve(self: &Arc<Self>) -> Reply<Pending> {
        let mut state = self.0.try_lock().map_err(|e| match e {
            std::sync::TryLockError::WouldBlock => "BUSY",
            std::sync::TryLockError::Poisoned(_) => "UNAVAILABLE",
        })?;
        let document = state.document.clone().ok_or("FORBIDDEN")?;
        if state.pending { return Err("BUSY"); }
        state.pending = true;
        Ok(Pending { session: self.clone(), document })
    }

    fn begin(self: &Arc<Self>) -> Reply<Pending> {
        let op = self.reserve()?;
        {
            let state = op.current()?;
            if state.expected.is_some() { return Err("STALE"); }
            if state.roots.len() >= 2 { return Err("LIMIT"); }
        }
        Ok(op)
    }
}

// Never hold a session lock during the native dialog or repository inspection.
// A reset invalidates the old response while keeping the one-dialog limit.
struct Pending {
    session: Arc<Session>,
    document: Arc<()>,
}

impl Pending {
    fn current(&self) -> Reply<std::sync::MutexGuard<'_, State>> {
        let state = self.session.0.lock().map_err(|_| "UNAVAILABLE")?;
        if !state.document.as_ref().is_some_and(|d| Arc::ptr_eq(d, &self.document)) {
            return Err("FORBIDDEN");
        }
        Ok(state)
    }

    fn accept(self, root: Root, metadata: Value) -> Reply<Value> {
        let mut state = self.current()?;
        if state.roots.iter().any(|(existing, _)| existing.same(&root)) {
            return Err("DUPLICATE");
        }
        state.roots.push((root, metadata.clone()));
        Ok(metadata)
    }

    #[cfg(all(test, unix))]
    fn save(&self, dir: &Path, choices: &[Value]) -> Reply<Value> {
        self.save_checked(dir, choices, |_| Ok(()))
    }

    fn save_checked(&self, dir: &Path, choices: &[Value], check: impl FnOnce(&Value) -> Reply<()>) -> Reply<Value> {
        let roots = self.current()?.roots.clone();
        if roots.is_empty() || roots.len() != choices.len() { return Err("STALE"); }
        vacant(dir)?;
        let repositories = roots.iter().zip(choices)
            .map(|((root, offered), choice)| pinned(root, offered, choice))
            .collect::<Reply<Vec<_>>>()?;
        let profile = json!({"schema":"triai-selection/1","repositories":repositories});
        let receipt = summary(&profile)?;
        #[cfg(windows)]
        let retain = build_enabled();
        // Serialize the final create-only commit against reset and close.
        // No lock is held while inspecting Git or awaiting user interaction.
        let mut state = self.current()?;
        record::create_checked(dir, &profile, || check(&profile))?;
        state.roots.clear();
        // A save-only session must release the Windows directory handles
        // immediately so the user can move the repository after saving.
        #[cfg(windows)]
        let roots = if retain { roots } else { Vec::new() };
        state.expected = Some(Receipt { profile, picks: roots });
        Ok(receipt)
    }

    fn saved(&self, dir: &Path) -> Reply<Value> {
        let published_only = {
            let mut state = self.current()?;
            if let Some(receipt) = &mut state.expected { receipt.picks.clear(); }
            if state.published_only { state.expected = None; }
            state.published_only
        };
        let loaded = record::load(dir)?;
        if published_only {
            #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
            {
                let Some(profile) = loaded.as_ref() else { return Ok(Value::Null) };
                bootstrap::verify_published_selection(profile)?;
                // The selection lock did not span the store checks. Compare
                // the full private record again before returning its summary.
                if record::load(dir)? != loaded { return Err("STALE"); }
                // Retain the verified private profile below for reopen's
                // before/after checks. Never restore picker handles.
            }
            #[cfg(not(all(installed_bootstrap, any(target_os = "macos", windows))))]
            return Err("FORBIDDEN");
        }
        let receipt = loaded.as_ref().map(summary).transpose()?.unwrap_or(Value::Null);
        let mut state = self.current()?;
        // A draft can only be cancelled against an empty profile slot. Do
        // not silently adopt a different process's profile over that draft.
        if loaded.is_some() && !state.roots.is_empty() { return Err("STALE"); }
        state.expected = loaded.map(|profile| Receipt { profile, picks: Vec::new() });
        Ok(receipt)
    }

    fn build_profile(&self, dir: &Path) -> Reply<Value> {
        let expected = self.current()?.expected.as_ref().ok_or("STALE")?.profile.clone();
        let disk = record::load(dir).map_err(|error| match error {
            "BUSY" => "BUSY",
            "BAD_REPOSITORY" => "STALE",
            _ => "UNAVAILABLE",
        })?;
        if disk.as_ref() != Some(&expected) { return Err("STALE"); }
        drop(self.current()?);
        Ok(expected)
    }

    fn confirmed_roots(&self, expected: &Value) -> Reply<Vec<PathBuf>> {
        let picks = {
            let state = self.current()?;
            let receipt = state.expected.as_ref().ok_or("STALE")?;
            if receipt.profile != *expected || receipt.picks.is_empty() { return Err("STALE"); }
            receipt.picks.clone()
        };
        let repositories = expected["repositories"].as_array().ok_or("STALE")?;
        if repositories.len() != picks.len() { return Err("STALE"); }
        let mut paths = Vec::with_capacity(picks.len());
        for ((root, offered), selected) in picks.into_iter().zip(repositories) {
            let current = pinned(&root, &offered, selected).map_err(|_| "STALE")?;
            if current != *selected { return Err("STALE"); }
            paths.push(root.path);
        }
        drop(self.current()?);
        Ok(paths)
    }

    fn build(&self, dir: &Path, api_slot: bool) -> Reply<Value> {
        if !build_enabled() { return Err("FORBIDDEN"); }
        let expected = self.build_profile(dir)?;
        // An explicit host owns its repository grants. The installed
        // bootstrap gets only roots from this document's picker and save.
        let roots = if std::env::var_os("TRIAI_INITIAL_HOST").is_some() {
            Vec::new()
        } else {
            self.confirmed_roots(&expected)?
        };
        // No lock held across process startup or polling. The reservation
        // excludes other commands, and reload/close invalidate its document.
        if api_slot && (!api_binding_enabled() || roots.len() != 2) {
            return Err("FORBIDDEN");
        }
        let result = bootstrap::run(dir, &expected, &roots, api_slot, || self.current().is_ok());
        #[cfg(windows)]
        if result.is_ok() {
            if let Some(receipt) = &mut self.current()?.expected { receipt.picks.clear(); }
        }
        drop(self.current()?);
        let receipt = result.map_err(|code| match code {
            "STALE" | "BUSY" | "FORBIDDEN" | "BAD_FRAME" => code,
            _ => "UNAVAILABLE",
        })?;
        build_receipt(receipt)
    }

    fn reopen<T>(&self, dir: &Path, connect: impl FnOnce(&Value) -> Reply<T>) -> Reply<T> {
        let expected = self.build_profile(dir)?;
        let activation = connect(&expected)?;
        // The service handshake may outlive this document or another
        // process's edit. Keep ownership until both checks pass.
        if self.build_profile(dir)? != expected { return Err("STALE"); }
        Ok(activation)
    }

    fn finish_setup(&self) -> Reply<()> {
        // Invalidate this document atomically with the last epoch check.
        // A late completion must not retire a replacement document.
        let mut state = self.current()?;
        state.document = None;
        state.reader_ready = true;
        state.expected = None;
        state.roots.clear();
        Ok(())
    }

    #[cfg(all(test, unix))]
    fn clear(&self, dir: &Path) -> Reply<bool> {
        self.clear_checked(dir, |_| Ok(()))
    }

    fn clear_checked(&self, dir: &Path, check: impl FnOnce(&Value) -> Reply<()>) -> Reply<bool> {
        let mut state = self.current()?;
        if let Some(receipt) = &mut state.expected { receipt.picks.clear(); }
        let expected = state.expected.as_ref().map(|receipt| &receipt.profile);
        record::clear_if_checked(dir, expected, || expected.map_or(Ok(()), check))?;
        state.roots.clear();
        state.expected = None;
        Ok(true)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.session.0.lock().unwrap_or_else(|e| e.into_inner()).pending = false;
    }
}

fn vacant(dir: &Path) -> Reply<()> {
    if record::load(dir)?.is_some() { return Err("STALE"); }
    Ok(())
}

fn build_receipt(value: Value) -> Reply<Value> {
    if value.as_object().is_none_or(|fields| fields.len() != 2)
        || ["files", "spans"].iter().any(|&key|
            value[key].as_u64().is_none_or(|n| n > 9_007_199_254_740_991))
    {
        return Err("BAD_FRAME");
    }
    Ok(value)
}

fn summary(profile: &Value) -> Reply<Value> {
    let repositories = profile["repositories"].as_array().ok_or("BAD_REPOSITORY")?;
    let items: Vec<_> = repositories.iter().map(|r| json!({
        "name":r["name"], "branch":r["branch"], "commit":r["commit"]
    })).collect();
    Ok(json!({"repositories":items}))
}

#[cfg(any(unix, windows))]
fn pinned(root: &Root, offered: &Value, choice: &Value) -> Reply<Value> {
    let advertised = offered["branches"].as_array().ok_or("BAD_REPOSITORY")?;
    if !advertised.iter().any(|r| r["name"] == choice["branch"] && r["commit"] == choice["commit"]) {
        return Err("STALE");
    }
    if &Root::resolve(&root.path)? != root { return Err("STALE"); }
    let current = refs::inspect(&root.path).map_err(|_| "BAD_REPOSITORY")?;
    if &current != offered || &Root::resolve(&root.path)? != root { return Err("STALE"); }
    Ok(json!({
        "path":root.path, "device":root.identity.0.to_string(), "inode":root.identity.1.to_string(),
        "name":current["name"], "branch":choice["branch"], "commit":choice["commit"]
    }))
}

#[cfg(not(any(unix, windows)))]
fn pinned(_: &Root, _: &Value, _: &Value) -> Reply<Value> { Err("FORBIDDEN") }

fn selections(body: &InvokeBody) -> Reply<Vec<Value>> {
    let rows = crate::boundary::payload(body, "selections")?.as_array().ok_or("BAD_FRAME")?;
    if !(1..=2).contains(&rows.len()) { return Err("BAD_FRAME"); }
    for row in rows {
        let branch = row["branch"].as_str().ok_or("BAD_FRAME")?;
        let hash = row["commit"].as_str().ok_or("BAD_FRAME")?;
        if row.as_object().is_none_or(|m| m.len() != 2)
            || branch.is_empty() || branch.len() > 255 || branch.chars().any(char::is_control)
            || !matches!(hash.len(), 40 | 64)
            || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("BAD_FRAME");
        }
    }
    Ok(rows.clone())
}

fn directory(webview: &tauri::Webview) -> Reply<PathBuf> {
    webview.app_handle().path().app_config_dir()
        .map(|root| root.join("selection")).map_err(|_| "UNAVAILABLE")
}

fn no_args(body: &InvokeBody) -> Reply<()> {
    match body {
        InvokeBody::Json(Value::Object(obj)) if obj.is_empty() => Ok(()),
        _ => Err("BAD_FRAME"),
    }
}

fn trusted_document(webview: &tauri::Webview) -> Reply<()> {
    if !cfg!(all(feature = "custom-protocol", not(feature = "offline-smoke")))
        || !origin::page(&webview.url().map_err(|_| "FORBIDDEN")?)
            .allows(true, webview.window().label(), webview.label())
    {
        return Err("FORBIDDEN");
    }
    Ok(())
}

fn authorize(webview: &tauri::Webview, bridge: &Bridge) -> Reply<()> {
    if bridge.grant().is_some() { return Err("FORBIDDEN"); }
    trusted_document(webview)
}

// An already-open picker can outlive a publication in another window.
// Save and clear additionally repeat this check under the selection lock.
fn authorize_edit(webview: &tauri::Webview, bridge: &Bridge) -> Reply<()> {
    authorize(webview, bridge)?;
    #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
    if installed_host() {
        unpublished(&webview.app_handle().path().app_data_dir().map_err(|_| "UNAVAILABLE")?)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn triai_setup_pick(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<Session>>,
    request: Request<'_>,
) -> Reply<Value> {
    authorize_edit(&webview, &bridge)?;
    no_args(request.body())?;
    let pick = session.inner().begin()?;
    let dir = directory(&webview)?;
    let check = dir.clone();
    tauri::async_runtime::spawn_blocking(move || vacant(&check))
        .await.map_err(|_| "UNAVAILABLE")??;
    authorize_edit(&webview, &bridge)?;
    drop(pick.current()?);
    let selected = rfd::AsyncFileDialog::new()
        .set_parent(&webview.window())
        .set_title("选择 Git 仓库")
        .pick_folder().await;
    authorize_edit(&webview, &bridge)?;
    drop(pick.current()?);
    let Some(folder) = selected else { return Ok(Value::Null); };
    let path = folder.path().to_owned();
    let inspected = tauri::async_runtime::spawn_blocking(move || {
        vacant(&dir)?;
        let root = Root::resolve(&path)?;
        let metadata = refs::inspect(&root.path).map_err(|_| "BAD_REPOSITORY")?;
        if Root::resolve(&path)? != root { return Err("STALE"); }
        Ok::<_, &'static str>((root, metadata))
    }).await.map_err(|_| "UNAVAILABLE")?;
    authorize_edit(&webview, &bridge)?;
    let (root, metadata) = inspected?;
    pick.accept(root, metadata)
}

async fn profile_action<T: Send + 'static>(
    webview: &tauri::Webview,
    bridge: &Bridge,
    session: &Arc<Session>,
    action: impl FnOnce(&Pending, &Path) -> Reply<T> + Send + 'static,
) -> Reply<T> {
    let pending = session.reserve()?;
    let dir = directory(webview)?;
    let (pending, result) = tauri::async_runtime::spawn_blocking(move || {
        let result = action(&pending, &dir);
        (pending, result)
    }).await.map_err(|_| "UNAVAILABLE")?;
    authorize(webview, bridge)?;
    drop(pending.current()?);
    result
}

#[tauri::command]
pub async fn triai_setup_save(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<Session>>,
    request: Request<'_>,
) -> Reply<Value> {
    authorize_edit(&webview, &bridge)?;
    let choices = selections(request.body())?;
    let check = selection_check(&webview);
    profile_action(&webview, &bridge, &session, move |op, dir| op.save_checked(dir, &choices, check)).await
}

#[tauri::command]
pub async fn triai_setup_saved(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<Session>>,
    request: Request<'_>,
) -> Reply<Value> {
    authorize(&webview, &bridge)?;
    no_args(request.body())?;
    profile_action(&webview, &bridge, &session, |pending, dir| {
        // Another window may have completed publication since setup began.
        // A draft can still be read before the first successful publication.
        #[cfg(all(installed_bootstrap, any(target_os = "macos", windows)))]
        if installed_host() && !bootstrap::installed_build_available()? {
            pending.session.require_publication();
        }
        pending.saved(dir)
    }).await
}

// Until promotion succeeds the command owns the new connection. A dropped
// future or a stale document must not leave the child or its grant alive.
struct Activation(Option<Arc<Bridge>>);

impl Activation {
    fn promote(mut self, webview: &tauri::Webview, pending: &Pending) -> Reply<()> {
        trusted_document(webview)?;
        let reader = self.0.as_ref().ok_or("FORBIDDEN")?;
        pending.finish_setup()?;
        if let Err(code) = crate::boundary::promote(webview, reader) {
            // The setup document has already retired. Let close exit the
            // window instead of minimizing it with a disconnected reader.
            // Drop still owns the connection and the publication is intact.
            pending.session.close();
            return Err(match code {
                "UNAVAILABLE" => "REOPEN_REQUIRED",
                other => other,
            });
        }
        self.0 = None;
        Ok(())
    }
}

impl Drop for Activation {
    fn drop(&mut self) {
        if let Some(reader) = self.0.take() { reader.disconnect(); }
    }
}

#[tauri::command]
pub async fn triai_setup_build(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<Session>>,
    request: Request<'_>,
) -> Reply<Value> {
    authorize_edit(&webview, &bridge)?;
    // The window may choose one fixed resolution rule, never a file path,
    // executable, repository grant or arbitrary module name.
    let api_slot = match request.body() {
        InvokeBody::Json(value) if *value == json!({"binding":"api-slot/1"}) => {
            if !api_binding_enabled() { return Err("FORBIDDEN"); }
            true
        }
        body => { no_args(body)?; false }
    };
    let pending = session.inner().reserve()?;
    let dir = directory(&webview)?;
    let reader = Arc::clone(bridge.inner());
    let (pending, receipt, activation) = tauri::async_runtime::spawn_blocking(move || {
        let receipt = pending.build(&dir, api_slot)?;
        // Publication has already committed. Missing optional configuration
        // or a failed startup cannot turn it into a failed build.
        let activation = pending.reopen(&dir, |expected| {
            let connected = bootstrap::connect(&reader, expected, api_slot, || pending.current().is_ok())?;
            Ok(Activation(connected.then_some(reader)))
        }).unwrap_or(Activation(None));
        Ok::<_, &'static str>((pending, receipt, activation))
    }).await.map_err(|_| "UNAVAILABLE")??;
    if activation.0.is_some() {
        activation.promote(&webview, &pending)?;
    } else {
        trusted_document(&webview)?;
        drop(pending.current()?);
    }
    Ok(receipt)
}

#[tauri::command]
pub async fn triai_setup_open(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<Session>>,
    request: Request<'_>,
) -> Reply<bool> {
    authorize(&webview, &bridge)?;
    no_args(request.body())?;
    let pending = session.inner().reserve()?;
    let dir = directory(&webview)?;
    let reader = Arc::clone(bridge.inner());
    let (pending, activation) = tauri::async_runtime::spawn_blocking(move || {
        let activation = pending.reopen(&dir, |expected| {
            bootstrap::reopen(&reader, expected, || pending.current().is_ok())?;
            Ok(Activation(Some(reader)))
        })?;
        Ok::<_, &'static str>((pending, activation))
    }).await.map_err(|_| "UNAVAILABLE")??;
    activation.promote(&webview, &pending)?;
    Ok(true)
}

#[tauri::command]
pub async fn triai_setup_clear(
    webview: tauri::Webview,
    bridge: tauri::State<'_, Arc<Bridge>>,
    session: tauri::State<'_, Arc<Session>>,
    request: Request<'_>,
) -> Reply<bool> {
    authorize_edit(&webview, &bridge)?;
    no_args(request.body())?;
    let check = selection_check(&webview);
    profile_action(&webview, &bridge, &session, move |op, dir| op.clear_checked(dir, check)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn setup_never_accepts_a_webview_path_or_selector() {
        assert_eq!(no_args(&InvokeBody::Json(json!({}))), Ok(()));
        for value in [json!(null), json!([]), json!({"path":"/tmp"}), json!({"repository":"r"}),
            json!({"workspace":"w"}), json!({"branches":[]}), json!({"authorized":true})] {
            assert_eq!(no_args(&InvokeBody::Json(value)), Err("BAD_FRAME"));
        }
        assert_eq!(no_args(&InvokeBody::Raw(Vec::new())), Err("BAD_FRAME"));
    }

    #[test]
    fn promotion_retires_only_the_document_that_started_the_build() {
        let session = Arc::new(Session::new(true));
        let old = session.reserve().unwrap();
        session.reset();
        assert_eq!(old.finish_setup(), Err("FORBIDDEN"));
        assert!(!session.reader_ready());
        drop(old);
        let current = session.reserve().unwrap();
        assert!(matches!(session.reserve(), Err("BUSY")));
        current.finish_setup().unwrap();
        assert!(session.reader_ready());
        assert!(matches!(current.current(), Err("FORBIDDEN")));
        drop(current);
        session.reset();
        assert!(session.reader_ready());
        assert!(matches!(session.reserve(), Err("FORBIDDEN")));
        session.close();
        assert!(!session.reader_ready());
    }

    #[test]
    fn build_accepts_no_host_configuration_and_only_returns_safe_counts() {
        for key in ["program","grammar","allow","profile","store","selections","expected","args"] {
            assert_eq!(no_args(&InvokeBody::Json(json!({(key):"x"}))), Err("BAD_FRAME"));
        }
        let valid = json!({"files":0,"spans":9_007_199_254_740_991u64});
        assert_eq!(build_receipt(valid.clone()), Ok(valid));
        for bad in [
            json!({"files":0}), json!({"files":0,"spans":1,"path":"x"}),
            json!({"files":1,"spans":-1}), json!({"files":0.5,"spans":0}),
            json!({"files":"2","spans":0}), json!({"files":9_007_199_254_740_992u64,"spans":0}),
        ] {
            assert_eq!(build_receipt(bad), Err("BAD_FRAME"));
        }
    }

    #[test]
    fn save_accepts_only_ordered_pairs_of_branch_and_commit() {
        let row = json!({"branch":"main","commit":"a".repeat(40)});
        let valid = json!({"selections":[row]});
        assert_eq!(selections(&InvokeBody::Json(valid.clone())), Ok(vec![row.clone()]));
        for bad in [
            json!({"selections":[]}), json!({"selections":[row,row,row]}),
            json!({"selections":[row],"path":"/tmp"}),
            json!({"selections":[{"branch":"main","commit":"a".repeat(40),"path":"/tmp"}]}),
            json!({"selections":[{"branch":"main","commit":"A".repeat(40)}]}),
            json!({"selections":[{"branch":"main","commit":"a".repeat(41)}]}),
        ] {
            assert_eq!(selections(&InvokeBody::Json(bad)), Err("BAD_FRAME"));
        }
        assert_eq!(no_args(&InvokeBody::Json(valid)), Err("BAD_FRAME"));
    }

    #[cfg(unix)]
    fn repo(path: &Path, oid: &str) {
        let git = path.join(".git");
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::create_dir_all(git.join("refs/heads")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(git.join("refs/heads/main"), format!("{oid}\n")).unwrap();
    }

    #[cfg(unix)]
    fn select(session: &Arc<Session>, path: &Path) {
        let root = Root::resolve(path).unwrap();
        let metadata = refs::inspect(&root.path).unwrap();
        session.begin().unwrap().accept(root, metadata).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn saved_summary_survives_missing_repositories_without_regranting_access() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("selection");
        let a = base.join("app");
        let b = base.join("library");
        let session = Arc::new(Session::new(true));
        assert_eq!(session.reserve().unwrap().saved(&dir), Ok(Value::Null));
        let hashes = ["a".repeat(40), "b".repeat(64)];
        repo(&a, &hashes[0]);
        repo(&b, &hashes[1]);
        select(&session, &a);
        select(&session, &b);
        let choices = hashes.map(|hash| json!({"branch":"main","commit":hash}));
        let save = |rows: &[Value]| session.reserve().unwrap().save(&dir, rows);
        assert_eq!(save(&choices[..1]), Err("STALE"));
        assert_eq!(save(&[choices[1].clone(), choices[0].clone()]), Err("STALE"));
        let expected = json!({"repositories":[
            {"name":"app","branch":"main","commit":"a".repeat(40)},
            {"name":"library","branch":"main","commit":"b".repeat(64)}
        ]});
        assert_eq!(save(&choices), Ok(expected.clone()));
        assert!(session.0.lock().unwrap().roots.is_empty());
        assert_eq!(vacant(&dir), Err("STALE"));
        assert_eq!(save(&choices), Err("STALE"));
        session.close();
        std::fs::rename(a, base.join("moved")).unwrap();
        std::fs::rename(b, base.join("moved-library")).unwrap();
        let fresh = Arc::new(Session::new(true));
        assert_eq!(fresh.reserve().unwrap().saved(&dir), Ok(expected));
        assert!(fresh.0.lock().unwrap().roots.is_empty());
        assert_eq!(fresh.reserve().unwrap().clear(&dir), Ok(true));
        assert_eq!(fresh.reserve().unwrap().saved(&dir), Ok(Value::Null));
        assert_eq!(vacant(&dir), Ok(()));
    }

    #[cfg(unix)]
    #[test]
    fn reopen_checks_the_private_profile_before_and_after_a_long_handshake() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("selection");
        assert!(!open_enabled(&dir));
        assert!(!dir.exists());
        let path = base.join("offline");
        let mut profile = json!({"schema":"triai-selection/1","repositories":[{
            "path":path,"name":"offline","branch":"main","commit":"a".repeat(40),
            "device":"1","inode":"42"
        }]});
        record::create(&dir, &profile).unwrap();
        let session = Arc::new(Session::new(true));
        assert_eq!(session.reserve().unwrap().reopen::<()>(&dir, |_| panic!("unseen profile")), Err("STALE"));
        session.reserve().unwrap().saved(&dir).unwrap();
        let pending = session.reserve().unwrap();
        assert_eq!(pending.reopen(&dir, |expected| {
            assert_eq!(expected, &profile);
            assert!(matches!(session.reserve(), Err("BUSY")));
            Ok(())
        }), Ok(()));
        assert!(!path.exists());
        let guard = Arc::new(());
        let result = pending.reopen(&dir, |expected| {
            record::clear_if(&dir, Some(expected))?;
            profile["repositories"][0]["inode"] = json!("43");
            record::create(&dir, &profile)?;
            Ok(Arc::clone(&guard))
        });
        assert!(matches!(result, Err("STALE")));
        assert_eq!(Arc::strong_count(&guard), 1);
        assert!(!session.reader_ready());
        assert_eq!(pending.reopen::<()>(&dir, |_| panic!("replaced profile")), Err("STALE"));
        drop(pending);
        session.reserve().unwrap().saved(&dir).unwrap();
        let pending = session.reserve().unwrap();
        let stale = pending.reopen(&dir, |_| {
            session.reset();
            Ok(Arc::clone(&guard))
        });
        assert!(matches!(stale, Err("FORBIDDEN")));
        assert_eq!(Arc::strong_count(&guard), 1);
        assert!(!session.reader_ready());
    }

    #[cfg(unix)]
    #[test]
    fn build_requires_a_live_receipt_even_if_the_disk_already_has_one() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("selection");
        let root = base.join("app");
        let oid = "a".repeat(40);
        repo(&root, &oid);
        let owner = Arc::new(Session::new(true));
        select(&owner, &root);
        assert_eq!(owner.reserve().unwrap().build_profile(&dir), Err("STALE"));
        owner.reserve().unwrap().save(&dir, &[json!({"branch":"main","commit":oid})]).unwrap();
        let full = record::load(&dir).unwrap().unwrap();
        assert_eq!(owner.reserve().unwrap().build_profile(&dir).unwrap(), full);
        let reader = Arc::new(Session::new(true));
        assert_eq!(reader.reserve().unwrap().build_profile(&dir), Err("STALE"));
        reader.reserve().unwrap().saved(&dir).unwrap();
        let pending = reader.reserve().unwrap();
        assert_eq!(pending.build_profile(&dir).unwrap(), full);
        assert!(matches!(reader.reserve(), Err("BUSY")));
        reader.reset();
        assert_eq!(pending.build_profile(&dir), Err("FORBIDDEN"));
        drop(pending);
        assert_eq!(reader.reserve().unwrap().build_profile(&dir), Err("STALE"));
        reader.reserve().unwrap().saved(&dir).unwrap();
        owner.reserve().unwrap().clear(&dir).unwrap();
        assert_eq!(reader.reserve().unwrap().build_profile(&dir), Err("STALE"));
    }

    #[cfg(unix)]
    #[test]
    fn clear_is_bound_to_the_private_record_even_when_both_summaries_match() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("selection");
        let a = base.join("first/app");
        let b = base.join("other/app");
        let oid = "a".repeat(40);
        let choices = [json!({"branch":"main","commit":oid})];
        repo(&a, &oid);
        repo(&b, &oid);
        let writer = Arc::new(Session::new(true));
        let reader = Arc::new(Session::new(true));
        let peer = Arc::new(Session::new(true));
        select(&writer, &a);
        let first = writer.reserve().unwrap().save(&dir, &choices).unwrap();
        assert_eq!(reader.reserve().unwrap().saved(&dir).unwrap(), first);
        assert_eq!(peer.reserve().unwrap().saved(&dir).unwrap(), first);
        peer.reserve().unwrap().clear(&dir).unwrap();
        select(&peer, &b);
        assert_eq!(peer.reserve().unwrap().save(&dir, &choices).unwrap(), first);
        let replacement = record::load(&dir).unwrap().unwrap();
        assert_eq!(replacement["repositories"][0]["path"], json!(b));
        for old in [&writer, &reader] {
            assert_eq!(old.reserve().unwrap().build_profile(&dir), Err("STALE"));
            assert_eq!(old.reserve().unwrap().clear(&dir), Err("STALE"));
            assert_eq!(old.reserve().unwrap().clear(&dir), Err("STALE"));
            assert!(matches!(old.begin(), Err("STALE")));
            assert_eq!(record::load(&dir).unwrap().unwrap(), replacement);
        }
        peer.reset();
        assert_eq!(peer.reserve().unwrap().clear(&dir), Err("STALE"));
        assert_eq!(peer.reserve().unwrap().saved(&dir).unwrap(), first);
        assert_eq!(peer.reserve().unwrap().clear(&dir), Ok(true));
        assert!(record::load(&dir).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_a_draft_cannot_remove_another_sessions_new_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("selection");
        let path = base.join("app");
        let oid = "a".repeat(40);
        repo(&path, &oid);
        let draft = Arc::new(Session::new(true));
        let peer = Arc::new(Session::new(true));
        select(&draft, &path);
        assert_eq!(draft.reserve().unwrap().clear(&dir), Ok(true));
        assert!(draft.0.lock().unwrap().roots.is_empty());
        select(&draft, &path);
        select(&peer, &path);
        peer.reserve().unwrap().save(&dir, &[json!({"branch":"main","commit":oid})]).unwrap();
        assert_eq!(draft.reserve().unwrap().saved(&dir), Err("STALE"));
        assert_eq!(draft.reserve().unwrap().clear(&dir), Err("STALE"));
        assert_eq!(draft.0.lock().unwrap().roots.len(), 1);
        assert!(record::load(&dir).unwrap().is_some());
        assert_eq!(peer.reserve().unwrap().clear(&dir), Ok(true));
        assert_eq!(draft.reserve().unwrap().clear(&dir), Ok(true));
    }

    #[cfg(unix)]
    #[test]
    fn moved_branch_replaced_root_and_reloaded_window_cannot_save() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("selection");
        let a = base.join("app");
        let session = Arc::new(Session::new(true));
        let oid = "a".repeat(40);
        let choice = [json!({"branch":"main","commit":oid})];
        repo(&a, &oid);
        select(&session, &a);
        repo(&a, &"b".repeat(40));
        assert_eq!(session.reserve().unwrap().save(&dir, &choice), Err("STALE"));
        let changed = [json!({"branch":"main","commit":"b".repeat(40)})];
        assert_eq!(session.reserve().unwrap().save(&dir, &changed), Err("STALE"));
        std::fs::rename(&a, base.join("old")).unwrap();
        repo(&a, &oid);
        assert_eq!(session.reserve().unwrap().save(&dir, &choice), Err("STALE"));
        let pending = session.reserve().unwrap();
        session.reset();
        assert_eq!(pending.save(&dir, &choice), Err("FORBIDDEN"));
        assert_eq!(pending.clear(&dir), Err("FORBIDDEN"));
        assert_eq!(record::load(&dir), Ok(None));
    }

    #[test]
    fn cancellation_and_errors_release_the_only_slot() {
        let session = Arc::new(Session::new(true));
        let dialog = session.begin().unwrap();
        assert!(matches!(session.begin(), Err("BUSY")));
        drop(dialog);
        assert!(session.0.lock().unwrap().roots.is_empty());
        let dialog = session.begin().unwrap();
        assert!(matches!(session.reserve(), Err("BUSY")));
        session.reset();
        assert!(matches!(dialog.current(), Err("FORBIDDEN")));
        assert!(matches!(session.begin(), Err("BUSY")));
        drop(dialog);
        assert!(session.begin().is_ok());
    }

    #[test]
    fn only_two_distinct_native_choices_are_retained_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().canonicalize().unwrap();
        let dependency = first.join("dep");
        std::fs::create_dir(&dependency).unwrap();
        let session = Arc::new(Session::new(true));
        let select = |path: &Path| {
            let dialog = session.begin()?;
            dialog.accept(Root::resolve(path)?, json!({"name":"repo"}))
        };
        assert_eq!(select(&first), Ok(json!({"name":"repo"})));
        assert_eq!(select(&first), Err("DUPLICATE"));
        assert!(select(&dependency).is_ok());
        assert_eq!(select(&first), Err("LIMIT"));
        {
            let state = session.0.lock().unwrap();
            assert_eq!(state.roots.len(), 2);
            assert_eq!(state.roots[0].0.path, first);
            assert_eq!(state.roots[1].0.path, dependency);
        }
        session.reset();
        assert!(session.0.lock().unwrap().roots.is_empty());
        assert!(select(&dependency).is_ok());
        session.reset();
        assert!(session.0.lock().unwrap().roots.is_empty());
    }

    #[test]
    fn stale_dialog_cannot_restore_authority() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap();
        let session = Arc::new(Session::new(true));
        let old = session.begin().unwrap();
        session.reset();
        assert_eq!(old.accept(Root::resolve(&path).unwrap(), Value::Null), Err("FORBIDDEN"));
        let current = session.begin().unwrap();
        session.close();
        assert_eq!(current.accept(Root::resolve(&path).unwrap(), Value::Null), Err("FORBIDDEN"));
        for disabled in [session, Arc::new(Session::new(false))] {
            disabled.reset();
            assert!(matches!(disabled.begin(), Err("FORBIDDEN")));
            assert!(matches!(disabled.reserve(), Err("FORBIDDEN")));
            assert!(disabled.0.lock().unwrap().roots.is_empty());
        }
    }

    #[cfg(unix)]
    #[test]
    fn aliases_and_non_directories_are_rejected_before_inspection() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("repo");
        std::fs::create_dir_all(dir.join("child")).unwrap();
        std::os::unix::fs::symlink(&dir, root.join("link")).unwrap();
        std::fs::write(root.join("file"), []).unwrap();
        for path in [PathBuf::from("relative"), root.join("link"), root.join("link/child"),
            dir.join("../repo"), dir.join("./child"), root.join("file"), root.join("missing")] {
            assert!(matches!(Root::resolve(&path), Err("BAD_REPOSITORY")));
        }
    }
}
