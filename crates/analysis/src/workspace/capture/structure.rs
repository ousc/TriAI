//! Opt-in deterministic inventory selection. Selection is local to a pinned
//! tree. Neither filenames nor repository contents can enable this policy.
use super::{
    Capture, File,
    language_files::{MAX_FILES, MAX_TOTAL_BYTES, charge, safe_path},
};
use crate::{
    git::repository::{self, Registry},
    workspace::sync::Failure,
};
use gix::objs::tree::EntryKind;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub fn structural_path(path: &[u8]) -> bool {
    let Ok(path) = std::str::from_utf8(path) else {
        return false;
    };
    let name = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    name == "cmakelists.txt"
        || name.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext,
                "c" | "cc"
                    | "cpp"
                    | "cxx"
                    | "h"
                    | "hh"
                    | "hpp"
                    | "hxx"
                    | "inc"
                    | "td"
                    | "m"
                    | "mm"
                    | "rs"
                    | "java"
                    | "kt"
                    | "ll"
                    | "s"
                    | "asm"
                    | "cmake"
            )
        })
}

const PREFIX: &[u8] = b"tracked-structure/1:";
pub fn structural_coverage(files: &[File]) -> Vec<u8> {
    let mut digest = Sha256::new();
    for file in files
        .iter()
        .filter(|f| structural_path(&f.path))
        .collect::<BTreeSet<_>>()
    {
        let slot = file.slot.as_deref().unwrap_or("");
        digest.update((slot.len() as u64).to_be_bytes());
        digest.update(slot.as_bytes());
        digest.update((file.path.len() as u64).to_be_bytes());
        digest.update(&file.path);
    }
    let mut pin = PREFIX.to_vec();
    pin.extend_from_slice(&digest.finalize());
    pin
}
pub(crate) fn structural_profile(coverage: &[u8]) -> bool {
    coverage
        .strip_prefix(PREFIX)
        .is_some_and(|bytes| bytes.len() == 32)
}

impl Capture {
    pub(in crate::workspace) fn check_structure_budget(
        &self,
        files: &[File],
    ) -> Result<usize, Failure> {
        let mut used = 0;
        for (i, f) in files.iter().enumerate() {
            let data = self
                .source(f.slot.as_deref(), &f.path)
                .ok_or(Failure::Missing)?;
            if !safe_path(&f.path) || data.contains(&0) || std::str::from_utf8(data).is_err() {
                return Err(Failure::Invalid);
            }
            used = charge(i, used, data.len())?;
        }
        Ok(used)
    }

