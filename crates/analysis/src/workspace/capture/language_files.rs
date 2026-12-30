//! First-build input discovery over already captured, immutable Git trees.
use super::{Capture, File};
use crate::workspace::sync::Failure;
use triai_core::workspace::Change;

// Bound both retained names and the selected input for later grammar passes.
// The per-file limit matches Tool::replay. Capture already owns the bytes.
pub(super) const MAX_FILES: usize = 4096;
pub(super) const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
pub(super) const MAX_TOTAL_BYTES: usize = 128 * 1024 * 1024;

pub(super) fn safe_path(path: &[u8]) -> bool {
    if path.len() > 4096 {
        return false;
    }
    let Ok(path) = std::str::from_utf8(path) else { return false };
    // Every selected file must be representable by the offline directory.
    path.split('/').count() <= 128 && path.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && part.len() <= 255
            && !part.eq_ignore_ascii_case(".git")
            && !part.contains(['\\', ':', '\u{fffd}'])
            && !part.chars().any(char::is_control)
    })
}

pub(super) fn charge(count: usize, total: usize, size: usize) -> Result<usize, Failure> {
    if count >= MAX_FILES || size > MAX_FILE_BYTES {
        return Err(Failure::Invalid);
    }
    total.checked_add(size).filter(|n| *n <= MAX_TOTAL_BYTES).ok_or(Failure::Invalid)
}

impl Capture {
    /// Root first, then dependency slots, then raw path order within a mount.
    /// Only exact .cj and .ets suffixes are language inputs. Unrelated entries
    /// (including links) are skipped without following them. Never return a
    /// partial list when a selected input is unsafe or the budget is exceeded.
    pub fn language_files(&self, cancelled: &dyn Fn() -> bool) -> Result<Vec<File>, Failure> {
        self.selected_files(false, cancelled)
    }

