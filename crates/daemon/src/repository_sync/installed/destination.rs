//! A writable publication target, separate from the installation and the
//! initial read-only workspace. Only the trusted installer chooses its path.
use crate::{protocol::Error, repository_sync::pipeline::Destination};
use std::{fs::{self, File}, path::{Path, PathBuf}, sync::Arc};
use triai_analysis::workspace::sync_language::SyntaxVerifier;
use triai_store::{archive::{Archive, ObjectKey}, catalog::commit::Native};

const DENIED: Error = Error::Forbidden;
type Result<T> = std::result::Result<T, Error>;

pub(super) struct Pin {
    root: PathBuf,
    held: platform::Directories,
}

impl Pin {
    pub(super) fn check(&self) -> Result<()> {
        self.held.check(&self.root)
    }

    // Inspect only quiescent targets. During a commit the archive and
    // database create temporary files which must not be mistaken for grants.
    fn inventory(&self) -> Result<()> {
        self.check()?;
        let archive = self.root.join("objects");
        for (path, objects) in [(&self.root, false), (&archive, true)] {
            for entry in fs::read_dir(path).map_err(|_| DENIED)? {
                let entry = entry.map_err(|_| DENIED)?;
                let name = entry.file_name();
                let name = name.to_str().ok_or(DENIED)?;
                if objects {
                    name.parse::<ObjectKey>().map_err(|_| DENIED)?;
                } else if name == "objects" {
                    continue;
                } else if !matches!(name, "catalog.lbug" | "catalog.lbug.wal"
                    | "catalog.lbug.checkpoint.intent.lock" | "catalog.lbug.checkpoint.apply.lock"
                    | "catalog.lbug.pinned.tmp")
                {
                    return Err(DENIED);
                }
                self.held.file(&entry.path())?;
            }
        }
        self.check()
    }
}

pub(super) fn prepare(path: &Path) -> Result<Pin> {
    let parent = path.parent().ok_or(DENIED)?;
    let name = path.file_name().ok_or(DENIED)?;
    let suffix = name.to_str().and_then(|n| n.strip_prefix("sync-publication-")).ok_or(DENIED)?;
    if suffix.len() != 64 || !suffix.bytes().all(|b| matches!(b, b'0'..=b'9'|b'a'..=b'f'))
        || !path.is_absolute() || parent.join(name).as_os_str() != path.as_os_str() {
        return Err(DENIED);
    }
    let pin = Pin { root: path.to_owned(), held: platform::Directories::new(path, true)? };
    pin.inventory()?;
    Ok(pin)
}

