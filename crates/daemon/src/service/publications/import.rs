//! Host-only input to the persistent proposal queue. No caller-selected
//! files, reviewer identity, decision ticket or management permission.
use crate::{
    protocol::{Error, Permission, Scope},
    review::{Actor, persistent::{Session, Submission}},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, Metadata, OpenOptions},
    io::{ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use triai_core::plan::Plan;

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ITEMS: usize = 100;
const MAX_OBJECT: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    workspace: String,
    release: String,
    revision: String,
    submissions: Vec<Submission>,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn text(s: &str) -> bool {
    s.len() <= 4096 && !s.trim().is_empty() && !s.chars().any(char::is_control)
}

fn validate(
    raw: &[u8], workspace: &str, release: &str, revision: &str, digest: &str,
) -> Result<BTreeMap<String, Submission>, Error> {
    if hash(raw) != digest { return Err(Error::ReplayMismatch); }
    let input: Manifest = serde_json::from_slice(raw).map_err(|_| Error::BadSource)?;
    if input.workspace != workspace || input.release != release { return Err(Error::Forbidden); }
    if input.revision != revision { return Err(Error::StaleParent); }
    if ![workspace, release, revision].into_iter().all(text)
        || !(1..=MAX_ITEMS).contains(&input.submissions.len())
    {
        return Err(Error::BadSource);
    }

    // Reject inconsistent duplicates and bad objects before consuming the
    // one-time initialization guard or dispatching any individual proposal.
    let mut unique = BTreeMap::new();
    for submission in input.submissions {
        let p = &submission.proposal;
        if p.revision != revision { return Err(Error::StaleParent); }
        if ![&p.task, &p.fragment, &p.item, &p.claim].into_iter().all(|s| text(s))
            || !(1..=MAX_OBJECT).contains(&submission.input.len())
            || !(1..=MAX_OBJECT).contains(&submission.response.len())
            || p.input_object != hash(&submission.input)
            || p.response_object != hash(&submission.response)
        {
            return Err(Error::BadSource);
        }
        if let Some(existing) = unique.get(&p.item) {
            if existing != &submission { return Err(Error::BadSource); }
        } else {
            unique.insert(p.item.clone(), submission);
        }
    }
    Ok(unique)
}

fn private(meta: &Metadata, mode: u32) -> bool {
    meta.uid() == rustix::process::geteuid().as_raw() && meta.mode() & 0o7777 == mode
}

fn directory(path: &Path) -> Result<(u64, u64), Error> {
    let meta = fs::symlink_metadata(path).map_err(|_| Error::Forbidden)?;
    if !meta.is_dir() || !private(&meta, 0o700) || !path.is_absolute()
        || path.canonicalize().map_err(|_| Error::Forbidden)? != path
    {
        return Err(Error::Forbidden);
    }
    Ok((meta.dev(), meta.ino()))
}

fn stamp(meta: &Metadata) -> Result<(u64, u64, u64, i64, i64), Error> {
    if !private(meta, 0o600) || !meta.is_file() || meta.nlink() != 1 {
        return Err(Error::Forbidden);
    }
    if !(1..=MAX_BYTES).contains(&meta.len()) { return Err(Error::BadSource); }
    Ok((meta.dev(), meta.ino(), meta.len(), meta.ctime(), meta.ctime_nsec()))
}

fn empty(dir: &Path) -> Result<bool, Error> {
    Ok(fs::read_dir(dir).map_err(|_| Error::Forbidden)?
        .next().transpose().map_err(|_| Error::Forbidden)?.is_none())
}

// Use the persistent queue's identity. Neither a new manifest digest nor a
// different input revision can select a fresh head for an existing release.
pub(super) fn paths(
    root: &Path, workspace: &str, release: &str,
) -> Result<(PathBuf, PathBuf), Error> {
    directory(root)?;
    let key = hash(&serde_json::to_vec(&(workspace, release)).map_err(|_| Error::Internal)?);
    let objects = root.join("review-objects");
    let heads = root.join("review-heads");
    if directory(&objects)? == directory(&heads)? { return Err(Error::Forbidden); }
    let objects = objects.join(&key);
    let heads = heads.join(&key);
    if directory(&objects)? == directory(&heads)? { return Err(Error::Forbidden); }
    Ok((objects, heads))
}

pub(super) fn proposals(
    root: &Path, workspace: &str, release: &str, revision: &str, digest: &str, plan: &Plan,
    authorize: &dyn Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    authorize()?;
    let (objects, heads) = paths(root, workspace, release)?;
    let key = heads.file_name().and_then(|v| v.to_str()).ok_or(Error::Internal)?;
    let marker = root.join(format!(".review-initialized-{key}"));
    let path = root.join("proposals.json");
    let directories = || Ok::<_, Error>((directory(root)?, directory(&objects)?, directory(&heads)?));
    let pinned = directories()?;
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path).map_err(|_| Error::Forbidden)?;
    let original = stamp(&file.metadata().map_err(|_| Error::Forbidden)?)?;
    let check = || {
        if directories()? != pinned
            || stamp(&fs::symlink_metadata(&path).map_err(|_| Error::Forbidden)?)? != original
        {
            return Err(Error::Forbidden);
        }
        authorize()
    };
    let mut bytes = Vec::new();
    (&file).take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| Error::BadSource)?;
    if bytes.len() as u64 != original.2 { return Err(Error::ReplayMismatch); }
    let submissions = validate(&bytes, workspace, release, revision, digest)?;
    check()?;

    // The guard carries no queue data. Persist it before genesis so an
    // interrupted initialization or loss of both directories fails closed.
    // Never initialize as a fallback from Session::open or a corrupt head.
    if empty(&objects)? && empty(&heads)? {
        check()?;
        let guard = OpenOptions::new().write(true).create_new(true).mode(0o600)
            .custom_flags(libc::O_NOFOLLOW).open(marker)
            .map_err(|e| if e.kind() == ErrorKind::AlreadyExists {
                Error::ReplayMismatch
            } else { Error::Forbidden })?;
        guard.sync_all().and_then(|_| File::open(root)?.sync_all()).map_err(|_| Error::Internal)?;
        if !empty(&objects)? || !empty(&heads)? { return Err(Error::StaleParent); }
        Session::initialize_checked(&objects, &heads, workspace, release, revision, &check)?;
    }

    let session = Session::open(&objects, &heads, workspace, release, revision, Actor::Agent, plan)?;
    let rights = BTreeSet::from([Permission::Propose]);
    let scope = Scope { workspace, permissions: &rights };
    session.import_manifest(&scope, submissions.into_values(), &check)
}
