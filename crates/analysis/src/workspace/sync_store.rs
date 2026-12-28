//! A private per-workspace, per-repository checkpoint. The caller holds Store
//! through shutdown and persists begin() before dispatching work. Interrupted
//! jobs get a new scheduler revision and a pending run on reopen. Never promote
//! a pending file, or silently replace a damaged checkpoint with defaults.
use super::sync::{Failure, Scheduler};
use std::path::Path;

#[cfg(windows)]
mod windows;

#[cfg(any(target_os="linux",target_os="macos",windows))]
mod native {
    use super::*;
    use sha2::{Digest,Sha256};
    #[cfg(unix)]
    use std::{
        ffi::{CStr,CString},
        fs::{File,OpenOptions},
        io::{self,Read,Write,ErrorKind},
        os::unix::{fs::{MetadataExt,OpenOptionsExt},io::{AsRawFd,FromRawFd}},
    };

    const MAX:usize=64*1024*1024;
    const HEADER:&[u8;8]=b"TRISYNC1";
    #[cfg(unix)]
    const FINAL:&CStr=c"checkpoint";
    #[cfg(unix)]
    const TEMP:&CStr=c"checkpoint.pending";

    pub struct Store{
        #[cfg(windows)]
        directory:windows::Directory,
        #[cfg(unix)]
        directory:File,
        #[cfg(unix)]
        owner:u32,
        workspace:String,
        repository:String,
        revision:u64,
        digest:[u8;32],
        metadata:Vec<u8>,
        restored:bool,
    }

    #[cfg(unix)]
    impl Drop for Store {
        fn drop(&mut self) {
            // A concurrently spawned child may still hold a duplicate until
            // exec. Release the lock when the owning process closes its store.
            if self.owner == std::process::id() {
                // SAFETY: the directory remains open until after this method.
                unsafe { libc::flock(self.directory.as_raw_fd(), libc::LOCK_UN); }
            }
        }
    }

    #[cfg(all(test,unix))]
    impl Store {
        pub(super) fn duplicate_directory(&self) -> File {
            self.directory.try_clone().unwrap()
        }
    }

