//! Per-repository synchronization host. The caller owns this handle outside
//! any window. Closing a desktop session never drops the background driver.

use super::{Backend, backend::Manager, driver::{Authorization,Driver}};
use crate::protocol::Error;
#[cfg(target_os="linux")]
use super::{
    Action,Status,
    port::{DesktopGrant,DirectoryReader,PublicationReader,Server,SourceReader},
};
use super::registry::Registry;
#[cfg(target_os="linux")]
use crate::protocol::{Scope,local::{LocalInput,LocalOutput}};
#[cfg(target_os="linux")]
use std::{net::Shutdown,os::unix::net::UnixStream,process::ExitStatus};
use std::{
    path::{Path,PathBuf},
    sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},mpsc},
    thread::{self,JoinHandle},time::{Duration,SystemTime,UNIX_EPOCH},
};

struct Policy{
    path:PathBuf,
    initial:Registry,
    revoked:AtomicBool,
    resources:Option<Authorization>,
    #[cfg(target_os="linux")]
    desktop_policy:Option<Authorization>,
}

impl Policy{
    // Once revoked, even restoring the old file cannot revive this worker.
    fn sync(&self)->Result<(),Error>{
        if self.revoked.load(Ordering::Acquire)||self.initial.authorize_sync(&self.path).is_err()
            ||self.resources.as_ref().is_some_and(|check|check().is_err()){
            self.revoked.store(true,Ordering::Release);
            return Err(Error::Forbidden)
        }
        Ok(())
    }
    #[cfg(target_os="linux")]
    fn desktop(&self)->Result<DesktopGrant,Error>{
        self.sync()?;
        let grant=self.initial.authorize(&self.path)?;
        // The idle socket monitor and each frame use the same read authority.
        // Losing it only retires the window, never the sync driver.
        if let Some(check)=&self.desktop_policy{check()?;}
        Ok(grant)
    }
}

struct Shared{
    policy:Arc<Policy>,
    driver:Mutex<Option<Driver>>,
    #[cfg(target_os="linux")]
    socket:Mutex<Option<(UnixStream,Option<Authorization>)>>,
}

impl Shared{
    #[cfg(target_os="linux")]
    fn disconnect(&self){
        if let Some((socket,_))=self.socket.lock().unwrap_or_else(|e|e.into_inner()).take(){
            let _=socket.shutdown(Shutdown::Both);
        }
    }

    fn stop(&self,revoke:bool)->Result<(),Error>{
        if revoke{self.policy.revoked.store(true,Ordering::Release)}
        #[cfg(target_os="linux")]
        self.disconnect();
        let driver=self.driver.lock().unwrap_or_else(|e|e.into_inner()).take();
        match driver{
            Some(driver) if revoke=>driver.revoke(),
            Some(driver)=>driver.shutdown(),
            None=>Ok(()),
        }
    }

    fn refresh(&self)->Result<(),Error>{
        if self.policy.sync().is_err(){
            self.stop(true)?;
            return Err(Error::Forbidden)
        }
        #[cfg(target_os="linux")]
        let mut socket=self.socket.lock().map_err(|_|Error::Internal)?;
        #[cfg(target_os="linux")]
        if let Some((port,_))=socket.take_if(|(_,grant)|self.policy.desktop().is_err()
            || grant.as_ref().is_some_and(|check|check().is_err())){
            let _=port.shutdown(Shutdown::Both);
        }
        Ok(())
    }
}

// Neither the management thread nor the window owns the driver. Repeat
// authorization under the backend lock for mutations queued behind a change.
#[cfg(target_os="linux")]
struct Desktop(Arc<Shared>);
#[cfg(target_os="linux")]
impl Backend for Desktop{
    fn jobs(&self,scope:&Scope<'_>,input:LocalInput)->Result<LocalOutput,Error>{
        let lock=self.0.driver.lock().map_err(|_|Error::Internal)?;
        let grant=self.0.policy.desktop()?;
        if grant.workspace!=scope.workspace{return Err(Error::Forbidden)}
        lock.as_ref().ok_or(Error::Forbidden)?.jobs(scope,input)
    }
    fn status(&self)->Result<Status,Error>{
        let lock=self.0.driver.lock().map_err(|_|Error::Internal)?;
        self.0.policy.desktop()?;
        lock.as_ref().ok_or(Error::Forbidden)?.status()
    }
    fn change(&mut self,expected:u64,action:Action)->Result<Status,Error>{
        let mut lock=self.0.driver.lock().map_err(|_|Error::Internal)?;
        self.0.policy.desktop()?;
        lock.as_mut().ok_or(Error::Forbidden)?.change(expected,action)
    }
}

