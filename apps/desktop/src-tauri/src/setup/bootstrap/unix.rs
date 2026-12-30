use rustix::{
    fs::{Mode, OFlags, fcntl_getfl, fcntl_setfl, open, openat},
    process::{Pid, Signal, geteuid, kill_process_group},
};
use serde::Deserialize;
#[cfg(target_os = "linux")]
use super::approvals::{Position, Call, ArchiveSource, archives, calls, positions};
use serde_json::{Value, json};
use triai_daemon::selection_binding::{MAX_POLICY, digest_for};
use std::{
    fs::{self, Metadata},
    io::{ErrorKind, Read, Write},
    os::{fd::AsFd, unix::{fs::MetadataExt, process::CommandExt}},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

type Reply<T> = Result<T, &'static str>;
const DENY: &str = "FORBIDDEN";
const IO: &str = "UNAVAILABLE";
const INVALID: &str = "BAD_FRAME";
const MAX_RECEIPT: usize = 4096;
const MAX_INPUT: usize = 32768;
const LOCAL_GRAMMAR: bool = cfg!(all(target_os = "linux", feature = "local-grammar"));

#[cfg(all(feature = "custom-protocol", not(feature = "offline-smoke")))]
mod installed;

#[cfg(all(installed_bootstrap, target_os = "macos"))]
pub(super) mod macos_launch;

#[cfg(installed_bootstrap)]
pub(crate) use installed::installed_build_available;

#[cfg(all(installed_bootstrap, target_os = "macos"))]
pub(super) fn verify_published_selection(expected: &Value, workspace: &str) -> Reply<()> {
    installed::verify_published_selection(expected, workspace)
}

#[cfg(all(feature = "custom-protocol", not(feature = "offline-smoke")))]
pub(super) fn install_roots(resources: PathBuf, data: PathBuf) {
    if std::env::var_os("TRIAI_INITIAL_HOST").is_none() {
        installed::initialize(resources, data);
    }
}

#[cfg(installed_bootstrap)]
use super::approvals::valid_handle;

// A Mac build host can only be constructed from the verified installation.
#[cfg_attr(target_os = "linux", derive(Deserialize), serde(deny_unknown_fields))]
pub(super) struct Host {
    program: PathBuf,
    store: PathBuf,
    workspace: String,
    release: String,
    grammar: PathBuf,
    #[cfg_attr(target_os = "linux", serde(default))]
    staged: bool,
    sha256: String,
    allow: Vec<PathBuf>,
    #[cfg_attr(target_os = "linux", serde(default, rename = "resolution", deserialize_with = "resolution"))]
    api_slot: bool,
    libs: Option<PathBuf>,
    daemon: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    position_sources: Option<Vec<Position>>,
    #[cfg(target_os = "linux")]
    call_sources: Option<Vec<Call>>,
    #[cfg(target_os = "linux")]
    archive_sources: Option<Vec<ArchiveSource>>,
    // Only the current native setup session supplies this receipt.
    #[cfg_attr(target_os = "linux", serde(skip))]
    expected: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    workspace: String,
    release: String,
    files: u64,
    spans: u64,
}

fn absolute(path: &Path) -> Reply<()> {
    let raw = path.to_str().ok_or(DENY)?;
    let rest = raw.strip_prefix('/').ok_or(DENY)?;
    if raw.len() > 4096 || raw.chars().any(char::is_control)
        || rest.split('/').count() > 128
        || rest.split('/').any(|part| matches!(part, "" | "." | "..") || part.len() > 255)
    { return Err(DENY); }
    Ok(())
}

fn trusted(meta: &Metadata, ancestor: bool) -> bool {
    let owner = meta.uid() == geteuid().as_raw() || meta.uid() == 0;
    let sticky = ancestor && meta.uid() == 0 && meta.mode() & 0o1000 != 0;
    owner && !meta.is_symlink() && (meta.mode() & 0o022 == 0 || sticky)
}

fn checked(path: &Path, directory: bool) -> Reply<Metadata> {
    absolute(path)?;
    for ancestor in path.ancestors().skip(1) {
        let meta = ancestor.symlink_metadata().map_err(|_| DENY)?;
        #[cfg(all(installed_bootstrap, target_os = "macos"))]
        if ancestor == Path::new("/Applications") && meta.mode() & 0o022 != 0 {
            if !crate::macos_install::system_bundle_ancestor(path, ancestor, &meta) { return Err(DENY); }
            continue;
        }
        if !meta.is_dir() || !trusted(&meta, true) { return Err(DENY); }
    }
    let meta = path.symlink_metadata().map_err(|_| DENY)?;
    if !trusted(&meta, false) || !(if directory {meta.is_dir()} else {meta.is_file()}) {
        return Err(DENY);
    }
    Ok(meta)
}

// Includes dynamic loader subdirectories, not just top-level .so files.
fn bundle(path: &Path) -> Reply<()> {
    checked(path, true)?;
    let mut pending = vec![path.to_owned()];
    let mut budget = 4096usize;
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(dir).map_err(|_| DENY)? {
            budget = budget.checked_sub(1).ok_or(DENY)?;
            let entry = item.map_err(|_| DENY)?;
            let meta = entry.metadata().map_err(|_| DENY)?;
            if !trusted(&meta, false) { return Err(DENY); }
            if meta.is_dir() { pending.push(entry.path()); }
            else if !meta.is_file() { return Err(DENY); }
        }
    }
    Ok(())
}

