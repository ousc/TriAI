//! Private desktop selection. A profile is data only: decoding it must also
//! work after the selected Git directories have been detached.
use super::{Path, Reply, Value, profile::{decode, INVALID, IO, LIMIT, NAME}, security::Private};
use super::super::windows_root::{local_drive, valid_part};
use std::{
    fs::{File, OpenOptions},
    io::{Error, Read, Write},
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::{AsRawHandle, FromRawHandle}},
    path::PathBuf,
    ptr::null_mut,
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
        ERROR_SHARING_VIOLATION, INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::{
        CREATE_NEW, CreateDirectoryW, CreateFileW, DELETE, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_BASIC_INFO, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH, FILE_GENERIC_READ,
        FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_RENAME_INFO,
        FILE_SHARE_READ, FILE_STANDARD_INFO, FileBasicInfo, FileDispositionInfo,
        FileRenameInfo, FileStandardInfo, GetFileInformationByHandleEx,
        GetFinalPathNameByHandleW, OPEN_EXISTING, READ_CONTROL, SetFileInformationByHandle,
        FILE_ID_INFO, FileIdInfo,
    },
};

static SERIAL: AtomicU64 = AtomicU64::new(0);

// Lexical only. Never resolve a profile's stored drive or contact a UNC host.
pub(super) fn local_path(raw: &str) -> Reply<String> {
    let path = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let bytes = path.as_bytes();
    if bytes.len() > 4096 - 4 || bytes.len() < 4 || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != b":\\" { return Err(INVALID); }
    let rest = &path[3..];
    if rest.split('\\').count() > 128 || !rest.split('\\').all(valid_part) { return Err(INVALID); }
    Ok(format!(r"\\?\{}:\{}", char::from(bytes[0].to_ascii_uppercase()), rest))
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn exact_name(file: &File, path: &Path) -> Reply<()> {
    let expected = wide(path);
    let mut actual = vec![0u16; expected.len()];
    // SAFETY: the destination contains exactly the advertised number of code units.
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), actual.as_mut_ptr(),
        actual.len() as u32, 0) };
    if len as usize + 1 != expected.len() || expected != actual { return Err(IO); }
    Ok(())
}

fn code(error: Error) -> u32 { error.raw_os_error().unwrap_or_default() as u32 }
fn unavailable(error: u32) -> &'static str {
    if error == ERROR_SHARING_VIOLATION { "BUSY" } else { IO }
}

struct Locked {
    path: PathBuf,
    private: Private,
    volume: u64,
    // Only the selection leaf takes exclusive FILE_LIST_DIRECTORY access.
    // Common ancestors and the bootstrap's initial directory share reads.
    _directories: Vec<File>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose { Selection, Initial, Imports }

pub(super) fn with_imports<T>(path: &Path, action: impl FnOnce() -> Reply<T>) -> Reply<T> {
    let _guard = directory(path, true, Purpose::Imports)?.ok_or(IO)?;
    action()
}

fn volume(file: &File) -> Reply<u64> {
    let mut id = FILE_ID_INFO::default();
    // SAFETY: FileIdInfo returns a FILE_ID_INFO into the indicated buffer.
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo,
        (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) } == 0
        || id.FileId.Identifier == [0; 16] { return Err(IO); }
    Ok(id.VolumeSerialNumber)
}

