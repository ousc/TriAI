//! Explicit Linux installation. Only the installation supplies paths and
//! publication routes. Each desktop or terminal attaches to one repository.
use super::{DENIED, Error, host::Host, uid};
use crate::{
    repository_sync::{
        Selection, driver::Authorization, fleet::Startup, pipeline::{Destination, Targets},
        registry::{Registry, private_file},
    },
    service::launch_with_repositories,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet, env, fs, io::{self, Read},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf}, sync::Arc,
};
use triai_analysis::{
    grammar::Tool,
    workspace::{
        capture::File, mirror::GitMirror, sync_build::Builder, sync_language::{Languages, SyntaxVerifier},
    },
};
use triai_store::{archive::Archive, catalog::commit::Native};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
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
    grammar: PathBuf,
    grammar_sha256: String,
    sources: Vec<Source>,
    files: Vec<Unit>,
    targets: Vec<Route>,
}

const LIST: &str = "tui-repositories.json";
const MEMBERS: &str = "tui-repositories";

mod bindings;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    schema: String,
    workspace: String,
    repositories: Vec<String>,
}

fn present(path: &Path) -> Result<bool, Error> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(DENIED),
    }
}

fn private_directory(path: &Path) -> Result<(u64, u64), Error> {
    canonical(path)?;
    let m = path.symlink_metadata().map_err(|_| DENIED)?;
    if !m.is_dir() || m.uid() != uid() || m.mode() & 0o7777 != 0o700 { return Err(DENIED); }
    Ok((m.dev(), m.ino()))
}

struct FleetPolicy {
    root: PathBuf,
    bytes: Vec<u8>,
    members: Vec<String>,
    store: (u64, u64),
    parent: (u64, u64),
    stamp: (u64, u64, i64, i64),
}

