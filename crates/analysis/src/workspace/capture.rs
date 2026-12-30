//! File contents for an already observed snapshot. Reopening a branch after
//! publication is never a substitute for the selected commit and overlay.
mod language_files;
mod structure;
pub use structure::{structural_path,structural_coverage};
pub(crate) use structure::structural_profile;

use crate::git::{overlay,repository::{self,Registry}};
use sha2::{Digest,Sha256};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::{
    incremental::impact::{self,Input,Manifest},
    workspace::{Change,Mount,Revision,Selection,Snapshot},
};

#[derive(Debug,PartialEq,Eq)]
pub enum Error {
    Repository(repository::Error),
    Tree(overlay::Error),
    Mismatch,
    MissingSource,
    InvalidScope,
}

#[derive(Debug,Clone,PartialEq,Eq,PartialOrd,Ord)]
pub struct File {
    pub slot:Option<String>,
    pub path:Vec<u8>,
}

pub struct Producer {
    pub name:String,
    pub version:String,
    pub files:BTreeSet<File>,
    pub slots:BTreeSet<String>,
    pub uses_configuration:bool,
}

#[derive(Debug)]
pub struct Capture {
    snapshot:Snapshot,
    trees:BTreeMap<Mount,overlay::Files>,
}

fn digest(data:&[u8])->String{format!("{:x}",Sha256::digest(data))}