    pub(in crate::workspace) fn selected_files(
        &self, clauses: bool, cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<File>, Failure> {
        let inputs = self.snapshot.inputs();
        let mounts = std::iter::once((None, &inputs.root))
            .chain(inputs.dependencies.iter().map(|(slot, mount)| (Some(slot.as_str()), mount)));
        let mut selected = Vec::new();
        let mut total = 0;
        for (slot, mount) in mounts {
            if cancelled() { return Err(Failure::Cancelled); }
            let revision = match slot {
                None => self.snapshot.root(),
                Some(name) => self.snapshot.dependency(name).ok_or(Failure::Missing)?,
            };
            if !revision.changes.is_empty() || slot.is_some_and(|name| name.len() > 255) {
                return Err(Failure::Invalid);
            }
            let files = self.trees.get(mount).ok_or(Failure::Missing)?;
            for (path, entry) in files {
                if cancelled() { return Err(Failure::Cancelled); }
                if !path.ends_with(b".cj") && !path.ends_with(b".ets") && !(clauses && path.ends_with(b".md")) {
                    continue;
                }
                let Change::File { bytes, .. } = entry else { return Err(Failure::Invalid) };
                total = charge(selected.len(), total, bytes.len())?;
                if !safe_path(path) || bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
                    return Err(Failure::Invalid);
                }
                selected.push(File { slot: slot.map(str::to_owned), path: path.clone() });
            }
        }
        if cancelled() { return Err(Failure::Cancelled); }
        if selected.is_empty() { return Err(Failure::Missing); }
        Ok(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell,collections::BTreeMap};
    use triai_core::workspace::{Inputs,Mount,Revision,Selection};

    fn sample(dirty: bool) -> Capture {
        let mount = |name:&str| Mount {repository:name.into(),selection:Selection::Commit("a".repeat(40))};
        let root=mount("app");
        let lib=mount("lib");
        let inputs=Inputs{
            workspace:"w".into(),root:root.clone(),dependencies:[("api".into(),lib.clone())].into(),
            configuration:b"debug".to_vec(),producer:"git".into(),coverage:b"selected".to_vec(),
        };
        let snapshot=inputs.resolve(|m|{
            let mut changes=BTreeMap::new();
            if dirty && m==&lib {changes.insert(b"gone.cj".to_vec(),Change::Delete);}
            Some(Revision{commit:"a".repeat(40),tree:"b".repeat(40),parents:vec![],changes})
        }).unwrap();
        Capture {snapshot,trees:[(root,BTreeMap::new()),(lib,BTreeMap::new())].into()}
    }

    fn regular(bytes:&[u8])->Change{Change::File{executable:true,bytes:bytes.to_vec()}}

    #[test]
    fn markdown_only_is_opt_in_and_preserves_mounts(){
        let mut capture=sample(false);
        for files in capture.trees.values_mut(){
            files.insert(b"rules.md".to_vec(),regular(b"# Types"));
            files.insert(b"rules.md.exe".to_vec(),regular(&[0,255]));
        }
        assert_eq!(capture.language_files(&||false),Err(Failure::Missing));
        let selected=capture.selected_files(true,&||false).unwrap();
        assert_eq!(selected,[None,Some("api".to_string())].map(|slot|File{
            slot,path:b"rules.md".to_vec(),
        }));
        assert_eq!(capture.selected_files(true,&||true),Err(Failure::Cancelled));
    }

    #[test]
    fn sorted_mounts_preserve_slot_identity_and_skip_unrelated_entries(){
        let mut capture=sample(false);
        for files in capture.trees.values_mut(){
            files.insert(b"shared.ets".to_vec(),regular(b"shared"));
            files.insert("源码/入口.cj".as_bytes().to_vec(),regular("蜜".as_bytes()));
            files.insert(b"unused.cj.txt".to_vec(),regular(&[0,255]));
            files.insert(b"README".to_vec(),Change::Symlink(b"shared.ets".to_vec()));
        }
        let files=capture.language_files(&||false).unwrap();
        let expected=[None,Some("api")].into_iter().flat_map(|slot|{
            ["shared.ets","源码/入口.cj"].into_iter().map(move|path|File{
                slot:slot.map(str::to_owned),path:path.as_bytes().to_vec(),
            })
        }).collect::<Vec<_>>();
        assert_eq!(files,expected);
        let calls=Cell::new(0);
        assert_eq!(capture.language_files(&||{
            calls.set(calls.get()+1);
            calls.get()>=4
        }),Err(Failure::Cancelled));
    }

    #[test]
    fn missing_dirty_and_invalid_inputs_never_yield_partial_success(){
        let mut capture=sample(false);
        assert_eq!(capture.language_files(&||false),Err(Failure::Missing));
        assert_eq!(capture.language_files(&||true),Err(Failure::Cancelled));
        assert_eq!(sample(true).language_files(&||false),Err(Failure::Invalid));
        let root=capture.snapshot.inputs().root.clone();
        capture.trees.get_mut(&root).unwrap().insert(b"a.cj".to_vec(),regular(b"ok"));
        assert_eq!(capture.language_files(&||false).unwrap().len(),1);
        capture.trees.get_mut(&root).unwrap().insert(b"z/../x.cj".to_vec(),regular(b"ok"));
        assert_eq!(capture.language_files(&||false),Err(Failure::Invalid));
        capture.trees.get_mut(&root).unwrap().remove(b"z/../x.cj".as_slice());
        for invalid in [Change::Symlink(b"a.cj".to_vec()),Change::Delete,regular(&[255]),regular(b"a\0b")]{
            capture.trees.get_mut(&root).unwrap().insert(b"z.ets".to_vec(),invalid);
            assert_eq!(capture.language_files(&||false),Err(Failure::Invalid));
        }
    }

    #[test]
    fn directory_and_input_limits_reject_without_allocating_large_blobs(){
        for path in [b"/x.cj".as_slice(),b"a//x.cj",b"a/../x.cj",b"./x.cj",b".GiT/x.cj",
            b"a:x.cj",b"a\\x.cj",b"a\nx.cj",b"\xff.cj","\u{fffd}.ets".as_bytes()]{
            assert!(!safe_path(path));
        }
        assert!(!safe_path(format!("{}x.cj","a/".repeat(128)).as_bytes()));
        assert!(!safe_path(format!("{}.ets","a".repeat(252)).as_bytes()));
        let segment=format!("{}/","a".repeat(127));
        assert!(!safe_path(format!("{}x.cj",segment.repeat(32)).as_bytes()));
        assert_eq!(charge(MAX_FILES-1,MAX_FILE_BYTES,MAX_FILE_BYTES),Ok(MAX_TOTAL_BYTES));
        assert_eq!(charge(MAX_FILES,0,0),Err(Failure::Invalid));
        assert_eq!(charge(0,0,MAX_FILE_BYTES+1),Err(Failure::Invalid));
        assert_eq!(charge(1,MAX_TOTAL_BYTES,1),Err(Failure::Invalid));
        assert_eq!(charge(1,usize::MAX,1),Err(Failure::Invalid));
    }
}
