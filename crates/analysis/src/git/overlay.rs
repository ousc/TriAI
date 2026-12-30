//! Read the selected commit's tree, not the index. The caller explicitly
//! requests a working-tree overlay; immutable dependency slots stay clean.
use super::repository::{self,Registry};
use cap_std::{ambient_authority,fs::Dir};
use gix::objs::tree::EntryKind;
use std::{collections::BTreeMap,io::Read,path::Path};
use triai_core::workspace::{Change,Mount,Revision};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error {
    Repository(repository::Error),
    InvalidObject,
    Unreadable,
    Unsupported,
    Changed,
}

impl From<repository::Error> for Error{
    fn from(e:repository::Error)->Self{Self::Repository(e)}
}

pub(crate) type Files=BTreeMap<Vec<u8>,Change>;

fn path(prefix:&[u8],component:&[u8])->Result<Vec<u8>,Error>{
    if component.is_empty() || component==b"." || component==b".." || component.contains(&0)
        || component.contains(&b'/') || component.eq_ignore_ascii_case(b".git"){
        return Err(Error::Unsupported);
    }
    let mut bytes=prefix.to_vec();
    if !bytes.is_empty(){bytes.push(b'/');}
    bytes.extend_from_slice(component);
    Ok(bytes)
}

pub(crate) fn baseline(dir:&Path,revision:&Revision)->Result<Files,Error>{
    read_tree(dir,revision,None)
}

/// For tracked-language discovery only. Verify every tree and selected
/// regular blob. A Git link grants no access to the pointed-to repository.
/// Never load unrelated binary blobs just to discard them after discovery.
pub(crate) fn syntax_baseline(dir:&Path,revision:&Revision)->Result<Files,Error>{
    read_tree(dir,revision,Some(&syntax_path))
}

fn syntax_path(path:&[u8])->bool {
    path.ends_with(b".cj") || path.ends_with(b".ets")
}

/// An explicit host grant extends the syntax inventory to regular Markdown
/// blobs in the same pinned trees. Unselected blobs and links are never read.
pub(crate) fn clause_baseline(dir:&Path,revision:&Revision)->Result<Files,Error>{
    read_tree(dir,revision,Some(&|path|syntax_path(path) || path.ends_with(b".md")))
}

/// Walk and authenticate the whole tree, but never open blobs outside the
/// approved regular paths (including symlinks and gitlinks).
pub(crate) fn explicit_baseline(
    dir:&Path,revision:&Revision,paths:Option<&std::collections::BTreeSet<&[u8]>>,
)->Result<Files,Error>{
    read_tree(dir,revision,Some(&|name|paths.is_some_and(|set|set.contains(name))))
}