fn stamp(path: &Path) -> Result<(u64, u64, i64, i64), Error> {
    let m = path.symlink_metadata().map_err(|_| DENIED)?;
    if !m.is_file() || m.nlink() != 1 || m.uid() != uid() || m.mode() & 0o7777 != 0o600 {
        return Err(DENIED);
    }
    Ok((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

impl FleetPolicy {
    fn load(root: &Path, workspace: &str) -> Result<Option<Self>, Error> {
        let path = root.join(LIST);
        let parent = root.join(MEMBERS);
        if !present(&path)? && !present(&parent)? { return Ok(None); }
        let store = private_directory(root)?;
        let parent = private_directory(&parent)?;
        let marker = stamp(&path)?;
        let bytes = private_file(&path)?;
        let catalog: Catalog = serde_json::from_slice(&bytes).map_err(|_| DENIED)?;
        let mut names = BTreeSet::new();
        if marker != stamp(&path)? || present(&root.join("tui.json"))?
            || catalog.schema != "triai-tui-repositories/1" || catalog.workspace != workspace
            || !(1..=16).contains(&catalog.repositories.len())
            || catalog.repositories.iter().any(|id|
                !crate::repository_sync::identity(id) || !names.insert(id.clone()))
        { return Err(DENIED); }
        Ok(Some(Self { root: root.into(), bytes, members: catalog.repositories, store, parent, stamp: marker }))
    }

    fn check(&self) -> Result<(), Error> {
        if private_directory(&self.root)? != self.store
            || private_directory(&self.root.join(MEMBERS))? != self.parent
            || present(&self.root.join("tui.json"))?
            || stamp(&self.root.join(LIST))? != self.stamp
            || private_file(&self.root.join(LIST))? != self.bytes
        { return Err(DENIED); }
        Ok(())
    }

    fn member(&self, repository: &str) -> Result<PathBuf, Error> {
        self.check()?;
        if !self.members.iter().any(|name| name == repository) { return Err(DENIED); }
        let path = self.root.join(MEMBERS).join(repository);
        private_directory(&path)?;
        Ok(path)
    }

    fn preflight(&self, repository: &str, workspace: &str, image: &Path, digest: Option<&str>) -> Result<(), Error> {
        let dir = self.member(repository)?;
        let Some(digest) = digest else {
            return Host::preflight(&dir, workspace, image, repository);
        };
        let path = dir.join("registry.json");
        let registry = Registry::load(&path)?;
        registry.authorize_sync(&path)?;
        let grant = registry.authorize(&path)?;
        if grant.workspace != workspace || grant.repository != repository || grant.desktop_sha256 != digest {
            return Err(DENIED);
        }
        Ok(())
    }
}

pub(super) fn grant_root(root: &Path, workspace: &str, repository: &str) -> Result<PathBuf, Error> {
    match FleetPolicy::load(root, workspace)? {
        Some(policy) => policy.member(repository),
        None => Ok(root.into()),
    }
}

fn canonical(path: &Path) -> Result<(), Error> {
    if !path.is_absolute() || path.canonicalize().map_err(|_| DENIED)?.as_os_str() != path.as_os_str() {
        return Err(DENIED);
    }
    Ok(())
}

fn directory(path: &Path) -> Result<(), Error> {
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(path) {
        if e.kind() != io::ErrorKind::AlreadyExists { return Err(DENIED); }
    }
    let m = path.symlink_metadata().map_err(|_| DENIED)?;
    if !m.is_dir() || m.uid() != uid() || m.mode() & 0o7777 != 0o700 { return Err(DENIED); }
    Ok(())
}

fn destination(path: &Path, verifier: SyntaxVerifier) -> Result<Destination<SyntaxVerifier>, Error> {
    directory(path)?;
    let objects = path.join("objects");
    directory(&objects)?;
    for item in path.read_dir().map_err(|_| DENIED)? {
        let entry = item.map_err(|_| DENIED)?.path();
        if entry != objects {
            let m = entry.symlink_metadata().map_err(|_| DENIED)?;
            if !m.is_file() || m.nlink() != 1 || m.uid() != uid() { return Err(DENIED); }
        }
    }
    let db = lbug::Database::new(path.join("catalog.lbug"), lbug::SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
        .throw_on_wal_replay_failure(true)).map_err(|_| Error::Internal)?;
    let archive = Archive::open(objects).map_err(|_| Error::Internal)?;
    let store = Arc::new(Native::open(db, archive, verifier).map_err(|_| Error::Internal)?);
    let grant = store.connect("repository-publisher".into()).map_err(|_| DENIED)?;
    Ok(Destination { store, grant })
}

fn startup(root: &Path, registry: Registry, path: PathBuf, fleet: Option<Arc<FleetPolicy>>) -> Result<Startup, Error> {
    let installation = path.parent().ok_or(DENIED)?.to_owned();
    let manifest = installation.join("tui-install.json");
    let bytes = private_file(&manifest)?;
    let install: Installation = serde_json::from_slice(&bytes).map_err(|_| DENIED)?;
    if install.schema != "triai-tui-install/1" || install.workspace != registry.workspace()
        || install.repository != registry.repository() || install.files.is_empty()
        || !(1..=16).contains(&install.targets.len()) { return Err(DENIED); }
    canonical(&install.grammar)?;
    let tool = Arc::new(Tool::bundle(&install.grammar, &install.grammar_sha256).map_err(|_| DENIED)?);
    let mut files = BTreeSet::new();
    for unit in install.files {
        if !(unit.path.ends_with(".cj") || unit.path.ends_with(".ets"))
            || unit.path.chars().any(char::is_control)
            || unit.path.split('/').any(|v| matches!(v, "" | "." | ".." | ".git"))
            || !files.insert(File { slot: unit.slot, path: unit.path.into_bytes() }) {
            return Err(DENIED);
        }
    }
    let files: Vec<_> = files.into_iter().collect();
    let mut required = BTreeSet::from([install.repository.clone()]);
    let coverage = Sha256::digest(&bytes).to_vec();
    for recipe in registry.recipes() {
        if recipe.inputs.producer != "git-syntax/1" || recipe.inputs.coverage != coverage
            || files.iter().filter_map(|f| f.slot.as_ref()).any(|s| !recipe.inputs.dependencies.contains_key(s)) {
            return Err(DENIED);
        }
        required.extend(recipe.inputs.dependencies.into_values().map(|m| m.repository));
    }
    let mut mirror = GitMirror::new(Path::new("/usr/bin/git")).map_err(|_| DENIED)?;
    for source in install.sources {
        canonical(&source.path)?;
        if !required.remove(&source.repository) || source.path.starts_with(root) || root.starts_with(&source.path) {
            return Err(DENIED);
        }
        mirror.grant_local(&source.repository, &source.path).map_err(|_| DENIED)?;
    }
    if !required.is_empty() { return Err(DENIED); }
    let member = fleet.as_ref().map(|_| private_directory(&installation)).transpose()?;
    let check: Authorization = Arc::new(move || {
        if let Some(policy) = &fleet {
            policy.check()?;
            if Some(private_directory(&installation)?) != member { return Err(DENIED); }
        }
        if private_file(&manifest)? != bytes { return Err(DENIED); }
        Ok(())
    });
    let mut targets = Targets::new();
    for route in install.targets {
        let key = (route.tracking, route.selection.mount(registry.repository())?);
        if !crate::repository_sync::identity(&key.0) || targets.contains_key(&key) { return Err(DENIED); }
        let encoded = serde_json::to_vec(&(registry.workspace(), &key)).map_err(|_| DENIED)?;
        let output = root.join(format!("publication-{:x}", Sha256::digest(encoded)));
        let (policy, file, current) = (registry.clone(), path.clone(), Arc::clone(&check));
        let verifier = SyntaxVerifier::new(tool.clone(), files.clone(), move ||
            current().is_ok() && policy.authorize_sync(&file).is_ok());
        targets.insert(key, destination(&output, verifier)?);
    }
    let builder = Builder::new(Languages::new(tool, files));
    Ok(Startup::pipeline(registry, path, mirror, builder, targets, None).require_resources(check))
}

pub fn launch_repository(cli: &Path) -> Result<(), Error> {
    supervise(cli, false)
}

pub fn launch_publications(desktop: &Path) -> Result<(), Error> {
    supervise(desktop, true)
}

fn supervise(image: &Path, desktop: bool) -> Result<(), Error> {
    if ["TRIAI_OWNER_PID","TRIAI_POSITION_GRANT","TRIAI_REPOSITORY_SYNC_FD","TRIAI_TUI_FD"]
        .into_iter().any(|key| env::var_os(key).is_some()) { return Err(DENIED); }
    let root = PathBuf::from(env::var_os("TRIAI_STORE").ok_or(DENIED)?);
    let workspace = env::var("TRIAI_WORKSPACE").map_err(|_| DENIED)?;
    let reader = env::current_exe().map_err(|_| Error::Internal)?.with_file_name("triai-reader");
    let fleet = FleetPolicy::load(&root, &workspace)?.map(Arc::new);
    // Check all members against one installed image before starting workers.
    // The management port checks the actual executable FD again on each launch.
    let desktop_digest = if desktop && fleet.is_some() {
        Some(super::host::checked_image(image)?.1)
    } else { None };
    let mut approved = Vec::new();
    if let Some(policy) = &fleet {
        // Validate every grant before opening any publication database.
        let mut directories = BTreeSet::new();
        for name in &policy.members {
            let dir = policy.member(name)?;
            if !directories.insert(private_directory(&dir)?) { return Err(DENIED); }
            let path = dir.join("registry.json");
            let registry = Registry::load(&path)?;
            if registry.workspace() != workspace || registry.repository() != name.as_str() { return Err(DENIED); }
            registry.authorize_sync(&path)?;
            if let Some(digest) = desktop_digest.as_deref() {
                if registry.authorize(&path)?.desktop_sha256 != digest { return Err(DENIED); }
            } else {
                Host::preflight(&dir, &workspace, image, name)?;
            }
            approved.push((registry, path));
        }
    } else {
        let path = root.join("registry.json");
        let registry = Registry::load(&path)?;
        registry.authorize_sync(&path)?;
        if registry.workspace() != workspace { return Err(DENIED); }
        if desktop {
            registry.authorize(&path)?;
            canonical(image)?;
        } else {
            Host::preflight(&root, &workspace, image, registry.repository())?;
        }
        approved.push((registry, path));
    }
    let mut repository = approved.first().ok_or(DENIED)?.0.repository().to_owned();
    let entries = approved.into_iter().map(|(registry, path)|
        startup(&root, registry, path, fleet.clone())).collect::<Result<Vec<_>, _>>()?;
    let mut host = if desktop {
        launch_with_repositories(&root, &workspace, &reader, entries)?
    } else {
        crate::service::launch_terminal_repositories(&root, &workspace, &reader, entries)?
    };
    loop {
        let available = |name: &str| match &fleet {
            Some(policy) => policy.preflight(name, &workspace, image, desktop_digest.as_deref()),
            None => Ok(()),
        };
        if let Some(policy) = &fleet {
            policy.check()?;
        } else if FleetPolicy::load(&root, &workspace)?.is_some() {
            return Err(DENIED);
        }
        if fleet.is_some() && (!host.repository_running(&repository) || available(&repository).is_err()) {
            eprintln!("当前仓库授权已失效");
        } else if desktop {
            let launch=bindings::load(&root,&workspace,&repository,fleet.clone())
                .and_then(|grant|host.open_authorized_window(&repository,image,grant));
            match launch {
                Ok(()) => {
                    // Do not accept another selection until this child has
                    // exited and its private management connection is gone.
                    let status = loop {
                        match host.wait_desktop(&repository, std::time::Duration::from_secs(1)) {
                            Err(Error::Timeout) if host.running() => continue,
                            Ok(status) => break status,
                            Err(error) => return Err(error),
                        }
                    };
                    host.close_desktop(&repository)?;
                    if !status.success() {
                        if fleet.is_none() { return Err(Error::Internal); }
                        eprintln!("桌面窗口已异常退出");
                    }
                }
                Err(Error::Forbidden) if fleet.is_some() && host.running() =>
                    eprintln!("当前仓库授权已失效"),
                Err(error) => return Err(error),
            }
        } else if fleet.is_some() {
            match host.run_tui(&repository, image) {
                Ok(()) => {}
                Err(Error::Forbidden) if host.running() => eprintln!("当前仓库授权已失效"),
                Err(Error::Internal) if host.running() &&
                    (!host.repository_running(&repository) || available(&repository).is_err()) =>
                    eprintln!("当前仓库授权已失效"),
                Err(error) => return Err(error),
            }
        } else {
            host.run_tui(&repository, image)?;
        }
        // q detaches the terminal. Keep reading a bounded supervisor command
        // without buffering input belonging to a newly attached child.
        loop {
            if let Some(policy) = &fleet {
                policy.check()?;
                eprintln!("triAI · {repository} · open 重新进入 · open <仓库> 切换 · stop 关闭服务");
                eprintln!("仓库  {}", policy.members.join("  "));
            } else {
                eprintln!("triAI · open 重新进入 · stop 关闭服务");
            }
            let mut command = Vec::new();
            let mut byte = [0];
            loop {
                if io::stdin().read(&mut byte).map_err(|_| Error::Internal)? == 0 { return host.shutdown(); }
                if byte[0] == b'\n' { break; }
                // Retain one overflow byte so a long command can never be
                // mistaken for a valid 128-byte repository name.
                if command.len() <= 5 + 128 { command.push(byte[0]); }
            }
            match command.as_slice() {
                b"open" => break,
                b"stop" => return host.shutdown(),
                bytes if fleet.is_some() && bytes.starts_with(b"open ") => {
                    let policy = fleet.as_ref().ok_or(DENIED)?;
                    policy.check()?;
                    let Some(name) = policy.members.iter().find(|id| id.as_bytes() == &bytes[5..])
                        else { eprintln!("仓库未获授权"); continue; };
                    if !host.repository_running(name) || available(name).is_err() {
                        eprintln!("仓库不可用");
                        continue;
                    }
                    repository.clone_from(name);
                    break;
                }
                _ => {}
            }
        }
    }
}
