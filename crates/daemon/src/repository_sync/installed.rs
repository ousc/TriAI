//! Explicit service-side grants for one local repository and its dependency
//! checkouts. registry.json pins the exact bytes of repository-install.json
//! in each recipe's coverage. Neither document can select an executable,
//! a network endpoint, an output directory or an implicit checkout.
mod destination;
pub(crate) mod control;

use super::{
    Selection, driver::Authorization, fleet::Startup, identity, pipeline::Targets,
    registry::{Registry, private_file},
};
use crate::protocol::Error;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
};
use triai_analysis::{
    grammar::Tool,
    workspace::{
        capture::File, mirror::GitMirror, sync_build::Builder,
        sync_language::{Languages, SyntaxVerifier},
    },
};

const DENIED: Error = Error::Forbidden;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    #[serde(default, rename="includeDirs")]
    include_dirs: Vec<String>,
    repository: String,
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unit {
    slot: Option<String>,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    tracking: String,
    selection: Selection,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Installation {
    schema: String,
    workspace: String,
    repository: String,
    grammar_sha256: String,
    sources: Vec<Source>,
    files: Vec<Unit>,
    targets: Vec<Route>,
    initial: Option<super::Binding>,
}

fn present(path: &Path) -> Result<bool, Error> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(DENIED),
    }
}

// Directory identities survive edits to tracked files and moving refs, but
// not replacement of a checkout or its Git directory at the approved path.
#[cfg(unix)]
type Id = (u64, u64);
#[cfg(unix)]
fn directory(path: &Path) -> Result<Id, Error> {
    use std::os::unix::fs::MetadataExt;
    let m = path.symlink_metadata().map_err(|_| DENIED)?;
    if !m.is_dir() || path.canonicalize().map_err(|_| DENIED)?.as_os_str() != path.as_os_str() {
        return Err(DENIED);
    }
    Ok((m.dev(), m.ino()))
}

#[cfg(windows)]
type Id = (u64, [u8; 16]);
#[cfg(windows)]
fn directory(path: &Path) -> Result<Id, Error> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };
    let chain = crate::windows_policy::pin_directory(path)?;
    let file = chain.last().ok_or(DENIED)?;
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the pinned handle is live and FileIdInfo writes FILE_ID_INFO.
    if unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo,
            (&raw mut info).cast(), size_of::<FILE_ID_INFO>() as u32)
    } == 0 { return Err(DENIED); }
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

fn path_key(path: &Path) -> Result<PathBuf, Error> {
    let canonical = path.canonicalize().map_err(|_| DENIED)?;
    #[cfg(windows)]
    { Ok(PathBuf::from(canonical.to_str().ok_or(DENIED)?.to_uppercase())) }
    #[cfg(unix)]
    { Ok(canonical) }
}

fn reserve(paths: &mut Vec<PathBuf>, path: &Path) -> Result<(), Error> {
    let key = path_key(path)?;
    if paths.iter().any(|p| p.starts_with(&key) || key.starts_with(p)) { return Err(DENIED); }
    paths.push(key);
    Ok(())
}

fn staged() -> Result<PathBuf, Error> {
    let image = std::env::current_exe().map_err(|_| DENIED)?;
    let bin = image.parent().ok_or(DENIED)?;
    #[cfg(target_os = "linux")]
    let stage = {
        if !image.ends_with("bin/triai-daemon") { return Err(DENIED); }
        bin.parent().ok_or(DENIED)?.join("lib/triAI/staged")
    };
    #[cfg(target_os = "macos")]
    let stage = {
        if !image.ends_with("Contents/MacOS/triai-daemon") { return Err(DENIED); }
        bin.parent().ok_or(DENIED)?.join("Resources/staged")
    };
    #[cfg(windows)]
    let stage = {
        if !image.ends_with("triai-daemon.exe") { return Err(DENIED); }
        bin.join("staged")
    };
    directory(&stage)?;
    Ok(stage)
}

#[cfg(unix)]
type Resource = (u64, u64, i64, i64, u64);
#[cfg(unix)]
fn resource(path: &Path) -> Result<Resource, Error> {
    use std::os::unix::fs::MetadataExt;
    let uid = rustix::process::geteuid().as_raw();
    let m = path.symlink_metadata().map_err(|_| DENIED)?;
    if !m.is_file() || m.nlink() != 1 || m.mode() & 0o022 != 0
        || ![0, uid].contains(&m.uid())
        || path.canonicalize().map_err(|_| DENIED)?.as_os_str() != path.as_os_str()
    { return Err(DENIED); }
    Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
}

