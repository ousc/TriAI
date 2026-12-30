//! The launcher grants roots. Neither the receipt nor stdin can add a path.
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::Read,
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Path, PathBuf},
};
use triai_analysis::{git::repository::Registry, workspace::initial::Selected};
use triai_core::workspace::{Mount, Selection as Selector};
use triai_daemon::windows_policy::{InputGuard, Stamp, private_guard, private_stamped};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FileIdInfo, GetDriveTypeW, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, QueryDosDeviceW,
};

type Reply<T> = Result<T, &'static str>;
type Identity = (u64, u128);
const INVALID: &str = "BAD_PROFILE";
const DENIED: &str = "FORBIDDEN";
const MOVED: &str = "STALE";
const LIMIT: u64 = triai_daemon::selection_binding::MAX_PROFILE as u64;

pub struct Selection {
    pub registry: Registry,
    pub root: Selected,
    pub dependencies: Vec<Selected>,
    file: PathBuf,
    stamp: Stamp,
    original: Profile,
    pins: Vec<Vec<Directory>>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Profile {
    schema: String,
    repositories: Vec<Entry>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    name: String,
    device: String,
    inode: String,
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

fn valid_part(part: &str) -> bool {
    if part.is_empty() || part.ends_with([' ', '.']) || part.encode_utf16().count() > 255
        || part.contains(['/', ':', '"', '*', '?', '<', '>', '|'])
    {
        return false;
    }
    let stem = part.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$" | "CLOCK$")
        && !stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|x| matches!(x, "¹" | "²" | "³") || (x.len() == 1 && x.as_bytes()[0].is_ascii_digit()))
}

fn local(text: &str) -> Reply<&str> {
    let dos = text.strip_prefix(r"\\?\").unwrap_or(text);
    if !(4..=4092).contains(&dos.len()) || !dos.as_bytes()[0].is_ascii_uppercase()
        || &dos.as_bytes()[1..3] != br":\" || !printable(text)
        || dos[3..].split('\\').count() > 128 || !dos[3..].split('\\').all(valid_part)
    {
        return Err(INVALID);
    }
    Ok(dos)
}

fn decode(bytes: &[u8]) -> Reply<Profile> {
    if bytes.len() > LIMIT as usize { return Err(INVALID); }
    // Reject duplicate keys before constructing a Value, and positional structs
    // by comparing against the named serialization.
    let p: Profile = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if p.schema != "triai-selection/1" || p.repositories.is_empty()
        || serde_json::from_slice::<serde_json::Value>(bytes).map_err(|_| INVALID)?
            != serde_json::to_value(&p).map_err(|_| INVALID)?
    {
        return Err(INVALID);
    }
    let mut paths = std::collections::BTreeSet::new();
    for row in &p.repositories {
        if row.include_dirs.as_ref().is_some_and(|d| !triai_core::workspace::directories::valid(d)) {
            return Err(INVALID);
        }
        let path = local(&row.path)?;
        let key = path.to_uppercase();
        if path.rsplit('\\').next() != Some(row.name.as_str())
            || !paths.insert(key)
            || !printable(&row.name) || !printable(&row.branch) || row.branch.len() > 255
            || row.branch.split('/').count() > 32 || row.commit.bytes().all(|b| b == b'0')
        {
            return Err(INVALID);
        }
        for selection in [Selector::Branch(row.branch.clone()), Selector::Commit(row.commit.clone())] {
            Mount { repository: "root".into(), selection }.validate().map_err(|_| INVALID)?;
        }
    }
    Ok(p)
}

fn device(drive: u8) -> Reply<String> {
    let name = [u16::from(drive), 58, 0];
    let mut buffer = [0u16; 1024];
    // SAFETY: name is terminated and the buffer size is in UTF-16 units.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    let end = buffer[..n as usize].iter().position(|&v| v == 0).ok_or(DENIED)?;
    let target = String::from_utf16(&buffer[..end]).map_err(|_| DENIED)?;
    let number = target.strip_prefix(r"\Device\HarddiskVolume").ok_or(DENIED)?;
    if number.is_empty() || !number.bytes().all(|v| v.is_ascii_digit()) { return Err(DENIED); }
    // Use the actual local volume throughout traversal, not a mutable drive
    // mapping. The final DOS spelling must still match the grant.
    let physical = format!(r"\\?\GLOBALROOT{target}\");
    let wide: Vec<_> = physical.encode_utf16().chain([0]).collect();
    // SAFETY: wide holds a terminated absolute volume path. 3 is DRIVE_FIXED.
    if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 { return Err(DENIED); }
    Ok(physical)
}

struct Directory {
    _handle: File,
    id: Identity,
}

fn hold(physical: &str, expected: &str) -> Reply<Directory> {
    let file = OpenOptions::new().access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ).open(physical).map_err(|_| DENIED)?;
    let metadata = file.metadata().map_err(|_| DENIED)?;
    let blocked = FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    if !metadata.is_dir() || metadata.file_attributes() & blocked != 0 { return Err(DENIED); }
    let mut info = FILE_ID_INFO::default();
    // SAFETY: file stays open and FileIdInfo matches the output buffer type.
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo,
        (&raw mut info).cast(), size_of::<FILE_ID_INFO>() as u32) } == 0
        || info.FileId.Identifier == [0; 16]
    {
        return Err(DENIED);
    }
    let mut actual = vec![0u16; expected.encode_utf16().count() + 1];
    // SAFETY: the length includes room for the terminator. A longer normalized
    // spelling (including an expanded short name) fails comparison.
    let n = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), actual.as_mut_ptr(),
        actual.len() as u32, 0) } as usize;
    if n >= actual.len() || !expected.encode_utf16().eq(actual[..n].iter().copied()) {
        return Err(DENIED);
    }
    let id = (info.VolumeSerialNumber, u128::from_le_bytes(info.FileId.Identifier));
    Ok(Directory { _handle: file, id })
}

