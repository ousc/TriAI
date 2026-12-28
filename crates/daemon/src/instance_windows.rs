//! Local Windows pipe endpoint. The pipe name is a locator only. The kernel
//! enforces the DACL and both peers check process identities before Hello.
#[path = "instance_windows/server.rs"]
mod server;
pub use server::{ServerListener, ServerPeer, ServerPipe};
use sha2::{Digest,Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self,Error,ErrorKind},
    os::windows::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt,MetadataExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component,Path,PathBuf,Prefix},
    ptr::null_mut,
    sync::Mutex,
    time::{Duration,Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_SHARING_VIOLATION, HANDLE, INVALID_HANDLE_VALUE,LocalFree},
    Security::{
        Authorization::{ConvertSidToStringSidW,ConvertStringSecurityDescriptorToSecurityDescriptorW,GetSecurityInfo,SDDL_REVISION_1,SE_FILE_OBJECT},
        GetTokenInformation,OWNER_SECURITY_INFORMATION, PSID,SECURITY_ATTRIBUTES,TOKEN_QUERY,TOKEN_USER,TokenUser,
    },
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT,FILE_FLAG_BACKUP_SEMANTICS,FILE_FLAG_FIRST_PIPE_INSTANCE,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,FILE_LIST_DIRECTORY,FILE_READ_ATTRIBUTES,FILE_READ_DATA,
        FILE_SHARE_READ,FILE_SHARE_WRITE,FILE_WRITE_DATA,FileIdInfo,GetDriveTypeW,GetFileInformationByHandleEx,
        PIPE_ACCESS_DUPLEX,READ_CONTROL,SECURITY_IDENTIFICATION,SECURITY_SQOS_PRESENT,SYNCHRONIZE,
    },
    System::{
        Pipes::{ConnectNamedPipe,CreateNamedPipeW,GetNamedPipeClientProcessId,
            GetNamedPipeServerProcessId,PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES,WaitNamedPipeW},
        Threading::{GetCurrentProcess,OpenProcess,OpenProcessToken,PROCESS_QUERY_LIMITED_INFORMATION},
    },
};

fn denied()->Error{ErrorKind::PermissionDenied.into()}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}

struct Local(*mut std::ffi::c_void);
impl Drop for Local{
    fn drop(&mut self){
        // SAFETY: constructed only from the allocated output of security APIs.
        unsafe{LocalFree(self.0);}
    }
}

// SAFETY: sid must point to a live, OS-provided SID for this call.
unsafe fn sid_string(sid:PSID)->io::Result<String>{
    let mut text=null_mut();
    // SAFETY: the SID is valid by caller contract, output is a local pointer.
    if sid.is_null()||unsafe{ConvertSidToStringSidW(sid,&mut text)}==0{return Err(denied())}
    let _guard=Local(text.cast());
    // SAFETY: the conversion API returns a nul-terminated UTF-16 string.
    unsafe{
        let mut len=0;
        while *text.add(len)!=0{len+=1;}
        String::from_utf16(std::slice::from_raw_parts(text,len)).map_err(|_|denied())
    }
}

pub(crate) fn user(process:HANDLE)->io::Result<String>{
    let mut handle=null_mut();
    // SAFETY: process is a live process handle and the output starts empty.
    if unsafe{OpenProcessToken(process,TOKEN_QUERY,&mut handle)}==0{return Err(Error::last_os_error())}
    // SAFETY: successful OpenProcessToken transfers one token handle.
    let token=unsafe{OwnedHandle::from_raw_handle(handle)};
    let mut bytes=0;
    // SAFETY: the first call retrieves only the required buffer length.
    unsafe{GetTokenInformation(token.as_raw_handle(),TokenUser,null_mut(),0,&mut bytes);}
    if (bytes as usize)<size_of::<TOKEN_USER>(){return Err(denied())}
    let mut words=vec![0usize;(bytes as usize).div_ceil(size_of::<usize>())];
    // SAFETY: words is pointer-aligned and has at least bytes writable bytes.
    if unsafe{GetTokenInformation(token.as_raw_handle(),TokenUser,words.as_mut_ptr().cast(),bytes,&mut bytes)}==0{
        return Err(Error::last_os_error())
    }
    // SAFETY: TOKEN_USER and its SID remain in words during conversion.
    unsafe{sid_string((*words.as_ptr().cast::<TOKEN_USER>()).User.Sid)}
}