pub(super) fn open(pin: &Pin, verifier: SyntaxVerifier) -> Result<Destination<SyntaxVerifier>> {
    pin.inventory()?;
    let archive = Archive::open(pin.root.join("objects")).map_err(|_| Error::Internal)?;
    let db = lbug::Database::new(pin.root.join("catalog.lbug"), lbug::SystemConfig::default()
        .max_num_threads(2).buffer_pool_size(128 << 20).max_db_size(1 << 34)
        .throw_on_wal_replay_failure(true)).map_err(|_| Error::Internal)?;
    let store = Arc::new(Native::open(db, archive, verifier).map_err(|_| Error::Internal)?);
    pin.check()?;
    let grant = store.connect("repository-publisher".into()).map_err(|_| DENIED)?;
    Ok(Destination { store, grant })
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::{fs::{Mode, OFlags, mkdirat, open, openat}, io::Errno, process::geteuid};
    use std::{os::unix::fs::MetadataExt, path::Component};

    pub(super) struct Directories([File; 3]);

    fn identity(file: &File) -> Result<(u64, u64)> {
        let m = file.metadata().map_err(|_| DENIED)?;
        if !m.is_dir() || m.uid() != geteuid().as_raw() || m.mode() & 0o7777 != 0o700 {
            return Err(DENIED);
        }
        Ok((m.dev(), m.ino()))
    }

    impl Directories {
        pub(super) fn new(path: &Path, create: bool) -> Result<Self> {
            let parent = path.parent().ok_or(DENIED)?;
            let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
            let mut dir = File::from(open("/", flags, Mode::empty()).map_err(|_| DENIED)?);
            for part in parent.components().skip(1) {
                let Component::Normal(name) = part else { return Err(DENIED) };
                dir = File::from(openat(&dir, name, flags, Mode::empty()).map_err(|_| DENIED)?);
                let m = dir.metadata().map_err(|_| DENIED)?;
                if (m.uid() != 0 && m.uid() != geteuid().as_raw())
                    || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
                {
                    return Err(DENIED);
                }
            }
            let (device, _) = identity(&dir)?;
            let child = |base: &File, leaf: &std::ffi::OsStr| -> Result<File> {
                if create {
                    match mkdirat(base, leaf, Mode::from_raw_mode(0o700)) {
                        Ok(()) => base.sync_all().map_err(|_| DENIED)?,
                        Err(Errno::EXIST) => (),
                        Err(_) => return Err(DENIED),
                    }
                }
                let file = File::from(openat(base, leaf, flags, Mode::empty()).map_err(|_| DENIED)?);
                if identity(&file)?.0 != device { return Err(DENIED); }
                Ok(file)
            };
            let root = child(&dir, path.file_name().ok_or(DENIED)?)?;
            let archive = child(&root, std::ffi::OsStr::new("objects"))?;
            Ok(Self([dir, root, archive]))
        }

        pub(super) fn check(&self, path: &Path) -> Result<()> {
            let current = Self::new(path, false)?;
            for (before, after) in self.0.iter().zip(&current.0) {
                if identity(before)? != identity(after)? { return Err(DENIED); }
            }
            Ok(())
        }

        pub(super) fn file(&self, path: &Path) -> Result<()> {
            let m = path.symlink_metadata().map_err(|_| DENIED)?;
            if !m.is_file() || m.nlink() != 1 || m.uid() != geteuid().as_raw()
                || m.dev() != identity(&self.0[1])?.0 || m.mode() & 0o6022 != 0
            {
                return Err(DENIED);
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::windows_policy::{pin_directory, pin_parent, security::Private};
    use std::{io, os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt},
                                io::AsRawHandle}, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, LocalFree},
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            ACCESS_ALLOWED_ACE, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
            GetSecurityDescriptorOwner, OWNER_SECURITY_INFORMATION,
        },
        Storage::FileSystem::{
            CreateDirectoryW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
            FILE_READ_ATTRIBUTES, FILE_STANDARD_INFO, FileIdInfo, FileStandardInfo,
            GetFileInformationByHandleEx, READ_CONTROL,
        },
    };

    // Each chain holds the root and every ancestor against rename or deletion.
    pub(super) struct Directories([Vec<File>; 3]);

    fn identity(file: &File, directory: bool) -> Result<(u64, [u8; 16])> {
        let mut id = FILE_ID_INFO::default();
        let mut info = FILE_STANDARD_INFO::default();
        // SAFETY: both buffers have the declared class and size.
        unsafe {
            if GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo,
                (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) == 0
                || GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo,
                    (&raw mut info).cast(), size_of::<FILE_STANDARD_INFO>() as u32) == 0
            { return Err(DENIED); }
        }
        let blocked = FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
        if file.metadata().map_err(|_| DENIED)?.file_attributes() & blocked != 0
            || info.Directory != directory || info.DeletePending || (!directory && info.NumberOfLinks != 1)
            || id.FileId.Identifier == [0; 16]
        { return Err(DENIED); }
        Ok((id.VolumeSerialNumber, id.FileId.Identifier))
    }

    // Database and archive writers create leaves via library APIs. Their
    // inherited grant must still consist of exactly one current-user ACE.
    fn private_leaf(file: &File) -> Result<()> {
        let user = Private::new()?;
        let (mut owner, mut acl, mut sd) = (null_mut(), null_mut(), null_mut());
        // SAFETY: all output pointers refer to writable locals. Windows owns
        // the returned SID and ACL inside the single descriptor allocation.
        let status = unsafe { GetSecurityInfo(file.as_raw_handle(), SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut owner,
            null_mut(), &mut acl, null_mut(), &mut sd) };
        if status != 0 || sd.is_null() { return Err(DENIED); }
        let (mut expected, mut defaulted, mut raw) = (null_mut(), 0, null_mut());
        // SAFETY: both descriptors are live and OS-produced. Only a plain
        // ACCESS_ALLOWED_ACE (type 0) has the SidStart layout used below.
        let valid = unsafe {
            !owner.is_null() && !acl.is_null() && (*acl).AceCount == 1
                && GetSecurityDescriptorOwner(user.attributes().lpSecurityDescriptor,
                    &mut expected, &mut defaulted) != 0
                && !expected.is_null() && EqualSid(owner, expected) != 0
                && GetAce(acl, 0, &mut raw) != 0 && !raw.is_null() && {
                    let ace = raw.cast::<ACCESS_ALLOWED_ACE>();
                    (*ace).Header.AceType == 0
                        && usize::from((*ace).Header.AceSize) >= size_of::<ACCESS_ALLOWED_ACE>()
                        && (*ace).Mask == FILE_ALL_ACCESS
                        && EqualSid((&raw mut (*ace).SidStart).cast(), expected) != 0
                }
        };
        // SAFETY: GetSecurityInfo allocated sd and no borrowed data survives.
        unsafe { LocalFree(sd); }
        if !valid { return Err(DENIED); }
        Ok(())
    }

    impl Directories {
        pub(super) fn new(path: &Path, create: bool) -> Result<Self> {
            let parent = pin_parent(path.parent().ok_or(DENIED)?)?;
            let volume = identity(parent.last().ok_or(DENIED)?, true)?.0;
            let acl = Private::cache()?;
            let child = |name: &Path| -> Result<Vec<File>> {
                if create {
                    let wide: Vec<_> = name.as_os_str().encode_wide().chain([0]).collect();
                    // SAFETY: the parent is pinned and the only appended
                    // component has been validated. Both arguments are live.
                    if unsafe { CreateDirectoryW(wide.as_ptr(), &acl.attributes()) } == 0
                        && io::Error::last_os_error().raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32)
                    { return Err(DENIED); }
                }
                let pins = pin_directory(name)?;
                let file = pins.last().ok_or(DENIED)?;
                acl.check(file)?;
                if identity(file, true)?.0 != volume { return Err(DENIED); }
                Ok(pins)
            };
            let root = child(path)?;
            let objects = child(&path.join("objects"))?;
            Ok(Self([parent, root, objects]))
        }

        pub(super) fn check(&self, path: &Path) -> Result<()> {
            let current = Self::new(path, false)?;
            for (before, after) in self.0.iter().zip(&current.0) {
                if identity(before.last().ok_or(DENIED)?, true)?
                    != identity(after.last().ok_or(DENIED)?, true)? { return Err(DENIED); }
            }
            Ok(())
        }

        pub(super) fn file(&self, path: &Path) -> Result<()> {
            let file = File::options().access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path).map_err(|_| DENIED)?;
            if identity(&file, false)?.0 != identity(self.0[1].last().ok_or(DENIED)?, true)?.0 {
                return Err(DENIED);
            }
            private_leaf(&file)
        }
    }
}