    // Keep the original grammar/document selection intact. Optional evidence
    // uses only its remaining slots/bytes. Track no more than a bounded set
    // of candidate names, even when the tree has millions of entries.
    #[cfg(test)]
    pub(in crate::workspace) fn extend_structure(&self,registry:&Registry,files:&mut Vec<File>,cancelled:&dyn Fn()->bool)->Result<(),Failure>{
        self.extend_scoped(registry,files,cancelled,&Default::default())
    }
    pub(in crate::workspace) fn extend_scoped(
        &self,
        registry: &Registry,
        files: &mut Vec<File>,
        cancelled: &dyn Fn() -> bool,
        scopes: &std::collections::BTreeMap<String,Vec<String>>,
    ) -> Result<(), Failure> {
        let mut used = self.check_structure_budget(files)?;
        let inputs = self.snapshot().inputs();
        let mut remaining = 1 + inputs.dependencies.len();
        for (slot, mount) in std::iter::once((None, &inputs.root)).chain(
            inputs
                .dependencies
                .iter()
                .map(|(s, m)| (Some(s.as_str()), m)),
        ) {
            let dirs=scopes.get(&mount.repository).map(Vec::as_slice).unwrap_or_default();
            let limit = files.len() + (MAX_FILES - files.len()).div_ceil(remaining);
            let bytes = used + (MAX_TOTAL_BYTES - used).div_ceil(remaining);
            remaining -= 1;
            if limit == files.len() || used == bytes {
                break;
            }
            let revision = match slot {
                None => self.snapshot().root(),
                Some(s) => self.snapshot().dependency(s).ok_or(Failure::Missing)?,
            };
            let root = registry
                .authorized_root(&mount.repository)
                .map_err(|_| Failure::Unauthorized)?;
            let dir = repository::git_dir(root).map_err(|_| Failure::Unauthorized)?;
            let repo = gix::open_opts(&dir, gix::open::Options::isolated().open_path_as_is(true))
                .map_err(|_| Failure::Build)?;
            let mut pending = vec![(
                Vec::<u8>::new(),
                gix::ObjectId::from_hex(revision.tree.as_bytes()).map_err(|_| Failure::Invalid)?,
            )];
            let mut names = BTreeSet::new();
            while let Some((prefix, id)) = pending.pop() {
                if cancelled() {
                    return Err(Failure::Cancelled);
                }
                repository::loose(&dir, &id.to_string()).map_err(|_| Failure::Unauthorized)?;
                let tree = repo
                    .find_object(id)
                    .map_err(|_| Failure::Build)?
                    .try_into_tree()
                    .map_err(|_| Failure::Build)?;
                if gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Tree, &tree.data)
                    .map_err(|_| Failure::Build)?
                    != id
                {
                    return Err(Failure::Build);
                }
                for entry in tree.iter() {
                    let entry = entry.map_err(|_| Failure::Build)?;
                    let mut path = prefix.clone();
                    if !path.is_empty() {
                        path.push(b'/')
                    }
                    path.extend_from_slice(entry.filename());
                    if !safe_path(&path) {
                        continue;
                    }
                    let kind = entry.mode().kind();
                    if kind == EntryKind::Tree {
                        if triai_core::workspace::directories::descend(dirs,&path){
                            pending.push((path, entry.object_id()));
                        }
                        continue;
                    }
                    if !matches!(kind, EntryKind::Blob | EntryKind::BlobExecutable)
                        || !triai_core::workspace::directories::includes(dirs,&path)
                        || !structural_path(&path)
                    {
                        continue;
                    }
                    let aux = path.split(|&b| b == b'/').any(|s| {
                        matches!(
                            s,
                            b"tests" | b"test" | b"unittests" | b"examples" | b"benchmarks"
                        )
                    });
                    let declaration = path.ends_with(b".td") || path.ends_with(b".inc");
                    names.insert((aux, !declaration, path, entry.object_id()));
                    if names.len() > MAX_FILES * 2 {
                        names.pop_last();
                    }
                }
            }
            for (_, _, path, id) in names {
                if cancelled() {
                    return Err(Failure::Cancelled);
                }
                if files.len() >= limit || used >= bytes {
                    break;
                }
                repository::loose(&dir, &id.to_string()).map_err(|_| Failure::Unauthorized)?;
                let header = repo.find_header(id).map_err(|_| Failure::Build)?;
                if header.size() > (bytes - used) as u64 {
                    continue;
                }
                let Ok(next) = charge(files.len(), used, header.size() as usize) else {
                    continue;
                };
                let blob = repo
                    .find_object(id)
                    .map_err(|_| Failure::Build)?
                    .try_into_blob()
                    .map_err(|_| Failure::Build)?;
                if blob.data.len() as u64 != header.size()
                    || gix::objs::compute_hash(
                        repo.object_hash(),
                        gix::objs::Kind::Blob,
                        &blob.data,
                    )
                    .map_err(|_| Failure::Build)?
                        != id
                {
                    return Err(Failure::Build);
                }
                if blob.data.contains(&0) || std::str::from_utf8(&blob.data).is_err() {
                    continue;
                }
                files.push(File {
                    slot: slot.map(str::to_owned),
                    path,
                });
                used = next;
            }
        }
        files.sort();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::repository::tests::Fixture;
    use triai_core::workspace::{Inputs, Mount, Selection};

