//! A picker grant owns the directory chain until reset or revocation.
//! Do not canonicalize an untrusted path: that could follow a junction or
//! open a network share before we have established the selected drive.
use super::Reply;
use std::{
    fs::{File, OpenOptions},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::Arc,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FileIdInfo,
    GetDriveTypeW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, QueryDosDeviceW,
};

const INVALID: &str = "BAD_REPOSITORY";
type Identity = (u64, u128);

struct Directory {
    _handle: File,
    id: Identity,
}

#[derive(Clone)]
pub(super) struct Root {
    pub(super) path: PathBuf,
    pub(super) identity: Identity,
    chain: Arc<[Directory]>,
}

// Reopening the exact spelling must yield the same ancestors, not just a
// matching basename. Cloned session receipts retain the original handles.
impl PartialEq for Root {
    fn eq(&self, other: &Self) -> bool {
        self.path.as_os_str() == other.path.as_os_str()
            && self.chain.iter().map(|d| d.id).eq(other.chain.iter().map(|d| d.id))
    }
}
impl Eq for Root {}

pub(super) fn valid_part(name: &str) -> bool {
    if name.is_empty() || name.ends_with([' ', '.']) || name.encode_utf16().count() > 255
        || name.chars().any(|c| c.is_control() || matches!(c,
            '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*' | '\u{061c}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$") {
        return false;
    }
    !stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|s| matches!(s, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

pub(super) fn local_drive(letter: u8) -> Reply<()> {
    let drive = [u16::from(letter), 58, 0];
    let mut device = [0u16; 1024];
    // SAFETY: both names are NUL terminated and the output length counts u16s.
    let len = unsafe { QueryDosDeviceW(drive.as_ptr(), device.as_mut_ptr(), device.len() as u32) };
    if len == 0 { return Err(INVALID); }
    let end = device[..len as usize].iter().position(|&ch| ch == 0).ok_or(INVALID)?;
    let target = String::from_utf16(&device[..end]).map_err(|_| INVALID)?;
    // Reject redirector and SUBST mappings before addressing the drive root.
    let volume = target.strip_prefix(r"\Device\HarddiskVolume").ok_or(INVALID)?;
    if volume.is_empty() || !volume.bytes().all(|n| n.is_ascii_digit()) { return Err(INVALID); }
    let root = [u16::from(letter), 58, 92, 0];
    // SAFETY: root is a NUL-terminated local drive root. Require DRIVE_FIXED.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 { return Err(INVALID); }
    Ok(())
}

fn hold(path: &Path) -> Reply<Directory> {
    // Directory-list access participates in share checks, unlike a metadata
    // handle. Do not grant sharing for writes or deletion of this component.
    let handle = OpenOptions::new().access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ).open(path).map_err(|_| INVALID)?;
    let meta = handle.metadata().map_err(|_| INVALID)?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(INVALID);
    }
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the directory stays open and the output type matches FileIdInfo.
    if unsafe {
        GetFileInformationByHandleEx(handle.as_raw_handle(), FileIdInfo,
            (&raw mut info).cast(), size_of::<FILE_ID_INFO>() as u32)
    } == 0 {
        return Err(INVALID);
    }
    // Reject aliases, including 8.3 spellings. Never use a returned path
    // as authority to open a different directory.
    let mut final_name = vec![0u16; path.as_os_str().encode_wide().count() + 1];
    // SAFETY: buffer size counts UTF-16 units including the terminator.
    let len = unsafe { GetFinalPathNameByHandleW(handle.as_raw_handle(), final_name.as_mut_ptr(),
        final_name.len() as u32, 0) } as usize;
    if len == 0 || len >= final_name.len()
        || !path.as_os_str().encode_wide().eq(final_name[..len].iter().copied()) {
        return Err(INVALID);
    }
    let id = (info.VolumeSerialNumber, u128::from_le_bytes(info.FileId.Identifier));
    if id.1 == 0 { return Err(INVALID); }
    Ok(Directory { _handle: handle, id })
}

impl Root {
    pub(super) fn resolve(input: &Path) -> Reply<Self> {
        let text = input.to_str().ok_or(INVALID)?;
        let dos = text.strip_prefix(r"\\?\").unwrap_or(text);
        let bytes = dos.as_bytes();
        if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || &bytes[1..3] != br":\"
            || dos.len() > 4096 - 4 { // The saved UTF-8 path includes the four-byte verbatim prefix.
            return Err(INVALID);
        }
        let parts = dos[3..].split('\\');
        for (i, part) in parts.clone().enumerate() {
            if i >= 128 || !valid_part(part) { return Err(INVALID); }
        }
        let drive = bytes[0].to_ascii_uppercase();
        local_drive(drive)?;
        let mut path = PathBuf::from(format!(r"\\?\{}:\", char::from(drive)));
        let root = hold(&path)?;
        let volume = root.id.0;
        let mut chain = vec![root];
        for part in parts {
            path.push(part);
            let dir = hold(&path)?;
            if dir.id.0 != volume { return Err(INVALID); }
            chain.push(dir);
        }
        let identity = chain.last().ok_or(INVALID)?.id;
        Ok(Self { path, identity, chain: chain.into() })
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        self.identity == other.identity || self.path == other.path
    }
}
