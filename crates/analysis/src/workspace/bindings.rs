//! Compile directed mount requests before resolving any revision. A slot is
//! local to one workspace and points to exactly one requested mount.
use crate::git::repository::{self,Registry};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::workspace::{Inputs,Mount,Snapshot};

#[derive(Debug,Clone)]
pub struct Binding {
    pub workspace:String,
    /// None is the workspace root. Otherwise the requiring mount's slot.
    pub from:Option<String>,
    pub slot:String,
    pub target:Mount,
}

#[derive(Debug,PartialEq,Eq)]
pub enum Error {
    WrongWorkspace,
    InvalidInput,
    Duplicate(String),
    UnknownSource(String),
    Resolution{slot:Option<String>,cause:repository::Error},
    Moved(Option<String>),
}

#[derive(Debug)]
pub struct Locked {
    pub snapshot:Snapshot,
    pub from:BTreeMap<String,Option<String>>,
}

impl Locked {
    /// Include removed slots and changed selectors even if they currently
    /// happen to resolve to the same revision.
    pub fn changed(&self,next:&Self)->Result<BTreeSet<String>,Error>{
        let a=self.snapshot.inputs();
        let b=next.snapshot.inputs();
        if a.workspace!=b.workspace{return Err(Error::WrongWorkspace);}
        Ok(a.dependencies.keys().chain(b.dependencies.keys()).filter(|slot|{
            self.from.get(*slot)!=next.from.get(*slot)
                || a.dependencies.get(*slot)!=b.dependencies.get(*slot)
                || self.snapshot.dependency(slot)!=next.snapshot.dependency(slot)
        }).cloned().collect())
    }
}

pub fn resolve(registry:&Registry,mut inputs:Inputs,bindings:impl IntoIterator<Item=Binding>)
    ->Result<Locked,Error>{
    let mut from:BTreeMap<_,_>=inputs.dependencies.keys().cloned().map(|s|(s,None)).collect();
    for binding in bindings {
        if binding.workspace !=inputs.workspace{return Err(Error::WrongWorkspace);}
        if from.insert(binding.slot.clone(),binding.from).is_some(){return Err(Error::Duplicate(binding.slot));}
        inputs.dependencies.insert(binding.slot,binding.target);
    }
    for source in from.values().flatten(){
        if !from.contains_key(source){return Err(Error::UnknownSource(source.clone()));}
    }
    inputs.validate().map_err(|_|Error::InvalidInput)?;
    // The graph is build input. Redirecting an edge cannot reuse a fingerprint
    // just because the flat set of target revisions is unchanged.
    inputs.configuration=serde_json::to_vec(&("bindings/1",&inputs.configuration,&from))
        .map_err(|_|Error::InvalidInput)?;
    let mut pinned=BTreeMap::new();
    let mounts=std::iter::once((None,&inputs.root))
        .chain(inputs.dependencies.iter().map(|(slot,mount)|(Some(slot.clone()),mount)));
    for (slot,mount) in mounts.clone(){
        if !pinned.contains_key(mount) {
            let revision=registry.resolve(mount).map_err(|cause|Error::Resolution{slot,cause})?;
            pinned.insert(mount.clone(),revision);
        }
    }
    for (slot,mount) in mounts {
        let observed=registry.resolve(mount).map_err(|cause|Error::Resolution{slot:slot.clone(),cause})?;
        if pinned.get(mount)!=Some(&observed){return Err(Error::Moved(slot));}
    }
    let snapshot=inputs.resolve(|mount|pinned.get(mount).cloned()).map_err(|_|Error::InvalidInput)?;
    Ok(Locked{snapshot,from})
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::git::repository::tests::Fixture;
    use triai_core::workspace::Selection;
    fn branch(repo:&str,name:&str)->Mount{
        Mount{repository:repo.into(),selection:Selection::Branch(name.into())}
    }
    fn setup()->Inputs{
        Inputs{workspace:"w".into(),root:branch("app","main"),dependencies:BTreeMap::new(),
            configuration:b"debug".to_vec(),coverage:b"src".to_vec(),producer:"git/1".into()}
    }
    fn slot(name:&str,target:Mount)->Binding{
        Binding{workspace:"w".into(),from:None,slot:name.into(),target}
    }
    #[test]
    fn one_moving_slot_does_not_rebind_a_pinned_dependency(){
        let root=Fixture::new();
        root.git(&["commit","-q","-m","root"]);
        let lib=Fixture::new();
        lib.git(&["commit","-q","-m","stable"]);
        let first=lib.git(&["rev-parse","HEAD"]);
        lib.git(&["commit","-q","--allow-empty","-m","next"]);
        let mut registry=Registry::default();
        registry.grant("app",&root.0).unwrap();
        registry.grant("lib",&lib.0).unwrap();
        let old=slot("old",Mount{repository:"lib".into(),selection:Selection::Commit(first.clone())});
        let mut latest=slot("next",branch("lib","main"));
        latest.from=Some("old".into());
        let a=resolve(&registry,setup(),[old.clone(),latest.clone()]).unwrap();
        assert_eq!(a.snapshot.dependency("old").unwrap().commit,first);
        assert_ne!(a.snapshot.dependency("next").unwrap().commit,first);
        lib.git(&["commit","-q","--allow-empty","-m","later"]);
        let b=resolve(&registry,setup(),[latest.clone(),old.clone()]).unwrap();
        assert_eq!(a.changed(&b).unwrap(),BTreeSet::from(["next".into()]));
        latest.from=None;
        let c=resolve(&registry,setup(),[latest,old]).unwrap();
        assert_ne!(b.snapshot.fingerprint(),c.snapshot.fingerprint());
        assert!(matches!(resolve(&registry,setup(),[slot("none",branch("lib","missing"))]),
            Err(Error::Resolution{slot:Some(s),cause:repository::Error::Missing}) if s=="none"));
    }
    #[test]
    fn bad_graph_fails_before_repository_reads(){
        let mut a=slot("v",branch("lib","main"));
        let registry=Registry::default();
        assert_eq!(resolve(&registry,setup(),[a.clone(),a.clone()]).unwrap_err(),Error::Duplicate("v".into()));
        a.from=Some("absent".into());
        assert_eq!(resolve(&registry,setup(),[a.clone()]).unwrap_err(),Error::UnknownSource("absent".into()));
        a.workspace="foreign".into();
        assert_eq!(resolve(&registry,setup(),[a]).unwrap_err(),Error::WrongWorkspace);
    }
}