pub struct Host{
    shared:Arc<Shared>,
    #[cfg(target_os="linux")]
    desktop:Option<super::port::DesktopIdentity>,
    stop:mpsc::Sender<()>,
    monitor:Option<JoinHandle<Result<(),Error>>>,
    // Signalled after the socket and all backend handles have been dropped.
    // The worker then only reaps its child, even if the GUI remains alive.
    #[cfg(target_os="linux")]
    disconnected:Option<mpsc::Receiver<()>>,
    #[cfg(target_os="linux")]
    exit:Option<mpsc::Receiver<std::io::Result<ExitStatus>>>,
}

#[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
pub(crate) struct Terminal {
    shared: Arc<Shared>,
    pub(crate) binding: crate::tui::Binding,
}

#[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
impl Terminal {
    pub(crate) fn current(&self) -> Result<(),Error> { self.shared.policy.sync() }

    pub(crate) fn dispatch(&self,scope:&Scope<'_>,request:&crate::protocol::Request,
        live:&dyn Fn()->Result<(),Error>)->Result<crate::protocol::Response,Error>{
        if scope.workspace!=self.shared.policy.initial.workspace(){return Err(Error::Forbidden)}
        live()?;
        let lock=self.shared.driver.try_lock().map_err(|error|match error{
            std::sync::TryLockError::WouldBlock=>Error::Busy,
            std::sync::TryLockError::Poisoned(_)=>Error::Internal,
        })?;
        let driver=lock.as_ref().ok_or(Error::Forbidden)?;
        let access=super::Access{repository:&self.binding.repository,
            profiles:&self.binding.profiles,dependencies:&self.binding.dependencies};
        driver.dispatch_locked(super::driver::Dispatch::Terminal,&access,scope,request,live)
    }
}

/// A local-user control grant has no desktop image identity. A weak handle
/// never keeps a stopped driver alive, and carries no authorization by itself.
#[cfg(feature="native")]
pub(crate) struct DesktopHandle(std::sync::Weak<Shared>);

#[cfg(feature="native")]
impl DesktopHandle {
    pub(crate) fn dispatch(
        &self,
        request:&crate::protocol::Request,
        live:&dyn Fn()->Result<(),Error>,
    )->Result<crate::protocol::Response,Error>{
        use crate::protocol::{Permission,Scope};
        use std::collections::BTreeSet;
        let shared=self.0.upgrade().ok_or(Error::Forbidden)?;
        let policy=&shared.policy;
        let check=||{
            live()?;
            policy.sync()?;
            // Never substitute file access for a registered desktop identity.
            // authorize_sync intentionally ignores desktop-only grant changes.
            if policy.initial.grant().is_ok() || Registry::load(&policy.path)?.grant().is_ok(){
                return Err(Error::Forbidden)
            }
            live()
        };
        check()?;
        let registry=&policy.initial;
        let workspace=registry.workspace();
        let repository=registry.repository();
        if request.args["workspace"]!=workspace || request.args["repository"]!=repository {
            return Err(Error::Forbidden)
        }
        let (profiles,dependencies)=registry.recipes().into_iter()
            .map(|recipe|(recipe.profile,recipe.dependencies)).unzip();
        // Manager::resolve additionally checks the exact pair on each edit.
        let access=super::Access{repository,profiles:&profiles,dependencies:&dependencies};
        let permissions=BTreeSet::from([Permission::Read,Permission::Manage]);
        let scope=Scope{workspace,permissions:&permissions};
        let result={
            let lock=shared.driver.try_lock().map_err(|error|match error{
                std::sync::TryLockError::WouldBlock=>Error::Busy,
                std::sync::TryLockError::Poisoned(_)=>Error::Internal,
            })?;
            let driver=lock.as_ref().ok_or(Error::Forbidden)?;
            driver.dispatch_locked(super::driver::Dispatch::LocalUser,&access,&scope,request,&check)
        };
        check()?;
        result
    }
}

