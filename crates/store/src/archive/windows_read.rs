//! A digest authenticates bytes only after the read. Inspect the object
//! handle before consuming any bytes, including during retry recovery.
use super::{ArchiveError, Bytes, File, Path, Result, io};
use std::{io::Read, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}};

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;
const DIRECTORY: u32 = 0x10;
// Device, reparse point, offline, recall on open, recall on data access.
const BLOCKED: u32 = 0x40 | 0x400 | 0x1000 | 0x40000 | 0x400000;

#[repr(C)]
#[derive(Default)]
struct Info {
    attributes: u32,
    times: [[u32; 2]; 3],
    volume: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

fn info(file: &File) -> io::Result<Info> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, out: *mut Info) -> i32;
    }
    let mut out = Info::default();
    // SAFETY: Info matches BY_HANDLE_FILE_INFORMATION (three DWORD-pair
    // FILETIMEs). The handle and output remain live throughout the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut out) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(out)
}

pub(super) fn checked_file(path: &Path, sync: bool) -> io::Result<File> {
    super::extended_archive_path(path)?;
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let dir = File::options().read(true).share_mode(SHARE_READ | SHARE_WRITE)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(parent)?;
    let root = info(&dir)?;
    if root.attributes & (BLOCKED | DIRECTORY) != DIRECTORY {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // The sync barrier opens for flushing only. Its caller subsequently
    // reacquires a write-denying handle and compares the complete object.
    let file = File::options().read(true).write(sync)
        .share_mode(if sync { SHARE_READ | SHARE_WRITE } else { SHARE_READ })
        .custom_flags(OPEN_REPARSE_POINT).open(path)?;
    let object = info(&file)?;
    if object.attributes & (BLOCKED | DIRECTORY) != 0 || object.links != 1
        || object.volume != root.volume
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

pub(super) fn read(path: &Path, expected: Option<u64>) -> Result<Bytes> {
    let file = match checked_file(path, false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(object_store::Error::NotFound {
                path: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                source: Box::new(e),
            }.into());
        }
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return Err(ArchiveError::Integrity),
        Err(e) => return Err(e.into()),
    };
    let length = file.metadata()?.len();
    if expected.is_some_and(|size| size != length) {
        return Err(ArchiveError::Integrity);
    }
    let mut bytes = Vec::new();
    (&file).take(length.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != length || info(&file)?.links != 1 {
        return Err(ArchiveError::Integrity);
    }
    Ok(bytes.into())
}