#[cfg(windows)]
type Resource = Vec<std::fs::File>;
#[cfg(windows)]
fn resource(path: &Path) -> Result<Resource, Error> {
    crate::windows_policy::pin_resource(path)
}

struct Grants {
    registry: Registry,
    registry_file: PathBuf,
    manifest: PathBuf,
    bytes: Vec<u8>,
    directories: BTreeMap<PathBuf, Id>,
    assets: Vec<(PathBuf, Resource)>,
    outputs: Vec<destination::Pin>,
    revoked: AtomicBool,
}

impl Grants {
    fn current(&self) -> Result<(), Error> {
        self.registry.authorize_sync(&self.registry_file)?;
        if private_file(&self.manifest)? != self.bytes { return Err(DENIED); }
        for (path, id) in &self.directories {
            if directory(path)? != *id { return Err(DENIED); }
        }
        for (path, pin) in &self.assets {
            #[cfg(unix)]
            if resource(path)? != *pin { return Err(DENIED); }
            // The NT handles deny replacement and writes. Reopening the
            // canonical name also checks that the local drive still resolves.
            #[cfg(windows)]
            if pin.is_empty() || resource(path)?.is_empty() { return Err(DENIED); }
        }
        for pin in &self.outputs { pin.check()?; }
        Ok(())
    }

    fn check(&self) -> Result<(), Error> {
        if self.revoked.load(Ordering::Acquire) { return Err(DENIED); }
        if self.current().is_err() {
            self.revoked.store(true, Ordering::Release);
            return Err(DENIED);
        }
        if self.revoked.load(Ordering::Acquire) { return Err(DENIED); }
        Ok(())
    }
}

