//! Trusted installation boundary. The launcher holds one Fleet per workspace
//! for the lifetime of its service, independent of desktop connections.
//! Registries and granted resources come from the launcher, never the wire.
use super::{Backend,backend::Manager,driver::{Authorization, Driver},host::Host,registry::Registry};
use crate::protocol::Error;
use std::{collections::BTreeSet,path::{Path,PathBuf}};

type Factory = Box<dyn FnOnce(Manager,Authorization)->Result<Driver,Error> + Send>;

/// A one-shot binding to the registry used to approve the host's resources.
/// No path discovery, automatic desktop launch or fallback Git grants.
pub struct Startup {
    registry:Registry,
    path:PathBuf,
    factory:Factory,
    destinations:Vec<usize>,
    resources:Option<Authorization>,
}

impl Startup {
    /// Trusted custom adapters must pass the exact live authorization to the
    /// driver and recheck it at commit. Host also verifies the driver binding.
    pub fn new(registry:Registry,path:PathBuf,
        factory:impl FnOnce(Manager,Authorization)->Result<Driver,Error> + Send + 'static,
    )->Self{
        Self{registry,path,factory:Box::new(factory),destinations:Vec::new(),resources:None}
    }

    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn require_resources(mut self,check:Authorization)->Self{
        self.resources=Some(check);
        self
    }

    #[cfg(feature="native")]
    pub fn pipeline<V:triai_core::package::EvidenceVerifier+Send+Sync+'static>(
        registry:Registry,path:PathBuf,mirror:triai_analysis::workspace::mirror::GitMirror,
        builder:triai_analysis::workspace::sync_build::Builder,
        targets:super::pipeline::Targets<V>,index:Option<super::pipeline::Indexer>,
    )->Self{
        use super::pipeline;
        // All target Arcs stay alive in the factories during preflight.
        let destinations=targets.values().map(|d|std::sync::Arc::as_ptr(&d.store) as usize).collect();
        let mut startup=Self::new(registry,path,move|manager,auth|match index{
            Some(adapter)=>pipeline::start_indexed(manager,mirror,builder,targets,auth,adapter),
            None=>pipeline::start(manager,mirror,builder,targets,auth),
        });
        startup.destinations=destinations;
        startup
    }
}

struct Member {
    registry:Registry,
    path:PathBuf,
    host:Host,
}

#[must_use = "retain the fleet until service shutdown"]
pub struct Fleet {
    members:Vec<Member>,
}

impl Fleet {
    /// Start in registration order. On failure stop all previously started
    /// workers and release their store locks. Already committed releases stand.
    pub fn start(root:&Path,workspace:&str,entries:Vec<Startup>)->Result<Self,Error>{
        Self::start_checked(root,workspace,entries,None)
    }

    pub(crate) fn start_checked(root:&Path,workspace:&str,entries:Vec<Startup>,
        desktop_policy:Option<Authorization>)->Result<Self,Error>{
        if !root.is_absolute() || !super::identity(workspace) || entries.is_empty(){
            return Err(Error::BadQuery)
        }
        let mut repositories=BTreeSet::new();
        let mut stores=BTreeSet::new();
        for entry in &entries{
            if entry.registry.workspace()!=workspace || !repositories.insert(entry.registry.repository())
                || entry.destinations.iter().any(|id|!stores.insert(*id)){
                return Err(Error::Forbidden)
            }
            entry.registry.authorize_sync(&entry.path)?;
            if let Some(check)=&entry.resources{check()?;}
        }
        let mut fleet=Self{members:Vec::with_capacity(entries.len())};
        for Startup{registry,path,factory,resources,..} in entries{
            registry.authorize_sync(&path)?;
            let host=Host::start_checked(root,&path,resources,desktop_policy.clone(),|manager,authorize|{
                let status=manager.status()?;
                if status.workspace!=workspace || status.repository!=registry.repository(){
                    return Err(Error::Forbidden)
                }
                registry.authorize_sync(&path)?;
                authorize()?;
                factory(manager,authorize)
            })?;
            fleet.members.push(Member{registry,path,host});
        }
        // An earlier authority may have been withdrawn while opening a later
        // catalog. Never report a partially live set as ready.
        for member in &fleet.members{
            member.registry.authorize_sync(&member.path)?;
            member.host.refresh()?;
            if !member.host.running(){return Err(Error::Internal)}
        }
        Ok(fleet)
    }

    fn member(&mut self,repository:&str)->Result<&mut Member,Error>{
        self.members.iter_mut().find(|m|m.registry.repository()==repository).ok_or(Error::Forbidden)
    }

