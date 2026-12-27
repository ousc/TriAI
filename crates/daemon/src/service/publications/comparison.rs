//! A comparison is authorized as an ordered pair, independently of read access
//! to the individual publications. Neither the pair mapping nor archive IDs
//! are supplied by the desktop.
use super::{
    Error, LocalInput, LocalOutput, MAX_CURSORS, PAGE_SIZE, Policy, Service, TTL, Viewer,
    random_token,
};
use crate::compare::native::{Binding, Pages};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::Instant,
};
use triai_core::package::Nat;

const MAX_BYTES: u64 = 1 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    workspace: String,
    pairs: Vec<Pair>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    releases: [String; 2],
    digests: [String; 2],
    snapshots: [String; 2],
    change: String,
}

struct Position {
    pages: Pages,
    internal: String,
    expires: Instant,
    config: [u8; 32],
}

#[derive(Default)]
pub(super) struct Positions(BTreeMap<String, Position>);

fn read_config(service: &Service<Policy>, initial: bool) -> Result<Vec<u8>, Error> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(service.root.join("comparisons.json"))
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound if initial => Error::NoRelease,
            _ => Error::Forbidden,
        })?;
    let meta = file.metadata().map_err(|_| Error::Forbidden)?;
    if !meta.is_file()
        || meta.mode() & 0o7777 != 0o600
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.nlink() != 1
        || meta.len() > MAX_BYTES
    {
        return Err(Error::Forbidden);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Forbidden)?;
    if bytes.len() as u64 != meta.len() {
        return Err(Error::Forbidden);
    }
    Ok(bytes)
}

fn id(value: &str) -> Result<Nat, Error> {
    if value.is_empty()
        || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(Error::Forbidden);
    }
    value.parse().map(Nat).map_err(|_| Error::Forbidden)
}

fn resolve(
    bytes: &[u8],
    policy: &Policy,
    workspace: &str,
    left: &str,
    right: &str,
    initial: bool,
) -> Result<Binding, Error> {
    // Serde struct visitors also accept positional arrays. Require named
    // fields, then decode the original bytes to catch duplicate keys.
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::Forbidden)?;
    if !raw.get("pairs").and_then(|v| v.as_array())
        .is_some_and(|pairs| pairs.iter().all(|p| p.is_object()))
    {
        return Err(Error::Forbidden);
    }
    let file: File = serde_json::from_slice(bytes).map_err(|_| Error::Forbidden)?;
    if file.workspace != workspace || policy.workspace != workspace {
        return Err(Error::Forbidden);
    }
    let mut releases = BTreeSet::new();
    let mut changes = BTreeSet::new();
    let mut found = None;
    for pair in file.pairs {
        let [a, b] = &pair.releases;
        if a == b
            || pair.snapshots[0] == pair.snapshots[1]
            || !releases.insert(pair.releases.clone())
            || !changes.insert((b.clone(), pair.change.clone()))
        {
            return Err(Error::Forbidden);
        }
        for (release, digest) in pair.releases.iter().zip(&pair.digests) {
            if release.trim().is_empty()
                || release.chars().any(char::is_control)
                || digest.len() != 64
                || !digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                || policy.approved.get(release) != Some(digest)
            {
                return Err(Error::Forbidden);
            }
        }
        let snapshots = [id(&pair.snapshots[0])?, id(&pair.snapshots[1])?];
        let change = id(&pair.change)?;
        if a == left && b == right {
            found = Some(Binding {
                releases: pair.releases,
                digests: pair.digests,
                snapshots,
                change,
            });
        }
    }
    found.ok_or(if initial { Error::NoRelease } else { Error::Forbidden })
}

pub(super) fn page(
    service: &Service<Policy>,
    viewer: &Viewer<'_, Policy>,
    positions: &mut Positions,
    input: LocalInput,
    now: Instant,
    calls: &BTreeMap<String, BTreeSet<[String; 3]>>,
) -> Result<(LocalOutput, Instant), Error> {
    let LocalInput::Compare { workspace, release, other_release, cursor } = input else {
        return Err(Error::BadQuery);
    };
    positions.0.retain(|_, pos| pos.expires > now);
    let previous = match &cursor {
        Some(token) => Some(positions.0.remove(token).ok_or(Error::BadCursor)?),
        None if positions.0.len() >= MAX_CURSORS => return Err(Error::Busy),
        None => None,
    };
    (viewer.authorize)()?;
    let initial = previous.is_none();
    let bytes = read_config(service, initial)?;
    let config: [u8; 32] = Sha256::digest(&bytes).into();
    let binding = resolve(&bytes, &service.policy, &workspace, &release, &other_release, initial)?;
    // One authenticated desktop session, two independently pinned revisions.
    let sides = [viewer, viewer];
    let request = |cursor| LocalInput::Compare { workspace, release, other_release, cursor };
    let (mut pages, expires, request) = if let Some(old) = previous {
        if old.config != config {
            return Err(Error::Forbidden);
        }
        (old.pages, old.expires, request(Some(old.internal)))
    } else {
        let expires = now + TTL;
        let input = request(None);
        let pages = Pages::pin_with_calls(sides, &input, &binding, expires, super::super::BUDGET,
            calls.get(&binding.releases[1]))?;
        (pages, expires, input)
    };
    let LocalOutput::Compare { release, other_release, differences, next_cursor } =
        pages.page(sides, &binding, request, PAGE_SIZE)?
    else {
        return Err(Error::Internal);
    };
    if read_config(service, false)? != bytes {
        return Err(Error::Forbidden);
    }
    (viewer.authorize)()?;
    if Instant::now() >= expires {
        return Err(Error::BadCursor);
    }
    let next_cursor = if let Some(internal) = next_cursor {
        let token = random_token()?;
        if positions.0.contains_key(&token) || Some(&token) == cursor.as_ref() {
            return Err(Error::Internal);
        }
        positions.0.insert(token.clone(), Position { pages, internal, expires, config });
        Some(token)
    } else {
        None
    };
    Ok((LocalOutput::Compare { release, other_release, differences, next_cursor }, expires))
}