fn owner(file:&File)->io::Result<String>{
    let mut sid=null_mut();
    let mut security=null_mut();
    // SAFETY: file stays open and only owner and descriptor outputs are requested.
    let result=unsafe{GetSecurityInfo(file.as_raw_handle(),SE_FILE_OBJECT,OWNER_SECURITY_INFORMATION,
        &mut sid,null_mut(),null_mut(),null_mut(),&mut security)};
    if result!=0{return Err(Error::from_raw_os_error(result as i32))}
    let _guard=Local(security);
    // SAFETY: the SID points into the descriptor, still held by the guard.
    unsafe{sid_string(sid)}
}

struct Location{
    path:PathBuf,
    endpoint:String,
    sid:String,
    // Deny delete/rename of every traversed directory while the endpoint
    // and the instance lock still depend on this pathname.
    _directories:Vec<File>,
}
impl Location{
    fn open(input:&Path)->io::Result<Self>{
        // Do not canonicalize an untrusted path: that would follow a junction
        // or contact a UNC server before locality has been established.
        let mut components=input.components();
        let Some(Component::Prefix(prefix))=components.next() else{return Err(denied())};
        let drive=match prefix.kind(){
            Prefix::Disk(d)|Prefix::VerbatimDisk(d)=>d,
            _=>return Err(denied()),
        };
        if components.next()!=Some(Component::RootDir){return Err(denied())}
        let drive_root=[u16::from(drive),58,92,0];
        // SAFETY: drive_root is a terminated drive root. Require DRIVE_FIXED.
        if unsafe{GetDriveTypeW(drive_root.as_ptr())}!=3{return Err(denied())}
        let mut path=PathBuf::from(format!(r"\\?\{}:\",char::from(drive)));
        let mut directories=Vec::new();
        let mut parts=components.filter(|part|*part!=Component::CurDir).peekable();
        while let Some(part)=parts.next(){
            let Component::Normal(name)=part else{return Err(denied())};
            // Reject alternate streams, verbatim path separators and names
            // that would change meaning under ordinary Win32 normalization.
            if directories.len()>=256 || name.encode_wide().any(|c|matches!(c,0..=31|47|58|92))
                || matches!(name.encode_wide().last(),Some(32|46)){
                return Err(denied())
            }
            path.push(name);
            // A metadata-only handle is exempt from share-mode checking.
            let mut access=FILE_LIST_DIRECTORY|FILE_READ_ATTRIBUTES;
            if parts.peek().is_none(){access|=READ_CONTROL;}
            let directory=OpenOptions::new().access_mode(access)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS|FILE_FLAG_OPEN_REPARSE_POINT)
                .share_mode(FILE_SHARE_READ|FILE_SHARE_WRITE).open(&path)?;
            let meta=directory.metadata()?;
            if !meta.is_dir()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0{return Err(denied())}
            directories.push(directory);
        }
        let directory=directories.last().ok_or_else(denied)?;
        // SAFETY: the current process pseudo-handle does not require closing.
        let sid=user(unsafe{GetCurrentProcess()})?;
        if owner(directory)?!=sid{return Err(denied())}
        let mut info=FILE_ID_INFO::default();
        // SAFETY: output matches FileIdInfo and remains live for the whole call.
        if unsafe{GetFileInformationByHandleEx(directory.as_raw_handle(),FileIdInfo,
            (&raw mut info).cast(),size_of::<FILE_ID_INFO>() as u32)}==0{return Err(Error::last_os_error())}
        let mut hash=Sha256::new();
        hash.update(info.VolumeSerialNumber.to_le_bytes());
        hash.update(info.FileId.Identifier);
        hash.update(sid.as_bytes());
        let endpoint=format!(r"\\.\pipe\triai-{:x}",hash.finalize());
        Ok(Self{path,endpoint,sid,_directories:directories})
    }

    fn pipe(&self,first:bool)->io::Result<File>{
        self.create_pipe(first,false)
    }

    fn create_pipe(&self,first:bool,overlapped:bool)->io::Result<File>{
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;
        let policy=wide(&format!("O:{}D:P(A;;GA;;;{})",self.sid,self.sid));
        let mut desc=null_mut();
        // SAFETY: only the OS-derived SID is interpolated into this SDDL.
        if unsafe{ConvertStringSecurityDescriptorToSecurityDescriptorW(policy.as_ptr(),
            SDDL_REVISION_1,&mut desc,null_mut())}==0{return Err(Error::last_os_error())}
        let _guard=Local(desc);
        let attrs=SECURITY_ATTRIBUTES{nLength:size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor:desc,bInheritHandle:0};
        let flags=PIPE_ACCESS_DUPLEX | (if first{FILE_FLAG_FIRST_PIPE_INSTANCE}else{0})
            | (if overlapped{FILE_FLAG_OVERLAPPED}else{0});
        // SAFETY: name and descriptor outlive the call. The listener selects
        // its I/O mode independently of synchronous client handles.
        let raw=unsafe{CreateNamedPipeW(wide(&self.endpoint).as_ptr(),flags,PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,64*1024,64*1024,1000,&attrs)};
        if raw==INVALID_HANDLE_VALUE{return Err(Error::last_os_error())}
        // SAFETY: raw is an owned pipe handle returned by CreateNamedPipeW.
        Ok(unsafe{File::from_raw_handle(raw)})
    }

    fn authenticate(&self,stream:File,server:bool)->io::Result<Peer>{
        let mut pid=0;
        // SAFETY: stream owns the connected pipe, pid is a live output.
        let ok=unsafe{
            if server{GetNamedPipeClientProcessId(stream.as_raw_handle(),&mut pid)}
            else{GetNamedPipeServerProcessId(stream.as_raw_handle(),&mut pid)}
        };
        if ok==0||pid==0||owner(&stream)?!=self.sid{return Err(denied())}
        // SAFETY: the returned handle is checked for failure then transferred once.
        let process=unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid)};
        if process.is_null(){return Err(denied())}
        // SAFETY: OpenProcess returned an owned non-null process handle.
        let process=unsafe{OwnedHandle::from_raw_handle(process)};
        let sid=user(process.as_raw_handle())?;
        if sid!=self.sid{return Err(denied())}
        Ok(Peer{stream,sid})
    }
}

