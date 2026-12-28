//! Hold a non-shared directory handle for each scheduler. All descendant
//! accesses use the resolved local volume, never a mutable drive mapping.
mod security;

use super::Failure;
use security::Private;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::{AsRawHandle, FromRawHandle}},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SHARING_VIOLATION,
        INVALID_HANDLE_VALUE},
    Storage::FileSystem::{
        CREATE_NEW, CreateDirectoryW, CreateFileW, DELETE, FILE_ATTRIBUTE_DEVICE,
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH,
        FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_ID_INFO, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_SHARE_READ, FILE_STANDARD_INFO,
        FileBasicInfo, FileDispositionInfo, FileIdInfo, FileRenameInfo, FileStandardInfo,
        GetDriveTypeW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, OPEN_EXISTING,
        QueryDosDeviceW, READ_CONTROL, SetFileInformationByHandle, VOLUME_NAME_NT,
    },
};

type Result<T> = std::result::Result<T, Failure>;
const FINAL: &str = "checkpoint";
const TEMP: &str = "checkpoint.pending";

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn device(drive: u8) -> Result<PathBuf> {
    let name = [u16::from(drive), 58, 0];
    let mut buffer = [0u16; 1024];
    // SAFETY: the DOS device name is terminated and the output count is in WCHARs.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    let end = buffer[..n as usize].iter().position(|&v| v == 0).ok_or(Failure::Unauthorized)?;
    let target = String::from_utf16(&buffer[..end]).map_err(|_| Failure::Unauthorized)?;
    let id = target.strip_prefix(r"\Device\HarddiskVolume").ok_or(Failure::Unauthorized)?;
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_digit()) { return Err(Failure::Unauthorized); }
    let root = PathBuf::from(format!(r"\\?\GLOBALROOT{target}\"));
    // SAFETY: the supplied path is a terminated local volume root. DRIVE_FIXED is 3.
    if unsafe { GetDriveTypeW(wide(&root).as_ptr()) } != 3 { return Err(Failure::Unauthorized); }
    Ok(root)
}

fn exact(file: &File, path: &Path) -> Result<()> {
    let expected = path.to_str().and_then(|s| s.strip_prefix(r"\\?\GLOBALROOT"))
        .ok_or(Failure::Unauthorized)?;
    let mut actual = vec![0u16; expected.encode_utf16().count() + 2];
    // SAFETY: the handle stays live and the buffer has the declared length.
    let n = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), actual.as_mut_ptr(),
        actual.len() as u32, VOLUME_NAME_NT) } as usize;
    if n == 0 || n >= actual.len() || !actual[..n].iter().copied().eq(expected.encode_utf16()) {
        return Err(Failure::Unauthorized);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    volume: u64,
    id: [u8; 16],
    size: i64,
    change: i64,
}

fn stamp(file: &File, path: &Path, directory: bool) -> Result<Stamp> {
    macro_rules! info {
        ($class:expr, $ty:ty) => {{
            let mut value = <$ty>::default();
            // SAFETY: the buffer type and size match the requested information class.
            if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), $class,
                (&raw mut value).cast(), size_of::<$ty>() as u32) } == 0 {
                return Err(Failure::Unauthorized);
            }
            value
        }};
    }
    let id = info!(FileIdInfo, FILE_ID_INFO);
    let info = info!(FileStandardInfo, FILE_STANDARD_INFO);
    let basic = info!(FileBasicInfo, FILE_BASIC_INFO);
    let invalid = FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    if basic.FileAttributes & invalid != 0 || info.Directory != directory || info.DeletePending
        || (!directory && (info.NumberOfLinks != 1 || info.EndOfFile < 0))
        || id.FileId.Identifier == [0; 16]
    {
        return Err(Failure::Unauthorized);
    }
    exact(file, path)?;
    Ok(Stamp { volume: id.VolumeSerialNumber, id: id.FileId.Identifier,
        size: info.EndOfFile, change: basic.ChangeTime })
}

fn pin(path: &Path, locked: bool, owner: Option<&Private>) -> Result<(File, u64)> {
    let file = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | if owner.is_some() { READ_CONTROL } else { 0 })
        .share_mode(if locked { 0 } else { FILE_SHARE_READ })
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path).map_err(|e| {
            if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) { Failure::Build }
            else { Failure::Unauthorized }
        })?;
    let volume = stamp(&file, path, true)?.volume;
    if let Some(acl) = owner { acl.check(&file)?; }
    Ok((file, volume))
}

pub(super) struct Directory {
    drive: u8,
    device: PathBuf,
    path: PathBuf,
    volume: u64,
    owners: Vec<File>,
    lock: File,
    committed: Option<Stamp>,
}

impl Directory {
    pub(super) fn open(root: &Path, scope: &str) -> Result<Self> {
        let acl = Private::new()?;
        let raw = root.to_str().ok_or(Failure::Unauthorized)?;
        let dos = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        if !(4..=32000).contains(&dos.len()) || &dos.as_bytes()[1..3] != br":\"
            || !dos.as_bytes()[0].is_ascii_alphabetic()
        {
            return Err(Failure::Unauthorized);
        }
        let drive = dos.as_bytes()[0].to_ascii_uppercase();
        let device = device(drive)?;
        let mut path = device.clone();
        let (top, volume) = pin(&path, false, None)?;
        let mut owners = vec![top];
        let mut parts = dos[3..].split('\\').peekable();
        while let Some(part) = parts.next() {
            if owners.len() > 256 || part.is_empty() || part.ends_with([' ', '.'])
                || part.encode_utf16().count() > 255
                || part.chars().any(|c| c.is_control() || r#"/\:"*?<>|"#.contains(c))
            {
                return Err(Failure::Unauthorized);
            }
            path.push(part);
            let (dir, actual) = pin(&path, false, parts.peek().is_none().then_some(&acl))?;
            if actual != volume { return Err(Failure::Unauthorized); }
            owners.push(dir);
        }
        path.push(scope);
        // SAFETY: verified parent chain and a single hash-derived leaf. The
        // protected descriptor is live through creation; never repair ACLs.
        if unsafe { CreateDirectoryW(wide(&path).as_ptr(), &acl.attributes()) } == 0
            && io::Error::last_os_error().raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32)
        {
            return Err(Failure::Build);
        }
        let (lock, actual) = pin(&path, true, Some(&acl))?;
        if actual != volume { return Err(Failure::Unauthorized); }
        let dir = Self { drive, device, path, volume, owners, lock, committed: None };
        dir.verify(&acl)?;
        dir.discard(&acl)?;
        Ok(dir)
    }

