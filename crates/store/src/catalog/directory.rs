//! Names of published files only. The host supplies the authorized root binding
//! and publication. No file contents, filesystem paths or Git calls cross this
//! boundary. A dependency needs a separate grant and its own root publication.
use super::{Error, Result, snapshot::Snapshot};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
    sync::Arc,
};
use triai_core::{
    package::{Nat, ObjectId, Package, identity_key},
    session::Grant,
    workspace::{Snapshot as Workspace, snapshot::Publication},
};

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub directory: bool,
}

/// Kept on the server. Scoped to this exact view, including its grant and pin.
pub struct Cursor {
    view: Arc<()>,
    parent: String,
    last: String,
}

pub struct Page {
    pub entries: Vec<Entry>,
    pub next: Option<Cursor>,
}

pub struct Directory<'a> {
    snapshot: &'a Snapshot,
    grant: &'a Grant,
    view: Arc<()>,
    tree: Tree,
}

#[derive(Default)]
struct Tree(BTreeMap<String, Option<Tree>>);

fn safe(path: &str) -> bool {
    path.len() <= 4096
        && path.split('/').count() <= 128
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part.len() <= 255
                && !part.eq_ignore_ascii_case(".git")
                && !part.contains(['\\', ':', '\u{fffd}'])
                && !part.chars().any(char::is_control)
        })
}

impl Tree {
    fn add(&mut self, path: &str) -> Result<()> {
        if !safe(path) {
            return Err(Error::ReplayMismatch);
        }
        let mut tree = self;
        let mut parts = path.split('/').peekable();
        while let Some(name) = parts.next() {
            if parts.peek().is_none() {
                if tree.0.insert(name.into(), None).is_some() {
                    return Err(Error::ReplayMismatch);
                }
                break;
            }
            tree = tree
                .0
                .entry(name.into())
                .or_insert_with(|| Some(Tree::default()))
                .as_mut()
                .ok_or(Error::ReplayMismatch)?;
        }
        Ok(())
    }
}

impl Directory<'_> {
    /// Empty parent denotes the root. Pages contain immediate children only,
    /// ordered by UTF-8 bytes. The host must recheck its grant on delivery.
    pub fn list(&self, parent: &str, after: Option<&Cursor>, limit: usize) -> Result<Page> {
        self.snapshot.lease().revision(self.grant)?;
        if !(1..=200).contains(&limit) || (!parent.is_empty() && !safe(parent)) {
            return Err(Error::Denied);
        }
        let lower = match after {
            Some(c) if Arc::ptr_eq(&self.view, &c.view) && c.parent == parent => {
                Bound::Excluded(c.last.as_str())
            }
            Some(_) => return Err(Error::Denied),
            None => Bound::Unbounded,
        };
        let mut tree = &self.tree;
        if !parent.is_empty() {
            for part in parent.split('/') {
                tree = tree.0.get(part).and_then(Option::as_ref).ok_or(Error::Denied)?;
            }
        }
        let mut rows = tree.0.range::<str, _>((lower, Bound::Unbounded));
        let entries: Vec<_> = rows
            .by_ref()
            .take(limit)
            .map(|(name, child)| Entry {
                name: name.clone(),
                directory: child.is_some(),
            })
            .collect();
        let next = if rows.next().is_some() {
            Some(Cursor {
                view: self.view.clone(),
                parent: parent.into(),
                last: entries.last().ok_or(Error::ReplayMismatch)?.name.clone(),
            })
        } else {
            None
        };
        self.snapshot.lease().revision(self.grant)?;
        Ok(Page { entries, next })
    }
}

impl Snapshot {
    pub fn directory<'a>(
        &'a self,
        grant: &'a Grant,
        publication: &Publication,
        workspace: &str,
        repository: &str,
        commit: &str,
    ) -> Result<Directory<'a>> {
        let revision = self.lease().revision(grant)?;
        if publication.release != revision.id
            || publication.target.generation != revision.target.generation
            || publication.target.fingerprint != revision.target.fingerprint
        {
            return Err(Error::StaleTarget);
        }
        let tree = inventory(self.package(grant)?, publication, workspace, repository, commit)?;
        self.lease().revision(grant)?;
        Ok(Directory {
            snapshot: self,
            grant,
            view: Arc::new(()),
            tree,
        })
    }
}