pub struct Peer{stream:File,sid:String}
impl Peer{
    pub fn sid(&self)->&str{&self.sid}
    pub fn into_stream(self)->File{self.stream}
}

pub struct Instance{
    pending:Mutex<File>,
    location:Location,
    _lock:File,
}
impl Instance{
    pub fn acquire(root:impl AsRef<Path>)->io::Result<Self>{
        Self::acquire_mode(root.as_ref(),false)
    }
    fn acquire_mode(root:&Path,overlapped:bool)->io::Result<Self>{
        let location=Location::open(root)?;
        // Keep the sidecar, never delete a stale lock by pathname. No sharing
        // prevents a second writer or replacement until the kernel closes it.
        let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).share_mode(0)
            .open(location.path.join(".triai-instance")).map_err(|e|{
                if e.raw_os_error()==Some(ERROR_SHARING_VIOLATION as i32){Error::from(ErrorKind::AddrInUse)}else{e}
            })?;
        let meta=lock.metadata()?;
        if !meta.is_file()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0||owner(&lock)?!=location.sid{
            return Err(denied())
        }
        let pending=Mutex::new(location.create_pipe(true,overlapped)?);
        Ok(Self{pending,location,_lock:lock})
    }
    pub fn root(&self)->&Path{&self.location.path}
    pub fn endpoint(&self)->&Path{Path::new(&self.location.endpoint)}
    pub fn accept(&self)->io::Result<Peer>{
        let mut listener=self.pending.lock().map_err(|_|denied())?;
        // SAFETY: synchronous pipe, null OVERLAPPED, listener held exclusively.
        if unsafe{ConnectNamedPipe(listener.as_raw_handle(),null_mut())}==0{
            let err=Error::last_os_error();
            if err.raw_os_error()!=Some(ERROR_PIPE_CONNECTED as i32){
                *listener=self.location.pipe(false)?;
                return Err(err)
            }
        }
        let connected=std::mem::replace(&mut *listener,self.location.pipe(false)?);
        drop(listener);
        self.location.authenticate(connected,true)
    }
    pub fn connect(root:impl AsRef<Path>)->io::Result<Peer>{
        let location=Location::open(root.as_ref())?;
        let open=||OpenOptions::new().access_mode(FILE_READ_DATA|FILE_WRITE_DATA|READ_CONTROL|SYNCHRONIZE)
            .security_qos_flags(SECURITY_SQOS_PRESENT|SECURITY_IDENTIFICATION).share_mode(0)
            .open(&location.endpoint);
        let name=wide(&location.endpoint);
        let deadline=Instant::now()+Duration::from_secs(1);
        let stream=loop{
            match open(){
                Err(e) if e.raw_os_error()==Some(ERROR_PIPE_BUSY as i32)=>{
                    // WaitNamedPipe does not reserve the next instance. A
                    // racing client can take it before our CreateFile call.
                    // Share one deadline across retries; zero means the pipe
                    // default timeout, so never pass a rounded-down zero.
                    let remaining=deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero(){return Err(ErrorKind::TimedOut.into())}
                    let millis=remaining.as_millis().max(1) as u32;
                    // SAFETY: name remains nul-terminated for the whole call.
                    if unsafe{WaitNamedPipeW(name.as_ptr(),millis)}==0{
                        return Err(Error::last_os_error())
                    }
                }
                result=>break result?,
            }
        };
        location.authenticate(stream,false)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{io::{Read,Write},process::{self,Command}};

    #[test]
    fn directory_aliases_compete_and_pipe_survives_multiple_connections(){
        let root=tempfile::tempdir().unwrap();
        let alias=root.path().join(".");
        let listener=Instance::acquire(&alias).unwrap();
        assert!(matches!(Instance::acquire(root.path()),Err(e) if e.kind()==ErrorKind::AddrInUse));
        assert!(listener.location.pipe(true).is_err());
        let mut open=Vec::new();
        for seq in [1,2]{
            let client=Instance::connect(root.path()).unwrap();
            let server=listener.accept().unwrap();
            assert_eq!(client.sid(),server.sid());
            assert_eq!(client.sid(),listener.location.sid);
            let (mut c,mut s)=(client.into_stream(),server.into_stream());
            c.write_all(&[seq]).unwrap();
            let mut buf=[0];
            s.read_exact(&mut buf).unwrap();
            assert_eq!(buf,[seq]);
            s.write_all(&[seq+1]).unwrap();
            c.read_exact(&mut buf).unwrap();
            assert_eq!(buf,[seq+1]);
            open.push((c,s));
        }
        drop(open);
        drop(listener);
        assert!(Instance::connect(root.path()).is_err());
        Instance::acquire(root.path()).unwrap();
    }

    #[test]
    fn restart_after_process_exit(){
        const KEY:&str="TRIAI_WIN_INSTANCE_CHILD";
        if let Some(root)=std::env::var_os(KEY){
            let _service=Instance::acquire(root).unwrap();
            process::exit(73)
        }
        let root=tempfile::tempdir().unwrap();
        let result=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","instance::tests::restart_after_process_exit"])
            .env(KEY,root.path()).status().unwrap();
        assert_eq!(result.code(),Some(73));
        Instance::acquire(root.path()).unwrap();
    }

    #[test]
    fn mismatched_owner_cannot_authenticate(){
        use crate::access::{Authority,Policy,Role};
        use std::collections::BTreeMap;
        use triai_core::session::Sessions;
        let root=tempfile::tempdir().unwrap();
        let listener=Instance::acquire(root.path()).unwrap();
        let mut foreign=Location::open(root.path()).unwrap();
        foreign.sid="S-1-0-0".to_owned();
        let client=Instance::connect(root.path()).unwrap();
        let server=listener.accept().unwrap();
        let mut acl=Authority::default();
        let sessions=BTreeMap::from([("w".into(),Sessions::default())]);
        let policy=Policy{role:Role::Reader,replay:false};
        acl.register(0,"w".into(),policy.clone()).unwrap();
        acl.register_sid(&foreign.sid,"w".into(),policy.clone()).unwrap();
        assert!(acl.bind(&server,None,&sessions).is_err());
        acl.register_sid(server.sid(),"w".into(),policy).unwrap();
        assert_eq!(acl.bind(&server,None,&sessions).unwrap().workspace(),"w");
        assert!(matches!(foreign.authenticate(server.into_stream(),true),
            Err(e) if e.kind()==ErrorKind::PermissionDenied));
        drop(client);
    }
}