#[derive(Clone,Copy)]
pub(super) enum Sources<'a> {
    All, Syntax, Clauses,
    Scoped(&'a BTreeMap<String,Vec<String>>,bool),
    Explicit(&'a BTreeMap<&'a Mount,BTreeSet<&'a [u8]>>),
}

fn load(registry:&Registry,mount:&Mount,revision:&Revision,sources:Sources<'_>)->Result<overlay::Files,Error>{
    let pinned=Mount{repository:mount.repository.clone(),selection:Selection::Commit(revision.commit.clone())};
    let checked=registry.resolve(&pinned).map_err(Error::Repository)?;
    if checked.tree!=revision.tree || checked.parents!=revision.parents{return Err(Error::Mismatch);}
    let root=registry.authorized_root(&pinned.repository).map_err(Error::Repository)?;
    let dir=repository::git_dir(root).map_err(Error::Repository)?;
    if !matches!(sources,Sources::All) {
        if !revision.changes.is_empty() { return Err(Error::InvalidScope); }
        if let Sources::Scoped(scopes,clauses)=sources {
            let dirs=scopes.get(&mount.repository).ok_or(Error::InvalidScope)?;
            return overlay::scoped_baseline(&dir,&checked,dirs,clauses).map_err(Error::Tree);
        }
        if let Sources::Explicit(paths)=sources {
            return overlay::explicit_baseline(&dir,&checked,paths.get(mount)).map_err(Error::Tree);
        }
        let baseline=if matches!(sources,Sources::Clauses) {
            overlay::clause_baseline
        }else{
            overlay::syntax_baseline
        };
        return baseline(&dir,&checked).map_err(Error::Tree);
    }
    let mut files=overlay::baseline(&dir,&checked).map_err(Error::Tree)?;
    for (path,change) in &revision.changes{
        match change{
            Change::Delete=>{files.remove(path);}
            other=>{files.insert(path.clone(),other.clone());}
        }
    }
    Ok(files)
}

impl Capture {
    pub fn from_snapshot(registry:&Registry,snapshot:Snapshot)->Result<Self,Error>{
        Self::read(registry,snapshot,false)
    }

    pub(super) fn read(registry:&Registry,snapshot:Snapshot,syntax_only:bool)->Result<Self,Error>{
        Self::read_selected(registry,snapshot,if syntax_only{Sources::Syntax}else{Sources::All})
    }

    pub(super) fn read_selected(registry:&Registry,snapshot:Snapshot,sources:Sources<'_>)->Result<Self,Error>{
        let inputs=snapshot.inputs();
        let mut trees=BTreeMap::new();
        trees.insert(inputs.root.clone(),load(registry,&inputs.root,snapshot.root(),sources)?);
        for (slot,mount) in &inputs.dependencies {
            if !trees.contains_key(mount){
                let rev=snapshot.dependency(slot).ok_or(Error::MissingSource)?;
                trees.insert(mount.clone(),load(registry,mount,rev,sources)?);
            }
        }
        Ok(Self{snapshot,trees})
    }

    pub fn snapshot(&self)->&Snapshot{&self.snapshot}

    /// Keep the verified revision bindings while releasing captured file bytes.
    pub(super) fn into_snapshot(self)->Snapshot{self.snapshot}

    pub fn source(&self,slot:Option<&str>,path:&[u8])->Option<&[u8]>{
        let inputs=self.snapshot.inputs();
        let mount=match slot{None=>&inputs.root,Some(name)=>inputs.dependencies.get(name)?};
        match self.trees.get(mount)?.get(path)?{
            Change::File{bytes,..}=>Some(bytes),
            Change::Symlink(_)|Change::Delete=>None,
        }
    }

    /// Include only dependencies declared by each producer. Missing inputs
    /// fail the entire pass so downstream callers cannot mistake gaps for an
    /// empty yet complete producer manifest.
    pub fn manifests(&self,producers:&[Producer])->Result<BTreeMap<String,Option<Manifest>>,Error>{
        let mut complete=BTreeMap::new();
        let inputs=self.snapshot.inputs();
        for producer in producers{
            if producer.name.trim().is_empty() || producer.version.trim().is_empty() ||
                complete.contains_key(&producer.name) || producer.files.is_empty(){
                return Err(Error::InvalidScope);
            }
            let mut m=Manifest::new();
            m.insert((Input::Producer,"version".into()),producer.version.clone());
            m.insert((Input::Producer,"workspace".into()),digest(&serde_json::to_vec(&(
                &inputs.workspace,&inputs.producer,&inputs.coverage)).map_err(|_|Error::InvalidScope)?));
            if producer.uses_configuration {
                m.insert((Input::Build,"config".into()),digest(&inputs.configuration));
            }
            let mut slots=producer.slots.clone();
            for file in &producer.files {
                let bytes=self.source(file.slot.as_deref(),&file.path).ok_or(Error::MissingSource)?;
                let mount=match &file.slot{
                    None=>&inputs.root,
                    Some(slot)=>{
                        slots.insert(slot.clone());
                        inputs.dependencies.get(slot).ok_or(Error::MissingSource)?
                    }
                };
                let mode=matches!(self.trees[mount][&file.path],Change::File{executable:true,..});
                let name=serde_json::to_string(&(&file.slot,&file.path)).map_err(|_|Error::InvalidScope)?;
                let commit=if file.slot.is_none(){Some(&self.snapshot.root().commit)}else{None};
                let source=serde_json::to_vec(&(mount,commit,mode,digest(bytes))).map_err(|_|Error::InvalidScope)?;
                m.insert((Input::Source,name),digest(&source));
            }
            for slot in slots {
                let mount=inputs.dependencies.get(&slot).ok_or(Error::MissingSource)?;
                let rev=self.snapshot.dependency(&slot).ok_or(Error::MissingSource)?;
                let bytes=serde_json::to_vec(&(mount,rev)).map_err(|_|Error::InvalidScope)?;
                m.insert((Input::Dependency,slot),digest(&bytes));
            }
            complete.insert(producer.name.clone(),Some(m));
        }
        Ok(complete)
    }

    pub fn affected(&self,previous:&Self,producers:&[Producer])->Result<BTreeSet<String>,Error>{
        if previous.snapshot.inputs().workspace!=self.snapshot.inputs().workspace{return Err(Error::Mismatch);}
        Ok(impact::affected(&previous.manifests(producers)?,&self.manifests(producers)?))
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::git::repository::tests::Fixture;
    use triai_core::workspace::Inputs;
    use std::fs;

    fn inputs(config:u8)->Inputs{
        let mount=|repository:&str|Mount{repository:repository.into(),selection:Selection::Branch("main".into())};
        Inputs{workspace:"ws".into(),root:mount("app"),dependencies:[("util".into(),mount("lib"))].into(),
            configuration:vec![config],coverage:b"files".to_vec(),producer:"git/1".into()}
    }
    fn producer(name:&str,config:bool,dependency:bool)->Producer{
        Producer{name:name.into(),version:"1".into(),files:BTreeSet::from([File{slot:None,path:b"one".to_vec()}]),
            slots:if dependency{BTreeSet::from(["util".into()])}else{BTreeSet::new()},uses_configuration:config}
    }
    #[test]
    fn load_selected_bytes_after_branch_moves_and_scope_changes(){
        let root=Fixture::new();
        let dep=Fixture::new();
        let mut registry=Registry::default();
        for (name,repo) in [("app",&root),("lib",&dep)]{
            repo.git(&["commit","-q","-m","base"]);
            registry.grant(name,&repo.0).unwrap();
        }
        fs::write(root.0.join("one"),b"draft").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dep.0.join("one"),root.0.join("alias")).unwrap();
        let scan=|option| inputs(option).resolve(|mount|{
            if mount.repository=="app"{registry.working_tree(mount).ok()}else{registry.resolve(mount).ok()}
        }).unwrap();
        let pinned=scan(1);
        fs::write(dep.0.join("one"),b"updated").unwrap();
        dep.git(&["commit","-q","-a","-m","update"]);
        let old=Capture::from_snapshot(&registry,pinned).unwrap();
        assert_eq!(old.source(None,b"one"),Some(b"draft".as_slice()));
        assert_eq!(old.source(Some("util"),b"one"),Some(b"content".as_slice()));
        assert_eq!(old.source(Some("unknown"),b"one"),None);
        #[cfg(unix)]
        assert_eq!(old.source(None,b"alias"),None);
        let newer=Capture::from_snapshot(&registry,scan(1)).unwrap();
        assert_eq!(newer.source(Some("util"),b"one"),Some(b"updated".as_slice()));
        let producers=[producer("compile",false,true),producer("flags",true,false)];
        assert!(old.affected(&old,&producers).unwrap().is_empty());
        assert_eq!(newer.affected(&old,&producers).unwrap(),BTreeSet::from(["compile".to_owned()]));
        let changed=Capture::from_snapshot(&registry,scan(2)).unwrap();
        assert_eq!(changed.affected(&newer,&producers).unwrap(),BTreeSet::from(["flags".to_owned()]));
        fs::remove_file(root.0.join("one")).unwrap();
        let lost=Capture::from_snapshot(&registry,scan(2)).unwrap();
        assert_eq!(lost.manifests(&producers),Err(Error::MissingSource));
    }
}