fn digest(bytes: &[u8]) -> String {
    identity_key(&[format!("{:x}", Sha256::digest(bytes))])
}

fn inventory(
    package: &Package,
    publication: &Publication,
    workspace: &str,
    repository: &str,
    commit: &str,
) -> Result<Tree> {
    let mut ids = BTreeMap::new();
    let mut units = BTreeMap::new();
    for (id, kind, key) in &package.dictionary {
        ids.insert(id, (kind.as_str(), key.as_str()));
        if kind == "unit" {
            units.insert(key.as_str(), id);
        }
    }
    let objects: BTreeMap<_, _> = package.objects.iter().map(|(k, v)| (k, v)).collect();
    let mut targets = package.sources.iter().filter(|s| s.0.0 == "validTarget");
    let ((_, args), manifest, _, _, _) = targets.next().ok_or(Error::Denied)?;
    let [target] = args.as_slice() else { return Err(Error::ReplayMismatch) };
    let ObjectId::Number(id) = manifest else { return Err(Error::ReplayMismatch) };
    let raw = *objects.get(manifest).ok_or(Error::ReplayMismatch)?;
    if targets.next().is_some()
        || ids.get(id) != Some(&("manifest", digest(raw).as_str()))
        || ids.get(target) != Some(&("target", identity_key(&[&publication.target.fingerprint]).as_str()))
    {
        return Err(Error::ReplayMismatch);
    }
    let fixed = Workspace::restore(raw, publication).map_err(|_| Error::ReplayMismatch)?;
    if fixed.inputs().workspace != workspace
        || fixed.inputs().root.repository != repository
        || fixed.root().commit != commit
        || !fixed.root().changes.is_empty()
    {
        return Err(Error::Denied);
    }
    let producer = identity_key(&["inventory", "1"]);
    let mut facts = BTreeSet::new();
    for (row, object, lo, hi, origin) in &package.sources {
        if object == manifest && origin == &producer && *lo == Nat::from(0)
            && *hi == Nat::from(raw.len() as u64)
        {
            facts.insert(row);
        }
    }
    let recorded = |name: &str, fields: &[&Nat]| {
        facts.contains(&(name.to_owned(), fields.iter().copied().cloned().collect()))
    };
    if !recorded("validTarget", &[target]) {
        return Err(Error::ReplayMismatch);
    }
    let tree_key = identity_key(&[&fixed.root().tree]);
    let mut digests = BTreeMap::new();
    let mut tree = Tree::default();
    for (name, fields) in &package.rows {
        if name != "fileIn" {
            continue;
        }
        let [tree_id, file, path, blob] = fields.as_slice() else { return Err(Error::ReplayMismatch) };
        if ids.get(tree_id) != Some(&("tree", tree_key.as_str())) {
            continue;
        }
        let Some(&("path", key)) = ids.get(path) else { return Err(Error::ReplayMismatch) };
        let [tag]: [String; 1] = serde_json::from_str(key).map_err(|_| Error::ReplayMismatch)?;
        let (slot, bytes): (Option<String>, Vec<u8>) =
            serde_json::from_str(&tag).map_err(|_| Error::ReplayMismatch)?;
        // Two mounts may have the very same Git tree and even the same blobs.
        if slot.is_some() {
            continue;
        }
        let unit = *units.get(key).ok_or(Error::ReplayMismatch)?;
        let original = objects.get(&ObjectId::Number(blob.clone())).ok_or(Error::ReplayMismatch)?;
        // Many paths may share a large immutable blob.
        let blob_key = digests.entry(blob).or_insert_with(|| digest(original));
        let file_key = identity_key(&[tag.as_str(), blob_key.as_str()]);
        if serde_json::to_string(&(slot, &bytes)).map_err(|_| Error::ReplayMismatch)? != tag
            || ids.get(blob) != Some(&("blob", blob_key.as_str()))
            || ids.get(file) != Some(&("file", file_key.as_str()))
            || !recorded("fileIn", &[tree_id, file, path, blob])
            || !recorded("targetUnit", &[target, unit])
            || !recorded("memberOf", &[unit, file])
            || !recorded("buildPath", &[unit, file, path])
        {
            return Err(Error::ReplayMismatch);
        }
        tree.add(std::str::from_utf8(&bytes).map_err(|_| Error::ReplayMismatch)?)?;
    }
    Ok(tree)
}

#[cfg(test)]
mod tests;
