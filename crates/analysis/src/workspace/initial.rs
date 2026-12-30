//! First detached release from a trusted, live registry. A UI selection is
//! only a request to check an existing grant and an expected branch tip.
use super::{
    capture::{self, Capture, File},
    sync::{Failure, Mode, Plan},
    sync_build::Builder,
    sync_language::{Languages, Symbol},
};
use crate::{git::repository::{self, Registry}, grammar::Tool};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use triai_core::{
    package::{History, Package, identity_key},
    workspace::{Inputs, Mount, Revision, Selection, Target, snapshot::Publication},
};

mod verify;
mod direct;
pub use crate::production::s02::pipeline::source_semantics;
pub use super::sync_language::SourceIndex;

const PRODUCER: &str = "triai-syntax";
const COVERAGE: &[u8] = b"tracked-languages/1";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile { Syntax, ApiSlot, Clauses([u8;32]), Structure(Option<[u8;32]>) }

impl Profile {
    fn configuration(self, tool:&Tool)->Vec<u8> {
        let name = match self { Self::Syntax | Self::Clauses(_) | Self::Structure(_) => "default", Self::ApiSlot => "api-slot/1" };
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

#[cfg(windows)]
mod windows {
    use super::Failure;
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
        path::{Component, Path, Prefix},
    };

    const FILE_LIST_DIRECTORY: u32 = 0x0001;
    const FILE_READ_ATTRIBUTES: u32 = 0x0080;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const FILE_ID_INFO_CLASS: i32 = 18;

    // FILE_ID_INFO contains a FILE_ID_128 byte array, not a 64-bit file index.
    #[repr(C)]
    #[derive(Default, Clone, Copy, PartialEq, Eq)]
    struct Identity {
        volume: u64,
        file: [u8; 16],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut c_void, class: i32, buffer: *mut c_void, size: u32,
        ) -> i32;
    }

    fn hold(path: &Path) -> Result<(File, Identity), Failure> {
        let handle = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path).map_err(|_| Failure::Unauthorized)?;
        let meta = handle.metadata().map_err(|_| Failure::Unauthorized)?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(Failure::Unauthorized);
        }
        let mut id = Identity::default();
        // SAFETY: handle stays open and the writable C-layout buffer has
        // exactly the size required by FileIdInfo.
        let ok = unsafe {
            GetFileInformationByHandleEx(handle.as_raw_handle(), FILE_ID_INFO_CLASS,
                (&raw mut id).cast(), size_of::<Identity>() as u32)
        };
        if ok == 0 || id.file == [0; 16] {
            return Err(Failure::Unauthorized);
        }
        Ok((handle, id))
    }

    pub(super) struct Pins {
        chain: Vec<Identity>,
        root: Identity,
        git: Identity,
        // Keep the first observation live through capture and final recheck.
        _handles: Vec<File>,
    }

    impl PartialEq for Pins {
        fn eq(&self, other: &Self) -> bool {
            self.chain == other.chain && self.root == other.root && self.git == other.git
        }
    }
    impl Eq for Pins {}

    impl Pins {
        pub(super) fn new(root: &Path, directory: &Path) -> Result<Self, Failure> {
            let mut parts = root.components();
            let Some(Component::Prefix(prefix)) = parts.next() else {
                return Err(Failure::Unauthorized);
            };
            if !matches!(prefix.kind(), Prefix::VerbatimDisk(_) | Prefix::Disk(_))
                || parts.next() != Some(Component::RootDir)
                || parts.any(|part| !matches!(part, Component::Normal(_)))
                || (directory != root && directory != root.join(".git"))
            {
                return Err(Failure::Unauthorized);
            }
            let mut chain: Vec<Identity> = Vec::new();
            let mut handles = Vec::new();
            // Match the picker's maximum of 128 components below the drive.
            let ancestors: Vec<_> = root.ancestors().take(130).collect();
            if ancestors.len() > 129 { return Err(Failure::Unauthorized); }
            for ancestor in ancestors.iter().rev() {
                let (file, id) = hold(ancestor)?;
                if chain.first().is_some_and(|first| first.volume != id.volume) {
                    return Err(Failure::Unauthorized);
                }
                handles.push(file);
                chain.push(id);
            }
            let root_id = *chain.last().ok_or(Failure::Unauthorized)?;
            let git = if directory == root {
                root_id
            } else {
                let (file, id) = hold(directory)?;
                if id.volume != root_id.volume { return Err(Failure::Unauthorized); }
                handles.push(file);
                id
            };
            Ok(Self { chain, root: root_id, git, _handles: handles })
        }

        pub(super) fn aliases(&self, other: &Self) -> bool {
            [self.root, self.git].iter().any(|id| *id == other.root || *id == other.git)
        }
    }
}

