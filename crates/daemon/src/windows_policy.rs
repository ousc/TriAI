//! Bounded reads of private service inputs. Resolve the local device once,
//! then open individual names relative to live handles, never via a repo.
use crate::protocol::Error::{self, Forbidden};
use std::{
    fs::File,
    io::Read,
    os::windows::io::{AsRawHandle, FromRawHandle},
    path::Path,
    ptr::null_mut,
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_NON_DIRECTORY_FILE, FILE_OPEN_NO_RECALL,
            FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, NtOpenFile,
        },
    },
    Win32::{
        Foundation::{OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, STATUS_OBJECT_NAME_NOT_FOUND, UNICODE_STRING},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_ID_INFO, FILE_LIST_DIRECTORY,
            FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_STANDARD_INFO,
            FileBasicInfo, FileIdInfo, FileStandardInfo, GetDriveTypeW,
            GetFileInformationByHandleEx, QueryDosDeviceW, READ_CONTROL, SYNCHRONIZE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

pub mod security;
mod model;
pub use model::{pin_model, pin_vector_cache, prepare_vector_cache};
type Result<T> = std::result::Result<T, Error>;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    volume: u64,
    id: [u8; 16],
    length: u64,
    changed: i64,
    written: i64,
}

fn stamp(file: &File, directory: bool) -> Result<Stamp> {
    macro_rules! info {
        ($class:expr, $ty:ty) => {{
            let mut value = <$ty>::default();
            // SAFETY: each information class below matches its output type.
            if unsafe {
                GetFileInformationByHandleEx(file.as_raw_handle(), $class,
                    (&raw mut value).cast(), size_of::<$ty>() as u32)
            } == 0 {
                return Err(Forbidden);
            }
            value
        }};
    }
    let basic = info!(FileBasicInfo, FILE_BASIC_INFO);
    let standard = info!(FileStandardInfo, FILE_STANDARD_INFO);
    let identity = info!(FileIdInfo, FILE_ID_INFO);
    let blocked = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    if basic.FileAttributes & blocked != 0
        || (basic.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (standard.Directory as u8 != 0) != directory
        || standard.DeletePending as u8 != 0 || (!directory && standard.NumberOfLinks != 1)
        || identity.FileId.Identifier == [0; 16]
    {
        return Err(Forbidden);
    }
    Ok(Stamp {
        volume: identity.VolumeSerialNumber,
        id: identity.FileId.Identifier,
        length: standard.EndOfFile.try_into().map_err(|_| Forbidden)?,
        changed: basic.ChangeTime,
        written: basic.LastWriteTime,
    })
}

fn device(drive: u8) -> Result<String> {
    let name = [u16::from(drive), 58, 0];
    let mut buffer = [0u16; 1024];
    // SAFETY: name is terminated and buffer holds the indicated number of units.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    let end = buffer[..n as usize].iter().position(|&v| v == 0).ok_or(Forbidden)?;
    let target = String::from_utf16(&buffer[..end]).map_err(|_| Forbidden)?;
    let number = target.strip_prefix(r"\Device\HarddiskVolume").ok_or(Forbidden)?;
    if number.is_empty() || !number.bytes().all(|v| v.is_ascii_digit()) {
        return Err(Forbidden);
    }
    // Use the resolved device even for the type query. A substituted DOS
    // drive must not redirect an in-progress open to a remote filesystem.
    let local: Vec<_> = format!(r"\\?\GLOBALROOT{target}\").encode_utf16().chain([0]).collect();
    // SAFETY: local is a NUL-terminated volume root. DRIVE_FIXED is 3.
    if unsafe { GetDriveTypeW(local.as_ptr()) } != 3 {
        return Err(Forbidden);
    }
    Ok(format!(r"{target}\"))
}

pub fn valid(part: &str) -> bool {
    if part.is_empty() || part.ends_with([' ', '.']) || part.encode_utf16().count() > 255
        || part.chars().any(|v| v.is_control() || r#"/\:"*?<>|"#.contains(v))
    {
        return false;
    }
    let stem = part.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$" | "CLOCK$")
        && !stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|x| matches!(x, "¹" | "²" | "³") || (x.len() == 1 && x.as_bytes()[0].is_ascii_digit()))
}

fn open(parent: Option<&File>, name: &str, directory: bool, private: bool) -> Result<File> {
    existing(parent, name, directory, private)?.ok_or(Forbidden)
}

fn existing(parent: Option<&File>, name: &str, directory: bool, private: bool) -> Result<Option<File>> {
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    let length = (wide.len() * 2).try_into().map_err(|_| Forbidden)?;
    let mut counted = UNICODE_STRING { Length: length, MaximumLength: length, Buffer: wide.as_mut_ptr() };
    let object = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.map_or(null_mut(), |dir| dir.as_raw_handle()),
        ObjectName: &raw mut counted,
        Attributes: OBJ_DONT_REPARSE | OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut access = SYNCHRONIZE | FILE_READ_ATTRIBUTES
        | if directory { FILE_LIST_DIRECTORY } else { FILE_READ_DATA };
    if private { access |= READ_CONTROL; }
    // FILE_DIRECTORY_FILE rejects the no-recall/reparse flags on Windows.
    // Keep both protections and verify directory type on the pinned handle
    // via FileBasicInfo and FileStandardInfo before traversing any child.
    let options = FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_NO_RECALL | FILE_OPEN_REPARSE_POINT
        | if directory { 0 } else { FILE_NON_DIRECTORY_FILE };
    let mut raw = null_mut();
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: the parent handle and buffers live through this synchronous
    // call. Only the verified NT device root has no parent.
    let status = unsafe { NtOpenFile(&mut raw, access, &object, &mut io, FILE_SHARE_READ, options) };
    // Access denied, sharing violations and blocked reparses cannot establish
    // absence. Only a missing final name in a pinned directory qualifies.
    if status == STATUS_OBJECT_NAME_NOT_FOUND && parent.is_some() {
        return Ok(None);
    }
    if status != 0 || raw.is_null() {
        return Err(Forbidden);
    }
    // SAFETY: NtOpenFile transferred the new handle.
    Ok(Some(unsafe { File::from_raw_handle(raw) }))
}

fn local_path(path: &Path) -> Result<(u8, Vec<&str>)> {
    let text = path.to_str().ok_or(Forbidden)?;
    let dos = text.strip_prefix(r"\\?\").unwrap_or(text);
    if !(4..=32_760).contains(&dos.len()) || &dos.as_bytes()[1..3] != br":\"
        || !dos.as_bytes()[0].is_ascii_alphabetic()
    {
        return Err(Forbidden);
    }
    let drive = dos.as_bytes()[0].to_ascii_uppercase();
    let parts: Vec<_> = dos[3..].split('\\').take(258).collect();
    if !(1..=257).contains(&parts.len()) || !parts.iter().all(|s| valid(s)) {
        return Err(Forbidden);
    }
    Ok((drive, parts))
}

fn pin_chain(target: &str, directories: &[&str]) -> Result<(u64, Vec<File>)> {
    if !(1..=256).contains(&directories.len()) { return Err(Forbidden); }
    let root = open(None, target, true, false)?;
    let volume = stamp(&root, true)?.volume;
    let mut pins = vec![root];
    for (i, part) in directories.iter().enumerate() {
        let dir = open(pins.last(), part, true, i + 1 == directories.len())?;
        if stamp(&dir, true)?.volume != volume { return Err(Forbidden); }
        pins.push(dir);
    }
    Ok((volume, pins))
}

// An NT relative open can accept a short alias or different casing.
// Compare the name of the open file, without traversing the input again.
fn exact(file: &File, drive: u8, parts: &[&str]) -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let expected = format!(r"\\?\{}:\{}", char::from(drive), parts.join("\\"));
    let mut buf = vec![0u16; expected.encode_utf16().count() + 1];
    // SAFETY: live handle, buffer length is in WCHARs. Flags 0 request
    // a normalized DOS spelling of the opened object.
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    if len + 1 != buf.len() || !buf[..len].iter().copied().eq(expected.encode_utf16()) {
        return Err(Forbidden);
    }
    Ok(())
}

/// Hold a local directory and its ancestors against removal and redirection.
pub fn pin_directory(path: &Path) -> Result<Vec<File>> {
    let (drive, parts) = local_path(path)?;
    let target = device(drive)?;
    let (_, pins) = pin_chain(&target, &parts)?;
    exact(pins.last().ok_or(Forbidden)?, drive, &parts)?;
    if device(drive)? != target { return Err(Forbidden); }
    Ok(pins)
}

pub fn pin_parent(path: &Path) -> Result<Vec<File>> {
    let pins = pin_directory(path)?;
    security::Private::new()?.check(pins.last().ok_or(Forbidden)?)?;
    Ok(pins)
}

/// Pin an installed grammar input without requiring a per-user DACL.
/// Content authentication remains the grammar loader's responsibility.
pub fn pin_resource(path: &Path) -> Result<Vec<File>> {
    let (drive, parts) = local_path(path)?;
    let (name, directories) = parts.split_last().ok_or(Forbidden)?;
    let target = device(drive)?;
    let (volume, mut pins) = pin_chain(&target, directories)?;
    let file = open(pins.last(), name, false, false)?;
    exact(&file, drive, &parts)?;
    if stamp(&file, false)?.volume != volume || device(drive)? != target {
        return Err(Forbidden);
    }
    pins.push(file);
    Ok(pins)
}

/// Require a protected, owner-only DACL on the containing directory and file.
/// Keep every ancestor open without delete/write sharing until the final check.
pub fn private_stamped(path: &Path) -> Result<(Vec<u8>, Stamp)> {
    private_guard(path).map(|(bytes, stamp, _)| (bytes, stamp))
}

/// Prevent selection replacement or deletion until the publisher commits.
#[must_use]
pub struct InputGuard {
    _file: File,
    _chain: Vec<File>,
}

pub fn private_guard(path: &Path) -> Result<(Vec<u8>, Stamp, InputGuard)> {
    let (drive, parts) = local_path(path)?;
    let (name, directories) = parts.split_last().ok_or(Forbidden)?;
    let target = device(drive)?;
    let (volume, pins) = pin_chain(&target, directories)?;
    let parent = pins.last().ok_or(Forbidden)?;
    let acl = security::Private::new()?;
    acl.check(parent)?;
    let file = open(Some(parent), name, false, true)?;
    exact(&file, drive, &parts)?;
    let before = stamp(&file, false)?;
    if before.volume != volume || before.length > MAX_BYTES { return Err(Forbidden); }
    acl.check(&file)?;
    let mut bytes = Vec::with_capacity(before.length as usize);
    (&file).take(before.length + 1).read_to_end(&mut bytes).map_err(|_| Forbidden)?;
    acl.check(parent)?;
    acl.check(&file)?;
    if bytes.len() as u64 != before.length || stamp(&file, false)? != before
        || device(drive)? != target
    {
        return Err(Forbidden);
    }
    // A pathname lookup must still select the very same object.
    let reopened = open(Some(parent), name, false, true)?;
    if stamp(&reopened, false)? != before { return Err(Forbidden); }
    for dir in &pins {
        if stamp(dir, true)?.volume != volume { return Err(Forbidden); }
    }
    Ok((bytes, before, InputGuard { _file: file, _chain: pins }))
}

/// Keep alive through the last read-only database and archive access.
/// This guard confers no permission to create a store, replay a checkpoint
/// into the database, publish, or read individual objects without validation.
#[must_use]
pub struct RootGuard {
    _directories: Vec<File>,
    _files: Vec<File>,
}

/// Inspect an existing private service root. NtOpenFile cannot create missing
/// entries. The caller must configure the database itself as read-only.
pub fn verify_root(root: &Path) -> Result<RootGuard> {
    let (drive, parts) = local_path(root)?;
    let target = device(drive)?;
    let (volume, mut directories) = pin_chain(&target, &parts)?;
    let parent = directories.last().ok_or(Forbidden)?;
    let acl = security::Private::new()?;
    acl.check(parent)?;
    let objects = open(Some(parent), "objects", true, true)?;
    if stamp(&objects, true)?.volume != volume { return Err(Forbidden); }
    acl.check(&objects)?;

    // lbug 0.24.1 StorageUtils appends these suffixes to the full
    // database name. Its read-only WAL replayer refuses frozen checkpoints.
    for name in ["catalog.lbug.wal.checkpoint", "catalog.lbug.shadow"] {
        if existing(Some(parent), name, false, true)?.is_some() { return Err(Forbidden); }
    }
    let mut files = Vec::new();
    for name in [
        "catalog.lbug",
        "catalog.lbug.wal",
        "catalog.lbug.checkpoint.intent.lock",
        "catalog.lbug.checkpoint.apply.lock",
        "catalog.lbug.pinned.tmp",
    ] {
        let Some(file) = existing(Some(parent), name, false, true)? else {
            if name == "catalog.lbug" { return Err(Forbidden); }
            continue;
        };
        let before = stamp(&file, false)?;
        if before.volume != volume || (name == "catalog.lbug" && before.length == 0) {
            return Err(Forbidden);
        }
        acl.check(&file)?;
        if stamp(&file, false)? != before { return Err(Forbidden); }
        files.push(file);
    }
    acl.check(parent)?;
    acl.check(&objects)?;
    if device(drive)? != target { return Err(Forbidden); }
    directories.push(objects);
    for dir in &directories {
        if stamp(dir, true)?.volume != volume { return Err(Forbidden); }
    }
    Ok(RootGuard { _directories: directories, _files: files })
}
