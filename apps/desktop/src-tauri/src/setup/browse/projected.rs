//! Identifier roles from the published desktop syntax inventory. A fresh
//! Git selection, a different slot or an unbound store yields no roles.
use super::Tree;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

type Roles = BTreeMap<(usize, usize), &'static str>;

#[derive(Default)]
pub(super) struct Index(BTreeMap<String, (String, Roles)>);

impl Index {
    pub(super) fn contains(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }

    pub(super) fn roles(&self, path: &str, bytes: &[u8]) -> Option<&Roles> {
        let (hash, roles) = self.0.get(path)?;
        (hash == &format!("{:x}", Sha256::digest(bytes))).then_some(roles)
    }
}

pub(in crate::setup::browse) fn binding(data: &Path) -> Option<Vec<u8>> {
    #[cfg(installed_bootstrap)]
    {
        if !data.is_absolute() {
            return None;
        }
        published::read(&data.join("initial/knowledge"), "selection.sha256", 64).filter(|value| {
            value.len() == 64 && value.iter().all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f'))
        })
    }
    #[cfg(not(installed_bootstrap))]
    {
        let _ = data;
        None
    }
}

pub(super) fn load(data: &Path, profile: &Value, tree: &Tree, workspace: Option<&str>) -> Index {
    #[cfg(installed_bootstrap)]
    {
        published::load(data, profile, tree, workspace).unwrap_or_default()
    }
    #[cfg(not(installed_bootstrap))]
    {
        let _ = (data, profile, tree, workspace);
        Index::default()
    }
}

#[cfg(installed_bootstrap)]
pub(in crate::setup::browse) mod published {
    use super::*;
    use serde::Deserialize;
    use std::io::Read;
    use triai_daemon::selection_binding::{MAX_POLICY, digest_for};

    const RELEASE: &str = "first";
    const MAX_BYTES: usize = 160 * 1024 * 1024;

    #[derive(Deserialize)]
    struct Policy {
        workspace: String,
        replay: bool,
        approved: BTreeMap<String, String>,
        text_search: Vec<Search>,
    }
    #[derive(Deserialize)]
    struct Search {
        release: String,
        spans: Vec<Span>,
    }
    #[derive(Deserialize)]
    struct Span {
        entity: u64,
        object: u64,
        kind: String,
        lo: usize,
        hi: usize,
    }
    // Avoid materializing base64 payloads and unrelated tables. Their wire
    // bytes are covered by the same installed approval digest.
    #[derive(Deserialize)]
    struct Inventory {
        schema: String,
        release: String,
        dictionary: Vec<(u64, String, String)>,
    }

    #[cfg(unix)]
    fn opened(dir: &Path, name: &str, limit: usize) -> Option<std::fs::File> {
        use rustix::{
            fs::{Mode, OFlags, open, openat},
            process::geteuid,
        };
        use std::{fs::File, os::unix::fs::MetadataExt, path::Component};
        let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut parent = File::from(open("/", flags, Mode::empty()).ok()?);
        for part in dir.components().skip(1) {
            let Component::Normal(segment) = part else {
                return None;
            };
            parent = File::from(openat(&parent, segment, flags, Mode::empty()).ok()?);
        }
        let meta = parent.metadata().ok()?;
        if meta.uid() != geteuid().as_raw() || meta.mode() & 0o077 != 0 {
            return None;
        }
        let file = File::from(
            openat(
                &parent,
                name,
                OFlags::NOFOLLOW
                    | OFlags::RDONLY
                    | OFlags::CLOEXEC
                    | OFlags::NONBLOCK
                    | OFlags::NOCTTY,
                Mode::empty(),
            )
            .ok()?,
        );
        let meta = file.metadata().ok()?;
        if !meta.is_file()
            || meta.uid() != geteuid().as_raw()
            || meta.nlink() != 1
            || meta.mode() & 0o022 != 0
            || meta.len() > limit as u64
            || (limit != MAX_BYTES && limit != usize::MAX && meta.mode() & 0o077 != 0)
        {
            return None;
        }
        Some(file)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn opened(dir: &Path, name: &str, limit: usize) -> Option<std::fs::File> {
        use triai_daemon::windows_policy::pin_parent;
        let path = dir.join(name);
        // private_guard limits policy files to 16 MiB. Larger immutable
        // archive objects have a pinned private parent and a content digest.
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        let _pins = pin_parent(dir).ok()?;
        let file = std::fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.len() > limit as u64
        {
            return None;
        }
        Some(file)
    }

    #[cfg(not(any(unix, all(windows, target_arch = "x86_64"))))]
    fn opened(_: &Path, _: &str, _: usize) -> Option<std::fs::File> {
        None
    }

    pub(super) fn read(dir: &Path, name: &str, limit: usize) -> Option<Vec<u8>> {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if limit != MAX_BYTES {
            let (bytes, _, _guard) =
                triai_daemon::windows_policy::private_guard(&dir.join(name)).ok()?;
            return (bytes.len() <= limit).then_some(bytes);
        }
        let file = opened(dir, name, limit)?;
        let size = file.metadata().ok()?.len();
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 == size).then_some(bytes)
    }

    fn sha(value: &str) -> bool {
        value.len() == 64
            && value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }

