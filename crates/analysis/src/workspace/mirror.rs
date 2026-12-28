//! A trusted host grants repository identities and storage locations. Sync
//! jobs only supply the identity. No caller-controlled refspec, transport,
//! executable, credential, config or working directory crosses that boundary.
use super::sync::{Failure,Mirror};
use crate::git::repository::{self,Registry};
use sha2::{Digest,Sha256};
use std::{
    collections::{BTreeMap,BTreeSet},fs,
    path::{Path,PathBuf},process::{Command,Stdio},
    sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant},
};
use triai_core::workspace::{Mount,Revision,Selection};

type Tips=BTreeMap<String,String>;
type Result<T>=std::result::Result<T,Failure>;
const CONFIG:&[u8]=b"[core]\n\trepositoryformatversion = 0\n\tbare = true\n";
const MARKER:&str="triai-origin";

enum Source{
    Local,
    Bare(PathBuf),
    Https{url:String,askpass:Option<PathBuf>},
}

struct Grant{
    source:Source,
    root:PathBuf,
    tips:Option<Tips>,
}

pub struct GitMirror{
    git:Option<PathBuf>,
    registry:Registry,
    grants:BTreeMap<String,Grant>,
}

fn check(cancel:&AtomicBool)->Result<()>{
    if cancel.load(Ordering::Acquire){Err(Failure::Cancelled)}else{Ok(())}
}
fn map(error:repository::Error)->Failure{
    match error{
        repository::Error::Unauthorized|repository::Error::UnsafePath=>Failure::Unauthorized,
        repository::Error::Missing=>Failure::Missing,
        _=>Failure::Invalid,
    }
}
fn validate(id:&str,selection:Selection)->Result<()>{
    Mount{repository:id.into(),selection}.validate().map_err(|_|Failure::Invalid)
}
fn executable(path:&Path)->Result<PathBuf>{
    if !path.is_absolute()||!path.is_file(){return Err(Failure::Unauthorized)}
    path.canonicalize().map_err(|_|Failure::Unauthorized)
}
fn no_links(dir:&Path)->Result<()>{
    if fs::symlink_metadata(dir).is_err_and(|e|e.kind()==std::io::ErrorKind::NotFound){return Ok(())}
    let mut todo=vec![dir.to_owned()];
    while let Some(path)=todo.pop(){
        let meta=fs::symlink_metadata(&path).map_err(|_|Failure::Unauthorized)?;
        if meta.is_symlink(){return Err(Failure::Unauthorized)}
        if meta.is_dir(){
            for entry in fs::read_dir(&path).map_err(|_|Failure::Unauthorized)?{
                todo.push(entry.map_err(|_|Failure::Unauthorized)?.path());
            }
        }else if !meta.is_file(){return Err(Failure::Unauthorized)}
    }
    Ok(())
}

fn local_bare(root:&Path)->Result<()>{
    if !root.is_dir(){return Err(Failure::Offline)}
    if repository::git_dir(root).map_err(map)?!=root||!root.join("HEAD").is_file()
        ||!root.join("objects").is_dir()||!root.join("refs").is_dir(){
        return Err(Failure::Unauthorized)
    }
    no_links(&root.join("refs"))?;
    Ok(())
}

fn identity(id:&str,source:&Source)->Result<String>{
    let mut digest=Sha256::new();
    digest.update(id.as_bytes());
    digest.update([0]);
    match source{
        Source::Bare(path)=>{digest.update(b"file:");digest.update(path.as_os_str().as_encoded_bytes());}
        Source::Https{url,..}=>digest.update(url.as_bytes()),
        Source::Local=>return Err(Failure::Invalid),
    }
    Ok(format!("{:x}",digest.finalize()))
}

