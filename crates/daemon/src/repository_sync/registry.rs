//! Host-only authority for one workspace and repository. The supervisor
//! supplies an absolute registry path outside any checkout. No MCP/desktop
//! request, environment lookup, repository hook or default location selects it.
//! The host separately grants each Git mirror and selects executable paths.
//!
//! The private JSON file contains schema "triai-repository-sync/1", workspace,
//! repository, interval_seconds, allow_sync, optional desktop_sha256, and a
//! recipes array of {profile, dependencies, inputs}. Inputs uses the core wire
//! format. A recipe authorizes that exact pair, not the Cartesian product.
use super::{backend::Recipe,identity,port::DesktopGrant,valid_interval,Error};
#[cfg(unix)]
use rustix::fs::{Mode,OFlags,open,openat};
use serde::{Deserialize,Deserializer,de::{MapAccess,Visitor,Error as _}};
use std::{
    collections::{BTreeMap,BTreeSet},
    fmt, path::{Path,PathBuf},
};
#[cfg(unix)]
use std::{fs::File,io::Read,os::unix::fs::MetadataExt,path::Component};
use triai_core::workspace::{Inputs,Mount,Selection};

const LIMIT:u64=4*1024*1024;

fn forbidden<T>(_:T)->Error{Error::Forbidden}
#[cfg(all(windows,target_arch="x86_64"))]
pub(crate) fn private_file(path:&Path)->Result<Vec<u8>,Error>{
    // The same pinned NT chain and protected, owner-only ACL as the daemon
    // policy. Release the guard after each read so revocation can replace it.
    let (bytes, _, _guard) = crate::windows_policy::private_guard(path).map_err(forbidden)?;
    if bytes.is_empty() || bytes.len() as u64 > LIMIT { return Err(Error::Forbidden); }
    Ok(bytes)
}

