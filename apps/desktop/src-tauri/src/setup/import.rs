//! Remote sources are approved in native UI. Never reuse a repository's
//! Git configuration, check out a tree, or send the local path to JS.
use super::{InvokeBody, RootIndex, Path, PathBuf, Pending, Reply, Root, Value, record, refs};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, sync::atomic::{AtomicU64, Ordering}};

pub(super) mod fetch;

const BAD: &str = "BAD_REPOSITORY";
const IO: &str = "UNAVAILABLE";
type Items = Vec<(Root, Value)>;

// Enforce the response budget as metadata arrives, before inspecting the
// rest of a large directory or starting another network request.
fn push_item(rows: &mut Items, bytes: &mut usize, item: (Root, Value)) -> Reply<()> {
    let size = serde_json::to_vec(&item.1).map_err(|_| BAD)?.len();
    *bytes += size + usize::from(!rows.is_empty());
    if *bytes > super::MAX_SELECTION_BYTES { return Err("LIMIT"); }
    rows.push(item);
    Ok(())
}

pub(super) enum Source {
    Local(bool),
    Scan,
    Remote(Vec<String>, Option<Pin>),
}

pub(super) struct Pin {
    pub(super) branch: String,
    pub(super) commit: String,
}

impl Pin {
    pub(super) fn decode(fields: &serde_json::Map<String, Value>) -> Reply<Self> {
        use triai_core::workspace::{Mount, Selection};
        let branch = fields.get("branch").and_then(Value::as_str).ok_or("BAD_FRAME")?;
        let commit = fields.get("commit").and_then(Value::as_str).ok_or("BAD_FRAME")?;
        if branch.len() > 255 || branch.trim() != branch || branch.chars().any(|c|
            c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
            || branch.split('/').count() > 32 || commit.len() > 64 || commit.bytes().all(|b| b == b'0')
        {
            return Err("BAD_FRAME");
        }
        for selection in [Selection::Branch(branch.into()), Selection::Commit(commit.into())] {
            Mount { repository: "picker".into(), selection }.validate().map_err(|_| "BAD_FRAME")?;
        }
        Ok(Self { branch: branch.into(), commit: commit.into() })
    }
}

impl Source {
    pub(super) fn decode(body: &InvokeBody) -> Reply<Self> {
        let InvokeBody::Json(Value::Object(fields)) = body else { return Err("BAD_FRAME") };
        if fields.is_empty() { return Ok(Self::Local(false)); }
        let pin = match fields.len() {
            1 => None,
            3 if fields.get("urls").and_then(Value::as_array).is_some_and(|a| a.len() == 1) =>
                Some(Pin::decode(fields)?),
            _ => return Err("BAD_FRAME"),
        };
        if fields.get("scan") == Some(&Value::Bool(true)) { return Ok(Self::Scan); }
        if fields.get("many") == Some(&Value::Bool(true)) { return Ok(Self::Local(true)); }
        let rows = fields.get("urls").and_then(Value::as_array).ok_or("BAD_FRAME")?;
        if rows.is_empty() { return Err("BAD_FRAME"); }
        super::check_payload(rows)?;
        let mut seen = BTreeSet::new();
        let urls = rows.iter().map(|item| {
            let raw = item.as_str().ok_or("BAD_FRAME")?;
            let remote = parse(raw)?;
            if !seen.insert(remote.id) { return Err("DUPLICATE"); }
            Ok(raw.to_owned())
        }).collect::<Reply<Vec<_>>>()?;
        Ok(Self::Remote(urls, pin))
    }
}

struct Remote<'a> {
    url: &'a str,
    ssh: bool,
    name: &'a str,
    id: String,
}

