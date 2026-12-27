//! Offline only. A job can reopen a partition only after the host prepared
//! its exact scope, selection and independently approved installation.
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs::{self, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::runtime::{Builder, Runtime};
use triai_core::search::{self, Source, VectorConfig};
use triai_daemon::{protocol::Error, service::text::{VectorBackend, VectorPartition}};
use triai_search_lance::{
    catalog::{Catalog, Key},
    chunks::Corpus,
    embedding::Installation,
    vector::{LocalEncoder, Vector},
};

const MAX_MANIFEST: u64 = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(25);

struct Binding {
    root: PathBuf,
    manifest: String,
    generation: String,
}

pub struct Backend {
    runtime: Arc<Runtime>,
}

struct Partition {
    runtime: Arc<Runtime>,
    catalog: Catalog,
    binding: Binding,
    key: Key,
}

pub fn new() -> Result<Backend, Error> {
    let runtime = Builder::new_multi_thread().worker_threads(2).enable_all()
        .build().map_err(|_| Error::Internal)?;
    Ok(Backend { runtime: Arc::new(runtime) })
}

// A denial must survive nested I/O errors and cannot become a hybrid
// fallback if a subsequent policy read succeeds.
fn latched<'a>(authorized: &'a dyn Fn() -> bool, denied: &'a Cell<bool>) -> impl Fn() -> bool + Copy + 'a {
    move || {
        if denied.get() || !authorized() {
            denied.set(true);
            return false;
        }
        true
    }
}

fn digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn private_dir(path: &Path) -> Result<(), Error> {
    let meta = path.symlink_metadata().map_err(|_| Error::IndexNotReady)?;
    if !meta.is_dir() || meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o7077 != 0 {
        return Err(Error::Forbidden);
    }
    Ok(())
}

impl Binding {
    fn load(&self, corpus: &Corpus) -> Result<(PathBuf, Vec<u8>, VectorConfig), Error> {
        if !digest(&self.manifest) || !digest(&self.generation) ||
            self.root.canonicalize().map_err(|_| Error::Forbidden)? != self.root {
            return Err(Error::Forbidden);
        }
        let models = self.root.join("search-models");
        let dir = models.join(&self.manifest);
        for path in [&self.root, &models, &dir] {
            private_dir(path)?;
        }
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join("installation.json")).map_err(|_| Error::IndexNotReady)?;
        let meta = file.metadata().map_err(|_| Error::Forbidden)?;
        if !meta.is_file() || meta.uid() != rustix::process::geteuid().as_raw() ||
            meta.nlink() != 1 || meta.mode() & 0o7177 != 0 || meta.len() > MAX_MANIFEST {
            return Err(Error::Forbidden);
        }
        let mut bytes = Vec::new();
        file.take(MAX_MANIFEST + 1).read_to_end(&mut bytes).map_err(|_| Error::IndexNotReady)?;
        if bytes.len() as u64 != meta.len() || format!("{:x}", Sha256::digest(&bytes)) != self.manifest {
            return Err(Error::Forbidden);
        }
        let spec: Installation = serde_json::from_slice(&bytes).map_err(|_| Error::Forbidden)?;
        // Check file kinds before the encoder reads assets. Its preflight
        // verifies the actual digests, tokenizer bundle and distinct paths.
        for asset in [&spec.license, &spec.tokenizer, &spec.weights, &spec.runtime, &spec.launcher] {
            let mut path = dir.clone();
            for part in asset.file.components() {
                let Component::Normal(name) = part else { return Err(Error::Forbidden) };
                path.push(name);
                let meta = fs::symlink_metadata(&path).map_err(|_| Error::IndexNotReady)?;
                if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o7022 != 0 ||
                    !(meta.is_dir() || (meta.is_file() && meta.nlink() == 1)) {
                    return Err(Error::Forbidden);
                }
            }
        }
        let config = VectorConfig {
            model: format!("{}@{}", spec.model, spec.weights.sha256),
            tokenizer: spec.tokenizer.sha256,
            dimensions: spec.dimensions,
            distance: "cosine".into(),
            chunker: corpus.chunker().into(),
            generation: self.generation.clone(),
        };
        Ok((dir, bytes, config))
    }
}

impl VectorBackend for Backend {
    fn prepare(&self, root: &Path, catalog: &Catalog, corpus: &Corpus, manifest: &str,
        generation: &str, authorized: &dyn Fn() -> bool)
        -> Result<(VectorConfig, Box<dyn VectorPartition>), Error> {
        let denied = Cell::new(false);
        let allowed = latched(authorized, &denied);
        if !allowed() { return Err(Error::Forbidden); }
        let binding = Binding {
            root: root.into(), manifest: manifest.into(), generation: generation.into(),
        };
        let (dir, bytes, config) = binding.load(corpus)?;
        let encoder = LocalEncoder::open(&dir, &bytes, manifest, TIMEOUT, &config)
            .map_err(|_| Error::IndexNotReady)?;
        let key = Key::new(corpus.scope(), &Source::Vector(config.clone())).map_err(|_| Error::Internal)?;
        if !allowed() { return Err(Error::Forbidden); }
        // Build only on absence. Corrupt generations must stay unavailable.
        let prepared = self.runtime.block_on(async {
            if Vector::open(catalog, corpus, &config).await.is_err() {
                if !allowed() { return Err(Error::Forbidden); }
                if catalog.lease(&key).map_err(|_| Error::IndexNotReady)?.is_some() {
                    return Err(Error::IndexNotReady);
                }
                encoder.build_guarded(catalog, corpus, allowed).await.map_err(|_| Error::IndexNotReady)?;
            }
            Ok::<(), Error>(())
        });
        if !allowed() { return Err(Error::Forbidden); }
        prepared?;
        // The caller publishes this binding together with the checked
        // generation or drops it. No global state survives a failed publish.
        Ok((config, Box::new(Partition {
            runtime: Arc::clone(&self.runtime), catalog: catalog.clone(), binding, key,
        })))
    }
}

impl VectorPartition for Partition {
    fn search(&self, corpus: &Corpus, job: &search::Job, text: &str,
        authorized: &dyn Fn() -> bool) -> Result<search::Batch, Error> {
        let denied = Cell::new(false);
        let allowed = latched(authorized, &denied);
        let Source::Vector(requested) = &job.source else { return Err(Error::BadQuery) };
        if !allowed() || &job.scope != corpus.scope() || job.request.is_empty() {
            return Err(Error::Forbidden);
        }
        let key = Key::new(&job.scope, &job.source).map_err(|_| Error::Internal)?;
        if key != self.key { return Err(Error::Forbidden); }
        let (dir, bytes, config) = self.binding.load(corpus)?;
        if &config != requested { return Err(Error::Forbidden); }
        let encoder = LocalEncoder::open(&dir, &bytes, &self.binding.manifest, TIMEOUT, &config)
            .map_err(|_| Error::IndexNotReady)?;
        if !allowed() { return Err(Error::Forbidden); }
        let result = self.runtime.block_on(async {
            let vector = Vector::open(&self.catalog, corpus, &config).await
                .map_err(|_| Error::IndexNotReady)?;
            if !allowed() { return Err(Error::Forbidden); }
            let values = encoder.encode_guarded(text, allowed).map_err(|_| Error::IndexNotReady)?;
            if !allowed() { return Err(Error::Forbidden); }
            vector.search(job, &values, corpus.chunks().len()).await
                .map(|(batch, _)| batch).map_err(|_| Error::IndexNotReady)
        });
        if !allowed() { return Err(Error::Forbidden); }
        result
    }
}
