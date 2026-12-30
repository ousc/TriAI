//! Installed programs have platform-specific locations and build-time content pins.
//! The package supplies no repository grants. Only a live picker can authorize
//! the producer; reopening an existing store never probes a checkout.
use super::{absolute, bundle, checked, executable, trusted, valid_handle, Host, Reply, DENY, IO};
use rustix::{
    fs::{mkdirat, open, openat, Mode, OFlags},
    io::Errno,
    process::geteuid,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{ErrorKind, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct Roots {
    resources: PathBuf,
    data: PathBuf,
}

static ROOTS: OnceLock<Roots> = OnceLock::new();

pub(super) fn initialize(resources: PathBuf, data: PathBuf) {
    let _ = ROOTS.set(Roots { resources, data });
}

struct Installed {
    program: PathBuf,
    daemon: PathBuf,
    grammar: PathBuf,
    digest: String,
    store: PathBuf,
}

fn verify(path: &Path, pin: Option<&str>, program: bool) -> Reply<()> {
    let pin = pin.filter(|pin| valid_handle(pin)).ok_or(DENY)?;
    let before = checked(path, false)?;
    if program { executable(path)?; }
    let limit = if program { 1024 * 1024 * 1024 } else { 16 * 1024 * 1024 };
    if before.nlink() != 1 || before.len() == 0 || before.len() > limit { return Err(DENY); }
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
    let file = File::from(open(path, flags, Mode::empty()).map_err(|_| DENY)?);
    let stamp = |meta: &std::fs::Metadata| {
        (meta.dev(), meta.ino(), meta.len(), meta.ctime(), meta.ctime_nsec())
    };
    let original = stamp(&before);
    if stamp(&file.metadata().map_err(|_| IO)?) != original { return Err(DENY); }
    let mut hash = Sha256::new();
    let mut input = file.take(before.len() + 1);
    let mut buf = [0; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(|_| IO)?;
        if n == 0 { break; }
        hash.update(&buf[..n]);
        total += n as u64;
    }
    if total != before.len() || stamp(&checked(path, false)?) != original
        || format!("{:x}", hash.finalize()) != pin
    { return Err(DENY); }
    Ok(())
}

#[cfg(target_os = "linux")]
fn resource_root(exe: &Path, bin: &Path, _store: &Path) -> Reply<PathBuf> {
    if !exe.ends_with("bin/triai-desktop") { return Err(DENY); }
    Ok(bin.parent().ok_or(DENY)?.join("lib/triAI"))
}

#[cfg(target_os = "macos")]
mod macos_bundle;

// The producer derives this same directory from its installed executable.
// Neither the selection profile nor the launching environment supplies a pin.
#[cfg(all(target_os = "linux", feature = "local-grammar"))]
pub(super) fn local_model(program: &Path) -> Reply<Option<&'static str>> {
    let Some(pin) = option_env!("TRIAI_LOCAL_MODEL_SHA256") else { return Ok(None) };
    if !valid_handle(pin) { return Err(DENY); }
    let exe = env::current_exe().map_err(|_| IO)?;
    let bin = exe.parent().ok_or(DENY)?;
    if !exe.ends_with("bin/triai-desktop") || program != bin.join("triai-bootstrap") {
        return Err(DENY);
    }
    let directory = bin.parent().ok_or(DENY)?.join("lib/triAI/model");
    checked(&directory, true)?;
    verify(&directory.join("installation.json"), Some(pin), false)?;
    Ok(Some(pin))
}

#[cfg(target_os = "macos")]
fn resource_root(exe: &Path, bin: &Path, store: &Path) -> Reply<PathBuf> {
    macos_bundle::resolve(exe, bin, store)
}

#[cfg(not(all(target_os = "linux", feature = "local-grammar")))]
fn grammar_root(resources: &Path) -> Reply<(PathBuf, &'static str)> {
    let digest = option_env!("TRIAI_INSTALLED_RESOURCES_SHA256").filter(|pin| valid_handle(pin)).ok_or(DENY)?;
    let validation = option_env!("TRIAI_VALIDATION_RESOURCES_SHA256");
    if validation.is_some_and(|pin|
        pin != digest || option_env!("TRIAI_INSTALLED_MODEL_SHA256").is_some()) {
        return Err(DENY);
    }
    let grammar = resources.join("staged");
    verify(&grammar.join("resources.json"), Some(digest), false)?;
    let mut raw = Vec::new();
    File::open(grammar.join("resources.json")).map_err(|_| DENY)?
        .take(65537).read_to_end(&mut raw).map_err(|_| DENY)?;
    if raw.len() > 65536 || format!("{:x}", Sha256::digest(&raw)) != digest {
        return Err(DENY);
    }
    let assets = grammar.join("assets");
    super::super::resources::verify_inventory(&raw, validation.is_none(), |path, hash, program| {
        verify(&assets.join(path), Some(hash), program)
    })?;
    if let Some(pin) = option_env!("TRIAI_INSTALLED_MODEL_SHA256") {
        let model = grammar.join("assets/model");
        verify(&model.join("installation.json"), Some(pin), false)?;
        executable(&model.join("triai-embed-worker"))?;
    }
    Ok((grammar, digest))
}

// For a private Linux build the grammar is the original sealed runner, never
// an alternative to a failed distribution check. The pinned bootstrap calls
// Tool::bundle to recheck the language locks and runtime before execution.
#[cfg(all(target_os = "linux", feature = "local-grammar"))]
fn grammar_root(resources: &Path) -> Reply<(PathBuf, &'static str)> {
    if option_env!("TRIAI_INSTALLED_RESOURCES_SHA256").is_some()
        || env::var_os("TRIAI_INSTALLED_RESOURCES_SHA256").is_some()
    { return Err(DENY); }
    let digest = option_env!("TRIAI_LOCAL_GRAMMAR_SHA256").filter(|pin| valid_handle(pin)).ok_or(DENY)?;
    let grammar = resources.join("grammar");
    let path = grammar.join("manifest.json");
    if checked(&path, false)?.len() > 65536 { return Err(DENY); }
    verify(&path, Some(digest), false)?;
    let mut raw = Vec::new();
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
    File::from(open(&path, flags, Mode::empty()).map_err(|_| DENY)?)
        .take(65537).read_to_end(&mut raw).map_err(|_| IO)?;
    if raw.len() > 65536 || format!("{:x}", Sha256::digest(&raw)) != digest { return Err(DENY); }
    let manifest: Value = serde_json::from_slice(&raw).map_err(|_| DENY)?;
    let probe = grammar.join("probe");
    if manifest["schema"] != "triai-grammar/2" || manifest["target"] != "x86_64-unknown-linux-gnu"
        || manifest["binary"] != "probe" || manifest["size"].as_u64() != Some(checked(&probe, false)?.len())
    { return Err(DENY); }
    verify(&probe, manifest["sha256"].as_str(), true)?;
    verify(&grammar.join("Cargo.lock"), manifest["cargo_lock"].as_str(), false)?;
    for name in ["cangjie", "arkts"] {
        verify(&grammar.join(format!("{name}.LICENSE")),
               manifest["grammar"][name]["sha256"]["LICENSE"].as_str(), false)?;
    }
    Ok((grammar, digest))
}

fn locate() -> Reply<Installed> { locate_for(None) }

fn locate_for(destination: Option<&Path>) -> Reply<Installed> {
    if env::var_os("TRIAI_INITIAL_HOST").is_some() { return Err(DENY); }
    let roots = ROOTS.get().ok_or(DENY)?;
    let exe = env::current_exe().map_err(|_| IO)?;
    executable(&exe)?;
    let bin = exe.parent().ok_or(DENY)?;
    let store = destination.unwrap_or(&roots.data).join("initial/knowledge");
    absolute(&store)?;
    let resources = resource_root(&exe, bin, &store)?;
    // The native resource root and the executable must refer to the same
    // installation. On Linux Tauri may spell this as bin/../lib/triAI.
    checked(&resources, true)?;
    if !roots.resources.is_absolute() || roots.resources.canonicalize().map_err(|_| DENY)? != resources {
        return Err(DENY);
    }
    let (grammar, digest) = grammar_root(&resources)?;
    let program = bin.join("triai-bootstrap");
    let daemon = bin.join("triai-daemon");
    #[cfg(all(target_os = "linux", feature = "local-grammar"))]
    local_model(&program)?;
    verify(&program, option_env!("TRIAI_INSTALLED_BOOTSTRAP_SHA256"), true)?;
    verify(&daemon, option_env!("TRIAI_INSTALLED_DAEMON_SHA256"), true)?;
    verify(&bin.join("triai-reader"), option_env!("TRIAI_INSTALLED_READER_SHA256"), true)?;
    bundle(&grammar)?;
    if store.starts_with(bin) || store.starts_with(&resources) { return Err(DENY); }
    Ok(Installed { program, daemon, grammar, digest: digest.to_owned(), store })
}

// Create only a private parent, never the store itself. Do this after native
// confirmation and reject writable ancestors, redirects and non-private leaves.
fn private_parent(path: &Path) -> Reply<()> {
    absolute(path)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut dir = File::from(open("/", flags, Mode::empty()).map_err(|_| IO)?);
    for component in path.iter().skip(1) {
        let child = match openat(&dir, component, flags, Mode::empty()) {
            Ok(child) => child,
            Err(Errno::NOENT) => {
                match mkdirat(&dir, component, Mode::from_raw_mode(0o700)) {
                    Ok(()) => dir.sync_all().map_err(|_| IO)?,
                    Err(Errno::EXIST) => {}
                    Err(_) => return Err(IO),
                }
                openat(&dir, component, flags, Mode::empty()).map_err(|_| DENY)?
            }
            Err(_) => return Err(DENY),
        };
        dir = File::from(child);
        if !trusted(&dir.metadata().map_err(|_| IO)?, true) { return Err(DENY); }
    }
    let meta = dir.metadata().map_err(|_| IO)?;
    if meta.uid() != geteuid().as_raw() || meta.mode() & 0o7777 != 0o700 { return Err(DENY); }
    Ok(())
}

pub(crate) fn installed_build_available() -> Reply<bool> {
    let install = locate()?;
    #[cfg(target_os = "macos")]
    if crate::setup::installed_host() {
        return crate::setup::initial_available(&ROOTS.get().ok_or(DENY)?.data);
    }
    Ok(matches!(install.store.symlink_metadata(),
        Err(error) if error.kind() == ErrorKind::NotFound))
}

pub(super) fn workspace(expected: &Value, api_digest: Option<&str>) -> Reply<String> {
    super::super::workspace(expected, api_digest)
}

#[cfg(installed_bootstrap)]
fn published_mode(mut host: Host, expected: &Value) -> Reply<Host> {
    // The published workspace must identify exactly one namespace. Do not
    // infer a mode from checkout count or retry a failed receipt in another mode.
    let dir = host.publication_directory()?;
    let saved = super::private_bytes(&dir, "workspace", 256)?;
    let syntax = saved == host.workspace.as_bytes();
    let api = if host.allow.len() == 2 {
        let current = workspace(expected, Some(&host.sha256))?;
        #[cfg(target_os = "macos")]
        let current = if !syntax && current.as_bytes() != saved.as_slice() {
            let prior = host.compatible_receipt_manifest().ok_or("STALE")?;
            workspace(expected, Some(prior))?
        } else { current };
        Some(current)
    } else { None };
    match (syntax, api.filter(|id| id.as_bytes() == saved.as_slice())) {
        (true, None) => {}
        (false, Some(id)) => {
            host.workspace = id;
            host.api_slot = true;
        }
        _ => return Err("STALE"),
    }
    host.check_binding(expected)?;
    Ok(host)
}

pub(super) fn configured(expected: &Value, roots: Option<&[PathBuf]>) -> Reply<Host> {
    // Producer grants always require live picker roots on Mac.
    #[cfg(target_os = "macos")]
    if roots.is_none() { return Err(DENY); }
    describe(expected, roots)
}

#[cfg(all(installed_bootstrap, target_os = "macos"))]
pub(super) fn published_host(expected: &Value) -> Reply<Host> {
    let host = describe(expected, None)?;
    host.validate_store()?;
    Ok(host)
}

#[cfg(all(installed_bootstrap, target_os = "macos"))]
pub(super) fn verify_published_selection(expected: &Value, expected_workspace: &str) -> Reply<()> {
    // No picker roots, no filesystem access to the saved checkout paths.
    // Keep the description private: the summary confers no launch authority.
    if workspace(expected, None)? != expected_workspace { return Err("STALE"); }
    describe(expected, None).map(|_| ())
}

fn describe(expected: &Value, roots: Option<&[PathBuf]>) -> Reply<Host> {
    describe_at(expected, roots, None)
}

pub(super) fn describe_at(expected: &Value, roots: Option<&[PathBuf]>, destination: Option<&Path>) -> Reply<Host> {
    let installed = locate_for(destination)?;
    let rows = expected["repositories"].as_array().ok_or(DENY)?;
    if expected["schema"] != "triai-selection/1"
        || rows.is_empty()
        || roots.is_some_and(|paths| paths.len() != rows.len())
    { return Err(DENY); }

    let mut allow = Vec::with_capacity(rows.len());
    let mut unique = std::collections::HashSet::new();
    let syntax_workspace = workspace(expected, None)?;
    for (index, row) in rows.iter().enumerate() {
        let path = Path::new(row["path"].as_str().ok_or(DENY)?);
        absolute(path)?;
        #[cfg(target_os = "macos")]
        if path.starts_with(installed.program.ancestors().nth(3).ok_or(DENY)?) {
            return Err(DENY);
        }
        if installed.store.starts_with(path) || path.starts_with(&installed.store)
            || installed.program.starts_with(path) || installed.grammar.starts_with(path)
            || !unique.insert(path)
        { return Err(DENY); }
        #[cfg(all(target_os = "linux", feature = "local-grammar"))]
        if option_env!("TRIAI_LOCAL_MODEL_SHA256").is_some() {
            let model = installed.grammar.with_file_name("model");
            if model.starts_with(path) || path.starts_with(model) { return Err(DENY); }
        }
        // Only the paths independently held by the native picker authorize
        // building. A restored profile is compared offline and never opened.
        if let Some(approved) = roots {
            let selected = &approved[index];
            if selected.as_os_str() != path.as_os_str() { return Err("STALE"); }
            let meta = checked(selected, true)?;
            if row["device"] != meta.dev().to_string() || row["inode"] != meta.ino().to_string() {
                return Err("STALE");
            }
            allow.push(selected.clone());
        } else {
            allow.push(path.to_path_buf());
        }
    }
    if roots.is_some() {
        private_parent(installed.store.parent().ok_or(DENY)?)?;
    } else {
        // Reopen is bound to an already published private store. There is no
        // implicit migration, repair, or attempt to build from a saved path.
        checked(&installed.store, true)?;
    }
    // A bound host cannot run the producer. The caller validates the store
    // and its private selection receipt before starting the read-only service.
    let host = Host {
        program: installed.program,
        daemon: Some(installed.daemon),
        grammar: installed.grammar,
        sha256: installed.digest,
        staged: !super::LOCAL_GRAMMAR,
        store: installed.store,
        workspace: syntax_workspace,
        release: "first".to_owned(),
        allow,
        api_slot: false,
        libs: None,
        #[cfg(target_os = "linux")]
        position_sources: None,
        #[cfg(target_os = "linux")]
        call_sources: None,
        #[cfg(target_os = "linux")]
        archive_sources: None,
        expected: roots.is_none().then(|| expected.clone()),
    };
    #[cfg(installed_bootstrap)]
    if roots.is_none() { return published_mode(host, expected); }
    Ok(host)
}