pub(crate) fn entries(root: &Path, workspace: &str) -> Result<Vec<Startup>, Error> {
    let manifest = root.join("repository-install.json");
    let registry_file = root.join("registry.json");
    if !present(&manifest)? || !present(&registry_file)? { return Ok(Vec::new()); }
    let registry = Registry::load(&registry_file)?;
    registry.authorize_sync(&registry_file)?;
    let bytes = private_file(&manifest)?;
    let install: Installation = serde_json::from_slice(&bytes).map_err(|_| DENIED)?;
    let structural=install.schema=="triai-repository-install/2";
    if (!structural && install.schema != "triai-repository-install/1") || install.workspace != workspace
        || (structural && install.files.len()>4096)
        || registry.workspace() != workspace || install.repository != registry.repository()
        || !(1..=16).contains(&install.targets.len()) || install.sources.is_empty()
        || install.files.is_empty()
    { return Err(DENIED); }
    let mut units = BTreeSet::new();
    for unit in install.files {
        if !(unit.path.ends_with(".cj") || unit.path.ends_with(".ets") || unit.path.ends_with(".md")
            || (structural && triai_analysis::workspace::capture::structural_path(unit.path.as_bytes())))
            || unit.path.chars().any(|c| c.is_control() || matches!(c, '\\' | ':'))
            || unit.path.split('/').any(|s| matches!(s, "" | "." | "..") || s.eq_ignore_ascii_case(".git"))
            || !units.insert(File { slot: unit.slot, path: unit.path.into_bytes() })
        { return Err(DENIED); }
    }
    let mut scopes=std::collections::BTreeMap::new();
    for source in &install.sources {
        if !triai_core::workspace::directories::valid(&source.include_dirs)
            || scopes.insert(source.repository.clone(),source.include_dirs.clone()).is_some() {
            return Err(DENIED)
        }
    }
    let mut files: Vec<_> = units.into_iter().collect();
    let scoped=scopes.values().any(|dirs|!dirs.is_empty());
    let mut selected=None;
    let mut required = BTreeSet::from([install.repository.clone()]);
    let coverage = Sha256::digest(&bytes).to_vec();
    for recipe in registry.recipes() {
        if recipe.inputs.producer != "git-syntax/1" || recipe.inputs.coverage != coverage
            || files.iter().filter_map(|f| f.slot.as_ref())
                .any(|slot| !recipe.inputs.dependencies.contains_key(slot))
        { return Err(DENIED); }
        if scoped {
            // The same verifier serves every approved recipe. Never merge
            // incompatible allowlists or let a route widen its siblings.
            let mut allowed=Vec::new();
            for file in &files {
                let mount=if let Some(slot)=&file.slot {recipe.inputs.dependencies.get(slot).ok_or(DENIED)?}
                    else {&recipe.inputs.root};
                let dirs=scopes.get(&mount.repository).ok_or(DENIED)?;
                if triai_core::workspace::directories::includes(dirs,&file.path){allowed.push(file.clone());}
            }
            if allowed.is_empty() || selected.as_ref().is_some_and(|old|old!=&allowed){return Err(DENIED)}
            selected=Some(allowed);
        }
        required.extend(recipe.inputs.dependencies.into_values().map(|m| m.repository));
    }
    if scoped {files=selected.ok_or(DENIED)?;}
    let mut routes = BTreeSet::new();
    for route in install.targets {
        let mount = route.selection.mount(registry.repository())?;
        if !identity(&route.tracking) || !routes.insert((route.tracking, mount)) { return Err(DENIED); }
    }
    if let Some(binding) = &install.initial {
        let mount = binding.selection.mount(registry.repository())?;
        if !matches!(&binding.selection, Selection::Branch(_))
            || !routes.contains(&(binding.tracking.clone(), mount.clone()))
            || !registry.recipes().iter().any(|recipe| recipe.profile == binding.profile
                && recipe.dependencies == binding.dependencies && recipe.inputs.root == mount)
        { return Err(DENIED); }
    }
    let stage = staged()?;
    let mut paths = Vec::new();
    reserve(&mut paths, root)?;
    reserve(&mut paths, &stage)?;
    let mut directories = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for path in [root, stage.as_path()] {
        let id = directory(path)?;
        if !ids.insert(id) { return Err(DENIED); }
        directories.insert(path.to_owned(), id);
    }
    let mut mirror = GitMirror::local_only();
    for source in install.sources {
        if !required.remove(&source.repository) { return Err(DENIED); }
        for path in [source.path.clone(), source.path.join(".git")] {
            let id = directory(&path)?;
            if !ids.insert(id) { return Err(DENIED); }
            directories.insert(path, id);
        }
        reserve(&mut paths, &source.path)?;
        mirror.grant_local(&source.repository, &source.path).map_err(|_| DENIED)?;
    }
    if !required.is_empty() { return Err(DENIED); }
    let grammar = stage.join("assets/grammar");
    let binary = if cfg!(windows) { "triai-syntax.exe" } else { "triai-syntax" };
    let assets = [stage.join("resources.json"), grammar.join(binary),
        grammar.join("THIRD-PARTY-NOTICES.txt")].into_iter()
        .map(|path| Ok((path.clone(), resource(&path)?))).collect::<Result<Vec<_>, Error>>()?;
    let tool = Arc::new(Tool::staged(&stage, &install.grammar_sha256).map_err(|_| DENIED)?);
    let mut grants = Grants {
        registry: registry.clone(), registry_file: registry_file.clone(), manifest, bytes,
        directories, assets, outputs: Vec::new(), revoked: AtomicBool::new(false),
    };
    grants.check()?;
    for key in &routes {
        let encoded = serde_json::to_vec(&(workspace, key)).map_err(|_| DENIED)?;
        let output = root.join(format!("sync-publication-{:x}", Sha256::digest(encoded)));
        grants.outputs.push(destination::prepare(&output)?);
    }
    let grants = Arc::new(grants);
    let live = Arc::clone(&grants);
    let check: Authorization = Arc::new(move || live.check());
    let mut targets = Targets::new();
    let mut initial = install.initial;
    for (key, pin) in routes.into_iter().zip(&grants.outputs) {
        check()?;
        let current = Arc::clone(&check);
        let verifier = SyntaxVerifier::new(tool.clone(), files.clone(), move || current().is_ok());
        let target = destination::open(pin, verifier)?;
        // Losing a scheduler checkpoint must not bootstrap a repository
        // whose independent publication store already has a history.
        if target.store.current(&target.grant).map_err(|_| DENIED)?.is_some() {
            initial = None;
        }
        targets.insert(key, target);
    }
    check()?;
    let mut builder = Builder::new(Languages::new(tool, files.clone()));
    if scoped {builder.restrict_capture(&files);}
    if let Some(agent)=crate::clause_mailbox::producer::Scheduled::from_host(){
        builder=builder.with_clause_agent(agent);
    }
    let mut entry = Startup::pipeline(registry, registry_file, mirror, builder, targets, None)
        .require_resources(check);
    if let Some(binding) = initial {
        entry = entry.initial_tracking(binding);
    }
    Ok(vec![entry])
}
