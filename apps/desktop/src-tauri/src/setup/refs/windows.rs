//! Open each child relative to a pinned directory, including loose heads.
//! No path derived from a ref, config, or object-store indirection is opened.
use super::super::windows_root::{local_drive, valid_part};
use super::local::{Heads, MAX_DEPTH, MAX_ENTRIES, MAX_PACK, Result, branch, finish, printable};
#[cfg(not(test))]
use super::local::check;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io::Read,
    mem::{offset_of, size_of, size_of_val},
    os::windows::{fs::OpenOptionsExt, io::{AsRawHandle, FromRawHandle}},
    path::{Component, Path, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_ID_EXTD_DIR_INFORMATION, FILE_NON_DIRECTORY_FILE,
            FILE_OPEN_NO_RECALL, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
            FileIdExtdDirectoryInformation, NtOpenFile, NtQueryDirectoryFile,
        },
    },
    Win32::{
        Foundation::{
            OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, STATUS_NO_MORE_FILES, STATUS_NO_SUCH_FILE,
            STATUS_OBJECT_NAME_NOT_FOUND, UNICODE_STRING,
        },
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
            FILE_READ_DATA, FILE_SHARE_READ, FILE_STANDARD_INFO, FileBasicInfo,
            FileIdInfo, FileStandardInfo, GetFileInformationByHandleEx, SYNCHRONIZE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

const UNSAFE_ATTRIBUTES: u32 = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE
    | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

#[cfg(test)]
#[track_caller]
fn check(ok: bool) -> Result<()> {
    if !ok {
        let caller = std::panic::Location::caller();
        eprintln!("refs windows check failed at {}:{}", caller.line(), caller.column());
    }
    super::local::check(ok)
}

fn refname(name: &str) -> Result<()> {
    branch(name)?;
    for part in name.split('/') {
        check(valid_part(part) && !part.to_ascii_lowercase().ends_with(".lock"))?;
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Stamp {
    volume: u64,
    id: [u8; 16],
    changed: i64,
    written: i64,
    len: u64,
    directory: bool,
}

fn stamp(file: &File) -> Result<Stamp> {
    macro_rules! info {
        ($class:expr, $ty:ty) => {{
            let mut value = <$ty>::default();
            // SAFETY: the class and output layout are paired below. The
            // borrowed handle and the entire buffer live through the call.
            let success = unsafe {
                GetFileInformationByHandleEx(file.as_raw_handle(), $class,
                    (&raw mut value).cast(), size_of::<$ty>() as u32)
            } != 0;
            #[cfg(test)]
            if !success {
                let code = std::io::Error::last_os_error().raw_os_error();
                eprintln!("GetFileInformationByHandleEx({}) Win32={code:?}", stringify!($class));
            }
            check(success)?;
            value
        }};
    }
    let basic = info!(FileBasicInfo, FILE_BASIC_INFO);
    let standard = info!(FileStandardInfo, FILE_STANDARD_INFO);
    let identity = info!(FileIdInfo, FILE_ID_INFO);
    check(basic.FileAttributes & UNSAFE_ATTRIBUTES == 0 && !standard.DeletePending
        && identity.FileId.Identifier != [0; 16]
        && standard.Directory == (basic.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0)
        && (standard.Directory || standard.NumberOfLinks == 1))?;
    Ok(Stamp {
        volume: identity.VolumeSerialNumber,
        id: identity.FileId.Identifier,
        changed: basic.ChangeTime,
        written: basic.LastWriteTime,
        len: standard.EndOfFile.try_into().map_err(|_| ())?,
        directory: standard.Directory,
    })
}

struct Pin {
    file: File,
    before: Stamp,
}

impl Pin {
    fn open(file: File, directory: bool) -> Result<Self> {
        let before = stamp(&file)?;
        check(before.directory == directory)?;
        Ok(Self { file, before })
    }

    fn verify(&self) -> Result<()> {
        check(stamp(&self.file)? == self.before)
    }

    fn read(&self, limit: u64) -> Result<String> {
        check(!self.before.directory && self.before.len <= limit)?;
        let mut text = String::new();
        (&self.file).take(limit + 1).read_to_string(&mut text).map_err(|_error| {
            #[cfg(test)]
            eprintln!("refs read Win32={:?}", _error.raw_os_error());
        })?;
        check(text.len() as u64 == self.before.len)?;
        self.verify()?;
        Ok(text)
    }

    fn child(&self, part: &str, directory: bool, data: bool) -> Result<Option<Self>> {
        check(valid_part(part))?;
        let mut wide: Vec<u16> = part.encode_utf16().collect();
        let length = (wide.len() * 2).try_into().map_err(|_| ())?;
        let name = UNICODE_STRING { Length: length, MaximumLength: length, Buffer: wide.as_mut_ptr() };
        let object = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: self.file.as_raw_handle(),
            ObjectName: &name,
            Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
            ..Default::default()
        };
        let access = FILE_READ_ATTRIBUTES | SYNCHRONIZE | match (directory, data) {
            (false, false) => 0,
            (true, _) => FILE_LIST_DIRECTORY,
            (false, true) => FILE_READ_DATA,
        };
        // FILE_DIRECTORY_FILE rejects the no-recall/reparse flags on Windows.
        // Keep both protections and verify directory type on the pinned handle
        // via FileBasicInfo and FileStandardInfo before traversing any child.
        let options = FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_NO_RECALL | FILE_OPEN_REPARSE_POINT
            | if directory { 0 } else { FILE_NON_DIRECTORY_FILE };
        let mut raw = null_mut();
        let mut io = IO_STATUS_BLOCK::default();
        // SAFETY: one counted, separator-free component. The directory,
        // UTF-16 buffer and output pointers outlive the synchronous call.
        let status = unsafe {
            NtOpenFile(&mut raw, access, &object, &mut io, FILE_SHARE_READ, options)
        };
        if status == STATUS_OBJECT_NAME_NOT_FOUND { return Ok(None); }
        #[cfg(test)]
        if status != 0 || raw.is_null() {
            eprintln!("NtOpenFile NTSTATUS={status:#010x} directory={directory} data={data}");
        }
        check(status == 0 && !raw.is_null())?;
        // SAFETY: a successful NtOpenFile returned a fresh owned handle.
        let pin = Self::open(unsafe { File::from_raw_handle(raw) }, directory)?;
        check(pin.before.volume == self.before.volume)?;
        Ok(Some(pin))
    }

    #[cfg_attr(test, track_caller)]
    fn dir(&self, part: &str) -> Result<Self> {
        let child = self.child(part, true, false)?;
        #[cfg(test)]
        if child.is_none() {
            eprintln!("refs missing directory at line {}", std::panic::Location::caller().line());
        }
        child.ok_or(())
    }

    fn absent(&self, part: &str) -> Result<()> {
        // A directory, reparse point or inaccessible entry also fails closed.
        check(self.child(part, false, false)?.is_none())
    }
}

// One bounded record at a time. No enumeration by a reopened pathname.
fn next(dir: &Pin, first: bool) -> Result<Option<(String, bool, [u8; 16])>> {
    type Entry = FILE_ID_EXTD_DIR_INFORMATION;
    let mut buffer = [0u64; 128];
    let mut io = IO_STATUS_BLOCK::default();
    let capacity = size_of_val(&buffer);
    // SAFETY: directory handles were opened for synchronous IO. The aligned
    // output buffer is live until the operation returns, with no APC or event.
    let status = unsafe {
        NtQueryDirectoryFile(dir.file.as_raw_handle(), null_mut(), None, null(), &mut io,
            buffer.as_mut_ptr().cast(), capacity as u32, FileIdExtdDirectoryInformation,
            true, null(), first)
    };
    if status == STATUS_NO_MORE_FILES || (first && status == STATUS_NO_SUCH_FILE) {
        return Ok(None);
    }
    let offset = offset_of!(Entry, FileName);
    #[cfg(test)]
    if status != 0 || !(offset..=capacity).contains(&io.Information) {
        eprintln!("NtQueryDirectoryFile NTSTATUS={status:#010x} first={first} bytes={}", io.Information);
    }
    check(status == 0 && (offset..=capacity).contains(&io.Information))?;
    // SAFETY: Entry's fixed fields are integers. The buffer is zero-filled,
    // aligned for Entry and large enough for its fixed header and first u16.
    let entry = unsafe { &*buffer.as_ptr().cast::<Entry>() };
    let bytes = entry.FileNameLength as usize;
    check(entry.NextEntryOffset == 0 && (2..=510).contains(&bytes) && bytes % 2 == 0
        && offset + bytes <= io.Information && entry.FileAttributes & UNSAFE_ATTRIBUTES == 0)?;
    // SAFETY: the checked name is wholly inside the buffer and u16 aligned.
    let units = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>().add(offset).cast::<u16>(), bytes / 2)
    };
    Ok(Some((String::from_utf16(units).map_err(|_| ())?,
        entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0, entry.FileId.Identifier)))
}

