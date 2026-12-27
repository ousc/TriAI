//! First detached release from a trusted, live registry. A UI selection is
//! only a request to check an existing grant and an expected branch tip.
use super::{
    capture::{self, Capture, File},
    sync::{Failure, Mode, Plan},
    sync_build::Builder,
    sync_language::Languages,
};
use crate::{git::repository::{self, Registry}, grammar::Tool};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use triai_core::{
    package::{History, Package, identity_key},
    workspace::{Inputs, Mount, Revision, Selection, Target, snapshot::Publication},
};

mod verify;
mod direct;

const PRODUCER: &str = "triai-syntax";
const COVERAGE: &[u8] = b"tracked-languages/1";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile { Syntax, ApiSlot }

impl Profile {
    fn configuration(self, tool:&Tool)->Vec<u8> {
        let name = match self { Self::Syntax => "default", Self::ApiSlot => "api-slot/1" };
        identity_key(&[name,tool.digest()]).into_bytes()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    pub repository: String,
    pub branch: String,
    pub commit: String,
}

#[derive(PartialEq, Eq)]
pub struct Initial {
    pub package: Package,
    pub publication: Publication,
    pub files: Vec<File>,
}

// Failure diagnostics must not print every archived source object.
impl std::fmt::Debug for Initial {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.debug_struct("Initial").field("files",&self.files.len()).finish_non_exhaustive()
    }
}

fn check(cancelled:&dyn Fn()->bool)->Result<(),Failure>{
    if cancelled(){Err(Failure::Cancelled)}else{Ok(())}
}

fn map_git(error:repository::Error)->Failure{
    match error {
        repository::Error::Unauthorized|repository::Error::UnsafePath=>Failure::Unauthorized,
        repository::Error::Missing=>Failure::Missing,
        _=>Failure::Invalid,
    }
}

#[derive(PartialEq,Eq)]
struct Observation {
    directory:PathBuf,
    #[cfg(unix)]
    identity:(u64,u64),
    revision:Revision,
}

impl Selected {
    fn mount(&self,selection:Selection)->Mount {
        Mount{repository:self.repository.clone(),selection}
    }

    fn pinned(&self)->Mount {
        self.mount(Selection::Commit(self.commit.clone()))
    }

    fn branch_mount(&self)->Mount {
        self.mount(Selection::Branch(self.branch.clone()))
    }

