//! One catalogue per workspace coordinator. Generation directories are immutable.
//! The caller chooses retained generations from committed releases. Abandoned
//! staging directories are invisible to readers and reclaimed by collect().
use crate::{digest, scope_id};
use serde::{Deserialize, Serialize};
use sha2::{Digest,Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};
use triai_core::search::{Scope, Source};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(String);
impl Key {
    pub fn new(scope: &Scope, source: &Source) -> io::Result<Self> {
        let scope = scope_id(scope);
        let bytes = match source {
            Source::Exact => return Err(io::ErrorKind::InvalidInput.into()),
            Source::Text(t) => {
                serde_json::to_vec(&("text", scope, &t.tokenizer, &t.chunker, &t.generation))
            }
            Source::Vector(v) => serde_json::to_vec(&(
                "vector",
                scope,
                &v.model,
                &v.tokenizer,
                &v.chunker,
                v.dimensions,
                &v.distance,
                &v.generation,
            )),
        }?;
        Ok(Self(digest(&bytes)))
    }
}

#[derive(Default)]
struct State {
    active: BTreeSet<Key>,
    leases: BTreeMap<Key, Weak<PathBuf>>,
}

#[derive(Clone)]
pub struct Catalog {
    root: PathBuf,
    state: Arc<Mutex<State>>,
}

pub struct Stage {
    catalog: Catalog,
    key: Key,
    path: PathBuf,
}
impl Drop for Stage {
    fn drop(&mut self) {
        if let Ok(mut state) = self.catalog.state.lock() {
            state.active.remove(&self.key);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Lease(Arc<PathBuf>);
impl Lease {
    pub fn path(&self) -> &Path {
        self.0.as_path()
    }
}

#[derive(PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    key: String,
    files: BTreeMap<String, String>,
}

fn check_entry(path:&Path)->io::Result<fs::Metadata>{
    let meta=path.symlink_metadata()?;
    if meta.is_symlink() || !(meta.is_dir() || meta.is_file()){
        return Err(io::ErrorKind::InvalidData.into())
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions and other reparse points can look like ordinary folders.
        // Reject them (and device/offline entries) before opening children.
        if meta.file_attributes() & (0x400 | 0x40 | 0x1000 | 0x40000 | 0x400000) != 0 {
            return Err(io::ErrorKind::InvalidData.into())
        }
    }
    Ok(meta)
}

fn inspect(root: &Path, key: &Key) -> io::Result<Manifest> {
    let mut todo = vec![root.to_owned()];
    let mut files = BTreeMap::new();
    while let Some(dir) = todo.pop() {
        if !check_entry(&dir)?.is_dir(){return Err(io::ErrorKind::InvalidData.into())}
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            let t = check_entry(&path)?;
            if t.is_dir() {
                todo.push(path);
                continue;
            }
            if !t.is_file() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .ok_or(io::ErrorKind::InvalidData)?;
            if name != ".triai-manifest" {
                let mut hash=Sha256::new();
                io::copy(&mut fs::File::open(&path)?,&mut hash)?;
                files.insert(name.to_owned(),format!("{:x}",hash.finalize()));
            }
        }
    }
    if files.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Manifest {
        key: key.0.clone(),
        files,
    })
}

impl Catalog {
    /// Native adapters can exclude overlap with their immutable model assets
    /// before admitting any staged partition. Never expose this path to clients.
    pub fn directory(&self) -> &Path {
        &self.root
    }