fn loose(dir: &Pin, prefix: &str, depth: usize, heads: &mut Heads, pins: &mut Vec<Pin>) -> Result<()> {
    check(depth <= MAX_DEPTH)?;
    let mut seen = BTreeSet::new();
    while let Some((part, directory, id)) = next(dir, seen.is_empty())? {
        check(seen.insert(part.clone()))?;
        if matches!(part.as_str(), "." | "..") { continue; }
        heads.entries += 1;
        check(heads.entries <= MAX_ENTRIES)?;
        let name = format!("{prefix}{part}");
        refname(&name)?;
        let child = dir.child(&part, directory, true)?;
        #[cfg(test)]
        if child.is_none() {
            eprintln!("refs enumerated child missing");
        }
        let child = child.ok_or(())?;
        check(child.before.id == id)?;
        if directory {
            loose(&child, &format!("{name}/"), depth + 1, heads, pins)?;
        } else {
            let raw = child.read(65)?;
            heads.insert(&name, raw.strip_suffix('\n').unwrap_or(&raw))?;
        }
        pins.push(child);
    }
    dir.verify()
}

pub(super) fn inspect(root: &Path) -> Result<Value> {
    let name = root.file_name().and_then(|s| s.to_str()).ok_or(())?;
    check(name.len() <= 255 && printable(name))?;
    let mut path = root.components();
    let Some(Component::Prefix(prefix)) = path.next() else { return Err(()) };
    let Prefix::VerbatimDisk(letter) = prefix.kind() else {
        #[cfg(test)]
        eprintln!("refs unexpected drive prefix");
        return Err(());
    };
    check(letter.is_ascii_alphabetic() && path.next() == Some(Component::RootDir))?;
    local_drive(letter).map_err(|_| {
        #[cfg(test)]
        eprintln!("refs local drive check failed");
    })?;
    let drive = OpenOptions::new().access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(format!(r"\\?\{}:\", char::from(letter))).map_err(|_error| {
            #[cfg(test)]
            eprintln!("refs drive open Win32={:?}", _error.raw_os_error());
        })?;
    let mut selected = Pin::open(drive, true)?;
    let mut ancestors = Vec::new();
    for (i, part) in path.enumerate() {
        check(i < 128)?;
        let Component::Normal(segment) = part else { return Err(()) };
        let child = selected.dir(segment.to_str().ok_or(())?)?;
        ancestors.push(selected);
        selected = child;
    }
    let git = selected.dir(".git")?;
    git.absent("commondir")?;
    git.absent("gitdir")?;
    git.absent("reftable")?;
    let _config = git.child("config", false, false)?;
    let objects = git.dir("objects")?;
    let info = objects.child("info", true, false)?;
    if let Some(info) = &info {
        info.absent("alternates")?;
        info.absent("http-alternates")?;
        info.verify()?;
    }
    let _pack = objects.child("pack", true, false)?;
    let refs = git.dir("refs")?;
    refs.absent("replace")?;
    let mut heads = Heads::default();
    let head = git.child("HEAD", false, true)?;
    #[cfg(test)]
    if head.is_none() {
        eprintln!("refs missing HEAD");
    }
    let head = head.ok_or(())?;
    let raw = head.read(512)?;
    let text = raw.strip_suffix('\n').unwrap_or(&raw);
    if let Some(target) = text.strip_prefix("ref: refs/heads/") {
        refname(target)?;
    } else {
        heads.oid(text)?;
    }
    let packed = git.child("packed-refs", false, true)?;
    if let Some(pack) = &packed {
        let raw = pack.read(MAX_PACK)?;
        for line in raw.lines() {
            if let Some((_, reference)) = line.split_once(' ') {
                check(!reference.to_ascii_lowercase().starts_with("refs/replace/"))?;
            }
        }
        heads.packed(&raw)?;
    }
    let mut pins = Vec::new();
    if let Some(dir) = refs.child("heads", true, true)? {
        loose(&dir, "", 1, &mut heads, &mut pins)?;
        pins.push(dir);
    }
    let mut folded = BTreeSet::new();
    for label in heads.values.keys() {
        refname(label)?;
        check(folded.insert(label.to_uppercase()))?;
    }
    for label in &folded {
        for (split, _) in label.match_indices('/') {
            check(!folded.contains(&label[..split]))?;
        }
    }
    for pin in pins.iter().chain(packed.iter()).chain(info.iter()).chain([&head, &refs, &objects, &git, &selected]) {
        pin.verify()?;
    }
    finish(name, heads)
}

