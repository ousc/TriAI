//! Bind a suspended reader to the installed daemon's independently pinned
//! sibling. No path lookups through PATH, the current directory or a manifest
//! supplied with a query. This check does not grant access to a snapshot.
use super::denied;
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Error, Read, Seek, SeekFrom},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, BorrowedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_STANDARD_INFO, FileIdInfo, FileStandardInfo, GetDriveTypeW, GetFileInformationByHandleEx,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::Threading::{GetCurrentProcess, QueryFullProcessImageNameW},
};

const MAX_IMAGE: u64 = 1 << 30;

/// Compare the DOS and extended drive spellings without resolving a user
/// supplied path. Keep component spelling exact, including on case-sensitive
/// directories. Reject device namespaces, UNC, alternate streams and aliases.
fn local_path(path: &Path) -> io::Result<PathBuf> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { return Err(denied()) };
    let drive = match prefix.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        _ => return Err(denied()),
    };
    if parts.next() != Some(Component::RootDir) {
        return Err(denied());
    }
    let mut full = PathBuf::from(format!(r"\\?\{}:\", char::from(drive)));
    for (index, component) in parts.enumerate() {
        let Component::Normal(name) = component else { return Err(denied()) };
        if index >= 256 || name.encode_wide().any(|c| matches!(c, 0..=31 | 34 | 47 | 58 | 92))
            || matches!(name.encode_wide().last(), Some(32 | 46))
        {
            return Err(denied());
        }
        full.push(name);
    }
    // Components silently strips interior "." and repeated separators.
    // Compare the tail to reject these spellings before opening anything.
    let prefix_len = prefix.as_os_str().encode_wide().count();
    if !path.as_os_str().encode_wide().skip(prefix_len)
        .eq(full.as_os_str().encode_wide().skip(6))
    {
        return Err(denied());
    }
    Ok(full)
}

fn file_id(file: &File) -> io::Result<(u64, [u8; 16])> {
    let mut standard = FILE_STANDARD_INFO::default();
    let mut id = FILE_ID_INFO::default();
    // SAFETY: both outputs match the indicated information classes, and the
    // file is held through both calls.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(), FileStandardInfo, (&raw mut standard).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    } == 0 {
        return Err(Error::last_os_error());
    }
    if standard.NumberOfLinks != 1 || standard.DeletePending as u8 != 0 || standard.Directory as u8 != 0 {
        return Err(denied());
    }
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(), FileIdInfo, (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0 {
        return Err(Error::last_os_error());
    }
    Ok((id.VolumeSerialNumber, id.FileId.Identifier))
}

fn open_image(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !(1..=MAX_IMAGE).contains(&meta.len())
    {
        return Err(denied());
    }
    Ok(file)
}

// Require a native AMD64 PE32+ executable even when Windows also supports
// launching an x86 image through WOW64. Hash the same locked file afterwards.
fn verify_architecture(file: &mut File) -> io::Result<()> {
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos)?;
    let offset = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]);
    if !cfg!(target_arch = "x86_64") || !dos.starts_with(b"MZ") || offset < 64 {
        return Err(denied());
    }
    file.seek(SeekFrom::Start(u64::from(offset)))?;
    let mut header = [0u8; 26];
    file.read_exact(&mut header)?;
    let flags = u16::from_le_bytes([header[22], header[23]]);
    if !header.starts_with(b"PE\0\0\x64\x86") || header[24..] != [0x0b, 0x02]
        || flags & 0x2002 != 0x0002
    {
        return Err(denied());
    }
    file.rewind()
}

pub(super) struct Identity {
    path: PathBuf,
    file: File,
    id: (u64, [u8; 16]),
    _directories: Vec<File>,
}

/// Authenticate the sibling with the same build-time pin used at startup.
/// Retain directory and image handles until both pathname checks complete.
pub(super) fn verify_installed_pair() -> io::Result<()> {
    let daemon = local_path(&std::env::current_exe()?)?;
    let reader = Identity::open(&daemon.with_file_name("triai-reader.exe"))?;
    let mut host = open_image(&daemon)?;
    let host_id = file_id(&host)?;
    verify_architecture(&mut host)?;
    // SAFETY: the current process pseudo-handle is valid for this query.
    let process = unsafe { GetCurrentProcess() };
    if host_id.0 != reader.id.0 || host_id == reader.id
        || process_path(process)?.as_os_str() != daemon.as_os_str()
        || file_id(&host)? != host_id || file_id(&open_image(&daemon)?)? != host_id
    {
        return Err(denied());
    }
    reader.verify_file()
}