    #[test]
    fn directory_scope_applies_before_language_and_structural_budgets() {
        let root = Fixture::new();
        for dir in ["lib", "lib-old", "debug/source", "debug/test"] {
            let path = root.0.join(dir);
            std::fs::create_dir_all(&path).unwrap();
            for name in ["main.cj", "doc.md", "impl.cpp"] {
                std::fs::write(path.join(name), name).unwrap();
            }
        }
        root.git(&["add", "."]);
        root.git(&["commit", "-qm", "scope"]);
        let mut registry = Registry::default();
        registry.grant("app", &root.0).unwrap();
        let inputs = Inputs {
            workspace: "w".into(),
            root: Mount {
                repository: "app".into(),
                selection: Selection::Commit(root.git(&["rev-parse", "HEAD"])),
            },
            dependencies: Default::default(),
            configuration: b"demo".to_vec(),
            producer: "syntax".into(),
            coverage: b"syntax".to_vec(),
        };
        let run = |dirs: Vec<String>| {
            let scopes = std::collections::BTreeMap::from([("app".into(), dirs)]);
            let snapshot = inputs.clone().resolve(|m| registry.resolve(m).ok()).unwrap();
            let tree = Capture::read_selected(&registry, snapshot,
                super::super::Sources::Scoped(&scopes,true)).unwrap();
            assert!(tree.source(None, b"lib-old/doc.md").is_none());
            assert!(tree.source(None, b"debug/test/main.cj").is_none());
            let mut files=tree.selected_files(true,&||false).unwrap();
            tree.extend_scoped(&registry,&mut files,&||false,&scopes).unwrap();
            files
        };
        let both=run(vec!["lib".into(),"debug/source".into()]);
        assert_eq!(both.len(),6);
        let one=run(vec!["lib".into()]);
        assert_eq!(one.len(),3);
        assert!(one.iter().all(|f|f.path.starts_with(b"lib/")));
        assert_ne!(structural_coverage(&both),structural_coverage(&one));
        assert_eq!(both,run(vec!["debug/source".into(),"lib".into()]));
    }

    #[test]
    fn pinned_structure_is_separate_from_syntax_and_markdown() {
        let root = Fixture::new();
        for name in [
            "main.cj",
            "doc.md",
            "types.h",
            "ops.td",
            "main.cpp",
            "main.cpp.old",
        ] {
            std::fs::write(root.0.join(name), name).unwrap();
        }
        std::fs::write(root.0.join("binary.h"), [255, 0]).unwrap();
        root.git(&["add", "."]);
        root.git(&["commit", "-qm", "inputs"]);
        let mut registry = Registry::default();
        registry.grant("app", &root.0).unwrap();
        let snapshot = Inputs {
            workspace: "w".into(),
            root: Mount {
                repository: "app".into(),
                selection: Selection::Commit(root.git(&["rev-parse", "HEAD"])),
            },
            dependencies: Default::default(),
            configuration: b"demo".to_vec(),
            producer: "syntax".into(),
            coverage: b"syntax".to_vec(),
        }
        .resolve(|m| registry.resolve(m).ok())
        .unwrap();
        let tree =
            Capture::read_selected(&registry, snapshot, super::super::Sources::Syntax).unwrap();
        let mut files = tree.language_files(&|| false).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(
            tree.extend_structure(&registry, &mut files, &|| true),
            Err(Failure::Cancelled)
        );
        tree.extend_structure(&registry, &mut files, &|| false)
            .unwrap();
        assert_eq!(
            files
                .iter()
                .map(|f| std::str::from_utf8(&f.path).unwrap())
                .collect::<Vec<_>>(),
            ["main.cj", "main.cpp", "ops.td", "types.h"]
        );
        let pin = structural_coverage(&files);
        files.reverse();
        assert_eq!(pin, structural_coverage(&files));
        files[0].slot = Some("api".into());
        assert_ne!(pin, structural_coverage(&files));
    }
}