fn host_settings(expected: Option<&Value>, roots: Option<&[PathBuf]>) -> Reply<Host> {
    if LOCAL_GRAMMAR && std::env::var_os("TRIAI_INITIAL_HOST").is_some() {
        return Err(DENY);
    }
    #[cfg(target_os = "macos")]
    if std::env::var_os("TRIAI_INITIAL_HOST").is_some() || roots.is_none() {
        return Err(DENY);
    }
    #[cfg(target_os = "linux")]
    match std::env::var("TRIAI_INITIAL_HOST") {
        Ok(raw) => return parse_host(&raw),
        Err(std::env::VarError::NotUnicode(_)) => return Err(DENY),
        Err(std::env::VarError::NotPresent) => {}
    }
    #[cfg(all(feature = "custom-protocol", not(feature = "offline-smoke")))]
    {
        if roots.is_some_and(|paths| paths.is_empty()) { return Err(DENY); }
        let host = installed::configured(expected.ok_or(IO)?, roots)?;
        if host.staged == LOCAL_GRAMMAR || host.has_sources() || host.daemon.is_none()
            || roots.is_some_and(|paths| paths != host.allow.as_slice())
        { return Err(DENY); }
        Ok(host)
    }
    #[cfg(not(all(feature = "custom-protocol", not(feature = "offline-smoke"))))]
    {
        let _ = (expected, roots);
        Err(IO)
    }
}

#[cfg(target_os = "linux")]
fn resolution<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    match String::deserialize(d)?.as_str() {
        "api-slot/1" => Ok(true),
        _ => Err(serde::de::Error::custom("unsupported resolution")),
    }
}

#[cfg(target_os = "linux")]
fn parse_host(raw: &str) -> Reply<Host> {
    if raw.len() > MAX_INPUT { return Err(DENY); }
    // Typed decoding rejects duplicate keys. Require named records as well:
    // serde's default struct decoding also accepts positional arrays.
    let host: Host = serde_json::from_str(raw).map_err(|_| DENY)?;
    let input: Value = serde_json::from_str(raw).map_err(|_| DENY)?;
    if !input.is_object() || !host.valid_roots() { return Err(DENY); }
    for key in ["position_sources", "call_sources", "archive_sources"] {
        if let Some(entries) = input.get(key) {
            if host.daemon.is_none() || !entries.as_array().is_some_and(|a| a.iter().all(Value::is_object)) {
                return Err(DENY);
            }
        }
    }
    host.validate_sources()?;
    Ok(host)
}

pub(super) fn enabled() -> bool {
    #[cfg(all(feature = "custom-protocol", not(feature = "offline-smoke")))]
    if std::env::var_os("TRIAI_INITIAL_HOST").is_none() {
        return installed::installed_build_available().unwrap_or(false);
    }
    host_settings(None, None).and_then(|host| host.validate()).is_ok()
}

#[cfg(installed_bootstrap)]
pub(super) fn extend(data: &Path, expected: &Value, roots: &[PathBuf], active: impl Fn() -> bool) -> Reply<Value> {
    let host = installed::describe_at(expected, Some(roots), Some(data))?;
    host.validate()?;
    let receipt = host.run(&data.join("selection"), expected, &active)?;
    let published = installed::describe_at(expected, None, Some(data))?;
    published.validate_store()?;
    if !active() || published.workspace != host.workspace { return Err("STALE"); }
    Ok(receipt)
}

pub(super) fn configured(expected: &Value, roots: &[PathBuf]) -> Reply<Host> {
    let host = host_settings(Some(expected), Some(roots))?;
    host.validate()?;
    Ok(host)
}

