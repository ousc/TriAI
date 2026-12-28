//! Freeze the host's repository list. Addresses describe provenance only:
//! all reads go through an existing grant, never a URL in a tree or manifest.
use crate::git::repository::{self, Registry};
use gix::objs::tree::EntryKind;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::workspace::{Mount, Revision, Selection};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Strategy {
    ReadOnly,
    Copy,
    /// Compare only against a separate, non-mirror input in this batch.
    Mirror { upstream: Option<Mount> },
}

#[derive(Clone, PartialEq, Eq)]
pub struct External {
    pub sha256: String,
    /// Bytes from the authorized acquisition step. None means unavailable.
    pub bytes: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub mount: Mount,
    pub address: String,
    pub role: String,
    pub strategy: Strategy,
    /// Exact file or subtree paths, relative to the commit. The empty byte
    /// string denotes the root. An empty set never grants a whole-tree read.
    pub scope: BTreeSet<Vec<u8>>,
    /// Optional gitlink path -> separately granted repository identity.
    pub submodules: BTreeMap<Vec<u8>, String>,
    pub external: BTreeMap<String, External>,
}

impl Entry {
    pub fn new(mount: Mount, address: String, role: String, strategy: Strategy) -> Self {
        Self {
            mount, address, role, strategy,
            scope: BTreeSet::from([Vec::new()]),
            submodules: BTreeMap::new(),
            external: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    File { bytes: Vec<u8>, executable: bool },
    Symlink(Vec<u8>),
    Submodule { commit: String, repository: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Repository,
    Path(Vec<u8>),
    External(String),
    Mirror,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    InvalidInput,
    Git(repository::Error),
    InvalidObject,
    Missing,
    ContentMismatch,
}

/// Read-only view of a sealed input. In particular, editing an entry after
/// freezing must not leave cached identity attached to different file bytes.
pub struct Contents {
    pub entry: Entry,
    pub revision: Option<Revision>,
    pub files: BTreeMap<Vec<u8>, Item>,
    pub failures: BTreeMap<Scope, Failure>,
    identity: Option<String>,
}

pub struct Frozen(Contents);

impl std::ops::Deref for Frozen {
    type Target = Contents;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Frozen {
    /// Content reuse does not merge occurrences. Callers still identify an
    /// occurrence by its own repository, revision and path.
    pub fn content_id(&self) -> Option<&str> {
        self.identity.as_deref()
    }
}

fn label(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.chars().any(char::is_control)
}

fn valid_part(part: &[u8]) -> bool {
    !part.is_empty() && part != b"." && part != b".." && !part.eq_ignore_ascii_case(b".git")
        && !part.contains(&0) && !part.contains(&b'/')
}

fn valid(entry: &Entry) -> bool {
    let path = |p: &[u8]| p.len() <= 4096 && p.split(|b| *b == b'/').all(valid_part);
    label(&entry.address) && label(&entry.role) && entry.mount.validate().is_ok()
        && !entry.scope.is_empty()
        && entry.scope.iter().all(|p| p.is_empty() || path(p))
        && entry.submodules.keys().all(|p| path(p))
}

fn includes(scope: &[u8], path: &[u8]) -> bool {
    scope.is_empty() || path == scope || path.strip_prefix(scope).is_some_and(|p| p.starts_with(b"/"))
}

// Every byte string has a length; the caller writes counts for lists.
fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

fn identity(out: &Contents, revision: &Revision) -> String {
    let mut hash = Sha256::new();
    field(&mut hash, b"triai-frozen/1");
    field(&mut hash, revision.commit.as_bytes());
    field(&mut hash, revision.tree.as_bytes());
    hash.update((out.entry.scope.len() as u64).to_be_bytes());
    for path in &out.entry.scope {
        field(&mut hash, path);
    }
    hash.update((out.files.len() as u64).to_be_bytes());
    for (path, item) in &out.files {
        field(&mut hash, path);
        match item {
            Item::File { executable, bytes } => {
                hash.update([0, u8::from(*executable)]);
                field(&mut hash, bytes);
            }
            Item::Symlink(bytes) => {
                hash.update([1]);
                field(&mut hash, bytes);
            }
            Item::Submodule { commit, .. } => {
                hash.update([2]);
                field(&mut hash, commit.as_bytes());
            }
        }
    }
    hash.update((out.entry.external.len() as u64).to_be_bytes());
    for (key, input) in &out.entry.external {
        field(&mut hash, key.as_bytes());
        field(&mut hash, input.sha256.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn blob(repo: &gix::Repository, id: gix::ObjectId) -> Result<Vec<u8>, Failure> {
    let mut blob = repo.find_object(id).map_err(|_| Failure::Missing)?
        .try_into_blob().map_err(|_| Failure::InvalidObject)?;
    let hash = gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Blob, &blob.data)
        .map_err(|_| Failure::InvalidObject)?;
    if hash != id { return Err(Failure::ContentMismatch); }
    Ok(std::mem::take(&mut blob.data))
}

type Children = BTreeMap<Vec<u8>, (EntryKind, gix::ObjectId)>;

fn tree(repo: &gix::Repository, id: gix::ObjectId) -> Result<Children, Failure> {
    let tree = repo.find_object(id).map_err(|_| Failure::Missing)?
        .try_into_tree().map_err(|_| Failure::InvalidObject)?;
    let hash = gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Tree, &tree.data)
        .map_err(|_| Failure::InvalidObject)?;
    if hash != id { return Err(Failure::ContentMismatch); }
    let mut children = BTreeMap::new();
    for entry in tree.iter() {
        let entry = entry.map_err(|_| Failure::InvalidObject)?;
        let name = entry.filename().to_vec();
        if !valid_part(&name) || children.insert(name, (entry.mode().kind(), entry.object_id())).is_some() {
            return Err(Failure::InvalidObject);
        }
    }
    Ok(children)
}

fn read_tree(registry: &Registry, out: &mut Contents, revision: &Revision) -> Result<(), Failure> {
    let root = registry.authorized_root(&out.entry.mount.repository).map_err(Failure::Git)?;
    let dir = repository::git_dir(root).map_err(Failure::Git)?;
    let repo = gix::open_opts(&dir, gix::open::Options::isolated().open_path_as_is(true))
        .map_err(|_| Failure::InvalidObject)?;
    if repo.git_dir().canonicalize().map_err(|_| Failure::InvalidObject)? != dir {
        return Err(Failure::Git(repository::Error::UnsafePath));
    }
    let oid = gix::ObjectId::from_hex(revision.tree.as_bytes()).map_err(|_| Failure::InvalidObject)?;
    let mut pending = vec![(Vec::new(), oid)];
    let mut missing = out.entry.scope.clone();
    while let Some((prefix, id)) = pending.pop() {
        missing.remove(&prefix);
        let children = repository::loose(&dir, &id.to_string()).map_err(Failure::Git)
            .and_then(|_| tree(&repo, id));
        let children = match children {
            Ok(children) => children,
            Err(reason) => {
                out.failures.insert(Scope::Path(prefix), reason);
                continue;
            }
        };
        for (name, (kind, oid)) in children {
            let mut path = prefix.clone();
            if !path.is_empty() { path.push(b'/'); }
            path.extend(name);
            let selected = out.entry.scope.iter().any(|p| includes(p, &path));
            let ancestor = kind == EntryKind::Tree
                && out.entry.scope.iter().any(|p| includes(&path, p));
            if !selected && !ancestor {
                continue;
            }
            missing.remove(&path);
            if path.len() > 4096 {
                out.failures.insert(Scope::Path(path), Failure::InvalidInput);
                continue;
            }
            if kind == EntryKind::Tree {
                pending.push((path, oid));
                continue;
            }
            if kind == EntryKind::Commit {
                let commit = oid.to_string();
                let repository = out.entry.submodules.get(&path).cloned();
                let check = repository.as_ref().ok_or(Failure::Missing).and_then(|name| {
                    registry.resolve(&Mount {
                        repository: name.clone(),
                        selection: Selection::Commit(commit.clone()),
                    }).map_err(Failure::Git)
                });
                if let Err(reason) = check {
                    out.failures.insert(Scope::Path(path.clone()), reason);
                }
                out.files.insert(path, Item::Submodule { commit, repository });
                continue;
            }
            let bytes = repository::loose(&dir, &oid.to_string()).map_err(Failure::Git)
                .and_then(|_| blob(&repo, oid));
            match bytes {
                Ok(bytes) => {
                    let item = match kind {
                        EntryKind::Link => Item::Symlink(bytes),
                        EntryKind::Blob | EntryKind::BlobExecutable =>
                            Item::File { bytes, executable: kind == EntryKind::BlobExecutable },
                        _ => return Err(Failure::InvalidObject),
                    };
                    out.files.insert(path, item);
                }
                Err(reason) => { out.failures.insert(Scope::Path(path), reason); }
            }
        }
    }
    for path in missing {
        out.failures.entry(Scope::Path(path)).or_insert(Failure::Missing);
    }
    for path in out.entry.submodules.keys() {
        if !matches!(out.files.get(path), Some(Item::Submodule { .. })) {
            out.failures.entry(Scope::Path(path.clone())).or_insert(Failure::Missing);
        }
    }
    Ok(())
}

/// Resolve each distinct selector once, before walking any tree. Failure is
/// local to that mount; results retain the original order and duplicate roles.
pub fn freeze(registry: &Registry, entries: &[Entry]) -> Vec<Frozen> {
    let mut pins = BTreeMap::new();
    for entry in entries.iter().filter(|e| valid(e)) {
        pins.entry(&entry.mount).or_insert_with(|| registry.resolve(&entry.mount));
    }
    let mut results = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut out = Contents {
            entry: entry.clone(), revision: None, files: BTreeMap::new(),
            failures: BTreeMap::new(), identity: None,
        };
        for (key, input) in &mut out.entry.external {
            let failure = match &input.bytes {
                None => Some(Failure::Missing),
                Some(_) if !label(key) => Some(Failure::InvalidInput),
                Some(bytes) if format!("{:x}", Sha256::digest(bytes)) != input.sha256 =>
                    Some(Failure::ContentMismatch),
                Some(_) => None,
            };
            if let Some(reason) = failure {
                input.bytes = None;
                out.failures.insert(Scope::External(key.clone()), reason);
            }
        }
        match pins.get(&entry.mount).filter(|_| valid(entry)) {
            Some(Ok(revision)) => {
                out.revision = Some(revision.clone());
                if let Err(reason) = read_tree(registry, &mut out, revision) {
                    out.failures.insert(Scope::Repository, reason);
                }
                if out.failures.is_empty() {
                    out.identity = Some(identity(&out, revision));
                }
            }
            Some(Err(error)) => { out.failures.insert(Scope::Repository, Failure::Git(*error)); }
            None => { out.failures.insert(Scope::Repository, Failure::InvalidInput); }
        }
        results.push(out);
    }
    // Never let a mirror vouch for another mirror or for itself. The digest
    // covers the pinned commit, scope, modes, bytes, gitlinks and externals.
    let verified: BTreeSet<_> = results.iter().filter_map(|input| {
        if matches!(input.entry.strategy, Strategy::Mirror { .. }) { return None; }
        Some((input.entry.mount.clone(), input.identity.clone()?))
    }).collect();
    for input in &mut results {
        let Strategy::Mirror { upstream } = &input.entry.strategy else { continue };
        let Some(identity) = input.identity.as_ref() else { continue };
        if let Some(mount) = upstream {
            if mount.repository != input.entry.mount.repository
                && verified.contains(&(mount.clone(), identity.clone())) {
                continue;
            }
            input.failures.insert(Scope::Mirror, Failure::ContentMismatch);
        }
        let mut hash = Sha256::new();
        field(&mut hash, b"triai-independent-mirror/1");
        field(&mut hash, input.entry.mount.repository.as_bytes());
        field(&mut hash, input.entry.address.as_bytes());
        field(&mut hash, identity.as_bytes());
        input.identity = Some(format!("{:x}", hash.finalize()));
    }
    results.into_iter().map(Frozen).collect()
}