    fn checked_policy(
        data: &Path,
        profile: &Value,
        grant: Option<&str>,
    ) -> Option<(Policy, Vec<u8>, Vec<u8>)> {
        use crate::setup::bootstrap;
        if !data.is_absolute() || std::env::var_os("TRIAI_INITIAL_HOST").is_some() {
            return None;
        }
        let store = data.join("initial/knowledge");
        let grammar = option_env!("TRIAI_INSTALLED_RESOURCES_SHA256")
            .or(option_env!("TRIAI_LOCAL_GRAMMAR_SHA256"))?;
        let workspace = String::from_utf8(read(&store, "workspace", 256)?).ok()?;
        if grant.is_some_and(|granted| granted != workspace) {
            return None;
        }
        let api = bootstrap::workspace(profile, None).ok()? != workspace;
        if api && bootstrap::workspace(profile, Some(grammar)).ok()? != workspace {
            return None;
        }
        let binding = read(&store, "selection.sha256", 64)?;
        let raw = read(&store, "policy.json", MAX_POLICY)?;
        let receipt = digest_for(profile, &workspace, RELEASE, grammar, &raw, api).ok()?;
        if binding != receipt.as_bytes() {
            return None;
        }
        let policy: Policy = serde_json::from_slice(&raw).ok()?;
        if policy.workspace != workspace || policy.replay || policy.approved.len() != 1 {
            return None;
        }
        let digest = policy.approved.get(RELEASE)?;
        if !sha(digest) {
            return None;
        }
        Some((policy, raw, binding))
    }

    pub(in crate::setup::browse) struct Snapshot {
        pub workspace: String,
        pub policy: Vec<u8>,
        pub binding: Vec<u8>,
        pub digest: String,
        pub object: std::fs::File,
    }

    pub(in crate::setup::browse) fn snapshot(
        data: &Path,
        profile: &Value,
        grant: Option<&str>,
    ) -> Option<Snapshot> {
        let (policy, raw, binding) = checked_policy(data, profile, grant)?;
        let digest = policy.approved.get(RELEASE)?.clone();
        let object = opened(&data.join("initial/knowledge/objects"), &digest, usize::MAX)?;
        Some(Snapshot {
            workspace: policy.workspace,
            policy: raw,
            binding,
            digest,
            object,
        })
    }

    pub(super) fn load(
        data: &Path,
        profile: &Value,
        tree: &Tree,
        grant: Option<&str>,
    ) -> Option<Index> {
        if tree.selection["commit"] != tree.commit {
            return None;
        }
        let mut positions = profile["repositories"]
            .as_array()?
            .iter()
            .enumerate()
            .filter(|(_, row)| *row == &tree.selection);
        let (position, _) = positions.next()?;
        if positions.next().is_some() {
            return None;
        }
        let slot = match position {
            0 => None,
            1 => Some("api".to_string()),
            n => Some(format!("api{n}")),
        };
        let (policy, raw, binding) = checked_policy(data, profile, grant)?;
        if tree
            .scope
            .as_ref()
            .is_some_and(|scope| scope.workspace != policy.workspace)
        {
            return None;
        }
        let store = data.join("initial/knowledge");
        let digest = policy.approved.get(RELEASE)?;
        let [search] = policy.text_search.as_slice() else {
            return None;
        };
        if search.release != RELEASE {
            return None;
        }
        let bytes = read(&store.join("objects"), digest, MAX_BYTES)?;
        if format!("{:x}", Sha256::digest(&bytes)) != *digest {
            return None;
        }
        let archive: Inventory = serde_json::from_slice(&bytes).ok()?;
        if archive.schema != "triai/1" || archive.release != RELEASE {
            return None;
        }
        let mut keys = BTreeMap::new();
        for (id, kind, key) in archive.dictionary {
            if matches!(kind.as_str(), "occurrence" | "blob")
                && keys.insert(id, (kind, key)).is_some()
            {
                return None;
            }
        }
        let mut index = Index::default();
        for span in &search.spans {
            if span.kind != "symbol" || span.hi <= span.lo {
                return None;
            }
            let (kind, key) = keys.get(&span.entity)?;
            let (object_kind, object_key) = keys.get(&span.object)?;
            if kind != "occurrence" || object_kind != "blob" {
                return None;
            }
            let [tag, blob, local]: [String; 3] = serde_json::from_str(key).ok()?;
            if blob != *object_key {
                return None;
            }
            let (mount, path): (Option<String>, Vec<u8>) = serde_json::from_str(&tag).ok()?;
            if mount != slot {
                continue;
            }
            let path = String::from_utf8(path).ok()?;
            if !tree.blobs.contains_key(&path) || !path.ends_with(".cj") && !path.ends_with(".ets")
            {
                continue;
            }
            let [hash]: [String; 1] = serde_json::from_str(&blob).ok()?;
            let [file, lo, hi, role, ordinal]: [String; 5] = serde_json::from_str(&local).ok()?;
            if !sha(&hash)
                || file != "1"
                || lo != span.lo.to_string()
                || hi != span.hi.to_string()
                || ordinal != "0"
            {
                return None;
            }
            let role = match role.as_str() {
                "decl" => "declaration",
                "ref" => "call",
                _ => return None,
            };
            let (expected, roles) = index
                .0
                .entry(path)
                .or_insert_with(|| (hash.clone(), Roles::new()));
            if *expected != hash || roles.insert((span.lo, span.hi), role).is_some() {
                return None;
            }
        }
        if read(&store, "selection.sha256", 64)? != binding
            || read(&store, "policy.json", MAX_POLICY)? != raw
        {
            return None;
        }
        Some(index)
    }
}
