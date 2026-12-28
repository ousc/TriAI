use crate::{boundary::authorize,service::Bridge};
use rustix::{fs::{AtFlags,CWD,Mode,OFlags,linkat,open,openat},process::geteuid};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{
    collections::BTreeMap,fs::File,io::{Read,Write},os::{fd::AsRawFd,unix::fs::MetadataExt},
    path::{Component,Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicUsize,Ordering}},
};
use triai_core::{honey::{self,Honey},package::{History,Nat,Package}};
pub(crate) mod review;
pub(crate) mod symbols;
pub(crate) mod timeline;
pub(crate) mod releases;

const LIMIT:usize=32*1024*1024;
const BLOCK:usize=64*1024;
const BUDGET:usize=2_000_000;
const DENIED:&str="FORBIDDEN";
const BAD:&str="BAD_SOURCE";
const CANCEL:&str="CANCELLED";
type Reply<T>=Result<T,&'static str>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    workspace:String,release:String,honey_id:String,package_sha256:String,
    // Root first. The last canonical package must also be approved by
    // the current reader policy. Ancestors only validate allocations.
    packages:Vec<PathBuf>,export:bool,replay:bool,
}
#[derive(Deserialize)]
struct Policy {workspace:String,approved:BTreeMap<String,String>}
#[derive(Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    workspace:String,release:String,relation:String,args:Vec<String>,
    honey_id:String,member:bool,rule_version:String,
}
struct Transfer { id:String, cancelled:AtomicBool, blocks:AtomicUsize }
pub(crate) struct Files {
    grant:Grant,generation:String,policy:PathBuf,stamp:[u8;32],
    running:Mutex<Option<Arc<Transfer>>>,
}
struct Ticket(Arc<Files>,Arc<Transfer>);
impl Drop for Ticket {
    fn drop(&mut self){
        self.1.cancelled.store(true,Ordering::Release);
        if let Ok(mut running)=self.0.running.lock(){
            if running.as_ref().is_some_and(|job|Arc::ptr_eq(job,&self.1)){running.take();}
        }
    }
}

fn parent(path:&Path)->Reply<File>{
    let mut components=path.parent().ok_or(DENIED)?.components();
    if components.next()!=Some(Component::RootDir){return Err(DENIED);}
    let flags=OFlags::CLOEXEC|OFlags::NOFOLLOW|OFlags::DIRECTORY|OFlags::RDONLY;
    let mut dir=File::from(open("/",flags,Mode::empty()).map_err(|_|DENIED)?);
    for part in components {
        let Component::Normal(name)=part else{return Err(DENIED)};
        dir=File::from(openat(&dir,name,flags,Mode::empty()).map_err(|_|DENIED)?);
    }
    Ok(dir)
}

fn input(path:&Path,max:usize,private:bool)->Reply<(File,usize)>{
    let dir=parent(path)?;
    let file=File::from(openat(&dir,path.file_name().ok_or(DENIED)?,
        OFlags::NOFOLLOW|OFlags::NONBLOCK|OFlags::CLOEXEC|OFlags::RDONLY|OFlags::NOCTTY,
        Mode::empty()).map_err(|_|BAD)?);
    let m=file.metadata().map_err(|_|BAD)?;
    if !m.is_file()||m.len()>max as u64||m.nlink()!=1||m.uid()!=geteuid().as_raw()
        ||(private&&m.mode()&0o077!=0){return Err(DENIED);}
    Ok((file,m.len() as usize))
}
fn read(path:&Path,max:usize)->Reply<Vec<u8>>{
    let (file,size)=input(path,max,true)?;
    let mut bytes=Vec::with_capacity(size);
    file.take(size as u64+1).read_to_end(&mut bytes).map_err(|_|BAD)?;
    if bytes.len()!=size{return Err(BAD);}
    Ok(bytes)
}
fn hex(id:&str)->bool{
    id.len()==64&&id.bytes().all(|c|matches!(c,b'0'..=b'9'|b'a'..=b'f'))
}
fn stamp(path:&Path,workspace:&str,release:&str,digest:&str)->Reply<[u8;32]>{
    let (file,size)=input(path,16*1024*1024,true)?;
    let meta=file.metadata().map_err(|_|DENIED)?;
    let mut bytes=Vec::with_capacity(size);
    file.take(size as u64+1).read_to_end(&mut bytes).map_err(|_|DENIED)?;
    if bytes.len()!=size{return Err(DENIED);}
    let policy:Policy=serde_json::from_slice(&bytes).map_err(|_|DENIED)?;
    if policy.workspace!=workspace||policy.approved.get(release).is_none_or(|value|value!=digest){
        return Err(DENIED);
    }
    let mut digest=Sha256::new();
    digest.update(meta.dev().to_le_bytes());
    digest.update(meta.ino().to_le_bytes());
    digest.update(meta.ctime().to_le_bytes());
    digest.update(meta.ctime_nsec().to_le_bytes());
    digest.update(bytes);
    Ok(digest.finalize().into())
}

