//! Repository-independent workspace locking. A trusted analysis adapter resolves
//! local selectors and captures the overlay relative to each selected commit.
//! Core never launches Git or reads a caller-supplied path.
pub mod snapshot;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Selection {
    /// Short local branch name, resolved by the adapter under refs/heads/.
    Branch(String),
    /// Full lowercase object ID, never a revision expression or abbreviation.
    Commit(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    pub repository: String,
    pub selection: Selection,
}

/// Changes relative to the pinned tree. Empty bytes and deletion are distinct.
/// A symlink's bytes are its target, not the contents of the target.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Change {
    Delete,
    File { executable: bool, bytes: Vec<u8> },
    Symlink(Vec<u8>),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub commit: String,
    pub tree: String,
    pub parents: Vec<String>,
    #[serde(with = "snapshot::entries")]
    pub changes: BTreeMap<Vec<u8>, Change>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    pub workspace: String,
    pub root: Mount,
    /// Slot identity is local to this workspace, not the dependency repository.
    pub dependencies: BTreeMap<String, Mount>,
    /// Canonical build manifest including toolchain, options and external inputs.
    pub configuration: Vec<u8>,
    pub producer: String,
    pub coverage: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidManifest,
    Unresolved(Mount),
    InvalidRevision(Mount),
    GenerationExhausted,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    inputs: Inputs,
    revisions: BTreeMap<Mount, Revision>,
}

fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64)
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// Opaque server-issued identities. Local paths, URLs and revision selectors
// are not identities. Admission to the authorized registry is checked by read.
fn identity(value: &str) -> bool {
    !value.is_empty()
        && !matches!(value, "." | "..")
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl Mount {
    pub fn validate(&self) -> Result<(), Error> {
        let valid = match &self.selection {
            Selection::Commit(id) => oid(id),
            Selection::Branch(name) => {
                !matches!(name.as_str(), "HEAD" | "@")
                    && !name.starts_with(['-', '/'])
                    && !name.starts_with("refs/")
                    && !name.ends_with('.')
                    && !name.contains("..")
                    && !name.contains("@{")
                    && !name
                        .bytes()
                        .any(|b| b <= b' ' || b == 127 || br"~^:?*[\".contains(&b))
                    && name.split('/').all(|part| {
                        !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock")
                    })
            }
        };
        if !identity(&self.repository) || !valid {
            return Err(Error::InvalidManifest);
        }
        Ok(())
    }
}

impl Inputs {
    /// Check the entire request before consulting the repository adapter.
    pub fn validate(&self) -> Result<(), Error> {
        if !identity(&self.workspace)
            || self.producer.trim().is_empty()
            || self.producer.chars().any(char::is_control)
            || self.coverage.is_empty()
            || self.configuration.is_empty()
            || self
                .dependencies
                .keys()
                .any(|slot| slot.trim().is_empty() || slot.chars().any(char::is_control))
        {
            return Err(Error::InvalidManifest);
        }
        self.root.validate()?;
        for mount in self.dependencies.values() {
            mount.validate()?;
        }
        Ok(())
    }

    /// Resolve each distinct repository/selector pair once. The adapter supplies
    /// a coherent observation and returns None if it cannot establish one.
    pub fn resolve(
        self,
        mut read: impl FnMut(&Mount) -> Option<Revision>,
    ) -> Result<Snapshot, Error> {
        self.validate()?;
        let mut revisions = BTreeMap::new();
        for mount in std::iter::once(&self.root).chain(self.dependencies.values()) {
            if revisions.contains_key(mount) {
                continue;
            }
            let rev = read(mount).ok_or_else(|| Error::Unresolved(mount.clone()))?;
            let width = rev.commit.len();
            if !oid(&rev.commit)
                || std::iter::once(&rev.tree)
                    .chain(&rev.parents)
                    .any(|id| id.len() != width || !oid(id))
                || matches!(&mount.selection, Selection::Commit(id) if id != &rev.commit)
                || rev.changes.keys().any(|p| {
                    p.contains(&0)
                        || p.split(|b| *b == b'/')
                            .any(|x| x.is_empty() || x == b"." || x == b"..")
                })
            {
                return Err(Error::InvalidRevision(mount.clone()));
            }
            revisions.insert(mount.clone(), rev);
        }
        Ok(Snapshot {
            inputs: self,
            revisions,
        })
    }
}

// Prefix variable fields and sequences with their lengths. Retain byte identity
// for non-UTF-8 Git paths and distinguish root, named slots and selector kinds.
fn field(hash: &mut Sha256, value: impl AsRef<[u8]>) {
    let bytes = value.as_ref();
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

fn selector(hash: &mut Sha256, mount: &Mount) {
    field(hash, &mount.repository);
    match &mount.selection {
        Selection::Branch(name) => {
            hash.update([0]);
            field(hash, name);
        }
        Selection::Commit(id) => {
            hash.update([1]);
            field(hash, id);
        }
    }
}

impl Snapshot {
    pub fn inputs(&self) -> &Inputs {
        &self.inputs
    }
    pub fn root(&self) -> &Revision {
        &self.revisions[&self.inputs.root]
    }
    pub fn dependency(&self, slot: &str) -> Option<&Revision> {
        self.revisions.get(self.inputs.dependencies.get(slot)?)
    }

    pub fn fingerprint(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(b"triAI/workspace/1\0");
        field(&mut hash, &self.inputs.workspace);
        field(&mut hash, &self.inputs.configuration);
        field(&mut hash, &self.inputs.producer);
        field(&mut hash, &self.inputs.coverage);
        selector(&mut hash, &self.inputs.root);
        hash.update((self.inputs.dependencies.len() as u64).to_be_bytes());
        for (slot, mount) in &self.inputs.dependencies {
            field(&mut hash, slot);
            selector(&mut hash, mount);
        }
        for (mount, rev) in &self.revisions {
            selector(&mut hash, mount);
            field(&mut hash, &rev.commit);
            field(&mut hash, &rev.tree);
            hash.update((rev.parents.len() as u64).to_be_bytes());
            for parent in &rev.parents {
                field(&mut hash, parent);
            }
            hash.update((rev.changes.len() as u64).to_be_bytes());
            for (path, change) in &rev.changes {
                field(&mut hash, path);
                match change {
                    Change::Delete => hash.update([0]),
                    Change::File { executable, bytes } => {
                        hash.update([1, u8::from(*executable)]);
                        field(&mut hash, bytes);
                    }
                    Change::Symlink(target) => {
                        hash.update([2]);
                        field(&mut hash, target);
                    }
                }
            }
        }
        format!("{:x}", hash.finalize())
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub generation: u64,
    pub fingerprint: String,
}

/// Serialize rescans for one workspace. A notification only requests a rescan.
/// Recheck the target under the same publication lock as the expected parent.
#[derive(Debug, Default)]
pub struct Tracker {
    generation: u64,
    current: Option<Target>,
}

impl Tracker {
    pub fn rescan(
        &mut self,
        inputs: Inputs,
        read: impl FnMut(&Mount) -> Option<Revision>,
    ) -> Result<(Target, Snapshot), Error> {
        let previous = self.current.take(); // Failed scans invalidate pending work.
        let snapshot = inputs.resolve(read)?;
        let fingerprint = snapshot.fingerprint();
        if previous
            .as_ref()
            .is_none_or(|p| p.fingerprint != fingerprint)
        {
            self.generation = self
                .generation
                .checked_add(1)
                .ok_or(Error::GenerationExhausted)?;
        }
        let target = Target {
            generation: self.generation,
            fingerprint,
        };
        self.current = Some(target.clone());
        Ok((target, snapshot))
    }

    pub fn accepts(&self, candidate: &Target) -> bool {
        self.current.as_ref() == Some(candidate)
    }
}
pub mod directories;