fn pin_roots(rows: &[Entry], allowed: &[PathBuf]) -> Reply<Vec<Vec<Directory>>> {
    if rows.len() != allowed.len() || allowed.is_empty() { return Err(DENIED); }
    for (row, root) in rows.iter().zip(allowed) {
        if root.to_str() != Some(row.path.as_str()) { return Err(DENIED); }
    }
    let mut identities = std::collections::BTreeSet::new();
    let mut pins = Vec::new();
    for (row, root) in rows.iter().zip(allowed) {
        let dos = local(root.to_str().ok_or(INVALID)?)?;
        let drive = dos.as_bytes()[0];
        let target = device(drive)?;
        let mut physical = target.clone();
        let mut expected = format!(r"\\?\{}", &dos[..3]);
        let first = hold(&physical, &expected)?;
        let volume = first.id.0;
        let mut chain = vec![first];
        for part in dos[3..].split('\\') {
            if chain.len() > 1 {
                physical.push('\\');
                expected.push('\\');
            }
            physical.push_str(part);
            expected.push_str(part);
            let dir = hold(&physical, &expected)?;
            if dir.id.0 != volume || chain.iter().any(|d| d.id == dir.id) { return Err(DENIED); }
            chain.push(dir);
        }
        let id = chain.last().ok_or(DENIED)?.id;
        if row.device != id.0.to_string() || row.inode != id.1.to_string()
            || !identities.insert(id) || device(drive)? != target
        {
            return Err(DENIED);
        }
        // Descend into the repository only after confirming the selected root.
        physical.push_str(r"\.git");
        expected.push_str(r"\.git");
        let git = hold(&physical, &expected)?;
        if git.id.0 != volume || chain.iter().any(|d| d.id == git.id) { return Err(DENIED); }
        chain.push(git);
        pins.push(chain);
    }
    Ok(pins)
}

fn verify(registry: &Registry, selected: &Selected) -> Reply<()> {
    let resolve = |selection| registry.resolve(&Mount { repository: selected.repository.clone(), selection })
        .map_err(|_| MOVED);
    let head = resolve(Selector::Branch(selected.branch.clone()))?;
    if head.commit != selected.commit || head != resolve(Selector::Commit(selected.commit.clone()))? {
        return Err(MOVED);
    }
    Ok(())
}

pub fn load(profile: &Path, allowed: &[PathBuf], expected: Option<impl Read>) -> Reply<Selection> {
    let mut bytes = Vec::new();
    expected.ok_or("NO_GRANT")?.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| INVALID)?;
    let wanted = decode(&bytes)?;
    if local(profile.to_str().ok_or(INVALID)?)?.rsplit('\\').next() != Some("profile.json") {
        return Err(INVALID);
    }
    let (bytes, stamp) = private_stamped(profile).map_err(|_| DENIED)?;
    let original = decode(&bytes)?;
    if wanted != original { return Err(MOVED); }
    let rows = &original.repositories;
    let pins = pin_roots(rows, allowed)?;
    let mut registry = Registry::default();
    let mut bind = |index: usize, id: &str| -> Reply<Selected> {
        registry.grant(id, &allowed[index]).map_err(|_| DENIED)?;
        Ok(Selected {
            repository: id.into(),
            branch: rows[index].branch.clone(),
            commit: rows[index].commit.clone(),
        })
    };
    let root = bind(0, "root")?;
    let mut dependencies = Vec::new();
    for index in 1..rows.len() {
        let name = if index == 1 { "dependency".to_owned() } else { format!("dependency{index}") };
        dependencies.push(bind(index, &name)?);
    }
    let selection = Selection { registry, root, dependencies, file: profile.into(), stamp, original, pins };
    selection.recheck(profile, allowed)?;
    Ok(selection)
}

impl Selection {
    pub fn profile(&self) -> Reply<serde_json::Value> {
        serde_json::to_value(&self.original).map_err(|_| INVALID)
    }

    fn compare(&self, bytes: &[u8], stamp: Stamp) -> Reply<()> {
        if self.stamp != stamp || decode(bytes)? != self.original { return Err(MOVED); }
        Ok(())
    }

    pub fn publication_guard(&self) -> Reply<InputGuard> {
        let (bytes, stamp, guard) = private_guard(&self.file).map_err(|_| DENIED)?;
        self.compare(&bytes, stamp)?;
        Ok(guard)
    }

    fn check_roots(&self, allowed: &[PathBuf]) -> Reply<()> {
        let current = pin_roots(&self.original.repositories, allowed)?;
        for (before, after) in self.pins.iter().zip(&current) {
            if !before.iter().map(|d| d.id).eq(after.iter().map(|d| d.id)) { return Err(MOVED); }
        }
        Ok(())
    }

    pub fn recheck(&self, profile: &Path, allowed: &[PathBuf]) -> Reply<()> {
        if profile.as_os_str() != self.file.as_os_str() { return Err(MOVED); }
        let (bytes, stamp) = private_stamped(profile).map_err(|_| DENIED)?;
        self.compare(&bytes, stamp)?;
        self.check_roots(allowed)?;
        verify(&self.registry, &self.root)?;
        for dep in &self.dependencies { verify(&self.registry, dep)?; }
        self.check_roots(allowed)?;
        let (bytes, stamp) = private_stamped(profile).map_err(|_| DENIED)?;
        self.compare(&bytes, stamp)
    }
}