#[cfg(installed_bootstrap)]
pub(super) fn configured_api(expected: &Value, roots: &[PathBuf]) -> Reply<Host> {
    if roots.len() != 2 || std::env::var_os("TRIAI_INITIAL_HOST").is_some() {
        return Err(DENY);
    }
    // This entry point receives both live picker grants from the caller.
    // Do not accept the host override or a restored read-only configuration.
    let mut host = installed::configured(expected, Some(roots))?;
    if host.staged == LOCAL_GRAMMAR || host.has_sources() || host.daemon.is_none() || host.expected.is_some()
        || host.libs.is_some() || host.allow.as_slice() != roots
    { return Err(DENY); }
    host.workspace = installed::workspace(expected, Some(&host.sha256))?;
    host.api_slot = true;
    host.validate()?;
    Ok(host)
}

#[cfg(target_os = "linux")]
fn published(expected: Option<&Value>) -> Reply<Option<Host>> {
    let host = host_settings(expected, None)?;
    if host.daemon.is_none() { return Ok(None); }
    host.validate_store()?;
    Ok(Some(host))
}

#[cfg(target_os = "linux")]
pub(super) fn source_enabled() -> bool {
    matches!(published(None), Ok(Some(host)) if host.has_sources())
}

#[cfg(target_os = "linux")]
pub(super) fn call_enabled() -> bool {
    matches!(published(None), Ok(Some(host)) if host.call_sources.is_some())
}

#[cfg(target_os = "linux")]
pub(super) fn archive_enabled() -> bool {
    matches!(published(None), Ok(Some(host)) if host.archive_sources.is_some())
}

#[cfg(target_os = "linux")]
pub(super) fn archive_allowed(request:&Value,response:Option<(&Value,u64)>)->bool {
    let Ok(Some(host))=published(None) else {return false};
    if request["workspace"]!=host.workspace || request["release"]!=host.release {return false;}
    let Some(entries)=host.archive_sources else {return false};
    super::approvals::archive_allowed(&entries,request,response)
}

#[cfg(target_os = "linux")]
pub(super) fn after_build(expected: &Value, api_slot: bool) -> Reply<Option<Host>> {
    let host = published(Some(expected))?;
    if cfg!(installed_bootstrap) && std::env::var_os("TRIAI_INITIAL_HOST").is_none()
        && host.as_ref().is_none_or(|host| host.api_slot != api_slot)
    { return Err("STALE"); }
    host.map(|host| host.bind(expected, false)).transpose()
}

#[cfg(target_os = "linux")]
pub(super) fn reopen(expected: &Value) -> Reply<Host> {
    published(Some(expected)).map_err(|_| "STALE")?.ok_or(DENY)?.bind(expected, true)
}

// Read publication files relative to the same directory handle. Reject
// FIFOs, symlinks, hard links and oversized input before allocating.
fn private_bytes(dir: &fs::File, name: &str, limit: usize) -> Reply<Vec<u8>> {
    private_record(dir, name, limit).map(|(bytes, _)| bytes)
}

fn private_record(dir: &fs::File, name: &str, limit: usize) -> Reply<(Vec<u8>, Metadata)> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW
        | OFlags::NONBLOCK | OFlags::NOCTTY;
    let file = fs::File::from(openat(dir, name, flags, Mode::empty()).map_err(|_| "STALE")?);
    let meta = file.metadata().map_err(|_| "STALE")?;
    if !meta.is_file() || meta.mode() & 0o7777 != 0o600 || meta.uid() != geteuid().as_raw()
        || meta.nlink() != 1 || meta.len() == 0 || meta.len() > limit as u64
    { return Err("STALE"); }
    let mut bytes = Vec::new();
    (&file).take(meta.len() + 1).read_to_end(&mut bytes).map_err(|_| "STALE")?;
    let after = file.metadata().map_err(|_| "STALE")?;
    if bytes.len() as u64 != meta.len() || meta.ctime() != after.ctime()
        || meta.ctime_nsec() != after.ctime_nsec() || after.nlink() != 1
    { return Err("STALE"); }
    Ok((bytes, after))
}

#[cfg(all(installed_bootstrap, target_os = "macos"))]
pub(super) fn grant_bytes(parent: &Path) -> Reply<(Vec<u8>, super::grant::Stamp)> {
    let (bytes, meta) = private_record(&Host::private_directory(parent)?, "source-grant.json", MAX_INPUT)?;
    Ok((bytes, (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())))
}