pub(crate) fn scoped_baseline(dir:&Path,revision:&Revision,dirs:&[String],clauses:bool)->Result<Files,Error>{
    read_scoped_tree(dir,revision,Some(&|path|syntax_path(path) || (clauses && path.ends_with(b".md"))),dirs)
}
fn read_tree(dir:&Path,revision:&Revision,selected:Option<&dyn Fn(&[u8])->bool>)->Result<Files,Error>{
    read_scoped_tree(dir,revision,selected,&[])
}
fn read_scoped_tree(dir:&Path,revision:&Revision,selected:Option<&dyn Fn(&[u8])->bool>,dirs:&[String])->Result<Files,Error>{
    use triai_core::workspace::directories::{includes,descend};
    let repo=gix::open_opts(dir,gix::open::Options::isolated().open_path_as_is(true))
        .map_err(|_|Error::InvalidObject)?;
    let root=gix::ObjectId::from_hex(revision.tree.as_bytes()).map_err(|_|Error::InvalidObject)?;
    let mut pending=vec![(Vec::new(),root)];
    let mut files=Files::new();
    while let Some((prefix,id))=pending.pop(){
        repository::loose(dir,&id.to_string())?;
        let tree=repo.find_object(id).map_err(|_|Error::InvalidObject)?
            .try_into_tree().map_err(|_|Error::InvalidObject)?;
        if gix::objs::compute_hash(repo.object_hash(),gix::objs::Kind::Tree,&tree.data)
            .map_err(|_|Error::InvalidObject)?!=id{return Err(Error::InvalidObject);}
        for entry in tree.iter(){
            let entry=entry.map_err(|_|Error::InvalidObject)?;
            let name=path(&prefix,entry.filename())?;
            let kind=entry.mode().kind();
            let oid=entry.object_id();
            if kind==EntryKind::Tree {
                if descend(dirs,&name){pending.push((name,oid));}
                continue;
            }
            if !includes(dirs,&name){continue;}
            if selected.is_some_and(|accept| !matches!(kind, EntryKind::Blob | EntryKind::BlobExecutable)
                || !accept(&name)) {
                continue;
            }
            if kind==EntryKind::Commit{return Err(Error::Unsupported);}
            repository::loose(dir,&oid.to_string())?;
            let mut blob=entry.object().map_err(|_|Error::InvalidObject)?
                .try_into_blob().map_err(|_|Error::InvalidObject)?;
            let bytes=std::mem::take(&mut blob.data);
            if gix::objs::compute_hash(repo.object_hash(),gix::objs::Kind::Blob,&bytes)
                .map_err(|_|Error::InvalidObject)?!=oid{return Err(Error::InvalidObject);}
            let value=match kind{
                EntryKind::Link=>Change::Symlink(bytes),
                EntryKind::Blob | EntryKind::BlobExecutable=>Change::File{bytes,executable:kind==EntryKind::BlobExecutable},
                _=>return Err(Error::Unsupported),
            };
            if files.insert(name,value).is_some(){return Err(Error::InvalidObject);}
        }
    }
    Ok(files)
}

