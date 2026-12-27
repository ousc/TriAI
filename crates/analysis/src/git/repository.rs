//! Explicit local grants only. Never discover a parent repository, resolve
//! revspecs, invoke hooks, or read another repository through an alternate.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use triai_core::workspace::{Mount, Revision, Selection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    InvalidSelector,
    UnsafePath,
    InvalidRepository,
    Missing,
    NotCommit,
    InvalidTree,
}

#[derive(Default)]
pub struct Registry {
    roots: BTreeMap<String, PathBuf>,
}

fn safe(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(Error::UnsafePath),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::UnsafePath),
    }
}

pub(crate) fn git_dir(root: &Path) -> Result<PathBuf, Error> {
    if root.canonicalize().map_err(|_| Error::UnsafePath)? != root {
        return Err(Error::UnsafePath);
    }
    let dir = root.join(".git");
    let dir = if safe(&dir)? { dir } else { root.to_owned() };
    if !dir.is_dir() {
        return Err(Error::UnsafePath);
    }
    for part in [
        "HEAD",
        "config",
        "objects",
        "objects/info",
        "objects/pack",
        "refs",
        "refs/heads",
        "packed-refs",
    ] {
        safe(&dir.join(part))?;
    }
    for part in [
        "commondir",
        "objects/info/alternates",
        "objects/info/http-alternates",
        "refs/replace",
    ] {
        if safe(&dir.join(part))? {
            return Err(Error::UnsafePath);
        }
    }
    let pack = dir.join("objects/pack");
    if pack.is_dir() {
        for entry in fs::read_dir(pack).map_err(|_| Error::UnsafePath)? {
            safe(&entry.map_err(|_| Error::UnsafePath)?.path())?;
        }
    }
    Ok(dir)
}

pub(super) fn loose(dir: &Path, id: &str) -> Result<(), Error> {
    let bucket = dir.join("objects").join(&id[..2]);
    safe(&bucket)?;
    safe(&bucket.join(&id[2..]))?;
    Ok(())
}

impl Registry {
    /// Called only by the trusted grant manager with the exact selected root.
    /// A repository ID cannot be silently rebound to a different directory.
    pub fn grant(&mut self, id: &str, root: &Path) -> Result<(), Error> {
        Mount {
            repository: id.into(),
            selection: Selection::Branch("main".into()),
        }
        .validate()
        .map_err(|_| Error::Unauthorized)?;
        let canonical = root.canonicalize().map_err(|_| Error::UnsafePath)?;
        git_dir(&canonical)?;
        if self.roots.get(id).is_some_and(|old| *old != canonical) {
            return Err(Error::Unauthorized);
        }
        self.roots.insert(id.into(), canonical);
        Ok(())
    }

    pub fn revoke(&mut self, id: &str) {
        self.roots.remove(id);
    }

    pub(crate) fn authorized_root(&self,id:&str)->Result<&Path,Error>{
        let root=self.roots.get(id).ok_or(Error::Unauthorized)?;
        git_dir(root)?;
        Ok(root)
    }