#[cfg(target_os="macos")]
fn exact_path(file:&File, path:&Path)->Result<(),Error>{
    use std::os::{fd::AsRawFd,unix::ffi::OsStrExt};
    // Case-insensitive lookup may succeed under a different spelling. Match
    // the opened descriptor, without following the original path a second time.
    let mut buffer=[0u8;libc::PATH_MAX as usize];
    // SAFETY: file is borrowed for the call; F_GETPATH writes at most PATH_MAX bytes.
    if unsafe { libc::fcntl(file.as_raw_fd(),libc::F_GETPATH,buffer.as_mut_ptr()) } != 0
        || std::ffi::CStr::from_bytes_until_nul(&buffer).map_err(forbidden)?.to_bytes() != path.as_os_str().as_bytes()
    {
        return Err(Error::Forbidden);
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn private_file(path:&Path)->Result<Vec<u8>,Error>{
    let mut components=path.components();
    if components.next()!=Some(Component::RootDir){return Err(Error::Forbidden)}
    let Some(Component::Normal(name))=components.next_back() else{return Err(Error::Forbidden)};
    let uid=rustix::process::geteuid().as_raw();
    let flags=OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;
    #[cfg(target_os="linux")]
    let flags=flags|OFlags::PATH;
    #[cfg(target_os="macos")]
    let flags=flags|OFlags::RDONLY;
    let mut dir=File::from(open("/",flags,Mode::empty()).map_err(forbidden)?);
    let mut canonical=PathBuf::from("/");
    for part in components{
        let Component::Normal(segment)=part else{return Err(Error::Forbidden)};
        canonical.push(segment);
        dir=File::from(openat(&dir,segment,flags,Mode::empty()).map_err(forbidden)?);
        let m=dir.metadata().map_err(forbidden)?;
        // A root-owned sticky ancestor such as /tmp is allowed above the
        // private parent. A writable, replaceable intermediary is not.
        if !m.is_dir() || (m.uid()!=uid && m.uid()!=0)
            || (m.mode()&0o022!=0 && !(m.uid()==0 && m.mode()&0o1000!=0)){
            return Err(Error::Forbidden)
        }
    }
    canonical.push(name);
    let parent=dir.metadata().map_err(forbidden)?;
    if canonical.as_os_str()!=path.as_os_str()||parent.uid()!=uid||parent.mode()&0o7777!=0o700{
        return Err(Error::Forbidden)
    }
    let file=File::from(openat(&dir,name,OFlags::RDONLY|OFlags::NOFOLLOW|OFlags::CLOEXEC|OFlags::NONBLOCK,
        Mode::empty()).map_err(forbidden)?);
    let m=file.metadata().map_err(forbidden)?;
    if !m.is_file()||m.uid()!=uid||m.nlink()!=1||!matches!(m.mode()&0o7777,0o400|0o600)
        ||m.len()==0||m.len()>LIMIT{return Err(Error::Forbidden)}
    #[cfg(target_os="macos")]
    exact_path(&file,path)?;
    let mut bytes=Vec::new();
    (&file).take(LIMIT+1).read_to_end(&mut bytes).map_err(forbidden)?;
    let after=file.metadata().map_err(forbidden)?;
    if bytes.len() as u64!=m.len()||after.nlink()!=1||after.mode()!=m.mode()||after.uid()!=uid
        ||after.len()!=m.len()||after.ctime()!=m.ctime()||after.ctime_nsec()!=m.ctime_nsec(){
        return Err(Error::Forbidden)
    }
    #[cfg(target_os="macos")]
    exact_path(&file,path)?;
    Ok(bytes)
}

// Derived structs also accept positional sequences. Require named fields
// on every grant record, retaining the original map for duplicate detection.
struct Object<T>(T);
impl<'de,T:Deserialize<'de>> Deserialize<'de> for Object<T>{
    fn deserialize<D:Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        struct Named<T>(std::marker::PhantomData<T>);
        impl<'de,T:Deserialize<'de>> Visitor<'de> for Named<T>{
            type Value=Object<T>;
            fn expecting(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str("a JSON object")}
            fn visit_map<M:MapAccess<'de>>(self,map:M)->Result<Self::Value,M::Error>{
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Named::<T>(std::marker::PhantomData))
    }
}

