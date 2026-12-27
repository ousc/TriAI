//! Picker metadata only. An advertised object ID is not a verified commit.
//! Do not run Git, consult configuration, or follow indirections into other roots.
use std::path::Path;

#[cfg(windows)]
mod windows;

pub(super) fn inspect(root: &Path) -> Result<serde_json::Value, &'static str> {
    #[cfg(unix)]
    return local::inspect(root).map_err(|_| "BAD_SOURCE");
    #[cfg(windows)]
    return windows::inspect(root).map_err(|_| "BAD_SOURCE");
    #[cfg(not(any(unix, windows)))]
    {
        let _ = root;
        Err("BAD_SOURCE")
    }
}

#[cfg(any(unix, windows))]
mod local {
    #[cfg(unix)]
    use rustix::fs::{open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
    #[cfg(unix)]
    use rustix::io::Errno;
    use serde_json::{json, Value};
    use std::collections::BTreeMap;
    #[cfg(unix)]
    use std::{
        ffi::OsStr,
        fs::File,
        io::Read,
        os::unix::fs::MetadataExt,
        path::{Component, Path},
    };
    use triai_core::workspace::{Mount, Selection};

    pub(super) type Result<T> = std::result::Result<T, ()>;
    const MAX_BRANCHES: usize = 512;
    pub(super) const MAX_ENTRIES: usize = 2048;
    pub(super) const MAX_DEPTH: usize = 32;
    pub(super) const MAX_PACK: u64 = 1024 * 1024;

    pub(super) fn check(ok: bool) -> Result<()> {
        ok.then_some(()).ok_or(())
    }

    #[cfg(unix)]
    fn flags() -> OFlags {
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY
    }

    // Every path lookup after opening / is a single component relative to
    // an already open directory. Never join a name read from HEAD or a pack.
    #[cfg(unix)]
    fn directory(parent: &File, part: &OsStr) -> Result<File> {
        openat(parent, part, flags() | OFlags::DIRECTORY, Mode::empty())
            .map(File::from).map_err(|_| ())
    }

    #[cfg(unix)]
    fn kind(parent: &File, part: &str) -> Result<Option<FileType>> {
        match statat(parent, part, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some(FileType::from_raw_mode(stat.st_mode))),
            Err(Errno::NOENT) => Ok(None),
            Err(_) => Err(()),
        }
    }

    #[cfg(unix)]
    fn read(parent: &File, part: &str, limit: u64) -> Result<String> {
        check(kind(parent, part)? == Some(FileType::RegularFile))?;
        let file = File::from(openat(parent, part, flags(), Mode::empty()).map_err(|_| ())?);
        let before = file.metadata().map_err(|_| ())?;
        check(before.is_file() && before.nlink() == 1 && before.len() <= limit)?;
        let mut value = String::new();
        (&file).take(limit + 1).read_to_string(&mut value).map_err(|_| ())?;
        let after = file.metadata().map_err(|_| ())?;
        check(value.len() as u64 == before.len() && after.len() == before.len()
            && after.nlink() == 1 && after.ctime() == before.ctime()
            && after.ctime_nsec() == before.ctime_nsec())?;
        Ok(value)
    }

    pub(super) fn printable(name: &str) -> bool {
        !name.is_empty() && name.trim() == name && !name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    }

    fn validate(selection: Selection) -> Result<()> {
        Mount { repository: "picker".into(), selection }.validate().map_err(|_| ())
    }

    pub(super) fn branch(name: &str) -> Result<()> {
        check(name.len() <= 255 && printable(name) && name.split('/').count() <= MAX_DEPTH)?;
        validate(Selection::Branch(name.into()))
    }

    #[derive(Default)]
    pub(super) struct Heads {
        width: Option<usize>,
        pub(super) entries: usize,
        pub(super) values: BTreeMap<String, String>,
    }

    impl Heads {
        pub(super) fn oid(&mut self, value: &str) -> Result<()> {
            check(value.len() <= 64 && value.bytes().any(|b| b != b'0'))?;
            validate(Selection::Commit(value.into()))?;
            check(*self.width.get_or_insert(value.len()) == value.len())
        }

        pub(super) fn insert(&mut self, name: &str, value: &str) -> Result<()> {
            branch(name)?;
            self.oid(value)?;
            self.values.insert(name.into(), value.into());
            check(self.values.len() <= MAX_BRANCHES)
        }