fn process_path(process: HANDLE) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    // SAFETY: the caller retains the process handle. The buffer is writable
    // for len UTF-16 units. Zero flags request a Win32 pathname.
    if unsafe {
        QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len)
    } == 0 {
        return Err(Error::last_os_error());
    }
    if len == 0 || len as usize >= buffer.len() {
        return Err(denied());
    }
    local_path(Path::new(&OsString::from_wide(&buffer[..len as usize])))
}

impl Identity {
    /// Pin both images until the outer job drains. The launcher's independent
    /// approval comes from the caller, never from its argument vector or disk.
    pub(super) fn launcher(expected: &[u8; 32]) -> io::Result<(Self, Self)> {
        if expected == &[0; 32] {
            return Err(denied());
        }
        let path = local_path(&std::env::current_exe()?)?;
        let reader = Self::open(&path.with_file_name("triai-reader.exe"))?;
        let mut file = open_image(&path)?;
        verify_architecture(&mut file)?;
        let id = file_id(&file)?;
        let len = file.metadata()?.len();
        let mut hash = Sha256::new();
        // SAFETY: pseudo-handle for the current host, retained throughout.
        let process = unsafe { GetCurrentProcess() };
        if id.0 != reader.id.0 || id == reader.id
            || process_path(process)?.as_os_str() != path.as_os_str()
            || io::copy(&mut (&file).take(len + 1), &mut hash)? != len
            || &hash.finalize()[..] != expected
        {
            return Err(denied());
        }
        // The pinned sibling retains the common directory chain.
        let host = Self { path, file, id, _directories: Vec::new() };
        host.verify_file()?;
        reader.verify_file()?;
        Ok((host, reader))
    }

    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let pin = option_env!("TRIAI_INSTALLED_READER_SHA256").ok_or_else(denied)?;
        if pin.len() != 64 || !pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || pin.bytes().all(|b| b == b'0')
        {
            return Err(denied());
        }
        let daemon = local_path(&std::env::current_exe()?)?;
        let path = local_path(path)?;
        if daemon.file_name() != Some(OsStr::new("triai-daemon.exe"))
            || daemon.with_file_name("triai-reader.exe").as_os_str() != path.as_os_str()
        {
            return Err(denied());
        }
        let mut parents: Vec<_> = path.ancestors().skip(1).collect();
        let root = parents.pop().ok_or_else(denied)?;
        let drive: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated drive root. Only DRIVE_FIXED is accepted.
        if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3 {
            return Err(denied());
        }
        let mut directories = Vec::new();
        for parent in parents.into_iter().rev() {
            // A metadata-only handle would not prevent directory replacement.
            let directory = OpenOptions::new()
                .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(parent)?;
            let meta = directory.metadata()?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(denied());
            }
            directories.push(directory);
        }
        let mut file = open_image(&path)?;
        verify_architecture(&mut file)?;
        let id = file_id(&file)?;
        let len = file.metadata()?.len();
        let mut hash = Sha256::new();
        if io::copy(&mut (&file).take(len + 1), &mut hash)? != len
            || format!("{:x}", hash.finalize()) != pin || file_id(&file)? != id
        {
            return Err(denied());
        }
        Ok(Self { path, file, id, _directories: directories })
    }

    pub(super) fn launch_path(&self) -> io::Result<PathBuf> {
        // local_path always emits a verbatim drive path. Use the DOS form
        // for short CreateProcessW names only if it names the locked file.
        let wide: Vec<_> = self.path.as_os_str().encode_wide().skip(4).collect();
        if wide.len() >= 260 {
            return Ok(self.path.clone());
        }
        let dos = PathBuf::from(OsString::from_wide(&wide));
        if local_path(&dos)?.as_os_str() != self.path.as_os_str()
            || file_id(&open_image(&dos)?)? != self.id
        {
            return Err(denied());
        }
        Ok(dos)
    }

    pub(super) fn check_path(&self, requested: &Path) -> io::Result<()> {
        if local_path(requested)?.as_os_str() != self.path.as_os_str() {
            return Err(denied());
        }
        self.verify_file()
    }

    pub(super) fn verify_process(&self, process: BorrowedHandle<'_>) -> io::Result<()> {
        if process_path(process.as_raw_handle())?.as_os_str() != self.path.as_os_str() {
            return Err(denied());
        }
        self.verify_file()
    }

    fn verify_file(&self) -> io::Result<()> {
        if file_id(&self.file)? != self.id || file_id(&open_image(&self.path)?)? != self.id {
            return Err(denied());
        }
        Ok(())
    }
}