fn part(value: &str) -> bool {
    !value.is_empty() && value.len() <= 255 && !value.starts_with(['-', '.'])
        && !value.ends_with('.') && value.bytes().all(|b|
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn parse(url: &str) -> Reply<Remote<'_>> {
    if url.len() > 1024 || !url.is_ascii() { return Err(BAD); }
    let (ssh, authority, path) = if let Some(rest) = url.strip_prefix("https://") {
        let (host, path) = rest.split_once('/').ok_or(BAD)?;
        (false, host, path)
    } else if let Some(rest) = url.strip_prefix("ssh://") {
        let (host, path) = rest.split_once('/').ok_or(BAD)?;
        (true, host, path)
    } else {
        let (host, path) = url.split_once(':').ok_or(BAD)?;
        if !host.starts_with("git@") { return Err(BAD); }
        (true, host, path)
    };
    let address = match authority.split_once('@') {
        Some((user, host)) if ssh && part(user) && user.len() <= 64 => host,
        Some(_) => return Err(BAD),
        None => authority,
    };
    let host = match address.split_once(':') {
        Some((host, port)) => {
            let number = port.parse::<u16>().map_err(|_| BAD)?;
            if number == 0 || number.to_string() != port { return Err(BAD); }
            host
        }
        None => address,
    };
    if host.len() > 253 || host.split('.').any(|label|
        !part(label) || label.len() > 63 || label.ends_with('-') || label.contains('_'))
        || !path.split('/').all(part) { return Err(BAD); }
    let leaf = path.rsplit('/').next().ok_or(BAD)?;
    let name = leaf.strip_suffix(".git").unwrap_or(leaf);
    if !part(name) { return Err(BAD); }
    #[cfg(windows)]
    if !super::windows_root::valid_part(name) { return Err(BAD); }
    let id = format!("{:x}", Sha256::digest(url.as_bytes()));
    Ok(Remote { url, ssh, name, id })
}

// Only persist a plain network endpoint, never a user name, credential,
// URL parameter, local path, Git helper or arbitrary SSH alias.
pub(super) fn safe_origin(url: &str) -> Option<&str> {
    let url = url.strip_suffix('/').unwrap_or(url);
    let remote = parse(url).ok()?;
    let (host, path) = if let Some(short) = url.strip_prefix("git@") {
        short.split_once(':')?
    } else {
        let (_, rest) = url.split_once("://")?;
        let (authority, path) = rest.split_once('/')?;
        let address = authority.strip_prefix("git@").unwrap_or(authority);
        if address.contains('@') {
            return None;
        }
        (address.split(':').next()?, path)
    };
    let suffix = host.rsplit_once('.')?.1.to_ascii_lowercase();
    if suffix.len() < 2 || !suffix.bytes().all(|b| b.is_ascii_alphabetic())
        || matches!(suffix.as_str(), "local" | "localhost" | "internal" | "lan" | "home" | "arpa" | "invalid" | "localdomain")
        || path.split('/').any(|part| {
            let lower = part.to_ascii_lowercase();
            ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "gitee_pat_", "gitcode_pat_"]
                .iter().any(|prefix| lower.starts_with(*prefix))
        })
    {
        return None;
    }
    Some(remote.url)
}

pub(super) enum Selection {
    Paths(Vec<PathBuf>),
    Scan(PathBuf),
    Remote(PathBuf, Vec<String>, Option<Pin>),
}

fn inspect(path: &Path) -> Reply<(Root, Value)> {
    let root = Root::resolve(path)?;
    let metadata = refs::inspect(&root.path).map_err(|_| BAD)?;
    if Root::resolve(path)? != root { return Err("STALE"); }
    Ok((root, metadata))
}

// Never traverse children of a candidate. The regular local inspector opens
// only its own Git metadata and rejects linked roots, junctions and gitfiles.
fn scan(parent: &Path, pick: &Pending) -> Reply<Items> {
    let base = Root::resolve(parent)?;
    let mut seen = RootIndex::default();
    let mut found = Items::new();
    let mut bytes = 2;
    let mut duplicates = false;
    for entry in fs::read_dir(&base.path).map_err(|_| IO)? {
        drop(pick.current()?);
        let entry = entry.map_err(|_| IO)?;
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) { continue; }
        let (root, metadata) = match inspect(&entry.path()) {
            Ok(item) => item,
            Err(BAD) => continue,
            Err(error) => return Err(error),
        };
        if pick.current()?.index.contains(&root) || seen.contains(&root) {
            duplicates = true;
            continue;
        }
        seen.insert(&root);
        push_item(&mut found, &mut bytes, (root, metadata))?;
    }
    if Root::resolve(parent)? != base { return Err("STALE"); }
    if found.is_empty() {
        return Err(if duplicates { "DUPLICATE" } else { "NO_REPOSITORIES" });
    }
    // The first entry becomes the primary repository, so filesystem enumeration
    // order must not determine the workspace.
    found.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    Ok(found)
}

