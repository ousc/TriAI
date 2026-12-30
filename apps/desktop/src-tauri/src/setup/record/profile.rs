use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use triai_core::workspace::{Mount, Selection};

pub(super) const NAME: &str = "profile.json";
pub(super) const LIMIT: u64 = triai_daemon::selection_binding::MAX_PROFILE as u64;
pub(super) const INVALID: &str = "BAD_REPOSITORY";
pub(super) const IO: &str = "UNAVAILABLE";

#[cfg(windows)]
type FileNumber = u128;
#[cfg(not(windows))]
type FileNumber = u64;

#[cfg(not(windows))]
fn path_key(path: &str, name: &str) -> Reply<String> {
    let relative = path.strip_prefix('/').ok_or(INVALID)?;
    if relative.split('/').any(|part| matches!(part, "" | "." | "..") || part.len() > 255)
        || relative.rsplit('/').next() != Some(name)
    { return Err(INVALID); }
    Ok(path.to_owned())
}

#[cfg(windows)]
fn path_key(path: &str, name: &str) -> Reply<String> {
    let spelling = super::storage::local_path(path)?;
    if spelling.rsplit('\\').next() != Some(name) { return Err(INVALID); }
    Ok(spelling.to_uppercase())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: String,
    repositories: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    device: String,
    inode: String,
    name: String,
    branch: String,
    commit: String,
    #[serde(default, rename="includeDirs", skip_serializing_if="Option::is_none")]
    include_dirs: Option<Vec<String>>,
}

fn printable(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
}

fn number<T: std::str::FromStr + ToString>(raw: &str) -> Reply<T> {
    let n = raw.parse::<T>().map_err(|_| INVALID)?;
    if n.to_string() != raw { return Err(INVALID); }
    Ok(n)
}

pub(super) fn decode(bytes: &[u8]) -> Reply<Value> {
    if bytes.len() > LIMIT as usize { return Err(INVALID); }
    // Deserialize the original bytes first so duplicate fields cannot
    // collapse into a valid object through serde_json::Value.
    let record: Record = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if record.schema != "triai-selection/1" || record.repositories.is_empty() {
        return Err(INVALID);
    }
    let mut paths = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for entry in &record.repositories {
        if entry.include_dirs.as_ref().is_some_and(|d| !triai_core::workspace::directories::valid(d)) {
            return Err(INVALID);
        }
        let id: (u64, FileNumber) = (number(&entry.device)?, number(&entry.inode)?);
        if id.1 == 0 || !identities.insert(id) || !paths.insert(path_key(&entry.path, &entry.name)?)
            || entry.path.len() > 4096 || !printable(&entry.path)
            || !printable(&entry.name) || entry.name.contains(['\\', ':'])
            || !printable(&entry.branch) || entry.branch.len() > 255
            || entry.branch.split('/').count() > 32
            || entry.commit.bytes().all(|b| b == b'0')
        {
            return Err(INVALID);
        }
        for selection in [Selection::Branch(entry.branch.clone()), Selection::Commit(entry.commit.clone())] {
            Mount { repository: "picker".into(), selection }.validate().map_err(|_| INVALID)?;
        }
    }
    // serde also accepts positional structs; only named JSON objects
    // belong to this file format. Whitespace and key order may vary.
    let value: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if value != serde_json::to_value(record).map_err(|_| INVALID)? { return Err(INVALID); }
    Ok(value)
}