// serde's default map deserializer overwrites a previous value. A repeated
// dependency slot in an authorization document must instead reject the file.
fn mounts<'de,D:Deserializer<'de>>(d:D)->Result<BTreeMap<String,Mount>,D::Error>{
    struct Slots;
    impl<'de> Visitor<'de> for Slots{
        type Value=BTreeMap<String,Mount>;
        fn expecting(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str("unique dependency slots")}
        fn visit_map<M:MapAccess<'de>>(self,mut map:M)->Result<Self::Value,M::Error>{
            let mut out=BTreeMap::new();
            while let Some((key,Object(value)))=map.next_entry::<String,Object<Mount>>()?{
                if out.insert(key,value).is_some(){return Err(M::Error::custom("duplicate slot"))}
            }
            Ok(out)
        }
    }
    d.deserialize_map(Slots)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedInputs{
    workspace:String,
    root:Object<Mount>,
    #[serde(deserialize_with="mounts")]
    dependencies:BTreeMap<String,Mount>,
    configuration:Vec<u8>,
    producer:String,
    coverage:Vec<u8>,
}
impl From<ApprovedInputs> for Inputs{
    fn from(v:ApprovedInputs)->Self{
        Self{workspace:v.workspace,root:v.root.0,dependencies:v.dependencies,
            configuration:v.configuration,producer:v.producer,coverage:v.coverage}
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry{
    profile:String,
    dependencies:String,
    inputs:Object<ApprovedInputs>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileGrant{
    schema:String,
    workspace:String,
    repository:String,
    interval_seconds:u64,
    allow_sync:bool,
    desktop_sha256:Option<String>,
    #[serde(default)]
    desktop_call_sources:Vec<Object<CallPermit>>,
    recipes:Vec<Object<Entry>>,
}

// This list stays in the host. It never becomes a desktop-supplied selector.
#[derive(Clone,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct CallPermit {
    pub release:String,
    pub digest:String,
    pub calls:Vec<[String;3]>,
}

fn validate_calls(entries:&[CallPermit])->Result<(),Error>{
    let mut releases=BTreeSet::new();
    if entries.len()>16{return Err(Error::Forbidden)}
    for entry in entries{
        let mut unique=BTreeSet::new();
        if !identity(&entry.release)||!releases.insert(&entry.release)
            ||entry.digest.len()!=64||!entry.digest.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f'))
            ||!(1..=1024).contains(&entry.calls.len()){
            return Err(Error::Forbidden)
        }
        for call in &entry.calls{
            if !unique.insert(call)||call.iter().any(|id|id.is_empty()||id.len()>4096
                ||(id.len()>1&&id.starts_with('0'))||!id.bytes().all(|b|b.is_ascii_digit())){
                return Err(Error::Forbidden)
            }
        }
    }
    Ok(())
}

/// Intentionally neither Deserialize nor Debug. Only the host file loader
/// constructs this value, and its private build inputs never enter logs.
#[derive(Clone)]
pub struct Registry{
    path:PathBuf,
    workspace:String,
    repository:String,
    interval_seconds:u64,
    allow_sync:bool,
    desktop_sha256:Option<String>,
    pub(super) desktop_call_sources:Vec<CallPermit>,
    approved:BTreeMap<(String,String),Inputs>,
}

impl Registry{
    pub fn load(path:&Path)->Result<Self,Error>{
        let bytes=private_file(path)?;
        let Object(document):Object<FileGrant>=serde_json::from_slice(&bytes).map_err(forbidden)?;
        let desktop_call_sources:Vec<_>=document.desktop_call_sources.into_iter().map(|v|v.0).collect();
        validate_calls(&desktop_call_sources)?;
        if document.schema!="triai-repository-sync/1"||!identity(&document.workspace)
            ||!identity(&document.repository)||!valid_interval(document.interval_seconds)
            || document.recipes.is_empty()
            || document.desktop_sha256.as_ref().is_some_and(|d|d.len()!=64||
                !d.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())){
            return Err(Error::Forbidden)
        }
        let mut approved=BTreeMap::new();
        for Object(entry) in document.recipes{
            let inputs=Inputs::from(entry.inputs.0);
            if !identity(&entry.profile)||!identity(&entry.dependencies)||inputs.workspace!=document.workspace
                ||inputs.root.repository!=document.repository||inputs.validate().is_err(){
                return Err(Error::Forbidden)
            }
            for mount in std::iter::once(&inputs.root).chain(inputs.dependencies.values()){
                if !identity(&mount.repository)||matches!(&mount.selection,Selection::Branch(name)
                    if name.len()>1024||name.chars().any(char::is_control)){
                    return Err(Error::Forbidden)
                }
            }
            if approved.insert((entry.profile,entry.dependencies),inputs).is_some(){return Err(Error::Forbidden)}
        }
        Ok(Self{path:path.into(),workspace:document.workspace,repository:document.repository,
            interval_seconds:document.interval_seconds,allow_sync:document.allow_sync,
            desktop_sha256:document.desktop_sha256,desktop_call_sources,approved})
    }

    pub fn workspace(&self)->&str{&self.workspace}
    pub fn repository(&self)->&str{&self.repository}
    pub fn interval_seconds(&self)->u64{self.interval_seconds}
    pub fn recipes(&self)->Vec<Recipe>{
        self.approved.iter().map(|((profile,dependencies),inputs)|Recipe{
            profile:profile.clone(),dependencies:dependencies.clone(),inputs:inputs.clone()
        }).collect()
    }

    /// The port checks handle visibility, while Manager checks the exact
    /// recipe pair and resolves it to the original approved inputs.
    pub fn grant(&self)->Result<DesktopGrant,Error>{
        let desktop_sha256=self.desktop_sha256.clone().ok_or(Error::Forbidden)?;
        let (profiles,dependencies):(BTreeSet<_>,BTreeSet<_>)=self.approved.keys().cloned().unzip();
        Ok(DesktopGrant{workspace:self.workspace.clone(),repository:self.repository.clone(),
            profiles,dependencies,desktop_sha256})
    }
    fn reload(&self,path:&Path)->Result<Self,Error>{
        if self.path.as_os_str()!=path.as_os_str(){return Err(Error::Forbidden)}
        let current=Self::load(path)?;
        if current.workspace!=self.workspace||current.repository!=self.repository||
            current.interval_seconds!=self.interval_seconds||current.approved!=self.approved{
            return Err(Error::Forbidden)
        }
        Ok(current)
    }
    pub fn authorize(&self,path:&Path)->Result<DesktopGrant,Error>{
        let original=self.grant()?;
        let updated=self.reload(path)?;
        // Retire the desktop channel on any scope change, independently of sync.
        if updated.desktop_call_sources!=self.desktop_call_sources{return Err(Error::Forbidden)}
        let current=updated.grant()?;
        if original!=current{return Err(Error::Forbidden)}
        Ok(current)
    }
    pub fn authorize_sync(&self,path:&Path)->Result<(),Error>{
        if !self.allow_sync||!self.reload(path)?.allow_sync{return Err(Error::Forbidden)}
        Ok(())
    }
}

#[cfg(all(test,unix))]
mod tests{
    use super::*;
    use crate::repository_sync::{Action,Binding,Selection as Selected,backend::Manager};
    use serde_json::{Value,json};
    use std::{fs,os::unix::fs::{symlink,PermissionsExt,OpenOptionsExt},io::Write};