fn executable(path: &Path) -> Reply<()> {
    let meta = checked(path, false)?;
    if meta.mode() & 0o111 == 0 || meta.mode() & 0o6000 != 0 { return Err(DENY); }
    Ok(())
}

#[cfg(any(installed_bootstrap, all(target_os = "linux", feature = "local-grammar", not(feature = "offline-smoke"))))]
fn check_model_policy(policy: &[u8], pin: Option<&str>, fresh: bool) -> Reply<()> {
    // Decode the fields that carry model authority separately. Serde rejects
    // duplicate fields, and a present pin must be a string, never JSON null.
    #[derive(Deserialize)]
    struct Policy {
        #[serde(default)]
        text_search: Vec<Selection>,
    }
    #[derive(Deserialize)]
    struct Selection {
        #[serde(default, deserialize_with = "manifest")]
        vector_manifest: Option<String>,
    }
    fn manifest<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        String::deserialize(d).map(Some)
    }
    let policy: Policy = serde_json::from_slice(policy).map_err(|_| "STALE")?;
    // A previously published lexical-only store stays lexical. Never add a
    // model to old selections or accept a partially bound set of releases.
    if !fresh && policy.text_search.iter().all(|row| row.vector_manifest.is_none()) {
        return Ok(());
    }
    if policy.text_search.iter().any(|row| row.vector_manifest.as_deref() != pin) {
        return Err("STALE");
    }
    Ok(())
}

impl Host {
    #[cfg(target_os = "linux")]
    fn bind(mut self, expected: &Value, reopening: bool) -> Reply<Self> {
        if !reopening && self.has_sources() { return Err(DENY); }
        self.check_binding(expected)?;
        self.expected = Some(expected.clone());
        Ok(self)
    }

    #[cfg(target_os = "macos")]
    fn has_sources(&self) -> bool { false }

    #[cfg(target_os = "linux")]
    fn has_sources(&self) -> bool {
        self.position_sources.is_some() || self.call_sources.is_some() || self.archive_sources.is_some()
    }

    #[cfg(target_os = "linux")]
    fn validate_sources(&self) -> Reply<()> {
        if let Some(rows)=&self.archive_sources {
            if self.position_sources.is_some() || self.call_sources.is_some() || self.daemon.is_none() {
                return Err(DENY);
            }
            return archives(rows,&self.workspace,&self.release);
        }
        match (&self.position_sources, &self.call_sources) {
            (None, None) => Ok(()),
            (Some(rows), None) => positions(rows),
            (None, Some(rows)) if self.api_slot && self.valid_roots() => calls(rows),
            _ => Err(DENY),
        }
    }

    fn valid_roots(&self) -> bool {
        !self.allow.is_empty()
            && (!self.api_slot || self.allow.len() == 2)
            && self.allow.iter().collect::<std::collections::HashSet<_>>().len() == self.allow.len()
    }