fn directory(path: &Path, create: bool, purpose: Purpose) -> Reply<Option<Locked>> {
    let path = local_path(path.to_str().ok_or(IO)?).map_err(|_| IO)?;
    let mut current = PathBuf::from(&path[..7]);
    local_drive(path.as_bytes()[4]).map_err(|_| IO)?;
    let private = if purpose == Purpose::Imports { Private::imports()? } else { Private::new()? };
    let mut handles = Vec::new();
    let mut drive = None;
    let mut parts = std::iter::once(None).chain(path[7..].split('\\').map(Some)).peekable();
    while let Some(part) = parts.next() {
        if let Some(name) = part { current.push(name); }
        let last = parts.peek().is_none();
        let open = || OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | if last { READ_CONTROL } else { 0 })
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(if last && purpose == Purpose::Selection { 0 } else { FILE_SHARE_READ })
            .open(&current);
        let file = match open() {
            Ok(file) => file,
            Err(error) => {
                let error = code(error);
                let missing = error == ERROR_FILE_NOT_FOUND
                    || (purpose == Purpose::Selection && error == ERROR_PATH_NOT_FOUND);
                if part.is_none() || !missing {
                    return Err(unavailable(error));
                }
                if !create { return Ok(None); }
                // SAFETY: all parents are pinned and the protected descriptor
                // lives through the call. A racing creator must pass the same checks.
                let path = wide(&current);
                if unsafe { CreateDirectoryW(path.as_ptr(), &private.attributes()) } == 0
                    && code(Error::last_os_error()) != ERROR_ALREADY_EXISTS { return Err(IO); }
                open().map_err(|e| unavailable(code(e)))?
            }
        };
        let meta = file.metadata().map_err(|_| IO)?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(IO);
        }
        exact_name(&file, &current)?;
        let current_volume = volume(&file)?;
        if *drive.get_or_insert(current_volume) != current_volume { return Err(IO); }
        if last { private.check(&file)?; }
        handles.push(file);
    }
    Ok(Some(Locked { path: current, private, volume: drive.ok_or(IO)?, _directories: handles }))
}

// The desktop prepares only the private parent. Bootstrap independently pins
// it and performs the final no-replace rename under its selection read guard.
pub(super) fn initial_target(data: &Path, create: bool) -> Reply<Option<PathBuf>> {
    // Validate before joining: Windows verbatim joins can normalize dot segments.
    let base = local_path(data.to_str().ok_or(IO)?).map_err(|_| IO)?;
    let parent = PathBuf::from(base).join("initial");
    let Some(dir) = directory(&parent, create, Purpose::Initial)? else { return Ok(None) };
    let target = dir.path.join("knowledge");
    // Keep the entire chain pinned. An existing file, directory or junction
    // blocks selection edits even if it cannot be opened as a knowledge store.
    match OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ).open(&target)
    {
        Ok(file) => {
            // Only an ordinary local directory can signal a previous publication.
            // Other occupants still block edits, without exposing a saved summary.
            let meta = file.metadata().map_err(|_| IO)?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                || volume(&file)? != dir.volume
            { return Err(IO); }
            exact_name(&file, &target)?;
            Err("STALE")
        }
        Err(error) => match code(error) {
            ERROR_FILE_NOT_FOUND => Ok(Some(target)),
            other => Err(unavailable(other)),
        },
    }
}

fn stamp(file: &File, dir: &Locked, name: &str) -> Reply<(u64, i64)> {
    let mut basic = FILE_BASIC_INFO::default();
    let mut info = FILE_STANDARD_INFO::default();
    // SAFETY: both writable buffers match the API classes and sizes.
    unsafe {
        if GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo,
            (&raw mut basic).cast(), size_of::<FILE_BASIC_INFO>() as u32) == 0
            || GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo,
                (&raw mut info).cast(), size_of::<FILE_STANDARD_INFO>() as u32) == 0
        { return Err(IO); }
    }
    if basic.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || info.Directory
        || info.DeletePending || info.NumberOfLinks != 1 || info.EndOfFile as u64 > LIMIT
        || volume(file)? != dir.volume
    { return Err(IO); }
    exact_name(file, &dir.path.join(name))?;
    dir.private.check(file)?;
    Ok((info.EndOfFile as u64, basic.ChangeTime))
}

fn open_file(dir: &Locked, name: &str, create: bool) -> Reply<Option<File>> {
    let path = wide(&dir.path.join(name));
    let attributes = dir.private.attributes();
    let access = FILE_GENERIC_READ | DELETE | if create { FILE_GENERIC_WRITE } else { 0 };
    // SAFETY: the terminated filename and descriptor live through CreateFileW.
    // Share mode zero prevents content writes or renames through other handles.
    let raw = unsafe { CreateFileW(path.as_ptr(), access, 0, &attributes,
        if create { CREATE_NEW } else { OPEN_EXISTING },
        FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH, null_mut()) };
    if raw == INVALID_HANDLE_VALUE {
        let error = code(Error::last_os_error());
        if !create && error == ERROR_FILE_NOT_FOUND { return Ok(None); }
        return Err(unavailable(error));
    }
    // SAFETY: this is the unique owner of the returned valid handle.
    Ok(Some(unsafe { File::from_raw_handle(raw) }))
}