    fn registration()->Value{
        let inputs=Inputs{workspace:"w".into(),root:Selected::Branch("main".into()).mount("r").unwrap(),
            dependencies:BTreeMap::from([("lib".into(),Selected::Commit("a".repeat(40)).mount("library").unwrap())]),
            configuration:vec![1],producer:"approved".into(),coverage:vec![1]};
        json!({"schema":"triai-repository-sync/1","workspace":"w","repository":"r",
            "interval_seconds":60,"allow_sync":true,"desktop_sha256":"a".repeat(64),
            "recipes":[{"profile":"debug","dependencies":"a","inputs":inputs},
                       {"profile":"release","dependencies":"b","inputs":inputs}]})
    }
    fn setup()->(tempfile::TempDir,PathBuf){
        let dir=tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o700)).unwrap();
        let path=dir.path().canonicalize().unwrap().join("registry.json");
        let mut file=fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        file.write_all(&serde_json::to_vec(&registration()).unwrap()).unwrap();
        (dir,path)
    }
    fn update(path:&Path,v:&Value){fs::write(path,serde_json::to_vec(v).unwrap()).unwrap()}

    #[test]
    fn independent_grants_reload_inputs_and_never_authorize_new_pairs(){
        let (dir,path)=setup();
        let reg=Registry::load(&path).unwrap();
        let grant=reg.authorize(&path).unwrap();
        assert_eq!(grant.profiles.len(),2);
        assert_eq!(grant.dependencies.len(),2);
        assert!(reg.authorize_sync(&path).is_ok());
        let mut manager=Manager::open(dir.path(),reg.workspace(),reg.repository(),reg.interval_seconds(),1,reg.recipes()).unwrap();
        let mut branch=Binding{tracking:"main".into(),profile:"debug".into(),dependencies:"b".into(),
            selection:Selected::Branch("topic/one".into())};
        assert_eq!(manager.change_at(1,Action::Track(branch.clone()),1),Err(Error::Forbidden));
        branch.dependencies="a".into();
        manager.change_at(1,Action::Track(branch),1).unwrap();
        let mut changed=registration();
        changed["allow_sync"]=json!(false);
        update(&path,&changed);
        assert!(reg.authorize(&path).is_ok());
        assert_eq!(reg.authorize_sync(&path),Err(Error::Forbidden));
        let desktop_only=Registry::load(&path).unwrap();
        changed["allow_sync"]=json!(true);
        changed["desktop_sha256"]=Value::Null;
        update(&path,&changed);
        let background_only=Registry::load(&path).unwrap();
        assert!(matches!(reg.authorize(&path),Err(Error::Forbidden)));
        assert_eq!(desktop_only.authorize_sync(&path),Err(Error::Forbidden));
        reg.authorize_sync(&path).unwrap();
        update(&path,&registration());
        assert!(matches!(background_only.authorize(&path),Err(Error::Forbidden)));
        let mut changed=registration();
        changed["recipes"][1]["inputs"]["coverage"]=json!([7]);
        update(&path,&changed);
        assert_eq!(reg.authorize_sync(&path),Err(Error::Forbidden));
        assert!(matches!(reg.authorize(&path),Err(Error::Forbidden)));
    }

    #[test]
    fn reject_injected_fields_duplicate_slots_and_conflicting_recipes(){
        let (_dir,path)=setup();
        for field in ["command","environment","credentials","git_path","permissions"]{
            let mut v=registration();
            v[field]=json!("untrusted");
            update(&path,&v);
            assert!(matches!(Registry::load(&path),Err(Error::Forbidden)));
        }
        for (pointer,value) in [
            ("/desktop_sha256",json!("F".repeat(64))),
            ("/allow_sync",json!("true")),
            ("/recipes/0/inputs/workspace",json!("other")),
            ("/recipes/0/inputs/root/repository",json!("foreign")),
            ("/recipes/0/inputs/dependencies/lib/repository",json!("../path")),
            ("/recipes/1",registration()["recipes"][0].clone()),
        ]{
            let mut v=registration();
            *v.pointer_mut(pointer).unwrap()=value;
            update(&path,&v);
            assert!(matches!(Registry::load(&path),Err(Error::Forbidden)));
        }
        let v=registration();
        let mount=&v["recipes"][0]["inputs"]["dependencies"]["lib"];
        let duplicate=v.to_string().replacen("\"lib\":",&format!("\"lib\":{mount},\"lib\":"),1);
        fs::write(&path,duplicate).unwrap();
        assert!(matches!(Registry::load(&path),Err(Error::Forbidden)));
    }

    #[test]
    fn registry_rejects_links_path_aliases_and_permission_changes(){
        let (dir,path)=setup();
        let reg=Registry::load(&path).unwrap();
        let alias=dir.path().join("alias");
        symlink(&path,&alias).unwrap();
        assert!(Registry::load(&alias).is_err());
        let indirect=dir.path().join("indirect");
        symlink(dir.path(),&indirect).unwrap();
        assert!(Registry::load(&indirect.join("registry.json")).is_err());
        assert!(Registry::load(Path::new("registry.json")).is_err());
        assert!(Registry::load(&dir.path().join("./registry.json")).is_err());
        let other=dir.path().join("copy");
        fs::hard_link(&path,&other).unwrap();
        assert_eq!(reg.authorize_sync(&path),Err(Error::Forbidden));
        fs::remove_file(&other).unwrap();
        fs::copy(&path,&other).unwrap();
        assert_eq!(reg.authorize_sync(&other),Err(Error::Forbidden));
        fs::set_permissions(&path,fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(reg.authorize_sync(&path),Err(Error::Forbidden));
        fs::set_permissions(&path,fs::Permissions::from_mode(0o400)).unwrap();
        reg.authorize_sync(&path).unwrap();
        fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(reg.authorize_sync(&path),Err(Error::Forbidden));
    }
}
