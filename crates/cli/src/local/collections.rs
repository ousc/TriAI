//! Walk private desktop collection receipts. A pointer is a complete selection,
//! never an arbitrary pathname. A broken link cannot select an older workspace.
use super::{ClientError, Error};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use triai_core::workspace::{Mount, Selection};

type Reply<T> = Result<T, ClientError>;
const DENIED: ClientError = ClientError::Tool(Error::Forbidden);

pub(super) fn resolve(base: PathBuf) -> Reply<PathBuf> {
    let mut data = base.clone();
    let mut current = None;
    let mut seen = BTreeSet::from([base.clone()]);
    while let Some(bytes) = read(&data.join("next"))? {
        let old = match current.take() {
            Some(rows) => rows,
            None => decode(&read(&config(&base)?.join("selection"))?.ok_or(DENIED)?)?,
        };
        let rows = decode(&bytes)?;
        let parent_bound = if !rows.is_empty() && rows.len()==old.len() && rows.iter().zip(&old).all(|(a,b)|
            a.path==b.path && a.name==b.name && a.device==b.device && a.inode==b.inode &&
            a.branch==b.branch && a.commit==b.commit) {
            true
        } else if rows.len()>old.len() && rows.starts_with(&old) {
            false
        } else if !rows.is_empty() && old.len()==rows.len()+1 {
            let at=old.iter().zip(&rows).position(|(a,b)|a!=b).unwrap_or(rows.len());
            if old[at+1..]!=rows[at..] {return Err(DENIED)}
            true
        } else {return Err(DENIED)};
        // Keep this derivation identical to desktop setup/extension.rs.
        // A rebuilt or removed set may recur, but never reuse its old directory.
        let parent = if data==base {"root"} else {
            data.file_name().and_then(|s|s.to_str()).ok_or(DENIED)?
        };
        let mut hash=Sha256::new();
        let prefix=if parent_bound || parent.starts_with('d') {
            hash.update(parent.as_bytes());
            hash.update([0u8]);
            'd'
        } else {'c'};
        hash.update(&bytes);
        let digest=format!("{:x}",hash.finalize());
        let child=base.join(format!("{prefix}{}",&digest[..8]));
        if !seen.insert(child.clone()){return Err(DENIED)}
        if read(&child.join("selection"))?.as_deref() != Some(bytes.as_slice()) {
            return Err(DENIED);
        }
        data = child;
        current = Some(rows);
    }
    Ok(data)
}

fn config(base: &Path) -> Reply<PathBuf> {
    #[cfg(not(target_os = "linux"))]
    return Ok(base.to_owned());
    #[cfg(target_os = "linux")]
    {
        use std::env::var_os;
        let _ = base;
        let dir = var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|v| v.is_absolute())
            .or_else(|| var_os("HOME").map(|v| PathBuf::from(v).join(".config")))
            .filter(|v| v.is_absolute()).ok_or(DENIED)?;
        Ok(dir.join("com.ousc.triai"))
    }
}

#[cfg(unix)]
fn read(dir: &Path) -> Reply<Option<Vec<u8>>> {
    use rustix::{
        fs::{AtFlags, FileType, Mode, OFlags, open, openat, statat},
        io::Errno,
        process::geteuid,
    };
    use std::{fs::File, io::Read, os::unix::fs::MetadataExt};
    use triai_daemon::selection_binding::MAX_PROFILE;
    let relative = dir.to_str().and_then(|s| s.strip_prefix('/')).ok_or(DENIED)?;
    if relative.len() >= 4096 || relative.split('/').count() > 128 {
        return Err(DENIED);
    }
    let uid = geteuid().as_raw();
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC | OFlags::RDONLY;
    let directory = flags | OFlags::DIRECTORY;
    let mut parent = File::from(open("/", directory, Mode::empty()).map_err(|_| DENIED)?);
    for part in relative.split('/') {
        if matches!(part, "" | "." | "..") { return Err(DENIED); }
        parent = match openat(&parent, part, directory, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(Errno::NOENT) => return Ok(None),
            Err(_) => return Err(DENIED),
        };
        let m = parent.metadata().map_err(|_| DENIED)?;
        if (m.uid() != uid && m.uid() != 0)
            || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
        { return Err(DENIED); }
    }
    let m = parent.metadata().map_err(|_| DENIED)?;
    if m.uid() != uid || m.mode() & 0o7777 != 0o700 { return Err(DENIED); }
    let stat = || statat(&parent, "profile.json", AtFlags::SYMLINK_NOFOLLOW);
    let before = match stat() {
        Ok(m) if FileType::from_raw_mode(m.st_mode) == FileType::RegularFile => m,
        Err(Errno::NOENT) => return Ok(None),
        _ => return Err(DENIED),
    };
    let file = File::from(openat(&parent, "profile.json", flags, Mode::empty()).map_err(|_| DENIED)?);
    let check = || {
        let m = file.metadata().map_err(|_| DENIED)?;
        if m.uid() != uid || m.mode() & 0o7777 != 0o600 || m.nlink() != 1
            || m.len() > MAX_PROFILE as u64 || m.dev() != before.st_dev as u64
            || m.ino() != before.st_ino as u64
        { return Err(DENIED); }
        Ok((m.len(), m.ctime(), m.ctime_nsec()))
    };
    let stamp = check()?;
    let mut bytes = Vec::new();
    (&file).take(stamp.0 + 1).read_to_end(&mut bytes).map_err(|_| DENIED)?;
    let after = stat().map_err(|_| DENIED)?;
    if check()? != stamp || bytes.len() as u64 != stamp.0
        || before.st_dev != after.st_dev || before.st_ino != after.st_ino
    { return Err(DENIED); }
    Ok(Some(bytes))
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn read(dir: &Path) -> Reply<Option<Vec<u8>>> {
    use std::fs::symlink_metadata;
    use std::io::ErrorKind;
    use triai_daemon::windows_policy::{pin_directory, pin_parent, private_stamped};
    let _root = pin_directory(dir.parent().ok_or(DENIED)?).map_err(|_| DENIED)?;
    let missing = |p: &Path| match symlink_metadata(p) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(_) => Err(DENIED),
    };
    if missing(dir)? { return Ok(None); }
    let _leaf = pin_parent(dir).map_err(|_| DENIED)?;
    let path = dir.join("profile.json");
    if missing(&path)? { return Ok(None); }
    private_stamped(&path).map(|(bytes, _)| Some(bytes)).map_err(|_| DENIED)
}