impl Host{
    #[cfg(feature="native")]
    pub(super) fn desktop_handle(&self)->Result<DesktopHandle,Error>{
        let policy=&self.shared.policy;
        policy.sync()?;
        if policy.initial.grant().is_ok() || Registry::load(&policy.path)?.grant().is_ok(){
            return Err(Error::Forbidden)
        }
        Ok(DesktopHandle(Arc::downgrade(&self.shared)))
    }
    #[cfg(feature="native")]
    pub(super) fn read_authority(&self)->Authorization{
        let weak=Arc::downgrade(&self.shared);
        Arc::new(move||{
            let shared=weak.upgrade().ok_or(Error::Forbidden)?;
            shared.policy.sync()?;
            if shared.driver.lock().map_err(|_|Error::Internal)?.is_none(){
                return Err(Error::Forbidden)
            }
            Ok(())
        })
    }

    #[cfg(feature="native")]
    pub(super) fn read_selector(&self)->super::fleet::ReadSelector{
        let weak=Arc::downgrade(&self.shared);
        Arc::new(move|release|{
            let shared=weak.upgrade().ok_or(Error::Forbidden)?;
            shared.policy.sync()?;
            let lock=shared.driver.lock().map_err(|_|Error::Internal)?;
            lock.as_ref().ok_or(Error::Forbidden)?.select_pin(release)
        })
    }
    #[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
    pub(crate) fn terminal(&self)->Result<Terminal,Error>{
        if !self.running(){return Err(Error::Forbidden)}
        let registry=&self.shared.policy.initial;
        let recipes:std::collections::BTreeSet<_>=registry.recipes().into_iter()
            .map(|r|(r.profile,r.dependencies)).collect();
        let (profiles,dependencies)=recipes.iter().cloned().unzip();
        let binding=crate::tui::Binding{repository:registry.repository().into(),profiles,dependencies,recipes};
        Ok(Terminal{shared:Arc::clone(&self.shared),binding})
    }
    /// The trusted factory supplies approved Git sources and publication
    /// targets. Forward the exact Authorization to Driver::start_authorized
    /// or pipeline::start. Desktop management remains disconnected.
    pub fn start(
        store_root:&Path,registry_file:&Path,
        factory:impl FnOnce(Manager,Authorization)->Result<Driver,Error>,
    )->Result<Self,Error>{
        Self::start_checked(store_root,registry_file,None,None,factory)
    }