// The destination is always a private, application-owned bare repository.
// Never initialize over an existing arbitrary directory, even if empty.
fn verify_cache(id:&str,root:&Path,source:&Source)->Result<()>{
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta=fs::symlink_metadata(root).map_err(|_|Failure::Unauthorized)?;
        // SAFETY: geteuid has no arguments or memory effects.
        if meta.mode()&0o077!=0||meta.uid()!=unsafe{libc::geteuid()}{
            return Err(Failure::Unauthorized)
        }
    }
    local_bare(root)?;
    for name in [MARKER,"config","HEAD"]{
        let meta=fs::symlink_metadata(root.join(name)).map_err(|_|Failure::Unauthorized)?;
        if !meta.is_file(){return Err(Failure::Unauthorized)}
    }
    if fs::read(root.join(MARKER)).map_err(|_|Failure::Unauthorized)?!=identity(id,source)?.as_bytes()
        ||fs::read(root.join("config")).map_err(|_|Failure::Unauthorized)?!=CONFIG{
        return Err(Failure::Unauthorized)
    }
    for name in ["objects","logs","hooks","info"]{no_links(&root.join(name))?;}
    Ok(())
}

fn destination(cache:&Path)->Result<PathBuf>{
    if !cache.is_absolute(){return Err(Failure::Unauthorized)}
    let parent=cache.parent().ok_or(Failure::Invalid)?.canonicalize().map_err(|_|Failure::Unauthorized)?;
    for dir in parent.ancestors(){
        if fs::symlink_metadata(dir.join(".git")).is_ok()||
            (dir.join("HEAD").is_file()&&dir.join("objects").is_dir()){
            return Err(Failure::Unauthorized)
        }
    }
    let root=parent.join(cache.file_name().ok_or(Failure::Invalid)?);
    if fs::symlink_metadata(&root).is_ok_and(|m|!m.is_dir()){return Err(Failure::Unauthorized)}
    Ok(root)
}

fn command(git:&Path,root:&Path)->Command{
    let mut cmd=Command::new(git);
    cmd.current_dir(root).env_clear()
        .env("HOME",root.join(MARKER))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .env("GIT_CONFIG_NOSYSTEM","1").env("GIT_CONFIG_GLOBAL",if cfg!(windows){"NUL"}else{"/dev/null"})
        .env("GIT_TERMINAL_PROMPT","0").env("GIT_NO_REPLACE_OBJECTS","1")
        .env("GIT_ATTR_NOSYSTEM","1").env("LC_ALL","C")
        .args(["-c",if cfg!(windows){"core.hooksPath=NUL"}else{"core.hooksPath=/dev/null"},
            "-c","credential.helper=","-c","protocol.allow=never",
            "-c","http.followRedirects=false","-c","http.sslVerify=true",
            "-c","fetch.fsckObjects=true","-c","core.fsmonitor=false",
            "-c","gc.auto=0","-c","maintenance.auto=false"]);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.env("PATH","/usr/bin:/bin").process_group(0);
    }
    #[cfg(windows)]
    if let Some(path)=std::env::var_os("SystemRoot"){cmd.env("SystemRoot",path);}
    cmd
}

fn run(cmd:&mut Command,cancel:&AtomicBool)->Result<()>{
    check(cancel)?;
    let mut child=cmd.spawn().map_err(|_|Failure::Offline)?;
    let start=Instant::now();
    loop{
        if cancel.load(Ordering::Acquire)||start.elapsed()>=Duration::from_secs(120){
            #[cfg(unix)]
            {
                // SAFETY: command creates a dedicated process group. Its
                // leader is still owned and has not been reaped.
                unsafe{libc::killpg(child.id() as libc::pid_t,libc::SIGKILL);}
            }
            let _=child.kill();
            let _=child.wait();
            check(cancel)?;
            return Err(Failure::Offline)
        }
        match child.try_wait(){
            Ok(Some(status)) if status.success()=>return check(cancel),
            Ok(Some(_))=>return Err(Failure::Offline),
            Ok(None)=>std::thread::sleep(Duration::from_millis(15)),
            Err(_)=>{let _=child.kill();let _=child.wait();return Err(Failure::Offline)}
        }
    }
}