    fn observe(&self,registry:&Registry)->Result<Observation,Failure>{
        let root=registry.authorized_root(&self.repository).map_err(map_git)?;
        let directory=repository::git_dir(root).map_err(map_git)?;
        #[cfg(unix)]
        let identity={
            use std::os::unix::fs::MetadataExt;
            let meta=directory.metadata().map_err(|_|Failure::Unauthorized)?;
            (meta.dev(),meta.ino())
        };
        let revision=registry.resolve(&self.branch_mount()).map_err(map_git)?;
        if revision.commit!=self.commit || registry.resolve(&self.pinned()).map_err(map_git)?!=revision{
            return Err(Failure::Cancelled)
        }
        Ok(Observation{directory,#[cfg(unix)] identity,revision})
    }
}

fn observe(
    registry:&Registry,root:&Selected,dependency:Option<&Selected>,cancelled:&dyn Fn()->bool,
)->Result<BTreeMap<Mount,Observation>,Failure>{
    let mut pins:BTreeMap<Mount,Observation>=BTreeMap::new();
    for selected in std::iter::once(root).chain(dependency){
        check(cancelled)?;
        let current=selected.observe(registry)?;
        for prior in pins.values(){
            if current.directory==prior.directory{return Err(Failure::Invalid)}
            #[cfg(unix)]
            if current.identity==prior.identity{return Err(Failure::Invalid)}
        }
        pins.insert(selected.pinned(),current);
    }
    check(cancelled)?;
    Ok(pins)
}

/// Resolve only commit-locked inputs. The pinned grammar provides syntax
/// observations. It cannot certify import resolution or a complete lookup.
pub fn build(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependency:Option<&Selected>,
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<Initial,Failure>{
    prepare(Profile::Syntax,registry,workspace,release,root,dependency,tool,cancelled)
}

/// Opt-in for a host that explicitly binds the bare 'api' module to the
/// pinned dependency's api.ets. Unsupported programs fail closed. This never
/// changes the syntax-only profile or authorizes installation of a release.
pub fn build_api_slot(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependency:Option<&Selected>,
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<Initial,Failure>{
    if dependency.is_none(){return Err(Failure::Invalid)}
    prepare(Profile::ApiSlot,registry,workspace,release,root,dependency,tool,cancelled)
}

fn prepare(
    profile:Profile,registry:&Registry,workspace:&str,release:&str,root:&Selected,
    dependency:Option<&Selected>,tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<Initial,Failure>{
    check(cancelled)?;
    if release.is_empty() || release.trim()!=release || release.len()>255 || release.chars().any(char::is_control)
        || dependency.is_some_and(|dep|dep.repository==root.repository){
        return Err(Failure::Invalid)
    }
    for selected in std::iter::once(root).chain(dependency){
        selected.branch_mount().validate().map_err(|_|Failure::Invalid)?;
    }
    let inputs=Inputs{
        workspace:workspace.into(),root:root.pinned(),
        dependencies:dependency.map(|dep|("api".into(),dep.pinned())).into_iter().collect(),
        configuration:profile.configuration(&tool),producer:PRODUCER.into(),coverage:COVERAGE.to_vec(),
    };
    inputs.validate().map_err(|_|Failure::Invalid)?;
    let pins=observe(registry,root,dependency,cancelled)?;
    let snapshot=inputs.resolve(|mount|pins.get(mount).map(|p|p.revision.clone()))
        .map_err(|_|Failure::Invalid)?;
    let capture=Capture::from_snapshot(registry,snapshot).map_err(|error|match error{
        capture::Error::Repository(err)=>map_git(err),
        capture::Error::MissingSource=>Failure::Missing,
        _=>Failure::Build,
    })?;
    let files=capture.language_files(cancelled)?;
    check(cancelled)?;
    if files.is_empty(){return Err(Failure::Missing)}
    if profile==Profile::ApiSlot {
        direct::preflight(&capture,&files)?;
    }
    let plan=Plan{
        id:"initial".into(),generation:1,mode:Mode::Initial,previous:None,
        snapshot:capture.into_snapshot(),
    };
    let publication=Publication{
        release:release.into(), review_manifest:"empty/1".into(), runs:Default::default(),
        target:Target{generation:plan.generation,fingerprint:plan.snapshot.fingerprint()},
    };
    let mut builder=Builder::new(Languages::new(tool.clone(),files.clone()));
    let package=builder.build(&plan,registry,&History::default(),release,cancelled)?;
    let mut result=Initial{package,publication,files};
    verify::check(&result,tool.clone(),profile,cancelled)?;
    if profile==Profile::ApiSlot {
        let input=Capture::from_snapshot(registry,plan.snapshot).map_err(|_|Failure::Build)?;
        result.package=direct::derive(&input,&result,tool,cancelled)?;
    }
    if observe(registry,root,dependency,cancelled)?!=pins{return Err(Failure::Cancelled)}
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::repository::tests::Fixture;

    #[test]
    fn observing_a_single_branch_locks_its_commit_and_rejects_an_alias(){
        let repo=Fixture::new();
        repo.git(&["commit","-qm","selected"]);
        let root=Selected{
            repository:"app".into(),branch:"main".into(),commit:repo.git(&["rev-parse","HEAD"]),
        };
        let alias=Selected{repository:"alias".into(),..root.clone()};
        let mut registry=Registry::default();
        registry.grant("app",&repo.0).unwrap();
        registry.grant("alias",&repo.0).unwrap();
        let pins=observe(&registry,&root,None,&||false).unwrap();
        assert_eq!(pins.len(),1);
        assert_eq!(pins[&root.pinned()].revision.commit,root.commit);
        assert!(matches!(observe(&registry,&root,Some(&alias),&||false),Err(Failure::Invalid)));
        repo.git(&["commit","--allow-empty","-qm","moved"]);
        assert!(matches!(observe(&registry,&root,None,&||false),Err(Failure::Cancelled)));
        registry.revoke("app");
        assert!(matches!(observe(&registry,&root,None,&||false),Err(Failure::Unauthorized)));
    }
}