    fn verify(&self, acl: &Private) -> Result<()> {
        if device(self.drive)? != self.device || stamp(&self.lock, &self.path, true)?.volume != self.volume {
            return Err(Failure::Unauthorized);
        }
        acl.check(self.owners.last().ok_or(Failure::Unauthorized)?)?;
        acl.check(&self.lock)
    }

    fn file(&self, acl: &Private, pending: bool, create: bool) -> Result<Option<(File, Stamp)>> {
        let path = self.path.join(if pending { TEMP } else { FINAL });
        let access = FILE_GENERIC_READ | if pending { DELETE } else { 0 }
            | if create { FILE_GENERIC_WRITE } else { 0 };
        // SAFETY: name and descriptor outlive the synchronous open. Share
        // nothing; only a missing final component means there is no file.
        let raw = unsafe { CreateFileW(wide(&path).as_ptr(), access, 0, &acl.attributes(),
            if create { CREATE_NEW } else { OPEN_EXISTING },
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH, null_mut()) };
        if raw == INVALID_HANDLE_VALUE {
            let code = io::Error::last_os_error().raw_os_error();
            if !create && code == Some(ERROR_FILE_NOT_FOUND as i32) { return Ok(None); }
            return Err(if create { Failure::Build } else { Failure::Unauthorized });
        }
        // SAFETY: a successful CreateFileW transferred this handle.
        let file = unsafe { File::from_raw_handle(raw) };
        let identity = stamp(&file, &path, false)?;
        if identity.volume != self.volume { return Err(Failure::Unauthorized); }
        acl.check(&file)?;
        Ok(Some((file, identity)))
    }

    fn discard(&self, acl: &Private) -> Result<()> {
        let Some((file, _)) = self.file(acl, true, false)? else { return Ok(()) };
        let delete = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: remove the validated, single-link temporary by handle only.
        if unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo,
            (&raw const delete).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) } == 0 {
            return Err(Failure::Build);
        }
        Ok(())
    }

    pub(super) fn read(&mut self, max: usize) -> Result<Option<Vec<u8>>> {
        let acl = Private::new()?;
        self.verify(&acl)?;
        let Some((file, before)) = self.file(&acl, false, false)? else { return Ok(None) };
        if before.size as u64 > max as u64 { return Err(Failure::Invalid); }
        let mut bytes = Vec::with_capacity(before.size as usize);
        (&file).take(max as u64 + 1).read_to_end(&mut bytes).map_err(|_| Failure::Build)?;
        if bytes.len() != before.size as usize || stamp(&file, &self.path.join(FINAL), false)? != before {
            return Err(Failure::Unauthorized);
        }
        acl.check(&file)?;
        self.committed = Some(before);
        Ok(Some(bytes))
    }

    pub(super) fn check(&self) -> Result<()> {
        let acl = Private::new()?;
        self.verify(&acl)?;
        if self.file(&acl, false, false)?.map(|(_, stamp)| stamp) != self.committed {
            return Err(Failure::Cancelled);
        }
        Ok(())
    }

    pub(super) fn replace(&mut self, bytes: &[u8]) -> Result<()> {
        let acl = Private::new()?;
        self.verify(&acl)?;
        self.discard(&acl)?;
        let (mut file, before) = self.file(&acl, true, true)?.ok_or(Failure::Build)?;
        file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|_| Failure::Build)?;
        acl.check(&file)?;
        let written = stamp(&file, &self.path.join(TEMP), false)?;
        if written.id != before.id || written.size as usize != bytes.len() { return Err(Failure::Build); }
        self.check()?;
        let name = wide(&self.path.join(FINAL));
        let length = size_of::<FILE_RENAME_INFO>() + name.len() * size_of::<u16>();
        let mut buffer = vec![0usize; length.div_ceil(size_of::<usize>())];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: aligned, zeroed storage including the trailing WCHAR array.
        // Replace only the locked store's validated checkpoint. No delete /
        // copy fallback if the filesystem rejects the atomic rename.
        let renamed = unsafe {
            (*info).Anonymous.ReplaceIfExists = self.committed.is_some();
            (*info).FileNameLength = ((name.len() - 1) * size_of::<u16>()) as u32;
            std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast(), name.len());
            SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfo, info.cast(), length as u32)
        };
        if renamed == 0 { return Err(Failure::Build); }
        file.sync_all().map_err(|_| Failure::Build)?;
        // Closing the writer can update change time; capture the next
        // comparison stamp only after reopening the committed name.
        drop(file);
        let (_, current) = self.file(&acl, false, false)?.ok_or(Failure::Build)?;
        if current.id != written.id || current.size != written.size { return Err(Failure::Build); }
        self.committed = Some(current);
        Ok(())
    }
}