impl Files {
    pub(crate) fn configured(bridge:&Bridge)->Option<Self>{
        let (workspace,generation)=bridge.grant()?;
        let raw=std::env::var("TRIAI_HONEY_HOST").ok()?;
        if raw.len()>32*1024||!raw.trim_start().starts_with('{'){return None;}
        let grant:Grant=serde_json::from_str(&raw).ok()?;
        if workspace!=grant.workspace||grant.release.trim().is_empty()||!hex(&grant.package_sha256)
            ||!hex(&grant.honey_id)||!(grant.export||grant.replay)||!(1..=64).contains(&grant.packages.len())
            ||grant.packages.iter().any(|path|!path.is_absolute()){return None;}
        let policy=PathBuf::from(std::env::var_os("TRIAI_STORE")?).join("policy.json");
        let stamp=stamp(&policy,&grant.workspace,&grant.release,&grant.package_sha256).ok()?;
        Some(Self{grant,generation:generation.to_owned(),policy,stamp,running:Mutex::new(None)})
    }
    pub(crate) fn script(&self)->String{
        let settings=json!({"workspace":self.grant.workspace,"generation":self.generation,
            "release":self.grant.release,"honey_id":self.grant.honey_id,
            "export":self.grant.export,"replay":self.grant.replay})
            .to_string().replace('<',"\\u003c").replace('\u{2028}',"\\u2028").replace('\u{2029}',"\\u2029");
        format!(";({})({settings});",include_str!("access.js"))
    }
    fn live(&self,bridge:&Bridge)->Reply<()>{
        if bridge.grant()!=Some((self.grant.workspace.as_str(),self.generation.as_str())){return Err(DENIED);}
        Ok(())
    }
    fn validate(&self)->Reply<()>{
        if stamp(&self.policy,&self.grant.workspace,&self.grant.release,&self.grant.package_sha256)
            .map_err(|_|DENIED)?!=self.stamp{return Err(DENIED);}
        Ok(())
    }
    fn args(&self,b:&Binding)->Reply<Vec<Nat>>{
        if self.grant.workspace!=b.workspace||self.grant.release!=b.release||b.honey_id!=self.grant.honey_id
            ||b.rule_version!="triai/1"||b.args.len()>16||b.relation.len()!=3||!b.relation.starts_with('R')
            ||!b.relation[1..].bytes().all(|c|c.is_ascii_digit())
            ||!b.relation[1..].parse::<u8>().is_ok_and(|x|(1..=85).contains(&x)){return Err(DENIED);}
        let mut args=Vec::new();
        for s in &b.args{
            if s.len()>128{return Err(DENIED);}
            let n:Nat=serde_json::from_str(s).map_err(|_|DENIED)?;
            if n.to_string()!=*s{return Err(DENIED);}
            args.push(n);
        }
        let encoded=serde_json::to_vec(&(&b.workspace,&b.release,&b.relation,&args)).map_err(|_|BAD)?;
        if format!("{:x}",Sha256::digest(encoded))!=b.honey_id{return Err(DENIED);}
        Ok(args)
    }
}
fn package(paths:&[PathBuf],release:&str,sha256:&str,check:&impl Fn()->Reply<()>)->Reply<Package>{
        if !(1..=64).contains(&paths.len()) || !hex(sha256){return Err(DENIED);}
        let mut history=History::default();
        let mut latest=None;
        let mut remaining=LIMIT;
        for path in paths{
            check()?;
            let bytes=read(path,remaining)?;
            remaining-=bytes.len();
            latest=Some(history.accept(&bytes).map_err(|_|BAD)?);
        }
        let package=latest.ok_or(BAD)?;
        let mut digest=Sha256::new();
        serde_json::to_writer(&mut digest,&package).map_err(|_|BAD)?;
        if package.release!=release||package.schema!="triai/1"
            ||format!("{:x}",digest.finalize())!=sha256{return Err(DENIED);}
        Ok(package)
}