    pub fn running(&self,repository:&str)->bool{
        self.members.iter().any(|m|m.registry.repository()==repository && m.host.running())
    }

    pub fn refresh(&self)->Result<(),Error>{
        // A failure must not prevent checking other repositories' revocations.
        let mut result=Ok(());
        for member in &self.members{result=result.and(member.host.refresh());}
        result
    }

    pub fn open_desktop(&mut self,repository:&str,executable:&Path)->Result<(),Error>{
        self.open_desktop_for(repository,executable,None)
    }

    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn terminal(&mut self,repository:&str)->Result<super::host::Terminal,Error>{
        let member=self.member(repository)?;
        member.registry.authorize_sync(&member.path)?;
        member.host.terminal()
    }

    pub(crate) fn open_desktop_for(&mut self,repository:&str,executable:&Path,instance:Option<&crate::instance::Instance>)->Result<(),Error>{
        let member=self.member(repository)?;
        member.registry.authorize(&member.path)?;
        member.host.open_desktop_for(executable,instance)
    }

    /// Source access must be explicitly attached by the trusted read service.
    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn open_desktop_with_source(&mut self,repository:&str,image:&Path,
        instance:&crate::instance::Instance,source:crate::repository_sync::port::SourceReader)->Result<(),Error>{
        let member=self.member(repository)?;
        member.registry.authorize(&member.path)?;
        member.host.launch_desktop(image,Some(instance),Some(source),None,None)
    }

    /// Directory listings and original source are independent desktop grants.
    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn open_desktop_with_directory(&mut self,repository:&str,image:&Path,
        instance:&crate::instance::Instance,source:Option<super::port::SourceReader>,
        directory:super::port::DirectoryReader)->Result<(),Error>{
        let member=self.member(repository)?;
        member.registry.authorize(&member.path)?;
        member.host.launch_desktop(image,Some(instance),source,Some(directory),None)
    }

    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn call_permits(&mut self,repository:&str)->Result<&[super::registry::CallPermit],Error>{
        let member=self.member(repository)?;
        member.registry.authorize(&member.path)?;
        Ok(&member.registry.desktop_call_sources)
    }

    /// History and directory listings are independently approved.
    /// Neither authorizes reading the original files.
    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn open_desktop_with_publications(&mut self,repository:&str,image:&Path,
        instance:&crate::instance::Instance,read:super::port::PublicationReader,
        directory:Option<super::port::DirectoryReader>,source:Option<super::port::SourceReader>)->Result<(),Error>{
        if source.is_some() && directory.is_some(){return Err(Error::Forbidden)}
        let member=self.member(repository)?;
        member.registry.authorize(&member.path)?;
        member.host.launch_desktop(image,Some(instance),source,directory,Some(read))
    }

    pub fn desktop_pid(&self,repository:&str)->Result<u32,Error>{
        let member=self.members.iter().find(|m|m.registry.repository()==repository).ok_or(Error::Forbidden)?;
        member.registry.authorize(&member.path)?;
        member.host.desktop_pid()
    }

    #[cfg(all(feature="native",target_arch="x86_64"))]
    pub(crate) fn desktop_read_coverage(&self,repository:&str)->Result<serde_json::Value,Error>{
        let member=self.members.iter().find(|m|m.registry.repository()==repository).ok_or(Error::Forbidden)?;
        member.registry.authorize(&member.path)?;
        member.host.desktop_read_coverage()
    }

    pub fn close_desktop(&mut self,repository:&str)->Result<(),Error>{
        self.member(repository)?.host.close_desktop()
    }

    /// Observe an already launched child even after management was revoked.
    /// Waiting never opens a port or renews a desktop grant.
    pub fn wait_desktop(&mut self,repository:&str,timeout:std::time::Duration)
        ->Result<std::process::ExitStatus,Error>{
        self.member(repository)?.host.wait_desktop(timeout)
    }

    fn stop(&mut self)->Result<(),Error>{
        let mut result=Ok(());
        while let Some(member)=self.members.pop(){
            result=result.and(member.host.shutdown());
        }
        result
    }

    pub fn shutdown(mut self)->Result<(),Error>{self.stop()}
}

impl Drop for Fleet {
    fn drop(&mut self){let _=self.stop();}
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::repository_sync::Selection;
    use std::{collections::BTreeMap,fs,io::Write,os::unix::fs::{PermissionsExt,OpenOptionsExt}};
    use triai_analysis::workspace::mirror::GitMirror;
    use triai_core::workspace::Inputs;