#[derive(PartialEq,Eq)]
struct Observation {
    directory:PathBuf,
    #[cfg(unix)]
    identity:(u64,u64),
    #[cfg(windows)]
    identity:windows::Pins,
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
        #[cfg(windows)]
        let identity=windows::Pins::new(root,&directory)?;
        let revision=registry.resolve(&self.branch_mount()).map_err(map_git)?;
        if revision.commit!=self.commit || registry.resolve(&self.pinned()).map_err(map_git)?!=revision{
            return Err(Failure::Cancelled)
        }
        Ok(Observation{directory,#[cfg(any(unix,windows))] identity,revision})
    }
}

fn observe<'a>(
    registry:&Registry,root:&'a Selected,dependency:impl IntoIterator<Item=&'a Selected>,cancelled:&dyn Fn()->bool,
)->Result<BTreeMap<Mount,Observation>,Failure>{
    let mut pins:BTreeMap<Mount,Observation>=BTreeMap::new();
    for selected in std::iter::once(root).chain(dependency){
        check(cancelled)?;
        let current=selected.observe(registry)?;
        for prior in pins.values(){
            if current.directory==prior.directory{return Err(Failure::Invalid)}
            #[cfg(unix)]
            if current.identity==prior.identity{return Err(Failure::Invalid)}
            #[cfg(windows)]
            if current.identity.aliases(&prior.identity){return Err(Failure::Invalid)}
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
    build_with_index(registry,workspace,release,root,dependency,tool,cancelled)
        .map(|(initial,_)|initial)
}

/// The default syntax build and its release-local symbol view share the
/// verification pass. No extra checkout or parser run is required.
pub fn build_with_symbols(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependency:Option<&Selected>,
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<(Initial,Vec<Symbol>),Failure>{
    build_with_index(registry,workspace,release,root,dependency,tool,cancelled)
        .map(|(initial,index)|(initial,index.symbols))
}

/// Source-only relationships share the snapshot and release of their anchors.
pub fn build_with_index(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependency:Option<&Selected>,
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<(Initial,SourceIndex),Failure>{
    build_many_with_index(registry,workspace,release,root,
        dependency.map_or(&[][..],std::slice::from_ref),tool,cancelled)
}

// Retain the original first slot so existing one- and two-repository
// fingerprints are unchanged. Slot names never come from repository files.
fn slot(index:usize)->String {
    if index == 0 { "api".into() } else { format!("api{}",index+1) }
}

/// All repositories are explicitly granted and ordered by the host. No
/// dependency is inferred from an import or a package/build configuration.
pub fn build_many_with_index(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependencies:&[Selected],
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<(Initial,SourceIndex),Failure>{
    let (initial,index)=prepare(Profile::Syntax,registry,workspace,release,root,dependencies,tool,cancelled,|b|b)?;
    Ok((initial,index.ok_or(Failure::Build)?))
}

/// Opt in to Markdown discovery and clause proposals for exactly the same
/// pinned repositories as the syntax index. Only the host chooses the Agent.
pub fn build_many_with_agent(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependencies:&[Selected],
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
    agent:impl crate::production::source_inventory::clauses::Agent+Send+'static,
)->Result<(Initial,SourceIndex),Failure>{
    let profile=Profile::Clauses(agent.identity());
    let (initial,index)=prepare(profile,registry,workspace,release,root,dependencies,
        tool,cancelled,|b|b.with_clause_agent(agent))?;
    Ok((initial,index.ok_or(Failure::Build)?))
}

/// Select a bounded structural subset in addition to authorized syntax.
/// Markdown is still opt-in via a separate, explicit Agent grant.
pub fn build_many_with_structure<A:crate::production::source_inventory::clauses::Agent+Send+'static>(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependencies:&[Selected],
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,agent:Option<A>,
)->Result<(Initial,SourceIndex),Failure>{
    let profile=Profile::Structure(agent.as_ref().map(|a|a.identity()));
    let (initial,index)=prepare(profile,registry,workspace,release,root,dependencies,tool,cancelled,
        |b|match agent{Some(a)=>b.with_clause_agent(a),None=>b})?;
    Ok((initial,index.ok_or(Failure::Build)?))
}

/// Explicit document grant, independent from syntax discovery. Keep the
/// returned index pin with the release for subsequent offline replay.
pub fn build_with_documents(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependency:Option<&Selected>,
    tool:Arc<Tool>,documents:&[File],cancelled:&dyn Fn()->bool,
)->Result<(Initial,super::sync_language::documents::Index),Failure>{
    use super::sync_language::documents;
    let pins=observe(registry,root,dependency,cancelled)?;
    let mut result=build(registry,workspace,release,root,dependency,tool,cancelled)?;
    let index=documents::attach(&mut result.package,&result.publication,registry,documents,cancelled)?;
    if observe(registry,root,dependency,cancelled)?!=pins{return Err(Failure::Cancelled)}
    Ok((result,index))
}

/// Opt-in for a host that explicitly binds the bare 'api' module to the
/// pinned dependency's api.ets. Unsupported programs fail closed. This never
/// changes the syntax-only profile or authorizes installation of a release.
pub fn build_api_slot(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependency:Option<&Selected>,
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
)->Result<Initial,Failure>{
    let dep = dependency.ok_or(Failure::Invalid)?;
    prepare(Profile::ApiSlot,registry,workspace,release,root,std::slice::from_ref(dep),tool,cancelled,|b|b)
        .map(|(initial,_)|initial)
}

fn prepare(
    profile:Profile,registry:&Registry,workspace:&str,release:&str,root:&Selected,
    dependencies:&[Selected],tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
    configure:impl FnOnce(Builder)->Builder,
)->Result<(Initial,Option<SourceIndex>),Failure>{
    prepare_scoped(profile,registry,workspace,release,root,dependencies,tool,cancelled,configure,&[])
}

/// The host supplies one directory list per pinned repository, root first.
/// An explicit directory grant enables the same bounded structural pass as
/// structural setup, so a C++-only directory can provide evidence.
pub fn build_scoped<A:crate::production::source_inventory::clauses::Agent+Send+'static>(
    registry:&Registry,workspace:&str,release:&str,root:&Selected,dependencies:&[Selected],
    tool:Arc<Tool>,cancelled:&dyn Fn()->bool,agent:Option<A>,dirs:&[Vec<String>],
)->Result<(Initial,SourceIndex),Failure>{
    let profile=Profile::Structure(agent.as_ref().map(|a|a.identity()));
    let (initial,index)=prepare_scoped(profile,registry,workspace,release,root,dependencies,tool,cancelled,
        |b|match agent{Some(a)=>b.with_clause_agent(a),None=>b},dirs)?;
    Ok((initial,index.ok_or(Failure::Build)?))
}

fn prepare_scoped(
    profile:Profile,registry:&Registry,workspace:&str,release:&str,root:&Selected,
    dependencies:&[Selected],tool:Arc<Tool>,cancelled:&dyn Fn()->bool,
    configure:impl FnOnce(Builder)->Builder,dirs:&[Vec<String>],
)->Result<(Initial,Option<SourceIndex>),Failure>{
    check(cancelled)?;
    if !dirs.is_empty() && (dirs.len()!=1+dependencies.len() || dirs.iter().any(|d| !triai_core::workspace::directories::valid(d))){
        return Err(Failure::Invalid)
    }
    let scopes:std::collections::BTreeMap<_,_>=std::iter::once(root).chain(dependencies)
        .zip(dirs).map(|(s,d)|(s.repository.clone(),d.clone())).collect();
    if release.is_empty() || release.trim()!=release || release.len()>255 || release.chars().any(char::is_control)
        || (profile==Profile::ApiSlot && dependencies.len()!=1){
        return Err(Failure::Invalid)
    }
    let mut repositories=std::collections::BTreeSet::new();
    for selected in std::iter::once(root).chain(dependencies){
        if !repositories.insert(&selected.repository){return Err(Failure::Invalid)}
        selected.branch_mount().validate().map_err(|_|Failure::Invalid)?;
    }
    let mut inputs=Inputs{
        workspace:workspace.into(),root:root.pinned(),
        dependencies:dependencies.iter().enumerate().map(|(i,dep)|(slot(i),dep.pinned())).collect(),
        configuration:profile.configuration(&tool),producer:PRODUCER.into(),coverage:COVERAGE.to_vec(),
    };
    inputs.validate().map_err(|_|Failure::Invalid)?;
    let pins=observe(registry,root,dependencies,cancelled)?;
    let snapshot=inputs.clone().resolve(|mount|pins.get(mount).map(|p|p.revision.clone()))
        .map_err(|_|Failure::Invalid)?;
    let sources=match profile {
        Profile::Syntax | Profile::Structure(None)=>capture::Sources::Syntax,
        Profile::ApiSlot=>capture::Sources::All,
        Profile::Clauses(_) | Profile::Structure(Some(_))=>capture::Sources::Clauses,
    };
    let clauses=matches!(profile,Profile::Clauses(_) | Profile::Structure(Some(_)));
    let structure=matches!(profile,Profile::Structure(_));
    let sources=if scopes.is_empty(){sources}else{capture::Sources::Scoped(&scopes,clauses)};
    let capture=Capture::read_selected(registry,snapshot,sources).map_err(|error|match error{
        capture::Error::Repository(err)=>map_git(err),
        capture::Error::MissingSource=>Failure::Missing,
        _=>Failure::Build,
    })?;
    let mut files=match capture.selected_files(clauses,cancelled){
        Err(Failure::Missing) if structure=>Vec::new(),
        other=>other?,
    };
    if structure {
        capture.extend_scoped(registry,&mut files,cancelled,&scopes)?;
        inputs.coverage=capture::structural_coverage(&files);
    }
    check(cancelled)?;
    if files.is_empty(){return Err(Failure::Missing)}
    if profile==Profile::ApiSlot {
        direct::preflight(&capture,&files)?;
    }
    let plan=Plan{
        id:"initial".into(),generation:1,mode:Mode::Initial,previous:None,
        snapshot:if structure {
            drop(capture);
            inputs.resolve(|mount|pins.get(mount).map(|p|p.revision.clone())).map_err(|_|Failure::Invalid)?
        }else{capture.into_snapshot()},
    };
    let publication=Publication{
        release:release.into(), review_manifest:"empty/1".into(), runs:Default::default(),
        target:Target{generation:plan.generation,fingerprint:plan.snapshot.fingerprint()},
    };
    let (languages, empty)=Languages::first(tool.clone(),files.clone());
    let mut builder=configure(Builder::new(languages));
    builder.clause_inputs=clauses && !files.iter().any(|f|capture::structural_path(&f.path));
    if !scopes.is_empty() {builder.restrict_capture(&files);}
    let package=builder.build(&plan,registry,&History::default(),release,cancelled)?;
    let mut result=Initial{package,publication,files};
    let symbols=verify::first(&result,tool.clone(),profile,cancelled,
        (profile!=Profile::ApiSlot).then_some(&empty))?;
    let index=if profile==Profile::ApiSlot {
        let input=Capture::from_snapshot(registry,plan.snapshot).map_err(|_|Failure::Build)?;
        result.package=direct::derive(&input,&result,tool,cancelled)?;
        None
    }else{
        let index=SourceIndex::derive(&result.package,symbols,None,cancelled)?;
        if index.snapshot!=result.publication.target.fingerprint{return Err(Failure::Build)}
        Some(index)
    };
    if observe(registry,root,dependencies,cancelled)?!=pins{return Err(Failure::Cancelled)}
    Ok((result,index))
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