impl Ticket {
    fn check(&self,bridge:&Bridge)->Reply<()>{
        self.0.live(bridge)?;
        if self.1.cancelled.load(Ordering::Acquire){return Err(CANCEL);}
        Ok(())
    }
    fn save(&self,path:&Path,content:&[u8],bridge:&Bridge)->Reply<()>{
        if content.is_empty()||content.len()>LIMIT{return Err(BAD);}
        let dir=parent(path)?;
        let name=path.file_name().ok_or(DENIED)?;
        // Keep unfinished bytes anonymous, including on process termination.
        // linkat creates a new name atomically and never replaces a file.
        let mut tmp=File::from(openat(&dir,".",OFlags::TMPFILE|OFlags::WRONLY|OFlags::CLOEXEC,
            Mode::RUSR|Mode::WUSR).map_err(|_|"UNAVAILABLE")?);
        for piece in content.chunks(BLOCK){
            self.check(bridge)?;
            tmp.write_all(piece).map_err(|_|"UNAVAILABLE")?;
            self.1.blocks.fetch_add(1,Ordering::Release);
        }
        tmp.sync_all().map_err(|_|"UNAVAILABLE")?;
        self.0.validate()?;
        self.check(bridge)?;
        let fd=format!("/proc/self/fd/{}",tmp.as_raw_fd());
        linkat(CWD,fd.as_str(),&dir,name,AtFlags::SYMLINK_FOLLOW).map_err(|e|
            if e==rustix::io::Errno::EXIST{"EXISTS"}else{"UNAVAILABLE"})?;
        Ok(())
    }
    fn load(&self,path:&Path,bridge:&Bridge)->Reply<Vec<u8>>{
        let (mut file,len)=input(path,LIMIT,false)?;
        let mut bytes=vec![0u8;len];
        for piece in bytes.chunks_mut(BLOCK){
            self.check(bridge)?;
            file.read_exact(piece).map_err(|_|"INCOMPLETE")?;
            self.1.blocks.fetch_add(1,Ordering::Release);
        }
        if file.read(&mut [0]).map_err(|_|BAD)?!=0{return Err(BAD);}
        Ok(bytes)
    }
    fn transfer(&self,path:&Path,export:bool,b:&Binding,bridge:&Bridge)->Reply<Value>{
        let check=||self.check(bridge);
        check()?;
        self.0.validate()?;
        let args=self.0.args(b)?;
        let g=&self.0.grant;
        let package=package(&g.packages,&g.release,&g.package_sha256,&check)?;
        check()?;
        let trusted=honey::explain(&package,&b.relation,&args,BUDGET).map_err(|_|BAD)?;
        if trusted.projection().member!=b.member{return Err("REPLAY_MISMATCH");}
        let mut integrity="complete";
        let mut recomputed=None;
        let mut compared=false;
        let mut differences=Vec::new();
        if export {
            let bytes=trusted.encode().map_err(|_|BAD)?;
            self.save(path,&bytes,bridge)?;
        }else{
            let bytes=self.load(path,bridge)?;
            check()?;
            match Honey::decode(&bytes) {
                Err(_) if bytes.is_empty()||serde_json::from_slice::<serde::de::IgnoredAny>(&bytes)
                    .is_err_and(|e|e.is_eof())=>integrity="missing",
                Err(_)=>integrity="corrupt",
                Ok(imported)=>{
                    let actual=imported.projection();
                    if actual.release!=b.release || actual.rule!=b.relation || actual.args!=args{
                        differences.push("发布或关系不符");
                    }else if actual!=trusted.projection(){
                        differences.push("归档与发布依据不符");
                    }else{
                        check()?;
                        match imported.replay(BUDGET){
                            Ok(value)=>{
                                recomputed=Some(value);
                                check()?;
                                if imported.verify_against(&package,&b.relation,&args,BUDGET)==Ok(value){
                                    compared=true;
                                }else{
                                    differences.push("归档与发布依据不符");
                                }
                            }
                            Err(honey::Error::ReplayMismatch)=>differences.push("包内结论与复算不符"),
                            Err(_)=>return Err(BAD),
                        }
                    }
                }
            }
        }
        self.0.validate()?;
        check()?;
        Ok(json!({"id":self.1.id,"binding":b,"blocks":self.1.blocks.load(Ordering::Acquire),"integrity":integrity,
            "tables":trusted.projection().tables,"differences":differences,
            "recomputed":recomputed,"comparedToRelease":compared}))
    }
}