#[cfg(test)]
mod tests {
    use super::{MAX_PACK, inspect};
    use serde_json::json;
    use std::{fs, path::PathBuf};

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("project");
        let git = root.join(".git");
        fs::create_dir_all(git.join(r"refs\heads")).unwrap();
        fs::create_dir_all(git.join(r"objects\info")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        (tmp, root)
    }

    #[test]
    fn local_heads_override_pack_and_release_all_handles() {
        let (_tmp, root) = repo();
        let git = root.join(".git");
        let heads = git.join(r"refs\heads");
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        fs::write(git.join("packed-refs"), format!("{a} refs/heads/main\n{a} refs/heads/stable\n")).unwrap();
        fs::write(heads.join("main"), format!("{b}\n")).unwrap();
        fs::create_dir(heads.join("topic")).unwrap();
        fs::write(heads.join(r"topic\发布"), &a).unwrap();
        assert_eq!(inspect(&root).unwrap(), json!({"name":"project","branches":[
            {"name":"main","commit":b},{"name":"stable","commit":a},{"name":"topic/发布","commit":a}
        ]}));
        fs::rename(&git, root.join("moved")).unwrap();
        fs::write(&git, "gitdir: moved\n").unwrap();
        assert!(inspect(&root).is_err());
    }

    #[test]
    fn reject_aliases_external_storage_and_oversized_input() {
        let (tmp, root) = repo();
        let git = root.join(".git");
        let main = git.join(r"refs\heads\main");
        let pack = git.join("packed-refs");
        let oid = "a".repeat(64);
        let outside = tmp.path().join("elsewhere");
        fs::write(&outside, &oid).unwrap();
        fs::hard_link(&outside, &main).unwrap();
        assert!(inspect(&root).is_err());
        fs::remove_file(&main).unwrap();
        fs::write(&main, &oid).unwrap();
        assert!(inspect(&root).is_ok());
        for bad in ["Main", "main/topic", "AUX.txt", "nested/x.LOCK", "x:stream"] {
            fs::write(&pack, format!("{oid} refs/heads/{bad}\n")).unwrap();
            assert!(inspect(&root).is_err());
        }
        fs::File::create(&pack).unwrap().set_len(MAX_PACK + 1).unwrap();
        assert!(inspect(&root).is_err());
        fs::remove_file(&pack).unwrap();
        fs::write(git.join(r"objects\info\alternates"), "other\n").unwrap();
        assert!(inspect(&root).is_err());
    }
}