    #[cfg(unix)]
    fn io_failure(_:io::Error)->Failure{Failure::Build}
    #[cfg(unix)]
    fn private(file:&File,mask:u32,is_dir:bool)->Result<(),Failure>{
        let m=file.metadata().map_err(io_failure)?;
        // SAFETY: geteuid has no arguments or memory preconditions.
        if m.uid()!=unsafe{libc::geteuid()} || m.mode()&mask!=0 ||
            (if is_dir{!m.is_dir()}else{!m.is_file() || m.nlink()!=1}){
            return Err(Failure::Unauthorized)
        }
        Ok(())
    }
    #[cfg(unix)]
    fn open_dir(path:&Path)->Result<File,Failure>{
        OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_DIRECTORY)
            .open(path).map_err(|_|Failure::Unauthorized)
    }
    fn scope(workspace:&str,repository:&str)->String{
        let mut key=Sha256::new();
        key.update((workspace.len() as u64).to_be_bytes());
        key.update(workspace.as_bytes());
        key.update(repository.as_bytes());
        format!("sync-{:x}",key.finalize())
    }
    #[cfg(unix)]
    fn directory(root:&Path,workspace:&str,repository:&str)->Result<File,Failure>{
        let parent=open_dir(root)?;
        private(&parent,0o022,true)?;
        let name=CString::new(scope(workspace,repository)).map_err(|_|Failure::Invalid)?;
        // SAFETY: both parent and name remain live. Keep all operations
        // relative to verified descriptors even if the host root is moved.
        if unsafe{libc::mkdirat(parent.as_raw_fd(),name.as_ptr(),0o700)}==0{
            parent.sync_all().map_err(io_failure)?;
        }else if io::Error::last_os_error().kind()!=ErrorKind::AlreadyExists{
            return Err(Failure::Build)
        }
        let dir=file(&parent,&name,libc::O_RDONLY|libc::O_DIRECTORY).map_err(|_|Failure::Unauthorized)?;
        private(&dir,0o077,true)?;
        // SAFETY: dir owns the descriptor for the entire call. Closing the
        // last descriptor releases this nonblocking advisory lock on crash.
        if unsafe{libc::flock(dir.as_raw_fd(),libc::LOCK_EX|libc::LOCK_NB)}!=0{
            return Err(Failure::Build)
        }
        Ok(dir)
    }
    #[cfg(unix)]
    fn file(dir:&File,name:&CStr,flags:i32)->io::Result<File>{
        // SAFETY: both borrows outlive openat, mode is promoted to int for
        // the variadic argument, and a successful fd is owned exactly once.
        let fd=unsafe{libc::openat(dir.as_raw_fd(),name.as_ptr(),
            flags|libc::O_CLOEXEC|libc::O_NOFOLLOW|libc::O_NONBLOCK,0o600 as libc::c_int)};
        if fd<0{return Err(io::Error::last_os_error())}
        Ok(unsafe{File::from_raw_fd(fd)})
    }
    #[cfg(unix)]
    fn discard(dir:&File)->Result<(),Failure>{
        // SAFETY: fixed relative name, live descriptor. Never follow links.
        if unsafe{libc::unlinkat(dir.as_raw_fd(),TEMP.as_ptr(),0)}!=0 &&
            io::Error::last_os_error().kind()!=ErrorKind::NotFound{return Err(Failure::Build)}
        Ok(())
    }
    impl Store{
        pub fn open(root:&Path,workspace:&str,repository:&str,interval_secs:u64,now:u64)
            ->Result<(Self,Scheduler),Failure>{
            if workspace.trim().is_empty(){return Err(Failure::Invalid)}
            let fresh=Scheduler::new(repository.into(),interval_secs,now)?;
            #[cfg(windows)]
            let directory=windows::Directory::open(root,&scope(workspace,repository))?;
            #[cfg(unix)]
            let directory=directory(root,workspace,repository)?;
            #[cfg(unix)]
            discard(&directory)?;
            let mut store=Self{directory,#[cfg(unix)] owner:std::process::id(),workspace:workspace.into(),repository:repository.into(),
                revision:0,digest:[0;32],metadata:Vec::new(),restored:false};
            #[cfg(windows)]
            let checkpoint=store.directory.read(MAX)?;
            #[cfg(unix)]
            let checkpoint=match file(&store.directory,FINAL,libc::O_RDONLY){
                Ok(f)=>{
                    private(&f,0o077,false)?;
                    let mut bytes=Vec::new();
                    f.take(MAX as u64+1).read_to_end(&mut bytes).map_err(io_failure)?;
                    Some(bytes)
                }
                Err(e) if e.kind()==ErrorKind::NotFound=>None,
                Err(e)=>return Err(io_failure(e)),
            };
            store.restored=checkpoint.is_some();
            let scheduler=match checkpoint{
                Some(bytes)=>{
                    if bytes.len()>MAX || bytes.len()<48 || !bytes.starts_with(HEADER){return Err(Failure::Invalid)}
                    let (body,checksum)=bytes.split_at(bytes.len()-32);
                    if store.checksum(body).as_slice()!=checksum{return Err(Failure::Invalid)}
                    let len=u64::from_be_bytes(body[8..16].try_into().map_err(|_|Failure::Invalid)?);
                    if len>(body.len()-16) as u64{return Err(Failure::Invalid)}
                    let (data,metadata)=body[16..].split_at(len as usize);
                    let scheduler=Scheduler::restore(data)?;
                    store.metadata=metadata.to_vec();
                    store.digest=Sha256::digest(data).into();
                    if scheduler.save()?==data{store.revision=scheduler.state().revision;}
                    scheduler
                }
                None=>fresh,
            };
            store.save(&scheduler)?;
            Ok((store,scheduler))
        }
        fn checksum(&self,body:&[u8])->[u8;32]{
            let mut hash=Sha256::new();
            for data in [self.workspace.as_bytes(),self.repository.as_bytes(),body]{
                hash.update((data.len() as u64).to_be_bytes());
                hash.update(data);
            }
            hash.finalize().into()
        }
        pub fn metadata(&self)->&[u8]{&self.metadata}
        /// Recorded under the exclusive lock, before writing the first
        /// checkpoint. An existing empty scheduler is still a restoration.
        pub fn restored(&self)->bool{self.restored}
        pub fn save(&mut self,s:&Scheduler)->Result<(),Failure>{
            self.save_with(s,&self.metadata.clone())
        }
        /// Metadata is a host-owned opaque mapping of approved handles, never
        /// a credential store. Both parts always move to disk in one rename.
        pub fn save_with(&mut self,s:&Scheduler,metadata:&[u8])->Result<(),Failure>{
            let state=s.state();
            if state.repository!=self.repository || state.branches.values().any(|b|b.inputs.workspace!=self.workspace){
                return Err(Failure::Unauthorized)
            }
            let data=s.save()?;
            if data.len().saturating_add(metadata.len())>MAX-48{return Err(Failure::Invalid)}
            let digest:[u8;32]=Sha256::digest(&data).into();
            if state.revision<self.revision || (state.revision==self.revision && self.digest!=digest){
                return Err(Failure::Cancelled)
            }
            if state.revision==self.revision && metadata==self.metadata{
                #[cfg(windows)]
                return self.directory.check();
                #[cfg(unix)]
                return self.directory.sync_all().map_err(io_failure)
            }
            let mut bytes=Vec::with_capacity(48+data.len()+metadata.len());
            bytes.extend_from_slice(HEADER);
            bytes.extend_from_slice(&(data.len() as u64).to_be_bytes());
            bytes.extend_from_slice(&data);
            bytes.extend_from_slice(metadata);
            bytes.extend_from_slice(&self.checksum(&bytes));
            #[cfg(windows)]
            self.directory.replace(&bytes)?;
            #[cfg(unix)]
            {
            discard(&self.directory)?;
            let mut pending=file(&self.directory,TEMP,libc::O_CREAT|libc::O_EXCL|libc::O_WRONLY).map_err(io_failure)?;
            pending.write_all(&bytes).and_then(|_|pending.sync_all()).map_err(io_failure)?;
            drop(pending);
            let fd=self.directory.as_raw_fd();
            // SAFETY: same locked directory, both filenames are static C strings.
            if unsafe{libc::renameat(fd,TEMP.as_ptr(),fd,FINAL.as_ptr())}!=0{return Err(Failure::Build)}
            }
            self.revision=state.revision;
            self.digest=digest;
            self.metadata=metadata.to_vec();
            #[cfg(unix)]
            { self.directory.sync_all().map_err(io_failure) }
            #[cfg(windows)]
            { Ok(()) }
        }
    }
}