impl Files {
    pub(crate) async fn execute(self:Arc<Self>,webview:tauri::Webview,bridge:Arc<Bridge>,frame:Value)->Reply<Value>{
        authorize(&webview,&bridge)?;
        self.live(&bridge)?;
        let fields=frame.as_object().ok_or(DENIED)?;
        let id=frame["id"].as_str().filter(|id|hex(id)).ok_or(DENIED)?;
        let op=frame["op"].as_str().ok_or(DENIED)?;
        if fields.len()==2 && matches!(op,"cancel"|"progress"){
            let state=self.running.lock().map_err(|_|DENIED)?;
            let Some(job)=state.as_ref().filter(|job|job.id==id) else{return Ok(Value::Null)};
            if op=="cancel"{job.cancelled.store(true,Ordering::Release);}
            return Ok(json!(job.blocks.load(Ordering::Acquire)));
        }
        let export=match op{
            "export" if self.grant.export=>true,
            "replay" if self.grant.replay=>false,
            _=>return Err(DENIED),
        };
        if fields.len()!=3||!frame["binding"].is_object(){return Err(DENIED);}
        let binding:Binding=serde_json::from_value(frame["binding"].clone()).map_err(|_|DENIED)?;
        self.args(&binding)?;
        let ticket={
            let mut running=self.running.lock().map_err(|_|DENIED)?;
            if running.is_some(){return Err("BUSY");}
            let job=Arc::new(Transfer{id:id.to_owned(),cancelled:AtomicBool::new(false),blocks:AtomicUsize::new(0)});
            *running=Some(job.clone());
            Ticket(self.clone(),job)
        };
        let dialog=rfd::AsyncFileDialog::new().set_parent(&webview.window());
        let file=if export{
            dialog.set_title("导出完整蜜 · 包含原文与读取表，请选择新文件")
                .set_file_name("triAI.honey.json").save_file().await
        }else{
            dialog.set_title("选择蜜归档进行离线回放").pick_file().await
        }.ok_or(CANCEL)?;
        authorize(&webview,&bridge)?;
        ticket.check(&bridge)?;
        let worker=bridge.clone();
        let result=tauri::async_runtime::spawn_blocking(move||
            ticket.transfer(file.path(),export,&binding,&worker)
        ).await.map_err(|_|"UNAVAILABLE")?;
        authorize(&webview,&bridge)?;
        self.live(&bridge)?;
        result
    }
}