#[cfg(all(windows, not(target_arch = "x86_64")))]
fn read(_: &Path) -> Reply<Option<Vec<u8>>> { Err(DENIED) }

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: String,
    repositories: Vec<Entry>,
}

#[derive(Deserialize, Serialize, PartialEq)]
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

#[cfg(windows)]
type FileNumber = u128;
#[cfg(not(windows))]
type FileNumber = u64;

#[cfg(not(windows))]
fn path_key(path: &str, name: &str) -> Reply<String> {
    let relative = path.strip_prefix('/').ok_or(DENIED)?;
    if relative.split('/').any(|part| matches!(part, "" | "." | "..") || part.len() > 255)
        || relative.rsplit('/').next() != Some(name)
    { return Err(DENIED); }
    Ok(path.to_owned())
}

#[cfg(windows)]
fn path_key(path: &str, name: &str) -> Reply<String> {
    let raw = path.strip_prefix(r"\\?\").unwrap_or(path);
    let b = raw.as_bytes();
    if raw.len() < 4 || raw.len() > 4092 || !b[0].is_ascii_alphabetic()
        || &b[1..3] != b":\\" || raw.rsplit('\\').next() != Some(name)
        || raw[3..].split('\\').count() > 128
    { return Err(DENIED); }
    #[cfg(target_arch = "x86_64")]
    if !raw[3..].split('\\').all(triai_daemon::windows_policy::valid) { return Err(DENIED); }
    Ok(raw.to_uppercase())
}

fn printable(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
}

fn number<T: std::str::FromStr + ToString>(raw: &str) -> Reply<T> {
    let n = raw.parse::<T>().map_err(|_| DENIED)?;
    if n.to_string() != raw { return Err(DENIED); }
    Ok(n)
}

fn decode(bytes: &[u8]) -> Reply<Vec<Entry>> {
    if bytes.len() > triai_daemon::selection_binding::MAX_PROFILE { return Err(DENIED); }
    // Deserialize the original bytes first so duplicate fields cannot
    // collapse into a valid object through serde_json::Value.
    let record: Record = serde_json::from_slice(bytes).map_err(|_| DENIED)?;
    if record.schema != "triai-selection/1" || record.repositories.is_empty() {
        return Err(DENIED);
    }
    let mut paths = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for entry in &record.repositories {
        if entry.include_dirs.as_ref().is_some_and(|d| !triai_core::workspace::directories::valid(d)) { return Err(DENIED); }
        let id: (u64, FileNumber) = (number(&entry.device)?, number(&entry.inode)?);
        if id.1 == 0 || !identities.insert(id) || !paths.insert(path_key(&entry.path, &entry.name)?)
            || entry.path.len() > 4096 || !printable(&entry.path)
            || !printable(&entry.name) || entry.name.contains(['\\', ':'])
            || !printable(&entry.branch) || entry.branch.len() > 255
            || entry.branch.split('/').count() > 32
            || entry.commit.bytes().all(|b| b == b'0')
        {
            return Err(DENIED);
        }
        for selection in [Selection::Branch(entry.branch.clone()), Selection::Commit(entry.commit.clone())] {
            Mount { repository: "picker".into(), selection }.validate().map_err(|_| DENIED)?;
        }
    }
    // serde also accepts positional structs; only named JSON objects
    // belong to this file format. Whitespace and key order may vary.
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| DENIED)?;
    if value != serde_json::to_value(&record).map_err(|_| DENIED)? { return Err(DENIED); }
    Ok(record.repositories)
}
