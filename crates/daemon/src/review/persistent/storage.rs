//! The archive and trusted heads are separate host-provisioned directories.
//! The host must protect the latter against modification or rollback. A
//! digest stored beside untrusted votes cannot establish their authenticity.
use super::{Error,Image,digest,key};
use std::{fs::{self,File},io::{Read,Write},path::{Path,PathBuf}};

const MAX:u64=64*1024*1024;

struct Directory {
    path:PathBuf,
    #[cfg(unix)]
    handle:File,
}

#[cfg(unix)]
impl Directory{
    fn open(path:&Path)->Result<Self,Error>{
        use rustix::fs::{open,OFlags,Mode};
        use std::os::unix::fs::MetadataExt;
        if !path.is_absolute()||path.canonicalize().map_err(|_|Error::Forbidden)?!=path{
            return Err(Error::Forbidden)
        }
        let handle=File::from(open(path,OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,
            Mode::empty()).map_err(|_|Error::Forbidden)?);
        let meta=handle.metadata().map_err(|_|Error::Internal)?;
        if meta.uid()!=rustix::process::geteuid().as_raw() || meta.mode()&0o077!=0{
            return Err(Error::Forbidden)
        }
        Ok(Self{path:path.to_owned(),handle})
    }
    fn check(&self)->Result<(),Error>{
        use std::os::unix::fs::MetadataExt;
        let pinned=self.handle.metadata().map_err(|_|Error::Internal)?;
        let current=fs::symlink_metadata(&self.path).map_err(|_|Error::Forbidden)?;
        if !current.is_dir() || (pinned.dev(),pinned.ino())!=(current.dev(),current.ino()) ||
            current.mode()&0o077!=0 || current.uid()!=rustix::process::geteuid().as_raw(){
            return Err(Error::Forbidden)
        }
        Ok(())
    }
    fn file(&self,name:&str)->Result<File,Error>{
        use rustix::fs::{openat,OFlags,Mode};
        use std::os::unix::fs::MetadataExt;
        self.check()?;
        let file=File::from(openat(&self.handle,name,OFlags::RDONLY|OFlags::NONBLOCK|OFlags::NOFOLLOW|OFlags::CLOEXEC,
            Mode::empty()).map_err(|_|Error::ReplayMismatch)?);
        let meta=file.metadata().map_err(|_|Error::Internal)?;
        if !meta.is_file()||meta.nlink()!=1||meta.uid()!=rustix::process::geteuid().as_raw()||meta.mode()&0o077!=0{
            return Err(Error::Forbidden)
        }
        Ok(file)
    }
    fn replace(&self,name:&str,bytes:&[u8],check:&dyn Fn()->Result<(),Error>)->Result<(),Error>{
        use rustix::fs::{openat,unlinkat,renameat,AtFlags,OFlags,Mode};
        self.check()?;
        let tmp=format!("{name}.pending");
        match unlinkat(&self.handle,tmp.as_str(),AtFlags::empty()){
            Ok(())|Err(rustix::io::Errno::NOENT)=>{},
            Err(_)=>return Err(Error::Internal),
        }
        let mut file=File::from(openat(&self.handle,tmp.as_str(),
            OFlags::WRONLY|OFlags::CREATE|OFlags::EXCL|OFlags::CLOEXEC|OFlags::NOFOLLOW,
            Mode::RUSR|Mode::WUSR).map_err(|_|Error::Internal)?);
        let result=(||{
            file.write_all(bytes).and_then(|_|file.sync_all()).map_err(|_|Error::Internal)?;
            drop(file);
            self.check()?;
            check()?;
            renameat(&self.handle,tmp.as_str(),&self.handle,name).map_err(|_|Error::Internal)?;
            self.handle.sync_all().map_err(|_|Error::Internal)
        })();
        if result.is_err(){let _=unlinkat(&self.handle,tmp.as_str(),AtFlags::empty());}
        result
    }
}