    pub(super) fn start_checked(
        store_root:&Path,registry_file:&Path,resources:Option<Authorization>,
        desktop_policy:Option<Authorization>,
        factory:impl FnOnce(Manager,Authorization)->Result<Driver,Error>,
    )->Result<Self,Error>{
        if !registry_file.is_absolute()||!store_root.is_absolute(){return Err(Error::Forbidden)}
        #[cfg(not(target_os="linux"))]
        if desktop_policy.is_some(){return Err(Error::Forbidden)}
        let initial=Registry::load(registry_file)?;
        let policy=Arc::new(Policy{
            path:registry_file.to_owned(),initial,revoked:AtomicBool::new(false),resources,
            #[cfg(target_os="linux")] desktop_policy,
        });
        policy.sync()?;
        let reg=&policy.initial;
        let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|Error::Internal)?.as_secs();
        let manager=Manager::open(store_root,reg.workspace(),reg.repository(),reg.interval_seconds(),now,reg.recipes())?;
        let authority=Arc::clone(&policy);
        let authorize:Authorization=Arc::new(move||authority.sync());
        authorize()?;
        let driver=factory(manager,Arc::clone(&authorize))?;
        if !driver.bound_to(&authorize)||authorize().is_err()
            || !driver.status().is_ok_and(|s|s.workspace==reg.workspace()&&s.repository==reg.repository()){
            driver.revoke()?;
            return Err(Error::Forbidden)
        }
        let shared=Arc::new(Shared{policy,driver:Mutex::new(Some(driver)),
            #[cfg(target_os="linux")] socket:Mutex::new(None)});
        let (stop,requests)=mpsc::channel();
        let check=Arc::clone(&shared);
        let monitor=thread::Builder::new().name("triai-sync-grants".into()).spawn(move||{
            while let Err(mpsc::RecvTimeoutError::Timeout)=requests.recv_timeout(Duration::from_secs(1)){
                check.refresh()?;
            }
            Ok(())
        }).map_err(|_|Error::Internal)?;
        Ok(Self{shared,stop,monitor:Some(monitor),
            #[cfg(target_os="linux")] disconnected:None,
            #[cfg(target_os="linux")] exit:None,
            #[cfg(target_os="linux")] desktop:None})
    }

    /// Promptly apply a registry notification in addition to periodic checks.
    pub fn refresh(&self)->Result<(),Error>{self.shared.refresh()}

    /// Trusted supervisor health check. No desktop permission is implied.
    pub fn running(&self)->bool{
        self.shared.policy.sync().is_ok()&&self.shared.driver.lock()
            .is_ok_and(|d|d.as_ref().is_some_and(|driver|driver.status().is_ok()))
    }

}

#[cfg(target_os="linux")]
impl Host {
    /// Start only the registered image on a fresh anonymous management port.
    /// An already-open window is never replaced by another launch.
    pub fn open_desktop(&mut self,desktop:&Path)->Result<(),Error>{
        self.open_desktop_for(desktop,None)
    }

    pub(super) fn open_desktop_for(&mut self,desktop:&Path,instance:Option<&crate::instance::Instance>)->Result<(),Error>{
        self.launch_desktop(desktop,instance,None,None,None)
    }

    pub(super) fn launch_desktop(&mut self,desktop:&Path,instance:Option<&crate::instance::Instance>,
        source:Option<SourceReader>,directory:Option<DirectoryReader>,publications:Option<PublicationReader>)->Result<(),Error>{
        self.launch_window(desktop,instance,source,directory,publications,None)
    }

    pub(super) fn launch_window(&mut self,desktop:&Path,instance:Option<&crate::instance::Instance>,
        source:Option<SourceReader>,directory:Option<DirectoryReader>,publications:Option<PublicationReader>,
        bindings:Option<(SourceReader,Authorization)>)->Result<(),Error>{
        self.refresh()?;
        self.shared.policy.desktop()?;
        let watch=bindings.as_ref().map(|(_,check)|check.clone());
        if let Some(check)=&watch{check()?;}
        if self.disconnected.as_ref().is_some_and(|rx|matches!(rx.try_recv(),Err(mpsc::TryRecvError::Empty))){
            return Err(Error::Busy)
        }
        self.shared.disconnect();
        self.desktop=None;
        let store=instance.map(|i|i.root().to_owned());
        self.disconnected=None;
        self.exit=None;
        let image=desktop.to_owned();
        let shared=Arc::clone(&self.shared);
        let (started,ready)=mpsc::channel();
        let (done,disconnected)=mpsc::channel();
        let (finish,exit)=mpsc::channel();
        thread::Builder::new().name("triai-sync-desktop".into()).spawn(move||{
            let policy=Arc::clone(&shared.policy);
            let editor=bindings.as_ref().map(|(_,check)|check.clone());
            let mut server=match Server::spawn_for_store(&image,move||{
                if let Some(check)=&editor{check()?;}
                policy.desktop()
            },store.as_deref(),source,directory,publications){
                Ok(server)=>server,
                Err(error)=>{let _=started.send(Err(error));return}
            };
            if let Some((handle,_))=bindings {server.attach_bindings(handle);}
            match server.shutdown_handle(){
                Ok(handle)=>{
                    if started.send(Ok((handle,server.desktop_identity()))).is_ok(){
                        let _=server.serve(&mut Desktop(Arc::clone(&shared)));
                    }
                }
                Err(error)=>{let _=started.send(Err(error));}
            }
            let mut child=server.into_child();
            drop(shared);
            let _=done.send(());
            let _=finish.send(child.wait());
        }).map_err(|_|Error::Internal)?;
        let (handle,identity)=ready.recv().map_err(|_|Error::Internal)??;
        self.desktop=Some(identity);
        self.disconnected=Some(disconnected);
        self.exit=Some(exit);
        *self.shared.socket.lock().map_err(|_|Error::Internal)?=Some((handle,watch));
        if let Err(error)=self.shared.policy.desktop(){
            self.close_desktop()?;
            return Err(error)
        }
        Ok(())
    }

    pub fn desktop_pid(&self)->Result<u32,Error>{
        self.shared.policy.desktop()?;
        if self.shared.socket.lock().map_err(|_|Error::Internal)?.is_none(){return Err(Error::Forbidden)}
        self.desktop.as_ref().ok_or(Error::Forbidden)?.pid()
    }

    /// Return operation coverage only for the still-authorized live window.
    pub fn desktop_read_coverage(&self)->Result<serde_json::Value,Error>{
        self.desktop_pid()?;
        let mut registry=crate::coverage::Registry::<()>::catalog()?;
        registry.observe_window(self.desktop.as_ref().ok_or(Error::Forbidden)?)?;
        let report=registry.export()?;
        self.desktop_pid()?;
        Ok(report)
    }

    /// Observe only this host's most recently launched desktop. A timeout
    /// neither disconnects the GUI nor consumes a future exit status.
    pub fn wait_desktop(&mut self,timeout:Duration)->Result<ExitStatus,Error>{
        let status=self.exit.as_ref().ok_or(Error::BadQuery)?.recv_timeout(timeout)
            .map_err(|err|match err{
                mpsc::RecvTimeoutError::Timeout=>Error::Timeout,
                mpsc::RecvTimeoutError::Disconnected=>Error::Internal,
            })?;
        self.exit=None;
        self.desktop=None;
        status.map_err(|_|Error::Internal)
    }

    /// Disconnect only the management endpoint. Its process may continue
    /// using the separate read-only service and is reaped on its own exit.
    pub fn close_desktop(&mut self)->Result<(),Error>{
        self.desktop=None;
        self.shared.disconnect();
        if let Some(done)=self.disconnected.take(){
            done.recv().map_err(|_|Error::Internal)?;
        }
        Ok(())
    }

}

impl Host {
    fn finish(&mut self,revoke:bool)->Result<(),Error>{
        let Some(monitor)=self.monitor.take() else{return Ok(())};
        let _=self.stop.send(());
        let revoked=revoke||self.shared.policy.sync().is_err();
        let stopped=self.shared.stop(revoked);
        #[cfg(target_os="linux")]
        let closed=self.close_desktop();
        let watched=monitor.join().map_err(|_|Error::Internal)?;
        stopped?;
        #[cfg(target_os="linux")]
        closed?;
        match watched{
            Err(Error::Forbidden) if revoked=>Ok(()),
            other=>other,
        }
    }
    /// Graceful process shutdown keeps interrupted work eligible for retry.
    pub fn shutdown(mut self)->Result<(),Error>{self.finish(false)}
    /// Explicit repository revocation cancels work without scheduling a retry.
    pub fn revoke(mut self)->Result<(),Error>{self.finish(true)}
}
impl Drop for Host{
    fn drop(&mut self){let _=self.finish(false);}
}

#[cfg(all(test,target_os="linux"))]
mod tests{
    use super::*;
    use crate::repository_sync::Selection;
    use serde_json::{Value,json};
    use sha2::{Digest,Sha256};
    use std::{
        collections::BTreeMap,env,fs,io::Write,
        os::unix::fs::{OpenOptionsExt,PermissionsExt},
    };
    use triai_analysis::workspace::mirror::GitMirror;
    use triai_core::workspace::Inputs;

    struct Setup{_temp:tempfile::TempDir,root:PathBuf,path:PathBuf,policy:Value}
    impl Setup{
        fn new()->Self{
            let temp=tempfile::tempdir().unwrap();
            let root=temp.path().canonicalize().unwrap();
            fs::set_permissions(&root,fs::Permissions::from_mode(0o700)).unwrap();
            let inputs=Inputs{workspace:"w".into(),root:Selection::Branch("main".into()).mount("r").unwrap(),
                dependencies:BTreeMap::new(),configuration:vec![1],producer:"fixture".into(),coverage:vec![1]};
            let policy=json!({"schema":"triai-repository-sync/1","workspace":"w","repository":"r",
                "interval_seconds":60,"allow_sync":true,
                "recipes":[{"profile":"debug","dependencies":"a","inputs":inputs},
                    {"profile":"release","dependencies":"b","inputs":inputs}]});
            Self{_temp:temp,path:root.join("registry.json"),root,policy}
        }
        fn save(&self){
            let next=self.root.join("new");
            fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&next).unwrap()
                .write_all(&serde_json::to_vec(&self.policy).unwrap()).unwrap();
            fs::rename(next,&self.path).unwrap();
        }
        fn start(&self)->Result<Host,Error>{
            Host::start(&self.root,&self.path,driver)
        }
    }
    fn driver(manager:Manager,check:Authorization)->Result<Driver,Error>{
        let git=env::split_paths(&env::var_os("PATH").unwrap())
            .map(|dir|dir.join("git")).find(|p|p.is_absolute()&&p.is_file()).unwrap();
        Driver::start_authorized(manager,GitMirror::new(&git).unwrap(),
            |_,_,_|Ok(()),|_,_|panic!("no tracked branches"),check)
    }

    #[test]
    fn no_implicit_management_or_unchecked_driver(){
        let mut s=Setup::new();
        s.save();
        let mut host=s.start().unwrap();
        assert!(host.running());
        assert_eq!(host.open_desktop(Path::new("/bin/true")),Err(Error::Forbidden));
        assert!(host.running());
        host.shutdown().unwrap();
        let unbound=Host::start(&s.root,&s.path,|manager,_|driver(manager,Arc::new(||Ok(()))));
        assert!(matches!(unbound,Err(Error::Forbidden)));
        s.policy["allow_sync"]=json!(false);
        s.save();
        assert!(matches!(Host::start(&s.root,&s.path,|_,_|panic!("unapproved factory")),Err(Error::Forbidden)));
    }

    #[test]
    fn desktop_exit_and_desktop_only_revocation_leave_sync_running(){
        let mut s=Setup::new();
        // An approved, immediately exiting executable exercises cleanup of
        // a desktop that disappeared even before its first handshake.
        let executable=Path::new("/bin/true").canonicalize().unwrap();
        s.policy["desktop_sha256"]=json!(format!("{:x}",Sha256::digest(fs::read(&executable).unwrap())));
        s.save();
        let mut host=s.start().unwrap();
        assert_eq!(host.wait_desktop(Duration::ZERO),Err(Error::BadQuery));
        assert_eq!(host.desktop_pid(),Err(Error::Forbidden));
        host.open_desktop(&executable).unwrap();
        assert!(host.wait_desktop(Duration::from_secs(10)).unwrap().success());
        assert_eq!(host.desktop_pid(),Err(Error::Forbidden));
        assert_eq!(host.wait_desktop(Duration::ZERO),Err(Error::BadQuery));
        host.close_desktop().unwrap();
        assert!(host.running());
        host.open_desktop(&executable).unwrap();
        s.policy["desktop_sha256"]=Value::Null;
        s.save();
        host.refresh().unwrap();
        assert_eq!(host.desktop_pid(),Err(Error::Forbidden));
        host.close_desktop().unwrap();
        assert_eq!(host.open_desktop(&executable),Err(Error::Forbidden));
        assert!(host.running());
        host.shutdown().unwrap();
        s.start().unwrap().revoke().unwrap();
    }

    #[test]
    fn narrower_registry_stops_driver_and_restoration_requires_fresh_host(){
        let mut s=Setup::new();
        s.save();
        let host=s.start().unwrap();
        let previous=s.policy.clone();
        s.policy["recipes"].as_array_mut().unwrap().pop();
        s.save();
        assert_eq!(host.refresh(),Err(Error::Forbidden));
        assert!(!host.running());
        s.policy=previous;
        s.save();
        assert_eq!(host.refresh(),Err(Error::Forbidden));
        host.shutdown().unwrap();
        let restarted=s.start().unwrap();
        fs::remove_file(&s.path).unwrap();
        assert_eq!(restarted.refresh(),Err(Error::Forbidden));
        restarted.revoke().unwrap();
    }
}