        pub(super) fn packed(&mut self, text: &str) -> Result<()> {
            let mut previous_tag = false;
            for (index, line) in text.lines().enumerate() {
                check(index < 16384 && line.len() <= 4096 && printable(line.trim_end()))?;
                if index == 0 && line.starts_with("# pack-refs with:") {
                    continue;
                }
                if let Some(oid) = line.strip_prefix('^') {
                    check(previous_tag)?;
                    self.oid(oid)?;
                    previous_tag = false;
                    continue;
                }
                let (oid, reference) = line.split_once(' ').ok_or(())?;
                self.oid(oid)?;
                previous_tag = reference.starts_with("refs/tags/");
                if let Some(name) = reference.strip_prefix("refs/heads/") {
                    check(!self.values.contains_key(name))?;
                    self.insert(name, oid)?;
                } else {
                    check(reference.starts_with("refs/") && !reference.starts_with("refs/replace/"))?;
                    validate(Selection::Branch(format!("packed/{reference}")))?;
                }
            }
            Ok(())
        }

        #[cfg(unix)]
        fn loose(&mut self, dir: &File, prefix: &str, depth: usize) -> Result<()> {
            check(depth <= MAX_DEPTH)?;
            for entry in Dir::read_from(dir).map_err(|_| ())? {
                let entry = entry.map_err(|_| ())?;
                let part = entry.file_name().to_str().map_err(|_| ())?;
                if matches!(part, "." | "..") { continue; }
                self.entries += 1;
                check(self.entries <= MAX_ENTRIES)?;
                let name = format!("{prefix}{part}");
                check(name.len() <= 255 && printable(part) && !part.starts_with('.')
                    && !part.ends_with(".lock"))?;
                match kind(dir, part)? {
                    Some(FileType::Directory) => {
                        self.loose(&directory(dir, part.as_ref())?, &format!("{name}/"), depth + 1)?;
                    }
                    Some(FileType::RegularFile) => {
                        let raw = read(dir, part, 65)?;
                        // A new loose ref legitimately supersedes an older packed entry.
                        self.insert(&name, raw.strip_suffix('\n').unwrap_or(&raw))?;
                    }
                    _ => return Err(()),
                }
            }
            Ok(())
        }
    }

    #[cfg(unix)]
    pub(super) fn inspect(root: &Path) -> Result<Value> {
        let name = root.file_name().and_then(OsStr::to_str).ok_or(())?;
        check(name.len() <= 255 && printable(name) && !name.contains(['\\', ':']))?;
        let mut parts = root.components();
        check(parts.next() == Some(Component::RootDir))?;
        let mut selected = File::from(open("/", flags() | OFlags::DIRECTORY, Mode::empty()).map_err(|_| ())?);
        for (index, part) in parts.enumerate() {
            check(index < 128)?;
            let Component::Normal(segment) = part else { return Err(()) };
            selected = directory(&selected, segment)?;
        }
        let git = directory(&selected, ".git".as_ref())?;
        check(kind(&git, "commondir")?.is_none() && kind(&git, "gitdir")?.is_none())?;
        check(matches!(kind(&git, "config")?, None | Some(FileType::RegularFile)))?;
        let objects = directory(&git, "objects".as_ref())?;
        if kind(&objects, "info")?.is_some() {
            let info = directory(&objects, "info".as_ref())?;
            check(kind(&info, "alternates")?.is_none() && kind(&info, "http-alternates")?.is_none())?;
        }
        check(matches!(kind(&objects, "pack")?, None | Some(FileType::Directory)))?;
        let refs = directory(&git, "refs".as_ref())?;
        check(kind(&refs, "replace")?.is_none())?;
        let mut heads = Heads::default();
        let raw = read(&git, "HEAD", 512)?;
        let head = raw.strip_suffix('\n').unwrap_or(&raw);
        if let Some(name) = head.strip_prefix("ref: refs/heads/") {
            branch(name)?;
        } else {
            heads.oid(head)?;
        }
        if kind(&git, "packed-refs")?.is_some() {
            heads.packed(&read(&git, "packed-refs", MAX_PACK)?)?;
        }
        if kind(&refs, "heads")?.is_some() {
            heads.loose(&directory(&refs, "heads".as_ref())?, "", 1)?;
        }
        finish(name, heads)
    }

    pub(super) fn finish(name: &str, heads: Heads) -> Result<Value> {
        check(!heads.values.is_empty())?;
        for name in heads.values.keys() {
            for (split, _) in name.match_indices('/') {
                check(!heads.values.contains_key(&name[..split]))?;
            }
        }
        let branches: Vec<_> = heads.values.into_iter()
            .map(|(name, commit)| json!({"name":name,"commit":commit})).collect();
        Ok(json!({"name": name, "branches": branches}))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::inspect;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink, path::PathBuf};

    fn repository() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("project");
        let git = root.join(".git");
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        fs::create_dir_all(git.join("objects/info")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        (temp, root)
    }