impl Selection {
    pub(super) fn inspect(self, pick: &Pending) -> Reply<(Items, Option<Batch>)> {
        match self {
            Self::Scan(parent) => Ok((scan(&parent, pick)?, None)),
            Self::Paths(paths) => {
                let mut bytes = 2;
                let mut items = Items::new();
                for path in paths {
                    drop(pick.current()?);
                    push_item(&mut items, &mut bytes, inspect(&path)?)?;
                }
                Ok((items, None))
            }
            Self::Remote(cache, urls, pin) => record::with_imports(&cache, || {
                let base = Root::resolve(&cache)?;
                let imported = pick.current()?.roots.iter()
                    .filter(|(root, _)| root.path.starts_with(&base.path))
                    .filter_map(|(root, _)| root.path.parent()?.file_name()?.to_str().map(str::to_owned))
                    .collect::<BTreeSet<_>>();
                let remotes = urls.iter().map(|url| parse(url)).collect::<Reply<Vec<_>>>()?;
                if remotes.iter().any(|remote| imported.contains(&remote.id)) {
                    return Err("DUPLICATE");
                }
                let batch = Batch::new(&cache)?;
                let mut bytes = 2;
                let mut items = Items::new();
                for remote in remotes {
                    let parent = batch.path.join(&remote.id);
                    let path = parent.join(remote.name);
                    private_dir(&parent)?;
                    private_dir(&path)?;
                    fetch::download(&path, remote, pick, pin.as_ref())?;
                    if let Some(target) = &pin {
                        fetch::pin(&path, target, pick)?;
                    }
                    push_item(&mut items, &mut bytes, inspect(&path)?)?;
                }
                if Root::resolve(&cache)? != base { return Err("STALE"); }
                Ok((items, Some(batch)))
            }),
        }
    }
}

fn private_dir(path: &Path) -> Reply<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).map_err(|_| IO)
}

// Only a directory created exclusively by this attempt can be discarded.
// Successfully accepted sources remain available for revalidation on save.
pub(super) struct Batch {
    path: PathBuf,
    retained: bool,
}

impl Batch {
    fn new(cache: &Path) -> Reply<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| IO)?.as_nanos();
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = cache.join(format!("{now:x}-{serial:x}"));
        private_dir(&path)?;
        Ok(Self { path, retained: false })
    }

    pub(super) fn keep(&mut self) { self.retained = true; }
}

impl Drop for Batch {
    fn drop(&mut self) {
        if !self.retained { let _ = fs::remove_dir_all(&self.path); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_named_remote_transports_with_plain_paths_are_accepted() {
        for (url, ssh) in [
            ("https://git.example.org/org/repo.git", false),
            ("ssh://git@git.example.org:2222/org/repo", true),
            ("git@git.example.org:org/repo.git", true),
        ] {
            let remote = parse(url).unwrap();
            assert_eq!((remote.ssh, remote.name), (ssh, "repo"));
        }
        for url in [
            "file:///tmp/repo", "/tmp/repo", "ext::cmd", "http://example.org/a",
            "https://secret@example.org/repo", "https://example.org/path?token=secret",
            "ssh://-oProxyCommand=x/repo", "ssh://git@example.org:0/a", "git@host:../repo",
            "git@host:repo;cmd", "git@host:org/%2e%2e/a", "ssh://user:password@host/repo",
        ] {
            assert!(parse(url).is_err());
        }
        let url = "git@host:org/repo";
        for body in [
            json!({"many":true,"urls":[url]}), json!({"path":"/tmp"}),
            json!({"urls":[]}), json!({"urls":[url,url]}), json!({"urls":[url, "ext::cmd"]}),
        ] {
            assert!(Source::decode(&InvokeBody::Json(body)).is_err());
        }
    }
}
