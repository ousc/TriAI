//! A private, immutable allowlist for this window. Each reader owns its own
//! catalog grant, snapshot and one-use cursors. No source rights are inferred.
use super::{Arc, BTreeMap, DirectoryReader, Error, Policy, Publication, Request, Service, bind, validate};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, VecDeque},
    fs::{Metadata, OpenOptions},
    io::{ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::Mutex,
};

const MAX_BYTES: u64 = 1024 * 1024;
const MAX_READERS: usize = 2;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    workspace: String,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    repository: String,
    release: String,
    digest: String,
    commit: String,
    publication: Publication,
}

fn name(s: &str) -> bool {
    s.len() <= 4096 && !s.trim().is_empty() && !s.chars().any(char::is_control)
}

fn hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Config {
    fn select(self, policy: &Policy, repository: &str) -> Result<BTreeMap<String, Entry>, Error> {
        if self.workspace != policy.workspace || !(1..=32).contains(&self.entries.len()) {
            return Err(Error::Forbidden);
        }
        let mut seen = BTreeSet::new();
        let mut entries = BTreeMap::new();
        for entry in self.entries {
            if !name(&entry.repository)
                || !name(&entry.release)
                || !seen.insert((entry.repository.clone(), entry.release.clone()))
                || entry.digest.len() != 64
                || !hex(&entry.digest)
                || policy.approved.get(&entry.release) != Some(&entry.digest)
                || !matches!(entry.commit.len(), 40 | 64)
                || !hex(&entry.commit)
                || entry.publication.release != entry.release
                || entry.publication.target.generation == 0
                || entry.publication.target.fingerprint.is_empty()
                || entry.publication.review_manifest.trim().is_empty()
                || entry.publication.runs.iter().any(|run| run.trim().is_empty())
            {
                return Err(Error::Forbidden);
            }
            if entry.repository == repository {
                entries.insert(entry.release.clone(), entry);
            }
        }
        Ok(entries)
    }
}

#[derive(PartialEq, Eq)]
struct Permit {
    stamp: (u64, u64, i64, i64),
    digest: [u8; 32],
}

fn stamp(meta: &Metadata) -> (u64, u64, i64, i64) {
    (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
}

impl Permit {
    fn read(root: &Path) -> Result<Option<(Self, Vec<u8>)>, Error> {
        let path = root.join("directories.json");
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Error::Forbidden),
        };
        let meta = file.metadata().map_err(|_| Error::Forbidden)?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.mode() & 0o7777 != 0o600
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.len() > MAX_BYTES
        {
            return Err(Error::Forbidden);
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| Error::Forbidden)?;
        let current = path.symlink_metadata().map_err(|_| Error::Forbidden)?;
        if bytes.len() as u64 != meta.len() || stamp(&current) != stamp(&meta) {
            return Err(Error::Forbidden);
        }
        let permit = Self { stamp: stamp(&meta), digest: Sha256::digest(&bytes).into() };
        Ok(Some((permit, bytes)))
    }

    fn check(&self, service: &Service<Policy>) -> Result<(), Error> {
        if Policy::read(&service.root, &service.policy.workspace)? != service.policy
            || Self::read(&service.root)?.is_none_or(|(permit, _)| permit != *self)
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
}

type Cache = VecDeque<(String, DirectoryReader)>;

struct Window {
    service: Arc<Service<Policy>>,
    repository: String,
    permit: Permit,
    entries: BTreeMap<String, Entry>,
}

impl Window {
    fn dispatch(&self, cache: &mut Cache, req: &Request) -> super::Reply {
        let release = req.args["release"].as_str().filter(|s| name(s)).ok_or(Error::BadQuery)?;
        let query = validate(req, &self.service.policy.workspace, &self.repository, release)?;
        let entry = self.entries.get(release).ok_or(Error::NoRelease)?;
        if let Some(index) = cache.iter().position(|(key, _)| key == release) {
            let reader = cache.remove(index).ok_or(Error::Internal)?;
            cache.push_front(reader);
        } else {
            // An evicted cursor can never belong to a newly opened snapshot.
            if query.cursor.is_some() {
                return Err(Error::BadCursor);
            }
            if cache.len() >= MAX_READERS {
                cache.pop_back();
            }
            let reader = bind(
                self.service.clone(),
                &self.repository,
                release,
                entry.publication.clone(),
                &entry.commit,
            )?;
            self.permit.check(&self.service)?;
            cache.push_front((release.into(), reader));
        }
        let (_, reader) = cache.front().ok_or(Error::Internal)?;
        reader(req)
    }
}

pub(super) fn open(
    service: Arc<Service<Policy>>,
    repository: &str,
) -> Result<Option<DirectoryReader>, Error> {
    let Some((permit, bytes)) = Permit::read(&service.root)? else {
        return Ok(None);
    };
    let config: Config = serde_json::from_slice(&bytes).map_err(|_| Error::Forbidden)?;
    let entries = config.select(&service.policy, repository)?;
    if entries.is_empty() {
        return Ok(None);
    }
    permit.check(&service)?;
    let window = Window { service, repository: repository.into(), permit, entries };
    let state = Mutex::new(Some(Cache::new()));
    Ok(Some(Arc::new(move |req: &Request| {
        // Serialize opens and evictions as well as reads. A revoked window
        // cannot recover its cursors even if the file is later restored.
        let mut locked = state.try_lock().map_err(|_| Error::Busy)?;
        let cache = locked.as_mut().ok_or(Error::Forbidden)?;
        let reply = window.permit.check(&window.service).and_then(|_| window.dispatch(cache, req));
        if matches!(reply, Err(Error::Forbidden)) || window.permit.check(&window.service).is_err() {
            *locked = None;
            return Err(Error::Forbidden);
        }
        reply
    })))
}