// On Windows the trusted host additionally enforces private ACLs on both roots.
#[cfg(not(unix))]
impl Directory{
    fn open(path:&Path)->Result<Self,Error>{
        if !path.is_absolute()||!fs::symlink_metadata(path).is_ok_and(|m|m.is_dir()){
            return Err(Error::Forbidden)
        }
        Ok(Self{path:path.canonicalize().map_err(|_|Error::Forbidden)?})
    }
    fn file(&self,name:&str)->Result<File,Error>{
        let path=self.path.join(name);
        if !fs::symlink_metadata(&path).is_ok_and(|m|m.is_file()){return Err(Error::ReplayMismatch)}
        File::open(path).map_err(|_|Error::Internal)
    }
    fn replace(&self,name:&str,bytes:&[u8],check:&dyn Fn()->Result<(),Error>)->Result<(),Error>{
        let tmp=self.path.join(format!("{name}.pending"));
        match fs::remove_file(&tmp){
            Ok(())=>{},
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
            Err(_)=>return Err(Error::Internal),
        }
        let mut file=File::create_new(&tmp).map_err(|_|Error::Internal)?;
        file.write_all(bytes).and_then(|_|file.sync_all()).map_err(|_|Error::Internal)?;
        drop(file);
        if let Err(error)=check(){
            let _=fs::remove_file(tmp);
            return Err(error);
        }
        fs::rename(tmp,self.path.join(name)).map_err(|_|Error::Internal)
    }
}

pub(super) struct Storage{
    objects:Directory,
    heads:Directory,
    head:String,
}

impl Storage{
    pub(super) fn new(objects:&Path,heads:&Path,workspace:&str,release:&str)->Result<Self,Error>{
        let objects=Directory::open(objects)?;
        let heads=Directory::open(heads)?;
        if heads.path.starts_with(&objects.path)||objects.path.starts_with(&heads.path){return Err(Error::Forbidden)}
        Ok(Self{objects,heads,head:format!("review-{}.head",key((workspace,release))?)})
    }
    pub(super) fn initialize(&self,image:&Image,authorize:&dyn Fn()->Result<(),Error>)->Result<(),Error>{
        let check=||{
            authorize()?;
            match fs::symlink_metadata(self.heads.path.join(&self.head)){
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),
                _=>Err(Error::StaleParent)
            }
        };
        check()?;
        self.commit_checked(image,&check)
    }
    pub(super) fn current(&self)->Result<String,Error>{
        let mut sha=String::new();
        self.heads.file(&self.head)?.take(65).read_to_string(&mut sha).map_err(|_|Error::ReplayMismatch)?;
        if sha.len()!=64||!sha.bytes().all(|b|b.is_ascii_hexdigit()){return Err(Error::ReplayMismatch)}
        Ok(sha)
    }
    pub(super) fn read(&self)->Result<Image,Error>{
        let sha=self.current()?;
        let mut data=Vec::new();
        self.objects.file(&sha)?.take(MAX+1).read_to_end(&mut data).map_err(|_|Error::ReplayMismatch)?;
        if data.len() as u64>MAX||digest(&data)!=sha{return Err(Error::ReplayMismatch)}
        let (format,image):(String,Image)=serde_json::from_slice(&data).map_err(|_|Error::ReplayMismatch)?;
        if format!="review/2"{return Err(Error::ReplayMismatch)}
        Ok(image)
    }
    pub(super) fn commit_checked(&self,image:&Image,check:&dyn Fn()->Result<(),Error>)->Result<(),Error>{
        let data=serde_json::to_vec(&("review/2",image)).map_err(|_|Error::Internal)?;
        if data.len() as u64>MAX{return Err(Error::BadSource)}
        let sha=digest(&data);
        self.objects.replace(&sha,&data,check)?;
        self.heads.replace(&self.head,sha.as_bytes(),check)
    }
}