fn read(dir: &Locked) -> Reply<Option<(Value, File)>> {
    let Some(file) = open_file(dir, NAME, false)? else { return Ok(None) };
    let before = stamp(&file, dir, NAME)?;
    let mut bytes = Vec::new();
    (&file).take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| IO)?;
    if bytes.len() as u64 != before.0 || stamp(&file, dir, NAME)? != before { return Err(IO); }
    Ok(Some((decode(&bytes)?, file)))
}

fn remove(file: &File) -> Reply<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: delete only the opened object on close, with no path lookup.
    if unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo,
        (&raw const info).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) } == 0
    { return Err(IO); }
    Ok(())
}

fn publish(file: &File, destination: &Path) -> Reply<()> {
    let name = wide(destination);
    let bytes = size_of::<FILE_RENAME_INFO>() + name.len() * size_of::<u16>();
    let mut words = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let info = words.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the pointer-aligned, zeroed buffer includes room for the full
    // UTF-16 destination. ReplaceIfExists remains false, RootDirectory null.
    let ok = unsafe {
        (*info).FileNameLength = ((name.len() - 1) * size_of::<u16>()) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast(), name.len());
        SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfo, info.cast(), bytes as u32)
    };
    if ok == 0 {
        let error = code(Error::last_os_error());
        return Err(if matches!(error, ERROR_FILE_EXISTS | ERROR_ALREADY_EXISTS) { "STALE" }
                   else { unavailable(error) });
    }
    Ok(())
}

pub(super) fn load(path: &Path) -> Reply<Option<Value>> {
    let Some(dir) = directory(path, false, Purpose::Selection)? else { return Ok(None) };
    Ok(read(&dir)?.map(|(value, _)| value))
}

pub(super) fn create(path: &Path, profile: &Value, check: impl FnOnce() -> Reply<()>) -> Reply<()> {
    let bytes = serde_json::to_vec(profile).map_err(|_| INVALID)?;
    decode(&bytes)?;
    let dir = directory(path, true, Purpose::Selection)?.ok_or(IO)?;
    if read(&dir)?.is_some() { return Err("STALE"); }
    write_new(&dir, NAME, &bytes, check)
}

#[cfg(installed_bootstrap)]
pub(super) fn query_choice(
    path: &Path, active: &dyn Fn() -> bool, prompt: impl FnOnce() -> Option<String>,
) -> Reply<()> {
    const KEY: &str = "query-mode";
    // Keep every parent pinned without denying the service's existing read guards.
    let dir = directory(path, false, Purpose::Initial)?.ok_or(IO)?;
    if open_file(&dir, KEY, false)?.is_some() { return Ok(()); }
    let check = || if active() { Ok(()) } else { Err("STALE") };
    check()?;
    let Some(bytes) = prompt() else { return Ok(()) };
    check()?;
    write_new(&dir, KEY, bytes.as_bytes(), check)
}

fn write_new(dir: &Locked, name: &str, bytes: &[u8], check: impl FnOnce() -> Reply<()>) -> Reply<()> {
    let temp = format!(".profile-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
    let mut file = open_file(dir, &temp, true)?.ok_or(IO)?;
    let result = (|| {
        stamp(&file, dir, &temp)?;
        file.write_all(bytes).map_err(|_| IO)?;
        file.sync_all().map_err(|_| IO)?;
        if stamp(&file, dir, &temp)?.0 != bytes.len() as u64 { return Err(IO); }
        check()?;
        publish(&file, &dir.path.join(name))
    })();
    if result.is_err() { let _ = remove(&file); }
    result?;
    stamp(&file, dir, name)?;
    file.sync_all().map_err(|_| IO)
}

pub(super) fn clear_if(
    path: &Path, expected: Option<&Value>, check: impl FnOnce() -> Reply<()>,
) -> Reply<()> {
    let absent = || if expected.is_none() { Ok(()) } else { Err("STALE") };
    let Some(dir) = directory(path, false, Purpose::Selection)? else { return absent() };
    let Some((current, file)) = read(&dir)? else { return absent() };
    if expected != Some(&current) { return Err("STALE"); }
    stamp(&file, &dir, NAME)?;
    check()?;
    remove(&file)
}