    pub fn resolve(&self, mount: &Mount) -> Result<Revision, Error> {
        mount.validate().map_err(|_| Error::InvalidSelector)?;
        let root = self
            .roots
            .get(&mount.repository)
            .ok_or(Error::Unauthorized)?;
        let dir = git_dir(root)?;
        let repo = gix::open_opts(&dir, gix::open::Options::isolated().open_path_as_is(true))
            .map_err(|_| Error::InvalidRepository)?;
        if repo
            .git_dir()
            .canonicalize()
            .map_err(|_| Error::UnsafePath)?
            != dir
        {
            return Err(Error::UnsafePath);
        }
        let id = match &mount.selection {
            Selection::Commit(value) => {
                gix::ObjectId::from_hex(value.as_bytes()).map_err(|_| Error::InvalidSelector)?
            }
            Selection::Branch(name) => {
                let mut path = dir.join("refs/heads");
                for part in name.split('/') {
                    path.push(part);
                    safe(&path)?;
                }
                let refname = format!("refs/heads/{name}");
                let reference = repo
                    .find_reference(refname.as_str())
                    .map_err(|_| Error::Missing)?;
                if reference.name().as_bstr() != refname.as_bytes() {
                    return Err(Error::InvalidSelector);
                }
                // No tag peeling or symbolic ref jumps.
                reference.try_id().ok_or(Error::InvalidSelector)?.detach()
            }
        };
        let commit = id.to_string();
        loose(&dir, &commit)?;
        let object = repo.find_object(id).map_err(|_| Error::Missing)?;
        let parsed = object.try_into_commit().map_err(|_| Error::NotCommit)?;
        parsed.decode().map_err(|_| Error::NotCommit)?;
        if gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Commit, &parsed.data)
            .map_err(|_| Error::NotCommit)?
            != id
        {
            return Err(Error::NotCommit);
        }
        let tree_id = parsed.tree_id().map_err(|_| Error::InvalidTree)?.detach();
        let tree = tree_id.to_string();
        loose(&dir, &tree)?;
        let root_tree = repo
            .find_object(tree_id)
            .map_err(|_| Error::Missing)?
            .try_into_tree()
            .map_err(|_| Error::InvalidTree)?;
        if gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Tree, &root_tree.data)
            .map_err(|_| Error::InvalidTree)?
            != tree_id
        {
            return Err(Error::InvalidTree);
        }
        let parents = parsed.parent_ids().map(|oid| oid.to_string()).collect();
        Ok(Revision {
            commit,
            tree,
            parents,
            changes: BTreeMap::new(),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        process::Command,
        sync::atomic::{AtomicU64, Ordering},
    };
    pub(crate) struct Fixture(pub(crate) PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl Fixture {
        pub(crate) fn new() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "triai-git-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            let repo = Self(path);
            repo.git(&["init", "-q", "-b", "main"]);
            fs::write(repo.0.join("one"), b"content").unwrap();
            repo.git(&["add", "one"]);
            repo
        }
        pub(crate) fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                ])
                .args(args)
                .current_dir(&self.0)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", self.0.join("no-config"))
                .env_remove("GIT_DIR")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_WORK_TREE")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        }
    }
    fn mount(selection: Selection) -> Mount {
        Mount {
            repository: "app".into(),
            selection,
        }
    }
    #[test]
    fn branch_and_tag_names_do_not_alias_and_merge_parents_keep_raw_order() {
        let repo = Fixture::new();
        let tree = repo.git(&["write-tree"]);
        let left = repo.git(&["commit-tree", &tree, "-m", "left"]);
        let right = repo.git(&["commit-tree", &tree, "-m", "right"]);
        let merge = repo.git(&[
            "commit-tree",
            &tree,
            "-p",
            &right,
            "-p",
            &left,
            "-m",
            "merge",
        ]);
        repo.git(&["update-ref", "refs/heads/main", &merge]);
        repo.git(&["update-ref", "refs/tags/main", &left]);
        let mut grants = Registry::default();
        let branch = mount(Selection::Branch("main".into()));
        assert_eq!(grants.resolve(&branch), Err(Error::Unauthorized));
        grants.grant("app", &repo.0).unwrap();
        let pinned = grants.resolve(&branch).unwrap();
        assert_eq!(pinned.commit, merge);
        assert_eq!(pinned.tree, tree);
        assert_eq!(pinned.parents, vec![right, left.clone()]);
        repo.git(&["update-ref", "refs/heads/main", &left]);
        assert_eq!(grants.resolve(&branch).unwrap().commit, left);
        assert_eq!(
            grants.resolve(&mount(Selection::Commit(merge))).unwrap(),
            pinned
        );
        assert_eq!(
            grants.resolve(&mount(Selection::Commit(tree))),
            Err(Error::NotCommit)
        );
        assert_eq!(
            grants.resolve(&mount(Selection::Commit(left[..8].into()))),
            Err(Error::InvalidSelector)
        );
        assert_eq!(
            grants.resolve(&mount(Selection::Commit("a".repeat(40)))),
            Err(Error::Missing)
        );
        grants.revoke("app");
        assert_eq!(grants.resolve(&branch), Err(Error::Unauthorized));
    }
    #[test]
    fn gitfile_and_alternate_are_not_implicit_grants() {
        let repo = Fixture::new();
        let other = Fixture::new();
        let mut grants = Registry::default();
        grants.grant("app", &repo.0).unwrap();
        assert_eq!(grants.grant("app", &other.0), Err(Error::Unauthorized));
        fs::write(
            repo.0.join(".git/objects/info/alternates"),
            other.0.join(".git/objects").to_string_lossy().as_bytes(),
        )
        .unwrap();
        assert_eq!(
            grants.resolve(&mount(Selection::Branch("main".into()))),
            Err(Error::UnsafePath)
        );
        let nested = repo.0.join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(
            nested.join(".git"),
            format!("gitdir: {}\n", other.0.join(".git").display()),
        )
        .unwrap();
        assert_eq!(grants.grant("nested", &nested), Err(Error::UnsafePath));
    }
}