    #[test]
    fn only_sorted_local_heads_and_basename_leave_the_picker() {
        let (_temp, root) = repository();
        let git = root.join(".git");
        let old = "a".repeat(40);
        let new = "b".repeat(40);
        fs::write(git.join("packed-refs"), format!(
            "# pack-refs with: peeled fully-peeled sorted \n{old} refs/heads/main\n\
             {old} refs/heads/release\n{old} refs/remotes/origin/main\n{old} refs/tags/v1\n^{old}\n"
        )).unwrap();
        fs::create_dir(git.join("refs/heads/feature")).unwrap();
        fs::write(git.join("refs/heads/feature/发布"), format!("{new}\n")).unwrap();
        fs::write(git.join("refs/heads/main"), &new).unwrap();
        fs::write(git.join("config"), "[remote \"origin\"]\nurl = private\n").unwrap();
        assert_eq!(inspect(&root).unwrap(), json!({"name":"project","branches":[
            {"name":"feature/发布","commit":new},{"name":"main","commit":new},
            {"name":"release","commit":old}
        ]}));
    }

    #[test]
    fn detached_sha256_packed_only_and_ref_budget() {
        let (_temp, root) = repository();
        let git = root.join(".git");
        let oid = "e".repeat(64);
        fs::write(git.join("HEAD"), &oid).unwrap();
        fs::remove_dir(git.join("refs/heads")).unwrap();
        assert!(inspect(&root).is_err());
        let pack = |count: usize| (0..count).map(|n| format!("{oid} refs/heads/b{n:03}\n")).collect::<String>();
        fs::write(git.join("packed-refs"), pack(512)).unwrap();
        assert_eq!(inspect(&root).unwrap()["branches"].as_array().unwrap().len(), 512);
        fs::write(git.join("packed-refs"), pack(513)).unwrap();
        assert!(inspect(&root).is_err());
        fs::File::create(git.join("packed-refs")).unwrap().set_len(1024 * 1024 + 1).unwrap();
        assert!(inspect(&root).is_err());
    }

    #[test]
    fn reject_ambiguous_invalid_or_indirect_refs_instead_of_partial_results() {
        let (_temp, root) = repository();
        let git = root.join(".git");
        let oid = "a".repeat(40);
        let main = git.join("refs/heads/main");
        fs::write(&main, &oid).unwrap();
        for bad in ["../outside", "HEAD", "refs/heads/nested", "a.lock", "a//b", "main/topic", "x\u{202e}"] {
            fs::write(git.join("packed-refs"), format!("{oid} refs/heads/{bad}\n")).unwrap();
            assert_eq!(inspect(&root), Err("BAD_SOURCE"));
        }
        fs::write(git.join("packed-refs"), format!("{oid} refs/heads/a\n").repeat(2)).unwrap();
        assert!(inspect(&root).is_err());
        fs::write(git.join("packed-refs"), format!("{oid} refs/heads/ok\n")).unwrap();
        for bad in ["ref: refs/heads/ok".into(), "A".repeat(40), "0".repeat(40),
                    "a".repeat(64), "f".repeat(66), format!("{oid}\n\n")] {
            fs::write(&main, bad).unwrap();
            assert!(inspect(&root).is_err());
        }
        fs::write(main, &oid).unwrap();
        fs::create_dir_all(git.join("refs/heads").join("x/".repeat(33))).unwrap();
        assert!(inspect(&root).is_err());
    }

    #[test]
    fn reject_linked_directories_files_and_external_store_aliases() {
        let (temp, root) = repository();
        let git = root.join(".git");
        let outside = temp.path().join("external");
        fs::write(&outside, "c".repeat(40)).unwrap();
        fs::write(git.join("refs/heads/main"), "b".repeat(40)).unwrap();
        for part in ["refs/heads/other", "packed-refs", "objects/info/alternates", "commondir"] {
            let path = git.join(part);
            symlink(&outside, &path).unwrap();
            assert!(inspect(&root).is_err());
            fs::remove_file(path).unwrap();
        }
        fs::hard_link(&outside, git.join("refs/heads/other")).unwrap();
        assert!(inspect(&root).is_err());
        fs::remove_file(git.join("refs/heads/other")).unwrap();
        let moved = temp.path().join("other-git");
        fs::rename(&git, &moved).unwrap();
        symlink(&moved, &git).unwrap();
        assert!(inspect(&root).is_err());
        fs::remove_file(&git).unwrap();
        fs::write(&git, "gitdir: ../../other-git\n").unwrap();
        assert!(inspect(&root).is_err());
    }
}