#[cfg(unix)]
fn executable(meta:&std::fs::Metadata,_:Option<&Change>)->bool{
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
fn executable(_:&std::fs::Metadata,old:Option<&Change>)->bool{
    matches!(old,Some(Change::File{executable:true,..}))
}

fn scan(root:&Path,tracked:&Files)->Result<Files,Error>{
    let dir=Dir::open_ambient_dir(root,ambient_authority()).map_err(|_|Error::Unreadable)?;
    let mut pending=vec![(Vec::new(),dir)];
    let mut current=Files::new();
    while let Some((prefix,dir))=pending.pop(){
        for entry in dir.entries().map_err(|_|Error::Unreadable)?{
            let name=entry.map_err(|_|Error::Changed)?.file_name();
            if prefix.is_empty() && name.as_encoded_bytes().eq_ignore_ascii_case(b".git"){continue;}
            let key=path(&prefix,name.as_encoded_bytes())?;
            let meta=dir.symlink_metadata(&name).map_err(|_|Error::Changed)?;
            if meta.is_dir(){
                let child=dir.open_dir(&name).map_err(|_|Error::Changed)?;
                pending.push((key,child));
                continue;
            }
            let content=if meta.file_type().is_symlink(){
                let link=dir.read_link_contents(&name).map_err(|_|Error::Changed)?;
                Change::Symlink(link.as_os_str().as_encoded_bytes().to_vec())
            }else if meta.is_file(){
                let mut file=dir.open(&name).map_err(|_|Error::Changed)?.into_std();
                let before=file.metadata().map_err(|_|Error::Changed)?;
                if !before.is_file() || before.len()!=meta.len(){return Err(Error::Changed);}
                let mut bytes=Vec::new();
                file.read_to_end(&mut bytes).map_err(|_|Error::Unreadable)?;
                let after=file.metadata().map_err(|_|Error::Changed)?;
                if bytes.len() as u64!=after.len() || before.len()!=after.len()
                    || before.modified().ok()!=after.modified().ok()
                    || before.permissions()!=after.permissions() {return Err(Error::Changed);}
                Change::File{bytes,executable:executable(&after,tracked.get(&key))}
            }else{return Err(Error::Unsupported)};
            if current.insert(key,content).is_some(){return Err(Error::Changed);}
        }
    }
    Ok(current)
}

impl Registry{
    pub fn working_tree(&self,mount:&Mount)->Result<Revision,Error>{
        self.capture_overlay(mount,||{})
    }

    fn capture_overlay(&self,mount:&Mount,mut between:impl FnMut())->Result<Revision,Error>{
        let root=self.authorized_root(&mount.repository)?;
        let git=repository::git_dir(root)?;
        if git==root{return Err(Error::Unsupported);}
        for _ in 0..3 {
            let mut revision=self.resolve(mount)?;
            let original=baseline(&git,&revision)?;
            let first=match scan(root,&original){Err(Error::Changed)=>continue,other=>other?};
            between();
            let second=match scan(root,&original){Err(Error::Changed)=>continue,other=>other?};
            if first!=second || self.resolve(mount)?!=revision{continue;}
            for key in original.keys(){
                if !first.contains_key(key){revision.changes.insert(key.clone(),Change::Delete);}
            }
            for (key,value) in first{
                if original.get(&key)!=Some(&value){revision.changes.insert(key,value);}
            }
            return Ok(revision);
        }
        Err(Error::Changed)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::git::repository::tests::Fixture;
    use std::fs;
    use triai_core::workspace::Selection;
    fn setup()->(Fixture,Registry,Mount){
        let repo=Fixture::new();
        repo.git(&["commit","-q","-m","base"]);
        let mut registry=Registry::default();
        registry.grant("app",&repo.0).unwrap();
        let mount=Mount{repository:"app".into(),selection:Selection::Branch("main".into())};
        (repo,registry,mount)
    }
    #[test]
    fn retry_detects_rewrites_and_preserves_empty_vs_deleted(){
        let (repo,registry,mount)=setup();
        assert!(registry.working_tree(&mount).unwrap().changes.is_empty());
        fs::remove_file(repo.0.join("one")).unwrap();
        fs::write(repo.0.join("empty"),[]).unwrap();
        let mut rounds=0;
        let revision=registry.capture_overlay(&mount,||{
            rounds+=1;
            if rounds==1{fs::write(repo.0.join("other"),b"new").unwrap();}
        }).unwrap();
        assert_eq!(rounds,2);
        assert_eq!(revision.changes[b"one".as_slice()],Change::Delete);
        assert!(matches!(&revision.changes[b"empty".as_slice()],Change::File{bytes,..} if bytes.is_empty()));
        assert!(revision.changes.contains_key(b"other".as_slice()));
        let mut seq=0u8;
        assert_eq!(registry.capture_overlay(&mount,||{
            seq+=1;
            fs::write(repo.0.join("other"),[seq]).unwrap();
        }),Err(Error::Changed));
    }
    #[cfg(unix)]
    #[test]
    fn link_bytes_non_utf8_and_mode_only_changes(){
        use std::os::unix::{ffi::OsStrExt,fs::{PermissionsExt,symlink}};
        let (repo,registry,mount)=setup();
        let fingerprint=||{
            let inputs=triai_core::workspace::Inputs{workspace:"w".into(),root:mount.clone(),
                dependencies:BTreeMap::new(),configuration:b"debug".to_vec(),
                producer:"git/1".into(),coverage:b"src".to_vec()};
            inputs.resolve(|m|registry.working_tree(m).ok()).unwrap().fingerprint()
        };
        let clean=fingerprint();
        fs::set_permissions(repo.0.join("one"),fs::Permissions::from_mode(0o755)).unwrap();
        assert_ne!(fingerprint(),clean);
        let outside=Fixture::new();
        let target=outside.0.join("one");
        symlink(&target,repo.0.join("link")).unwrap();
        fs::write(repo.0.join(std::ffi::OsStr::from_bytes(b"raw-\xff")),b"x").unwrap();
        let revision=registry.working_tree(&mount).unwrap();
        assert_eq!(revision.changes[b"link".as_slice()],Change::Symlink(target.as_os_str().as_bytes().to_vec()));
        assert_eq!(revision.changes[b"one".as_slice()],Change::File{bytes:b"content".to_vec(),executable:true});
        assert!(revision.changes.contains_key(b"raw-\xff".as_slice()));
        fs::remove_file(target).unwrap();
        assert_eq!(registry.working_tree(&mount).unwrap(),revision);
    }
}