    // These two pinned manifests differ only in components.json and SKILL.md.
    // The installed binaries and resource tree are always checked against their
    // own pins. A prior manifest can only verify an existing publication.
    #[cfg(all(installed_bootstrap, target_os = "macos"))]
    fn compatible_receipt_manifest(&self) -> Option<&'static str> {
        match self.sha256.as_str() {
            "def102d24ebf60e8db9c35b6460d752c29b452514e767757714710734143ae25" =>
                Some("5390d469f470a35533d6a7c6915d4857ecec698ddd95eaa1f86a9274ab51abc2"),
            _ => None,
        }
    }

    fn check_binding(&self, expected: &Value) -> Reply<()> {
        self.check_publication(expected, false)
    }

    fn publication_directory(&self) -> Reply<fs::File> {
        Self::private_directory(&self.store)
    }

    fn private_directory(path: &Path) -> Reply<fs::File> {
        let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        #[cfg(not(target_os = "macos"))]
        let dir = fs::File::from(open(path, flags, Mode::empty()).map_err(|_| "STALE")?);
        #[cfg(target_os = "macos")]
        let dir = {
            absolute(path)?;
            let mut dir = fs::File::from(open("/", flags, Mode::empty()).map_err(|_| "STALE")?);
            for part in path.iter().skip(1) {
                if !trusted(&dir.metadata().map_err(|_| "STALE")?, true) { return Err("STALE"); }
                dir = fs::File::from(openat(&dir, part, flags, Mode::empty()).map_err(|_| "STALE")?);
            }
            dir
        };
        let meta = dir.metadata().map_err(|_| "STALE")?;
        if meta.uid() != geteuid().as_raw() || meta.mode() & 0o077 != 0 { return Err("STALE"); }
        #[cfg(target_os = "macos")]
        if meta.mode() & 0o7777 != 0o700 { return Err("STALE"); }
        Ok(dir)
    }

    fn check_publication(&self, expected: &Value, _fresh: bool) -> Reply<()> {
        let selected = expected["repositories"].as_array().ok_or("STALE")?;
        if selected.len() != self.allow.len() || selected.iter().zip(&self.allow).any(|(repo, root)| {
            repo["path"].as_str().is_none_or(|path| root.to_str() != Some(path))
        }) { return Err("STALE"); }
        let dir = self.publication_directory()?;
        #[cfg(target_os = "macos")]
        let meta = dir.metadata().map_err(|_| "STALE")?;
        #[cfg(target_os = "macos")]
        if private_bytes(&dir, "workspace", 256)? != self.workspace.as_bytes() {
            return Err("STALE");
        }
        let bound = private_bytes(&dir, "selection.sha256", 64)?;
        if bound.len() != 64 { return Err("STALE"); }
        let policy = private_bytes(&dir, "policy.json", MAX_POLICY)?;
        let actual = digest_for(expected, &self.workspace, &self.release, &self.sha256, &policy, self.api_slot)
            .map_err(|_| "STALE")?;
        if bound != actual.as_bytes() {
            #[cfg(all(installed_bootstrap, target_os = "macos"))]
            {
                let prior = self.compatible_receipt_manifest().filter(|_| !_fresh).ok_or("STALE")?;
                let prior_receipt = digest_for(expected, &self.workspace, &self.release, prior, &policy, self.api_slot)
                    .map_err(|_| "STALE")?;
                if bound != prior_receipt.as_bytes() { return Err("STALE"); }
            }
            #[cfg(not(all(installed_bootstrap, target_os = "macos")))]
            return Err("STALE");
        }
        #[cfg(target_os = "macos")]
        {
            let current = checked(&self.store, true).map_err(|_| "STALE")?;
            let stamp = |m: &Metadata| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec());
            if stamp(&current) != stamp(&meta) { return Err("STALE"); }
        }
        #[cfg(all(target_os = "linux", feature = "local-grammar", not(feature = "offline-smoke")))]
        check_model_policy(&policy, installed::local_model(&self.program).map_err(|_| "STALE")?, _fresh)?;
        #[cfg(all(installed_bootstrap, not(all(target_os = "linux", feature = "local-grammar"))))]
        if let Some(pin) = option_env!("TRIAI_INSTALLED_MODEL_SHA256") {
            check_model_policy(&policy, Some(pin), _fresh)?;
        }
        Ok(())
    }

    fn validate_settings(&self) -> Reply<()> {
        if LOCAL_GRAMMAR && (self.staged || self.libs.is_some() || self.daemon.is_none()
            || self.has_sources() || std::env::var_os("TRIAI_INITIAL_HOST").is_some())
        { return Err(DENY); }
        #[cfg(target_os = "macos")]
        if !self.staged || self.libs.is_some() {
            return Err(DENY);
        }
        if !self.valid_roots()
            || self.workspace.len() > 256 || matches!(self.workspace.as_str(), "." | "..")
            || !self.workspace.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
            || self.release.len() > 255 || self.release.trim() != self.release
            || self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || [&self.workspace, &self.release].iter().any(|s| s.trim().is_empty() || s.starts_with("--")
                || s.chars().any(char::is_control))
        { return Err(DENY); }
        absolute(&self.store)?;
        if (self.staged || LOCAL_GRAMMAR)
            && (self.grammar.starts_with(&self.store) || self.store.starts_with(&self.grammar)) {
            return Err(DENY);
        }
        for path in &self.allow {
            absolute(path)?;
            // Never execute a selected checkout's own tools or load its
            // runtime libraries, even if the checkout is owned by this user.
            if self.store.starts_with(path) || self.program.starts_with(path)
                || ((self.staged || LOCAL_GRAMMAR) && path.starts_with(&self.grammar))
                || self.grammar.starts_with(path) || self.libs.as_ref().is_some_and(|libs|
                    libs.starts_with(path) || path.starts_with(libs))
            { return Err(DENY); }
        }
        let parent = checked(self.store.parent().ok_or(DENY)?, true)?;
        if parent.uid() != geteuid().as_raw() || parent.mode() & 0o077 != 0 { return Err(DENY); }
        if let Some(daemon) = &self.daemon {
            absolute(daemon)?;
            let reader = daemon.with_file_name("triai-reader");
            if daemon == &reader || self.allow.iter().any(|root|
                daemon.starts_with(root) || reader.starts_with(root))
            { return Err(DENY); }
            executable(daemon)?;
            executable(&reader)?;
        }
        if let Some(path) = &self.libs {
            if path.to_str().ok_or(DENY)?.contains([':', ';', '$']) { return Err(DENY); }
            bundle(path)?;
        }
        Ok(())
    }

    fn validate(&self) -> Reply<()> {
        #[cfg(target_os = "macos")]
        if self.expected.is_some() { return Err(DENY); }
        if self.has_sources() { return Err(DENY); }
        self.validate_settings()?;
        if !matches!(self.store.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound) {
            return Err(DENY);
        }
        for path in &self.allow { checked(path, true)?; }
        executable(&self.program)?;
        bundle(&self.grammar)?;
        if self.staged {
            // Tool::staged authenticates this manifest and both grammar files
            // against the host's digest before invoking the parser.
            let manifest = checked(&self.grammar.join("resources.json"), false)?;
            let assets = self.grammar.join("assets/grammar");
            let notice = checked(&assets.join("THIRD-PARTY-NOTICES.txt"), false)?;
            let parser = assets.join("triai-syntax");
            let binary = checked(&parser, false)?;
            if manifest.len() > 65536 || [manifest, notice, binary].iter().any(|m| m.len() == 0 || m.nlink() != 1) {
                return Err(DENY);
            }
            executable(&parser)?;
        }
        Ok(())
    }

    // The selection can be detached after publication. Never reopen its
    // checkouts or invoke the builder to connect a read-only service.
    fn validate_store(&self) -> Reply<()> {
        self.validate_settings()?;
        for path in [&self.store, &self.store.join("objects")] {
            let meta = checked(path, true)?;
            if meta.uid() != geteuid().as_raw() || meta.mode() & 0o077 != 0 { return Err(DENY); }
        }
        for name in ["workspace", "policy.json", "catalog.lbug"] {
            let meta = checked(&self.store.join(name), false)?;
            if meta.uid() != geteuid().as_raw() || meta.nlink() != 1 || meta.len() == 0
                || (name != "catalog.lbug" && meta.mode() & 0o077 != 0)
                || (name == "workspace" && meta.len() != self.workspace.len() as u64)
            { return Err(DENY); }
        }
        #[cfg(target_os = "linux")]
        if fs::read(self.store.join("workspace")).map_err(|_| DENY)? != self.workspace.as_bytes() {
            return Err(DENY);
        }
        #[cfg(target_os = "macos")]
        self.check_publication(self.expected.as_ref().ok_or(DENY)?, false)?;
        if !matches!(self.store.join("initial.json").symlink_metadata(),
                Err(e) if e.kind() == ErrorKind::NotFound)
        { return Err(DENY); }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn service_command(&self) -> Reply<Command> {
        let mut command = Command::new(self.daemon.as_ref().ok_or(DENY)?);
        command.env_clear().current_dir("/")
            .env("TRIAI_OWNER_PID", std::process::id().to_string())
            .env("TRIAI_STORE", &self.store).env("TRIAI_WORKSPACE", &self.workspace);
        super::clause_host(&mut command);
        if self.has_sources() {
            // Only a verified reopen may bind a host with a byte grant.
            self.expected.as_ref().ok_or(DENY)?;
            self.validate_sources()?;
            let mut grant = json!({"workspace":self.workspace,"release":self.release});
            if let Some(rows) = &self.archive_sources {
                grant["archives"] = json!(rows);
            } else if let Some(rows) = &self.call_sources {
                grant["calls"] = json!(rows);
            } else {
                grant["approved"] = json!(self.position_sources);
            }
            command.env("TRIAI_POSITION_GRANT", grant.to_string());
        }
        if let Some(path) = &self.libs { command.env("LD_LIBRARY_PATH", path); }
        Ok(command)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn start(self, active: impl Fn() -> bool) -> Reply<(PathBuf, String, String, Child)> {
        if !active() { return Err("STALE"); }
        self.validate_store()?;
        let expected = self.expected.as_ref().ok_or(DENY)?;
        self.check_binding(expected)?;
        #[cfg(installed_bootstrap)]
        if std::env::var_os("TRIAI_INITIAL_HOST").is_none() {
            super::query_mode::choose(&self.store, &self.workspace, || {
                active() && self.check_binding(expected).is_ok()
            });
            if !active() { return Err("STALE"); }
            self.validate_store()?;
            self.check_binding(expected)?;
        }
        let mut worker = Worker(Some(launch(self.service_command()?, &active, Duration::from_secs(45),
            self.has_sources())?));
        self.check_binding(expected)?;
        if !active() { return Err("STALE"); }
        Ok((self.store, self.workspace, self.release, worker.0.take().ok_or(IO)?))
    }

    fn command(&self, profile: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.env_clear().env("PATH", "/usr/bin:/bin").env("LANG", "C.UTF-8")
            .current_dir("/").arg("--profile").arg(profile)
            .arg("--store").arg(&self.store).arg("--workspace").arg(&self.workspace)
            .arg("--release").arg(&self.release).arg("--grammar").arg(&self.grammar)
            .arg("--sha256").arg(&self.sha256);
        #[cfg(target_os = "linux")]
        if let Some(path) = &self.libs { command.env("LD_LIBRARY_PATH", path); }
        if std::env::var("TRIAI_STRUCTURE").as_deref()==Ok("1") { command.env("TRIAI_STRUCTURE","1"); }
        super::clause_host(&mut command);
        if super::pipe_grants(&self.allow) {
            command.arg("--grants-stdin");
        } else {
            for path in &self.allow { command.arg("--allow").arg(path); }
        }
        if self.api_slot { command.arg("--api-slot"); }
        if self.staged { command.arg("--staged"); }
        command.arg("--expect-stdin");
        command
    }

    fn receipt(&self, raw: &[u8]) -> Reply<Value> {
        let line = raw.strip_suffix(b"\n").ok_or(INVALID)?;
        if raw.len() > MAX_RECEIPT || line.contains(&b'\n') || line.contains(&b'\r')
            || !line.starts_with(b"{") || !line.ends_with(b"}") { return Err(INVALID); }
        let receipt: Receipt = serde_json::from_slice(line).map_err(|_| INVALID)?;
        if receipt.workspace != self.workspace || receipt.release != self.release
            || receipt.files > (1u64 << 53) - 1 || receipt.spans > (1u64 << 53) - 1
        { return Err(INVALID); }
        Ok(json!({"files":receipt.files,"spans":receipt.spans}))
    }

    pub(super) fn run(&self, dir: &Path, expected: &Value, active: impl Fn() -> bool) -> Reply<Value> {
        if self.has_sources() || self.expected.is_some() { return Err(DENY); }
        let profile = dir.join("profile.json");
        let meta = checked(&profile, false)?;
        if meta.uid() != geteuid().as_raw() || meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
            return Err(DENY);
        }
        let input = serde_json::to_vec(expected).map_err(|_| INVALID)?;
        if !expected.is_object() { return Err(INVALID); }
        let input = super::build_input(&self.allow, &input)?;
        let command = self.command(&profile);
        #[cfg(all(target_os = "linux", feature = "local-grammar", not(feature = "offline-smoke")))]
        let command = {
            let mut command = command;
            if let Some(pin) = installed::local_model(&self.program)? {
                command.env("TRIAI_LOCAL_MODEL_SHA256", pin);
            }
            command
        };
        let bytes = exchange(command, &input, &active, super::INDEX_TIMEOUT)?;
        if !active() { return Err("STALE"); }
        let receipt = self.receipt(&bytes)?;
        self.check_publication(expected, true)?;
        if !active() { return Err("STALE"); }
        Ok(receipt)
    }
}