fn fetch(git:&Path,id:&str,grant:&Grant,cancel:&AtomicBool)->Result<()>{
    let root=&grant.root;
    let mut cmd=command(git,root);
    let remote=match &grant.source{
        Source::Local=>return Ok(()),
        Source::Bare(path)=>{
            local_bare(path)?;
            cmd.env("GIT_ALLOW_PROTOCOL","file");
            path.as_os_str()
        }
        Source::Https{url,askpass}=>{
            cmd.env("GIT_ALLOW_PROTOCOL","https");
            if let Some(helper)=askpass{
                if &executable(helper)?!=helper{return Err(Failure::Unauthorized)}
                cmd.env("GIT_ASKPASS",helper);
            }
            std::ffi::OsStr::new(url)
        }
    };
    verify_cache(id,root,&grant.source)?;
    cmd.args(["fetch","--atomic","--prune","--quiet","--no-tags","--no-recurse-submodules",
        "--no-write-fetch-head","--no-auto-maintenance","--"])
        .arg(remote).arg("+refs/heads/*:refs/heads/*");
    run(&mut cmd,cancel)?;
    verify_cache(id,root,&grant.source)
}

fn enumerate(id:&str,root:&Path,cancel:&AtomicBool)->Result<Tips>{
    let dir=repository::git_dir(root).map_err(map)?;
    no_links(&dir.join("refs/heads"))?;
    let repo=gix::open_opts(&dir,gix::open::Options::isolated().open_path_as_is(true))
        .map_err(|_|Failure::Invalid)?;
    let references=repo.references().map_err(|_|Failure::Invalid)?;
    let mut tips=Tips::new();
    for reference in references.local_branches().map_err(|_|Failure::Invalid)?{
        check(cancel)?;
        let reference=reference.map_err(|_|Failure::Invalid)?;
        let name=std::str::from_utf8(reference.name().as_bstr()).map_err(|_|Failure::Invalid)?
            .strip_prefix("refs/heads/").ok_or(Failure::Invalid)?;
        validate(id,Selection::Branch(name.into()))?;
        let oid=reference.try_id().ok_or(Failure::Invalid)?.detach().to_string();
        if tips.insert(name.into(),oid).is_some(){return Err(Failure::Invalid)}
    }
    Ok(tips)
}

impl GitMirror{
    /// Supply an installed Git executable from trusted host configuration.
    pub fn new(git:&Path)->Result<Self>{
        Ok(Self{git:Some(executable(git)?),registry:Registry::default(),grants:BTreeMap::new()})
    }

    /// Read explicitly granted checkouts using the in-process Git reader.
    /// No remote transport or executable discovery is available.
    pub fn local_only() -> Self {
        Self { git: None, registry: Registry::default(), grants: BTreeMap::new() }
    }

    pub fn grant_local(&mut self,id:&str,root:&Path)->Result<()>{
        if self.grants.contains_key(id){return Err(Failure::Unauthorized)}
        self.registry.grant(id,root).map_err(map)?;
        let root=self.registry.authorized_root(id).map_err(map)?.to_owned();
        self.grants.insert(id.into(),Grant{root,source:Source::Local,tips:None});
        Ok(())
    }

    /// Local bare transport for hosts that provide an already authorized
    /// filesystem remote. This may never point at a working checkout.
    pub fn grant_file(&mut self,id:&str,remote:&Path,cache:&Path)->Result<()>{
        if self.git.is_none() { return Err(Failure::Unauthorized); }
        let path=remote.canonicalize().map_err(|_|Failure::Offline)?;
        local_bare(&path)?;
        self.install(id,Source::Bare(path),cache)
    }