    pub fn open(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self {
            root: root.canonicalize()?,
            state: Arc::default(),
        })
    }
    fn lock(&self) -> io::Result<std::sync::MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("catalogue poisoned"))
    }
    fn ready(&self, key: &Key) -> PathBuf {
        self.root.join(format!("ready-{}", key.0))
    }
    pub fn begin(&self, key: Key) -> io::Result<Stage> {
        let mut state = self.lock()?;
        if state.active.contains(&key) || self.ready(&key).try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let path = self.root.join(format!("pending-{}", key.0));
        // A same-key abandoned stage can only be removed by the coordinator.
        if path.try_exists()? {
            if !check_entry(&path)?.is_dir(){return Err(io::ErrorKind::InvalidData.into())}
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir(&path)?;
        state.active.insert(key.clone());
        Ok(Stage {
            catalog: self.clone(),
            key,
            path,
        })
    }
    pub fn lease(&self, key: &Key) -> io::Result<Option<Lease>> {
        let mut state = self.lock()?;
        let path = self.ready(key);
        if !path.try_exists()? {
            return Ok(None);
        }
        if !check_entry(&path)?.is_dir(){
            return Err(io::ErrorKind::InvalidData.into());
        }
        let pin=state.leases.get(key).and_then(Weak::upgrade).unwrap_or_else(||Arc::new(path));
        state.leases.insert(key.clone(),Arc::downgrade(&pin));
        // Keep the generation alive during verification without serializing
        // unrelated channels behind potentially large partition reads.
        drop(state);
        let manifest_path=pin.join(".triai-manifest");
        if !check_entry(&manifest_path)?.is_file(){
            return Err(io::ErrorKind::InvalidData.into());
        }
        let manifest:Manifest=serde_json::from_slice(&fs::read(manifest_path)?)?;
        if inspect(&pin,key)?!=manifest{return Err(io::ErrorKind::InvalidData.into());}
        Ok(Some(Lease(pin)))
    }
    pub fn collect(&self, retained: &BTreeSet<Key>) -> io::Result<usize> {
        let mut state = self.lock()?;
        let mut deleted = 0;
        state.leases.retain(|_, weak| weak.strong_count() > 0);
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            if !check_entry(&item.path())?.is_dir() {
                continue;
            }
            let name = item.file_name();
            let Some((kind, id)) = name.to_str().and_then(|s| s.split_once('-')) else {
                continue;
            };
            if !matches!(kind, "ready" | "pending")
                || id.len() != 64
                || !id.bytes().all(|c| c.is_ascii_hexdigit())
            {
                continue;
            }
            let key = Key(id.to_owned());
            if state.active.contains(&key)
                || state.leases.contains_key(&key)
                || (kind == "ready" && retained.contains(&key))
            {
                continue;
            }
            fs::remove_dir_all(item.path())?;
            deleted += 1;
        }
        Ok(deleted)
    }
}
impl Stage {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn manifest(&self) -> io::Result<Manifest> {
        inspect(&self.path, &self.key)
    }
    /// The builder freezes a manifest after flushing and closing the index.
    /// Check the files again before the single directory rename.
    pub fn commit(self, want: &Manifest) -> io::Result<Lease> {
        self.commit_guarded(want, || true)
    }
    /// Final admission runs under the catalogue lock, after all manifest
    /// checks and durable writes. The callback must not re-enter this catalogue.
    pub fn commit_guarded(self, want: &Manifest, authorized: impl FnOnce() -> bool) -> io::Result<Lease> {
        use std::io::Write;
        if &self.manifest()? != want {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut file = fs::File::create_new(self.path.join(".triai-manifest"))?;
        file.write_all(&serde_json::to_vec(want)?)?;
        file.sync_all()?;
        drop(file);
        let mut state = self.catalog.lock()?;
        let path = self.catalog.ready(&self.key);
        if path.try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !authorized() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        fs::rename(&self.path, &path)?;
        let pin = Arc::new(path);
        state.leases.insert(self.key.clone(), Arc::downgrade(&pin));
        Ok(Lease(pin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::search::{TextConfig, VectorConfig};
    #[test]
    fn pending_vectors_do_not_hide_ready_text_and_leases_delay_collection() {
        let root = tempfile::tempdir().unwrap();
        let corpus = crate::chunks::fixture("a", "code", 8);
        let text = Key::new(
            corpus.scope(),
            &Source::Text(TextConfig {
                tokenizer: "t".into(),
                chunker: "c".into(),
                generation: "1".into(),
            }),
        )
        .unwrap();
        let vector = Key::new(
            corpus.scope(),
            &Source::Vector(VectorConfig {
                tokenizer: "t".into(),
                chunker: "c".into(),
                generation: "1".into(),
                dimensions: 2,
                distance: "cosine".into(),
                model: "m".into(),
            }),
        )
        .unwrap();
        let catalog = Catalog::open(root.path()).unwrap();
        let stage = catalog.begin(text.clone()).unwrap();
        fs::write(stage.path().join("segment"), b"text").unwrap();
        let expected = stage.manifest().unwrap();
        let lease = stage.commit(&expected).unwrap();
        let building = catalog.begin(vector.clone()).unwrap();
        fs::write(building.path().join("partial"), b"interrupted").unwrap();
        assert!(catalog.lease(&vector).unwrap().is_none());
        assert_eq!(catalog.collect(&BTreeSet::new()).unwrap(), 0);
        let second = catalog.lease(&text).unwrap().unwrap();
        drop(lease);
        assert_eq!(catalog.collect(&BTreeSet::new()).unwrap(), 0);
        drop((building, second, catalog));
        let recovered = Catalog::open(root.path()).unwrap();
        let pinned = recovered.lease(&text).unwrap().unwrap();
        assert!(recovered.lease(&vector).unwrap().is_none());
        assert_eq!(recovered.collect(&BTreeSet::new()).unwrap(), 1);
        assert_eq!(fs::read(pinned.path().join("segment")).unwrap(), b"text");
        drop(pinned);
        assert_eq!(recovered.collect(&BTreeSet::new()).unwrap(), 1);
    }
    #[test]
    fn altered_partitions_never_become_ready() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalog::open(root.path()).unwrap();
        let key = Key(digest(b"k"));
        let stage = cat.begin(key.clone()).unwrap();
        fs::write(stage.path().join("part"), b"one").unwrap();
        let manifest = stage.manifest().unwrap();
        fs::write(stage.path().join("part"), b"two").unwrap();
        assert!(stage.commit(&manifest).is_err());
        assert!(cat.lease(&key).unwrap().is_none());
    }
}