struct Worker(Option<Child>);
impl Drop for Worker {
    fn drop(&mut self) {
        let Some(child) = self.0.as_mut() else { return };
        if matches!(child.try_wait(), Ok(Some(_))) { return; }
        if let Some(pid) = Pid::from_raw(child.id() as i32) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn nonblocking(fd: &impl AsFd) -> Reply<()> {
    let flags = fcntl_getfl(fd).map_err(|_| IO)?;
    fcntl_setfl(fd, flags | OFlags::NONBLOCK).map_err(|_| IO)
}

// READY identifies only process startup. The bridge must verify this child's
// peer credentials and pinned workspace/release before installing a grant.
fn launch(mut command: Command, active: &dyn Fn() -> bool, timeout: Duration, positions: bool) -> Reply<Child> {
    if !active() { return Err("STALE"); }
    let start = Instant::now();
    let input = if positions { Stdio::piped() } else { Stdio::null() };
    let mut worker = Worker(Some(command.process_group(0).stdin(input)
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| IO)?));
    let child = worker.0.as_mut().ok_or(IO)?;
    if positions { nonblocking(child.stdin.as_ref().ok_or(IO)?)?; }
    let mut output = child.stdout.take().ok_or(IO)?;
    nonblocking(&output)?;
    const READY: &[u8] = b"READY\n";
    let mut frame = [0; READY.len() + 1];
    let mut used = 0;
    loop {
        if !active() { return Err("STALE"); }
        if start.elapsed() >= timeout || child.try_wait().map_err(|_| IO)?.is_some() {
            return Err(IO);
        }
        match output.read(&mut frame[used..]) {
            Ok(0) => return Err(IO),
            Ok(n) => {
                used += n;
                if !READY.starts_with(&frame[..used]) { return Err(INVALID); }
                if used == READY.len() {
                    if !active() { return Err("STALE"); }
                    if child.try_wait().map_err(|_| IO)?.is_some() { return Err(IO); }
                    if positions { child.stdout = Some(output); }
                    return worker.0.take().ok_or(IO);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(_) => return Err(IO),
        }
        thread::sleep(Duration::from_millis(10));
    }
}

// Never block the cancellation check behind a stuck stdin reader or an
// unbounded stdout writer. Wait for both a successful exit and pipe EOF.
// Only the final fixed-format line emitted by triai-bootstrap's error exit
// is meaningful. Keep a bounded tail even when a dependency logs to stderr.
fn bootstrap_error(tail: &[u8]) -> &'static str {
    let Some(code) = tail.strip_suffix(b"\n")
        .and_then(|s| s.rsplit(|b| *b == b'\n').next())
        .and_then(|line| line.strip_prefix(b"triAI bootstrap: "))
        .and_then(|s| std::str::from_utf8(s).ok())
    else { return "BOOTSTRAP_EXIT"; };
    match super::safe_error(code) {
        "UNAVAILABLE" => "BOOTSTRAP_EXIT",
        known => known,
    }
}

fn exchange(mut command: Command, mut input: &[u8], active: &dyn Fn() -> bool, timeout: Duration) -> Reply<Vec<u8>> {
    if !active() { return Err("STALE"); }
    let start = Instant::now();
    let mut worker = Worker(Some(command.process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn().map_err(|_| "BOOTSTRAP_LAUNCH")?));
    let child = worker.0.as_mut().ok_or(IO)?;
    let mut output = child.stdout.take().ok_or(IO)?;
    let mut errors = child.stderr.take().ok_or(IO)?;
    nonblocking(&output)?;
    nonblocking(&errors)?;
    nonblocking(child.stdin.as_ref().ok_or(IO)?)?;
    let mut raw = Vec::new();
    let mut eof = false;
    let mut stderr_eof = false;
    let mut tail = Vec::new();
    loop {
        if !active() { return Err("STALE"); }
        if start.elapsed() >= timeout {
            return Err(if cfg!(target_os = "macos") { "BOOTSTRAP_TIMEOUT" } else { IO });
        }
        if !input.is_empty() && child.stdin.is_some() {
            match child.stdin.as_mut().ok_or(IO)?.write(input) {
                Ok(0) => return Err(IO),
                Ok(n) => input = &input[n..],
                // Argument and profile validation can exit before the first
                // read. Still collect the real error, never accept a receipt.
                Err(e) if e.kind() == ErrorKind::BrokenPipe => { child.stdin.take(); }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(_) => return Err(IO),
            }
        }
        if input.is_empty() { child.stdin.take(); }
        let mut block = [0u8; MAX_RECEIPT + 1];
        if !eof {
            match output.read(&mut block) {
                Ok(0) => eof = true,
                Ok(n) => {
                    if raw.len() + n > MAX_RECEIPT { return Err(INVALID); }
                    raw.extend_from_slice(&block[..n]);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(_) => return Err(IO),
            }
        }
        if !stderr_eof {
            match errors.read(&mut block) {
                Ok(0) => stderr_eof = true,
                Ok(n) => {
                    tail.extend_from_slice(&block[..n]);
                    if tail.len() > 256 { tail.drain(..tail.len() - 256); }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(_) => return Err(IO),
            }
        }
        if eof && stderr_eof {
            if let Some(status) = child.try_wait().map_err(|_| IO)? {
                if !status.success() {
                    return Err(if status.code() == Some(1) { bootstrap_error(&tail) }
                               else { "BOOTSTRAP_EXIT" });
                }
                if !input.is_empty() { return Err(IO); }
                return Ok(raw);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