    /// Accept credential-free HTTPS URLs only. The host binds an optional
    /// credential broker executable for this origin. No inline shell command.
    pub fn grant_https(&mut self,id:&str,url:&str,cache:&Path,askpass:Option<&Path>)->Result<()>{
        if self.git.is_none() { return Err(Failure::Unauthorized); }
        let (host,path)=url.strip_prefix("https://").and_then(|s|s.split_once('/')).ok_or(Failure::Invalid)?;
        if host.split('.').any(|s|s.is_empty()||s.starts_with('-')||s.ends_with('-')||
            !s.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'))
            ||path.split('/').any(|s|s.is_empty()||matches!(s,"."|"..")||
                !s.bytes().all(|c|c.is_ascii_alphanumeric()||b"-_.".contains(&c))){
            return Err(Failure::Invalid)
        }
        let askpass=askpass.map(executable).transpose()?;
        if askpass.as_ref().is_some_and(|p|!p.as_os_str().as_encoded_bytes().iter()
            .all(|c|c.is_ascii_alphanumeric()||b"/-_.:".contains(c))){
            return Err(Failure::Unauthorized)
        }
        self.install(id,Source::Https{url:url.into(),askpass},cache)
    }

    fn install(&mut self,id:&str,source:Source,cache:&Path)->Result<()>{
        let git = self.git.as_deref().ok_or(Failure::Unauthorized)?;
        validate(id,Selection::Branch("main".into()))?;
        if self.grants.contains_key(id){return Err(Failure::Unauthorized)}
        let root=destination(cache)?;
        if self.grants.values().any(|g|root.starts_with(&g.root)||g.root.starts_with(&root)){
            return Err(Failure::Unauthorized)
        }
        if !root.try_exists().map_err(|_|Failure::Unauthorized)?{
            let dir=fs::DirBuilder::new();
            #[cfg(unix)]
            let dir={
                use std::os::unix::fs::DirBuilderExt;
                let mut dir=dir;
                dir.mode(0o700);
                dir
            };
            dir.create(&root).map_err(|_|Failure::Unauthorized)?;
            let mut init=command(git,&root);
            init.args(["init","--quiet","--bare","--template=","--initial-branch=main"]);
            run(&mut init,&AtomicBool::new(false))?;
            fs::write(root.join("config"),CONFIG).map_err(|_|Failure::Invalid)?;
            fs::write(root.join(MARKER),identity(id,&source)?).map_err(|_|Failure::Invalid)?;
        }
        verify_cache(id,&root,&source)?;
        self.registry.grant(id,&root).map_err(map)?;
        self.grants.insert(id.into(),Grant{root,source,tips:None});
        Ok(())
    }

    pub fn revoke(&mut self,id:&str){
        self.grants.remove(id);
        self.registry.revoke(id);
    }

    fn observed(&self,id:&str)->Result<&Tips>{
        let grant=self.grants.get(id).ok_or(Failure::Unauthorized)?;
        self.registry.authorized_root(id).map_err(map)?;
        grant.tips.as_ref().ok_or(Failure::Missing)
    }

    pub fn branches(&self,id:&str)->Result<BTreeMap<String,String>>{
        Ok(self.observed(id)?.clone())
    }

    /// For immutable file capture after a successful scheduler observation.
    pub fn registry(&self)->&Registry{&self.registry}

    /// Fetch caches are written by this worker. Watching them would cause
    /// each remote refresh to schedule another refresh.
    pub fn local_source(&self,id:&str)->bool{
        self.grants.get(id).is_some_and(|g|matches!(&g.source,Source::Local))
    }

    fn commit(&self,id:&str,oid:&str)->Result<Revision>{
        self.registry.resolve(&Mount{repository:id.into(),selection:Selection::Commit(oid.into())}).map_err(map)
    }
}

impl Mirror for GitMirror{
    fn refresh(&mut self,repository:&str,cancelled:&AtomicBool)->Result<()>{
        let grant=self.grants.get_mut(repository).ok_or(Failure::Unauthorized)?;
        grant.tips=None;
        check(cancelled)?;
        self.registry.authorized_root(repository).map_err(map)?;
        if !matches!(&grant.source, Source::Local) {
            fetch(self.git.as_deref().ok_or(Failure::Unauthorized)?, repository, grant, cancelled)?;
        }
        let tips=enumerate(repository,&grant.root,cancelled)?;
        check(cancelled)?;
        grant.tips=Some(tips);
        Ok(())
    }

    fn resolve(&self,mount:&Mount)->Result<Revision>{
        mount.validate().map_err(|_|Failure::Invalid)?;
        self.observed(&mount.repository)?;
        // Read again on scheduler commit. A local branch may have moved
        // since enumeration, or another authorized fetch may have completed.
        self.registry.resolve(mount).map_err(map)
    }

    fn is_ancestor(&self,repository:&str,old:&str,new:&str)->Result<bool>{
        self.observed(repository)?;
        self.commit(repository,old)?;
        let mut pending=vec![new.to_owned()];
        let mut seen=BTreeSet::new();
        while let Some(oid)=pending.pop(){
            if oid==old{return Ok(true)}
            if seen.insert(oid.clone()){
                let commit=self.commit(repository,&oid)?;
                pending.extend(commit.parents);
            }
        }
        Ok(false)
    }
}
