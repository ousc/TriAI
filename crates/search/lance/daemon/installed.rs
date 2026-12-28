//! Only the installed daemon registers this loader. Service::configure_search
//! verifies the local consent stamp before calling it and during every job.
use std::{
    env, fs::File, io::Read, path::{Path, PathBuf}, sync::Arc,
};
use sha2::{Digest, Sha256};
use triai_daemon::{protocol::Error, service::text::VectorBackend};
use triai_search_lance::{catalog::Catalog,embedding::{Installation,InstalledWorker}};

const DENY:Error=Error::Forbidden;
type Result<T>=std::result::Result<T,Error>;

struct Installed {
    root:PathBuf,
    pin:String,
    #[cfg(unix)]
    assets:Vec<unix::Guard>,
    #[cfg(windows)]
    _locks:Vec<File>,
}
impl InstalledWorker for Installed{
    fn authorized(&self,root:&Path,manifest:&str)->bool{
        if root!=self.root || manifest!=self.pin {return false}
        #[cfg(unix)]
        {self.assets.iter().all(unix::Guard::valid)}
        #[cfg(windows)]
        {!self._locks.is_empty()}
    }
}

fn directory()->Result<PathBuf>{
    let exe=env::current_exe().map_err(|_|DENY)?;
    if exe.file_name()!=Some(std::ffi::OsStr::new(if cfg!(windows){"triai-daemon.exe"}else{"triai-daemon"})){
        return Err(DENY)
    }
    let bin=exe.parent().ok_or(DENY)?;
    #[cfg(target_os="linux")]
    let resources=bin.parent().filter(|_|bin.ends_with("bin")).ok_or(DENY)?.join("lib/triAI");
    #[cfg(target_os="macos")]
    let resources=bin.parent().filter(|p|p.ends_with("triAI.app/Contents") && bin.ends_with("MacOS"))
        .ok_or(DENY)?.join("Resources");
    #[cfg(windows)]
    let resources=bin.to_path_buf();
    Ok(resources.join("staged").join("assets").join("model"))
}

pub(super) fn load(store:&Path,workspace:&str,pin:&str)->Result<(Arc<dyn VectorBackend>,Option<Catalog>)>{
    if option_env!("TRIAI_INSTALLED_MODEL_SHA256")!=Some(pin)
        || pin.bytes().all(|b|b==b'0')
        || env::var_os("TRIAI_INSTALLED_MODEL_SHA256").is_some()
        || env::var_os("TRIAI_LOCAL_MODEL_SHA256").is_some()
        || !store.is_absolute() || workspace.trim().is_empty(){return Err(DENY)}
    let root=directory()?;
    let manifest=root.join("installation.json");
    #[cfg(windows)]
    let mut locks=triai_daemon::windows_policy::pin_model(&root,pin)?;
    #[cfg(unix)]
    let mut assets=unix::directory(&root,&manifest)?;
    let mut bytes=Vec::new();
    File::open(&manifest).map_err(|_|DENY)?.take(1_048_577).read_to_end(&mut bytes).map_err(|_|DENY)?;
    if bytes.len()>1_048_576 || format!("{:x}",Sha256::digest(&bytes))!=pin{return Err(DENY)}
    let spec:Installation=serde_json::from_slice(&bytes).map_err(|_|DENY)?;
    let name=if cfg!(windows){"triai-embed-worker.exe"}else{"triai-embed-worker"};
    if spec.launcher.file!=Path::new(name){return Err(DENY)}
    #[cfg(unix)]
    unix::pin(&root,&spec,&mut assets)?;
    #[cfg(windows)]
    locks.extend(triai_daemon::windows_policy::pin_vector_cache(store,workspace)?);
    let root=root.canonicalize().map_err(|_|DENY)?;
    let worker=Arc::new(Installed{root:root.clone(),pin:pin.into(),
        #[cfg(unix)]
        assets,
        #[cfg(windows)]
        _locks:locks,
    });
    let backend=crate::backend::bundled(root,bytes,pin.into(),worker)?;
    #[cfg(windows)]
    let cache={
        let path=store.parent().ok_or(DENY)?.join("vector-index").join(workspace);
        // All existing directories are pinned by the cache grant above.
        Some(Catalog::open(&path).map_err(|_|Error::IndexNotReady)?)
    };
    #[cfg(unix)]
    let cache=None;
    Ok((Arc::new(backend),cache))
}

#[cfg(unix)]
mod unix{
    use super::*;
    use std::{fs::{Metadata,OpenOptions},os::unix::fs::{MetadataExt,OpenOptionsExt},path::Component};
    type Stamp=(u64,u64,u64,i64,i64,u32);
    fn stamp(m:&Metadata)->Stamp{(m.dev(),m.ino(),m.len(),m.ctime(),m.ctime_nsec(),m.mode())}

    pub(super) struct Guard{path:PathBuf,file:File,stamp:Stamp}
    impl Guard{
        fn new(path:&Path,directory:bool,executable:bool)->Result<Self>{
            let meta=path.symlink_metadata().map_err(|_|DENY)?;
            let wrong_type=if directory{!meta.is_dir()}else{
                !meta.is_file() || meta.nlink()!=1 || meta.len()==0 ||
                (meta.mode()&0o111!=0)!=executable
            };
            if (meta.uid()!=0 && meta.uid()!=rustix::process::geteuid().as_raw())
                || meta.mode()&0o6022!=0 || wrong_type {return Err(DENY)}
            let file=OpenOptions::new().read(true)
                .custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC)
                .open(path).map_err(|_|DENY)?;
            let lock=Self{path:path.into(),file,stamp:stamp(&meta)};
            if !lock.valid(){return Err(DENY)}
            Ok(lock)
        }
        pub(super) fn valid(&self)->bool{
            self.file.metadata().is_ok_and(|m|stamp(&m)==self.stamp) &&
                self.path.symlink_metadata().is_ok_and(|m|stamp(&m)==self.stamp)
        }
    }
    pub(super) fn directory(root:&Path,manifest:&Path)->Result<Vec<Guard>>{
        if root.canonicalize().map_err(|_|DENY)?!=root{return Err(DENY)}
        let mut locks=Vec::new();
        for path in root.ancestors().take(4){locks.push(Guard::new(path,true,false)?)}
        locks.push(Guard::new(manifest,false,false)?);
        Ok(locks)
    }
    pub(super) fn pin(root:&Path,spec:&Installation,locks:&mut Vec<Guard>)->Result<()>{
        let mut directories=std::collections::BTreeSet::from([root.to_owned()]);
        let mut files=std::collections::BTreeSet::from([root.join("installation.json")]);
        for asset in [&spec.license,&spec.tokenizer,&spec.weights,&spec.runtime,&spec.launcher]{
            let mut current=root.to_owned();
            let mut parts=asset.file.components().peekable();
            while let Some(part)=parts.next(){
                let Component::Normal(name)=part else{return Err(DENY)};
                current.push(name);
                locks.push(Guard::new(&current,parts.peek().is_some(),asset.file==spec.launcher.file)?);
                if parts.peek().is_some(){directories.insert(current.clone());}
            }
            if !files.insert(current){return Err(DENY)}
        }
        // The native loader must not discover an unlisted library beside
        // the runtime, including in a nested directory.
        for dir in &directories {
            for entry in std::fs::read_dir(dir).map_err(|_|DENY)? {
                let path=entry.map_err(|_|DENY)?.path();
                if !files.contains(&path) && !directories.contains(&path){return Err(DENY)}
            }
        }
        Ok(())
    }
}
