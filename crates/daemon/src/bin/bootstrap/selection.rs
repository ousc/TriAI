//! A desktop receipt is a comparison value, never a source of Git grants.
//! Only paths independently supplied by the launcher reach the registry.
use rustix::{
    fs::{flock, open, openat, statat, AtFlags, FileType, FlockOperation, Mode, OFlags},
    process::geteuid,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, Metadata}, io::Read, os::unix::fs::MetadataExt, path::{Path, PathBuf},
};
use triai_analysis::{git::repository::Registry, workspace::initial::Selected};
use triai_core::workspace::{Mount, Selection as Selector};

type Reply<T> = Result<T, &'static str>;
const INVALID: &str = "BAD_PROFILE";
const DENIED: &str = "FORBIDDEN";
const MOVED: &str = "STALE";
const LIMIT: u64 = triai_daemon::selection_binding::MAX_PROFILE as u64;

pub struct Selection {
    pub registry: Registry,
    pub root: Selected,
    pub dependencies: Vec<Selected>,
    original: Receipt,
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

#[derive(PartialEq, Eq)]
struct Receipt {
    file: PathBuf,
    stamp: (u64, u64, i64, i64),
    profile: Profile,
}

fn printable(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
}

fn absolute(path: &Path) -> Reply<&str> {
    let text = path.to_str().ok_or(INVALID)?;
    let parts = text.strip_prefix('/').ok_or(INVALID)?;
    if text.len() > 4096 || !printable(text)
        || parts.split('/').any(|s| matches!(s, "" | "." | "..") || s.len() > 255)
    {
        return Err(INVALID);
    }
    Ok(text)
}

fn decode(bytes: &[u8]) -> Reply<Profile> {
    // Do not collapse duplicate JSON keys before typed deserialization.
    if bytes.len() > LIMIT as usize { return Err(INVALID); }
    let p: Profile = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if p.schema != "triai-selection/1" || p.repositories.is_empty()
        || serde_json::from_slice::<serde_json::Value>(bytes).map_err(|_| INVALID)?
            != serde_json::to_value(&p).map_err(|_| INVALID)?
    {
        return Err(INVALID);
    }
    for row in &p.repositories {
        if row.include_dirs.as_ref().is_some_and(|d| !triai_core::workspace::directories::valid(d)) {
            return Err(INVALID);
        }
        absolute(Path::new(&row.path))?;
        if row.path.rsplit('/').next() != Some(row.name.as_str())
            || !printable(&row.name) || row.name.contains(['\\', ':'])
            || !printable(&row.branch) || row.branch.len() > 255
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

// Descend through real directories only, including the ancestors. For
// profile reads enforce the desktop's owner and mode rules as well.
fn directory(path: &Path, private: bool) -> Reply<File> {
    let flags = OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::RDONLY;
    let mut dir = File::from(open("/", flags, Mode::empty()).map_err(|_| DENIED)?);
    let uid = geteuid().as_raw();
    for part in absolute(path)?[1..].split('/') {
        dir = File::from(openat(&dir, part, flags, Mode::empty()).map_err(|_| DENIED)?);
        if private {
            let m = dir.metadata().map_err(|_| DENIED)?;
            if (m.uid() != uid && m.uid() != 0)
                || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
            {
                return Err(DENIED);
            }
        }
    }
    if private {
        let m = dir.metadata().map_err(|_| DENIED)?;
        if m.uid() != uid || m.mode() & 0o7777 != 0o700 { return Err(DENIED); }
        flock(&dir, FlockOperation::NonBlockingLockShared).map_err(|_| "BUSY")?;
    }
    Ok(dir)
}

fn stamp(meta: &Metadata) -> Reply<(u64, u64, i64, i64)> {
    if !meta.is_file() || meta.uid() != geteuid().as_raw() || meta.nlink() != 1
        || meta.mode() & 0o7777 != 0o600 || meta.len() > LIMIT
    {
        return Err(DENIED);
    }
    Ok((meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
}

fn receipt(path: &Path) -> Reply<Receipt> {
    absolute(path)?;
    let dir = directory(path.parent().ok_or(INVALID)?, true)?;
    let name = path.file_name().ok_or(INVALID)?;
    let stat = || {
        // Match the desktop's byte-exact receipt check on case-insensitive APFS.
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::ffi::OsStrExt;
            let entries = rustix::fs::Dir::read_from(&dir).map_err(|_| DENIED)?;
            let mut found = false;
            for entry in entries {
                if entry.map_err(|_| DENIED)?.file_name().to_bytes() == name.as_bytes() {
                    found = true;
                    break;
                }
            }
            if !found { return Err(MOVED); }
        }
        statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| DENIED)
    };
    let before = stat()?;
    if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile { return Err(DENIED); }
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC | OFlags::RDONLY;
    let file = File::from(openat(&dir, name, flags, Mode::empty()).map_err(|_| DENIED)?);
    let meta = file.metadata().map_err(|_| DENIED)?;
    let identity = stamp(&meta)?;
    let mut bytes = Vec::new();
    (&file).take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| DENIED)?;
    let after = stat()?;
    if [before, after].iter().any(|s| s.st_dev as u64 != meta.dev() || s.st_ino != meta.ino())
        || stamp(&file.metadata().map_err(|_| DENIED)?)? != identity || meta.len() != bytes.len() as u64
    {
        return Err(MOVED);
    }
    Ok(Receipt { file: path.into(), stamp: identity, profile: decode(&bytes)? })
}

fn check_roots(rows: &[Entry], allowed: &[PathBuf]) -> Reply<()> {
    if rows.len() != allowed.len() || allowed.is_empty() { return Err(DENIED); }
    for (row, root) in rows.iter().zip(allowed) {
        if row.path != absolute(root)? { return Err(DENIED); }
    }
    let mut identities = std::collections::BTreeSet::new();
    for (row, root) in rows.iter().zip(allowed) {
        let dir = directory(root, false)?;
        let meta = dir.metadata().map_err(|_| DENIED)?;
        let id = (meta.dev(), meta.ino());
        if id.1 == 0 || row.device != id.0.to_string() || row.inode != id.1.to_string()
            || !identities.insert(id)
        {
            return Err(DENIED);
        }
        let git = statat(&dir, ".git", AtFlags::SYMLINK_NOFOLLOW).map_err(|_| DENIED)?;
        if FileType::from_raw_mode(git.st_mode) != FileType::Directory { return Err(DENIED); }
    }
    Ok(())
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

// Finish reading the caller's expectation before taking a directory lock.
// Only the on-disk receipt is retained for all subsequent identity checks.
fn initial_receipt(profile: &Path, expected: Option<impl Read>) -> Reply<Receipt> {
    let Some(reader) = expected else { return receipt(profile) };
    let mut bytes = Vec::new();
    reader.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| INVALID)?;
    let expected = decode(&bytes)?;
    let original = receipt(profile)?;
    if original.profile != expected { return Err(MOVED); }
    Ok(original)
}

pub fn load(profile: &Path, allowed: &[PathBuf], expected: Option<impl Read>) -> Reply<Selection> {
    let original = initial_receipt(profile, expected)?;
    let rows = &original.profile.repositories;
    check_roots(rows, allowed)?;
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
    let selection = Selection { registry, root, dependencies, original };
    selection.recheck(profile, allowed)?;
    Ok(selection)
}

impl Selection {
    /// Use the full checked receipt, not just the resolved commit pair. Two
    /// branches or two checkouts may currently point at the same commits.
    pub fn profile(&self) -> Reply<serde_json::Value> {
        serde_json::to_value(&self.original.profile).map_err(|_| INVALID)
    }

    /// Block a cooperating desktop's clear/replace through the publication
    /// rename. Keep the expensive analysis outside the critical section.
    pub fn publication_guard(&self) -> Reply<File> {
        directory(self.original.file.parent().ok_or(INVALID)?, true)
    }

    pub fn recheck(&self, profile: &Path, allowed: &[PathBuf]) -> Reply<()> {
        if profile.as_os_str() != self.original.file.as_os_str() || receipt(profile)? != self.original {
            return Err(MOVED);
        }
        let rows = &self.original.profile.repositories;
        check_roots(rows, allowed)?;
        verify(&self.registry, &self.root)?;
        for dep in &self.dependencies { verify(&self.registry, dep)?; }
        check_roots(rows, allowed)?;
        if receipt(profile)? != self.original { return Err(MOVED); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{fs, os::unix::fs::{symlink, PermissionsExt}};

    fn entry(root: &Path) -> Value {
        let m = root.metadata().unwrap();
        json!({
            "path":root, "name":root.file_name().unwrap().to_str().unwrap(),
            "device":m.dev().to_string(), "inode":m.ino().to_string(),
            "branch":"topic/main", "commit":"a".repeat(40)
        })
    }

    fn put(path: &Path, value: &Value) {
        fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, Vec<PathBuf>) {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().canonicalize().unwrap();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
        let roots = vec![parent.join("app"), parent.join("lib")];
        for path in &roots { fs::create_dir_all(path.join(".git")).unwrap(); }
        let profile = parent.join("profile.json");
        put(&profile, &json!({"schema":"triai-selection/1","repositories":[entry(&roots[0]),entry(&roots[1])]}));
        (tmp, profile, roots)
    }

    #[test]
    fn large_profile_needs_a_matching_grant_for_every_entry() {
        let rows: Vec<_> = (1..=1001).map(|i| json!({
            "path":format!("/r/{i}"),"name":i.to_string(),"device":"1","inode":i.to_string(),
            "branch":"main","commit":"b".repeat(40)
        })).collect();
        let bytes = serde_json::to_vec(&json!({"schema":"triai-selection/1","repositories":rows})).unwrap();
        let profile = decode(&bytes).unwrap();
        assert_eq!(profile.repositories.len(), 1001);
        assert_eq!(check_roots(&profile.repositories, &[]), Err(DENIED));
        assert!(decode(br#"{"schema":"triai-selection/1","repositories":[]}"#).is_err());
    }

    #[test]
    fn stdin_must_match_the_whole_ordered_receipt_before_granting() {
        let (_tmp, profile, roots) = fixture();
        let bytes = fs::read(&profile).unwrap();
        let before = initial_receipt(&profile, None::<&[u8]>).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let pretty = serde_json::to_vec_pretty(&value).unwrap();
        assert!(initial_receipt(&profile, Some(pretty.as_slice())).unwrap() == before);
        let mut changed = value.clone();
        changed["repositories"][1]["commit"] = json!("b".repeat(40));
        let mut swapped = value.clone();
        swapped["repositories"].as_array_mut().unwrap().reverse();
        for altered in [changed, swapped] {
            let altered = serde_json::to_vec(&altered).unwrap();
            assert!(matches!(initial_receipt(&profile, Some(altered.as_slice())), Err("STALE")));
        }
        assert!(matches!(load(&profile, &roots[..1], Some(bytes.as_slice())), Err("FORBIDDEN")));
        assert!(matches!(load(&profile, &[], Some(bytes.as_slice())), Err("FORBIDDEN")));
    }

    #[test]
    fn stdin_is_one_strict_bounded_record() {
        let (_tmp, profile, _) = fixture();
        let mut bytes = fs::read(&profile).unwrap();
        let duplicate = String::from_utf8(bytes.clone()).unwrap()
            .replacen('{', r#"{"schema":"triai-selection/1","#, 1);
        let trailing = [bytes.as_slice(), b" {}"].concat();
        for invalid in [b"".as_slice(), b"{}", duplicate.as_bytes(), trailing.as_slice()] {
            assert!(matches!(initial_receipt(&profile, Some(invalid)), Err("BAD_PROFILE")));
        }
        bytes.resize(LIMIT as usize, b' ');
        assert!(initial_receipt(&profile, Some(bytes.as_slice())).is_ok());
        bytes.extend_from_slice(b"       ");
        let mut input = std::io::Cursor::new(bytes);
        assert!(matches!(initial_receipt(&profile, Some(&mut input)), Err("BAD_PROFILE")));
        assert_eq!(input.position(), LIMIT + 1);
    }

    #[test]
    fn only_distinct_ordered_grants_with_exact_native_identities_match() {
        let (_tmp, profile, roots) = fixture();
        let mut read = receipt(&profile).unwrap();
        let rows = &mut read.profile.repositories;
        assert_eq!(check_roots(rows, &roots), Ok(()));
        assert_eq!(check_roots(rows, &[]), Err(DENIED));
        assert_eq!(check_roots(rows, &roots[..1]), Err(DENIED));
        assert_eq!(check_roots(rows, &[roots[1].clone(), roots[0].clone()]), Err(DENIED));
        rows[0].device.insert(0, '0');
        assert_eq!(check_roots(rows, &roots), Err(DENIED));
        rows[0].device.remove(0);
        fs::rename(&roots[1], roots[1].with_file_name("previous")).unwrap();
        fs::create_dir_all(roots[1].join(".git")).unwrap();
        assert_eq!(check_roots(rows, &roots), Err(DENIED));
        let duplicated = decode(&serde_json::to_vec(&json!({
            "schema":"triai-selection/1","repositories":[entry(&roots[0]),entry(&roots[0])]
        })).unwrap()).unwrap();
        assert_eq!(check_roots(&duplicated.repositories, &[roots[0].clone(), roots[0].clone()]), Err(DENIED));
    }

    #[test]
    fn aliased_or_replaced_files_and_exposed_receipts_fail_closed() {
        let (_tmp, profile, roots) = fixture();
        let before = receipt(&profile).unwrap();
        let alias = profile.with_file_name("alias");
        symlink(&profile, &alias).unwrap();
        assert!(receipt(&alias).is_err());
        let other = profile.with_file_name("replacement");
        put(&other, &serde_json::to_value(&before.profile).unwrap());
        fs::rename(other, &profile).unwrap();
        assert!(receipt(&profile).unwrap() != before);
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(receipt(&profile).is_err());
        let root_alias = roots[0].with_file_name("app-alias");
        symlink(&roots[0], &root_alias).unwrap();
        assert!(directory(&root_alias, false).is_err());
    }

    #[test]
    fn strict_record_shape_and_ref_validation_precede_git_reads() {
        let (_tmp, profile, _) = fixture();
        let bytes = fs::read(profile).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        for (key, invalid) in [
            ("branch", json!("../other")), ("branch", json!("refs/heads/main")),
            ("commit", json!("0".repeat(40))), ("name", json!("other")),
            ("path", json!("/tmp/../app")), ("command", json!("read")),
        ] {
            let mut bad = value.clone();
            bad["repositories"][0][key] = invalid;
            assert!(decode(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
        let duplicate = String::from_utf8(bytes).unwrap()
            .replacen('{', r#"{"schema":"triai-selection/1","#, 1);
        assert!(decode(duplicate.as_bytes()).is_err());
        assert!(decode(&vec![b' '; LIMIT as usize + 1]).is_err());
    }
}