#[cfg(any(target_os="linux",target_os="macos",windows))]
pub use native::Store;

#[cfg(not(any(target_os="linux",target_os="macos",windows)))]
pub struct Store(());
#[cfg(not(any(target_os="linux",target_os="macos",windows)))]
impl Store{
    pub fn open(_:&Path,_:&str,_:&str,_:u64,_:u64)->Result<(Self,Scheduler),Failure>{Err(Failure::Unauthorized)}
    pub fn metadata(&self)->&[u8]{&[]}
    pub fn save(&mut self,_:&Scheduler)->Result<(),Failure>{Err(Failure::Unauthorized)}
    pub fn save_with(&mut self,_:&Scheduler,_:&[u8])->Result<(),Failure>{Err(Failure::Unauthorized)}
}

#[cfg(all(test,any(target_os="linux",target_os="macos")))]
mod tests{
    use super::*;
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt,MetadataExt,PermissionsExt,symlink},
        path::PathBuf,
        sync::atomic::{AtomicUsize,Ordering},
    };
    use triai_core::workspace::{Inputs,Mount,Selection};

    struct Root(PathBuf);
    impl Root{
        fn new()->Self{
            static NEXT:AtomicUsize=AtomicUsize::new(0);
            let path=std::env::temp_dir().join(format!("triai-sync-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }
        fn directory(&self)->PathBuf{
            fs::read_dir(&self.0).unwrap().next().unwrap().unwrap().path()
        }
        fn open(&self)->Result<(Store,Scheduler),Failure>{Store::open(&self.0,"w","app",60,10)}
    }
    impl Drop for Root{
        fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}
    }
    fn inputs(workspace:&str)->Inputs{
        Inputs{
            workspace:workspace.into(),root:Mount{repository:"app".into(),selection:Selection::Branch("main".into())},
            dependencies:Default::default(),configuration:b"debug".to_vec(),producer:"tests".into(),coverage:b"src".to_vec(),
        }
    }
    #[test]
    fn reopening_does_not_wait_for_a_child_to_exec() {
        let root = Root::new();
        let (store, _) = root.open().unwrap();
        let inherited = store.duplicate_directory();
        assert!(root.open().is_err());
        drop(store);
        let (next, _) = root.open().unwrap();
        drop(inherited);
        assert!(root.open().is_err());
        drop(next);
    }
    #[test]
    fn restart_queues_interrupted_scan_and_discards_partial_file(){
        let root=Root::new();
        let (mut store,mut s)=root.open().unwrap();
        let initial=s.save().unwrap();
        assert!(root.open().is_err());
        s.track("main".into(),inputs("w"),10).unwrap();
        s.configure(true,false,90,10).unwrap();
        store.save_with(&s,b"profile-1").unwrap();
        let generation=s.begin(11).unwrap().unwrap().generation();
        store.save(&s).unwrap();
        assert_eq!(store.save(&Scheduler::restore(&initial).unwrap()),Err(Failure::Cancelled));
        drop(store);
        let dir=root.directory();
        assert_eq!(fs::metadata(&dir).unwrap().mode()&0o077,0);
        assert_eq!(fs::metadata(dir.join("checkpoint")).unwrap().mode()&0o077,0);
        fs::write(dir.join("checkpoint.pending"),b"partial").unwrap();
        let (store,restored)=root.open().unwrap();
        assert!(!dir.join("checkpoint.pending").exists());
        assert_eq!(store.metadata(),b"profile-1");
        assert_eq!(restored.state().interval_secs,90);
        assert!(!restored.state().running);
        assert!(restored.state().manual_pending);
        drop(store);
        let (_store,mut again)=root.open().unwrap();
        assert_eq!(restored.state(),again.state());
        assert!(again.begin(12).unwrap().unwrap().generation()>generation);
    }
    #[test]
    fn reject_cross_scope_state_and_damaged_checkpoint(){
        let root=Root::new();
        let (mut store,mut s)=root.open().unwrap();
        s.track("main".into(),inputs("other"),10).unwrap();
        assert_eq!(store.save(&s),Err(Failure::Unauthorized));
        let path=root.directory().join("checkpoint");
        drop(store);
        let mut bytes=fs::read(&path).unwrap();
        bytes[20]^=1;
        fs::write(&path,&bytes).unwrap();
        assert!(matches!(root.open(),Err(Failure::Invalid)));
        assert_eq!(fs::read(path).unwrap(),bytes);
    }
    #[test]
    fn refuse_public_directory_and_never_follow_checkpoint_links(){
        let root=Root::new();
        drop(root.open().unwrap());
        let dir=root.directory();
        let path=dir.join("checkpoint");
        let external=root.0.join("untouched");
        fs::write(&external,b"unchanged").unwrap();
        symlink(&external,dir.join("checkpoint.pending")).unwrap();
        drop(root.open().unwrap());
        fs::remove_file(&path).unwrap();
        symlink(&external,&path).unwrap();
        assert!(root.open().is_err());
        assert_eq!(fs::read(external).unwrap(),b"unchanged");
        fs::set_permissions(dir,fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(root.open(),Err(Failure::Unauthorized)));
    }
}