    fn private()->tempfile::TempDir{
        let dir=tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }
    fn grant(root:&Path,repo:&str,allowed:bool)->PathBuf{
        let path=root.join(format!("{repo}.json"));
        let inputs=Inputs{workspace:"ws".into(),root:Selection::Branch("main".into()).mount(repo).unwrap(),
            dependencies:BTreeMap::new(),configuration:vec![1],producer:"fixture".into(),coverage:vec![1]};
        let file=serde_json::json!({"schema":"triai-repository-sync/1","workspace":"ws",
            "repository":repo,"interval_seconds":60,"allow_sync":allowed,
            "recipes":[{"profile":"debug","dependencies":"a","inputs":inputs}]});
        let tmp=root.join("pending");
        fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&tmp).unwrap()
            .write_all(&serde_json::to_vec(&file).unwrap()).unwrap();
        fs::rename(tmp,&path).unwrap();
        path
    }
    fn idle(manager:Manager,auth:Authorization)->Result<Driver,Error>{
        // No tracked inputs, no granted sources and no Git commands.
        let mirror=GitMirror::new(Path::new("/bin/true")).unwrap();
        Driver::start_authorized(manager,mirror,|_,_,_|panic!("unexpected build"),
            |_,_:()|panic!("unexpected publish"),auth)
    }
    fn entry(path:&Path)->Startup{
        Startup::new(Registry::load(path).unwrap(),path.to_owned(),idle)
    }

    #[test]
    fn later_failure_releases_every_earlier_store_before_return(){
        let dir=private();
        let root=dir.path().canonicalize().unwrap();
        let a=grant(&root,"a",true);
        let b=grant(&root,"b",true);
        let c=grant(&root,"c",true);
        let failing=Startup::new(Registry::load(&c).unwrap(),c.clone(),|_,_|Err(Error::InvalidBase));
        assert!(matches!(Fleet::start(&root,"ws",vec![entry(&a),entry(&b),failing]),Err(Error::InvalidBase)));
        let open=||Fleet::start(&root,"ws",vec![entry(&a),entry(&b),entry(&c)]).unwrap();
        let mut fleet=open();
        assert!(fleet.running("a")&&fleet.running("b")&&fleet.running("c"));
        assert!(Fleet::start(&root,"ws",vec![entry(&a)]).is_err());
        assert_eq!(fleet.open_desktop("b",Path::new("/bin/true")),Err(Error::Forbidden));
        assert_eq!(fleet.close_desktop("absent"),Err(Error::Forbidden));
        fleet.close_desktop("a").unwrap();
        assert!(fleet.running("a"));
        fleet.shutdown().unwrap();
        drop(open());
        open().shutdown().unwrap();
    }

    #[test]
    fn preflight_and_live_revocation_are_scoped(){
        let dir=private();
        let root=dir.path().canonicalize().unwrap();
        let a=grant(&root,"a",true);
        let b=grant(&root,"b",true);
        let blocked=||Startup::new(Registry::load(&a).unwrap(),a.clone(),|_,_|panic!("premature startup"));
        assert!(matches!(Fleet::start(&root,"other",vec![blocked()]),Err(Error::Forbidden)));
        assert!(matches!(Fleet::start(&root,"ws",vec![blocked(),entry(&a)]),Err(Error::Forbidden)));
        let mut swapped=blocked();
        swapped.path=b.clone();
        assert!(matches!(Fleet::start(&root,"ws",vec![swapped]),Err(Error::Forbidden)));
        let mut x=blocked();
        x.destinations.push(1);
        let mut y=entry(&b);
        y.destinations.push(1);
        assert!(matches!(Fleet::start(&root,"ws",vec![x,y]),Err(Error::Forbidden)));
        let fleet=Fleet::start(&root,"ws",vec![entry(&a),entry(&b)]).unwrap();
        grant(&root,"a",false);
        assert_eq!(fleet.refresh(),Err(Error::Forbidden));
        grant(&root,"a",true);
        assert!(!fleet.running("a")&&fleet.running("b"));
        fleet.shutdown().unwrap();
    }

    #[test]
    fn withdrawal_during_startup_prevents_readiness(){
        let dir=private();
        let root=dir.path().canonicalize().unwrap();
        let a=grant(&root,"a",true);
        let b=grant(&root,"b",true);
        let change=root.clone();
        let later=Startup::new(Registry::load(&b).unwrap(),b.clone(),move|manager,auth|{
            grant(&change,"a",false);
            idle(manager,auth)
        });
        assert!(matches!(Fleet::start(&root,"ws",vec![entry(&a),later]),Err(Error::Forbidden)));
        grant(&root,"a",true);
        Fleet::start(&root,"ws",vec![entry(&a),entry(&b)]).unwrap().shutdown().unwrap();
    }
}
