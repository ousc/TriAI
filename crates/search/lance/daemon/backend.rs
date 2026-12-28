//! Offline only. A job can reopen a partition only after the host prepared
//! its exact scope, selection and independently approved installation.
use sha2::{Digest, Sha256};
#[cfg(all(target_os="linux",target_arch="x86_64"))]
use std::{
    fs::{self, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Component,
};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::runtime::{Builder, Runtime};
use triai_core::search::{self, Source, VectorConfig};
use triai_daemon::{protocol::Error, service::text::{VectorBackend, VectorPartition}};
use triai_search_lance::{
    catalog::{Catalog, Key},
    chunks::Corpus,
    embedding::{Installation,InstalledWorker},
    vector::{LocalEncoder, Vector},
};

const MAX_MANIFEST: u64 = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(25);

struct Binding {
    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    root: PathBuf,
    manifest: String,
    generation: String,
    bundled: Option<Arc<Bundle>>,
}

struct Bundle {
    directory: PathBuf,
    bytes: Vec<u8>,
    pin: String,
    worker: Arc<dyn InstalledWorker>,
}

pub struct Backend {
    runtime: Arc<Runtime>,
    bundled: Option<Arc<Bundle>>,
}

struct Partition {
    runtime: Arc<Runtime>,
    catalog: Catalog,
    binding: Binding,
    key: Key,
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
pub fn new() -> Result<Backend, Error> {
    backend(None)
}

/// This installation is read-only. The host retains the asset locks in
/// the worker; no file is copied to or discovered from a repository. The
/// separately approved policy must name this exact manifest too.
pub(crate) fn bundled(directory:PathBuf, bytes:Vec<u8>, pin:String, worker:Arc<dyn InstalledWorker>)
    -> Result<Backend,Error> {
    if !digest(&pin) || !directory.is_absolute() || bytes.len() as u64 > MAX_MANIFEST
        || format!("{:x}",Sha256::digest(&bytes)) != pin || !worker.authorized(&directory,&pin)
        || directory.canonicalize().map_err(|_|Error::Forbidden)? != directory {
        return Err(Error::Forbidden);
    }
    triai_search_lance::embedding::preflight(&directory,&bytes,&pin).map_err(|_|Error::Forbidden)?;
    if !worker.authorized(&directory,&pin){return Err(Error::Forbidden)}
    backend(Some(Arc::new(Bundle{directory,bytes,pin,worker})))
}

fn backend(bundled:Option<Arc<Bundle>>) -> Result<Backend, Error> {
    let runtime = Builder::new_multi_thread().worker_threads(2).enable_all()
        .build().map_err(|_| Error::Internal)?;
    Ok(Backend { runtime: Arc::new(runtime), bundled })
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

#[cfg(all(target_os="linux",target_arch="x86_64"))]
fn private_dir(path: &Path) -> Result<(), Error> {
    let meta = path.symlink_metadata().map_err(|_| Error::IndexNotReady)?;
    if !meta.is_dir() || meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o7077 != 0 {
        return Err(Error::Forbidden);
    }
    Ok(())
}

impl Binding {
    fn authorized(&self) -> bool {
        match &self.bundled {
            Some(bundle) => self.manifest == bundle.pin &&
                bundle.worker.authorized(&bundle.directory,&self.manifest),
            None => cfg!(all(target_os="linux",target_arch="x86_64")),
        }
    }
    fn encoder<'a>(&'a self,dir:&'a Path,bytes:&'a [u8],config:&VectorConfig)
        ->Result<LocalEncoder<'a>,Error> {
        if !self.authorized(){return Err(Error::Forbidden)}
        let encoder=LocalEncoder::open(dir,bytes,&self.manifest,TIMEOUT,config)
            .map_err(|_|Error::IndexNotReady)?;
        match &self.bundled {
            Some(bundle)=>encoder.with_worker(bundle.worker.as_ref()).map_err(|_|Error::Forbidden),
            None=>Ok(encoder),
        }
    }

    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    fn store_assets(&self) -> Result<(PathBuf,Vec<u8>,Installation),Error> {
        if self.root.canonicalize().map_err(|_| Error::Forbidden)? != self.root {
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
        Ok((dir,bytes,spec))
    }

    fn load(&self, corpus: &Corpus) -> Result<(PathBuf, Vec<u8>, VectorConfig), Error> {
        if !digest(&self.manifest) || !digest(&self.generation) || !self.authorized() {
            return Err(Error::Forbidden);
        }
        let (dir,bytes,spec) = match &self.bundled {
            Some(bundle) => {
                let spec:Installation=serde_json::from_slice(&bundle.bytes).map_err(|_|Error::Forbidden)?;
                (bundle.directory.clone(),bundle.bytes.clone(),spec)
            }
            #[cfg(all(target_os="linux",target_arch="x86_64"))]
            None=>self.store_assets()?,
            #[cfg(not(all(target_os="linux",target_arch="x86_64")))]
            None=>return Err(Error::IndexNotReady),
        };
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
    fn prepare(&self, _root: &Path, catalog: &Catalog, corpus: &Corpus, manifest: &str,
        generation: &str, authorized: &dyn Fn() -> bool)
        -> Result<(VectorConfig, Box<dyn VectorPartition>), Error> {
        let denied = Cell::new(false);
        if let Some(bundle)=&self.bundled {
            if bundle.pin != manifest {return Err(Error::IndexNotReady)}
            if bundle.directory.starts_with(catalog.directory()) ||
                catalog.directory().starts_with(&bundle.directory) {return Err(Error::Forbidden)}
        }
        let binding = Binding {
            #[cfg(all(target_os="linux",target_arch="x86_64"))]
            root:_root.into(),
            manifest: manifest.into(), generation: generation.into(),
            bundled:self.bundled.clone(),
        };
        let live=||authorized() && binding.authorized();
        let allowed = latched(&live, &denied);
        if !allowed() { return Err(Error::Forbidden); }
        let (dir, bytes, config) = binding.load(corpus)?;
        let encoder = binding.encoder(&dir, &bytes, &config)?;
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
            } else if self.bundled.is_some() {
                // An old table proves nothing about the currently authorized
                // worker. Send no corpus fragment for this readiness check.
                let probe=encoder.encode_guarded("triAI",allowed).map_err(|_|Error::IndexNotReady)?;
                if probe.iter().all(|v|*v==0.0){return Err(Error::IndexNotReady)}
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
        let live=||authorized() && self.binding.authorized();
        let allowed = latched(&live, &denied);
        let Source::Vector(requested) = &job.source else { return Err(Error::BadQuery) };
        if !allowed() || &job.scope != corpus.scope() || job.request.is_empty() {
            return Err(Error::Forbidden);
        }
        let key = Key::new(&job.scope, &job.source).map_err(|_| Error::Internal)?;
        if key != self.key { return Err(Error::Forbidden); }
        let (dir, bytes, config) = self.binding.load(corpus)?;
        if &config != requested { return Err(Error::Forbidden); }
        let encoder = self.binding.encoder(&dir, &bytes, &config)?;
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
