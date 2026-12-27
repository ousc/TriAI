use super::*;
use crate::{
    access::{Authority,Policy as Endpoint,Role},
    instance::Instance,
    protocol::{Hello,MAX_FRAME,VERSION,local::LocalOutput},
    scheduler::{Client,Cost,Limits,Quota,Scheduler},
    transport::{read_frame,write_frame},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,fs,os::unix::{fs::PermissionsExt,net::UnixStream},
    path::Path,process::Command,sync::Barrier,thread,time::{Duration,Instant},
};
use triai_analysis::{git::repository::Registry,workspace::bindings};
use triai_core::{session::Sessions,workspace::{Inputs,Mount,Selection}};

const WS:&str="private-workspace";
const WORKSPACE:Caller=Caller::Desktop("repositories");
const SETTINGS:Caller=Caller::Desktop("settings");

struct Fixture{
    instance:Instance,
    sessions:BTreeMap<String,Sessions>,
    plan:Plan,
    roots:BTreeMap<String,PathBuf>,
    policy:Policy,
    _dir:tempfile::TempDir,
}
struct Window{
    client:UnixStream,
    server:UnixStream,
    session:Session,
}

impl Fixture{
    fn new()->Self{
        let dir=tempfile::tempdir().unwrap();
        let root=dir.path().canonicalize().unwrap();
        fs::set_permissions(&root,fs::Permissions::from_mode(0o700)).unwrap();
        let state=root.join("state");
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state,fs::Permissions::from_mode(0o700)).unwrap();
        let model=root.join("secret-token-onnx");
        fs::write(&model,"never disclose model bytes").unwrap();
        Self{instance:Instance::acquire(state).unwrap(),
            sessions:BTreeMap::from([(WS.into(),Sessions::default())]),
            plan:Plan::embedded().unwrap(),roots:BTreeMap::new(),
            policy:Policy{directories:BTreeSet::from([root]),models:BTreeSet::from([model]),
                occupied_bytes:20,maximum_bytes:100,max_parallelism:4},_dir:dir}
    }
    fn grants(&self)->Grants<'_>{Grants{repositories:&self.roots,resources:&self.policy}}
    fn restart(mut self)->Self{
        let root=self.instance.root().to_owned();
        drop(self.instance);
        self.sessions=BTreeMap::from([(WS.into(),Sessions::default())]);
        self.instance=Instance::acquire(root).unwrap();
        self
    }
    fn bind(&self,role:Role,page:Caller)->Result<Window,Error>{
        let mut clients=Authority::default();
        clients.register(rustix::process::geteuid().as_raw(),WS.into(),Endpoint{role,replay:false})?;
        let mut client=Instance::connect(self.instance.root()).unwrap().into_stream();
        let peer=self.instance.accept().unwrap();
        let access=clients.bind(&peer,Some(WS),&self.sessions)?;
        let session=Session::new(Admin::open(self.instance.root(),WS)?,access,page,&self.plan)?;
        let mut server=peer.into_stream();
        let hello=Hello{protocol:VERSION,max_frame:MAX_FRAME};
        write_frame(&mut client,&hello,256)?;
        let negotiated=read_frame::<Hello>(&mut server,256)?.negotiate(true)?;
        write_frame(&mut server,&negotiated,256)?;
        assert_eq!(read_frame::<Hello>(&mut client,256)?.protocol,VERSION);
        Ok(Window{session,client,server})
    }
    fn window(&self,page:Caller)->Window{self.bind(Role::Manager,page).unwrap()}
}
fn request(op:&str,mut args:Value)->Request{
    args.as_object_mut().unwrap().entry("workspace").or_insert(json!(WS));
    Request{id:"request".into(),op:op.into(),args}
}
impl Window{
    fn send(&mut self,f:&Fixture,op:&str,args:Value)->Result<LocalOutput,Error>{
        let req=request(op,args);
        req.local_reply(self.exchange(f,&req)?)
    }

    fn exchange(&mut self,f:&Fixture,req:&Request)->Result<Response,Error>{
        write_frame(&mut self.client,req,MAX_FRAME)?;
        let incoming=read_frame(&mut self.server,MAX_FRAME)?;
        let result=self.session.admit(incoming,&f.plan).and_then(|checked|
            self.session.execute(&checked,&f.plan,f.grants(),Metrics{queued:2,running:1,..Metrics::default()}));
        let reply=result.unwrap_or_else(|error|Response::Failure{id:req.id.clone(),error});
        write_frame(&mut self.server,&reply,MAX_FRAME)?;
        let reply:Response=read_frame(&mut self.client,MAX_FRAME)?;
        if reply.id()!=req.id{return Err(Error::BadFrame)}
        Ok(reply)
    }
}

fn git(root:&Path,args:&[&str])->String{
    let git=std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|p|p.join("git")).find(|p|p.is_absolute()&&p.is_file()).unwrap();
    let out=Command::new(git).current_dir(root).env_clear().env("PATH","/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM","1").env("GIT_CONFIG_GLOBAL","/dev/null")
        .args(["-c","user.name=Fixture","-c","user.email=fixture@example.invalid"])
        .args(args).output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn repositories(f:&mut Fixture)->Configuration{
    for name in ["app","lib"]{
        let path=f.instance.root().parent().unwrap().join(name);
        fs::create_dir(&path).unwrap();
        git(&path,&["init","--quiet","--template=","-b","main"]);
        fs::write(path.join("code"),"private source").unwrap();
        git(&path,&["add","code"]);
        git(&path,&["commit","-qm","base"]);
        f.roots.insert(name.into(),path);
    }
    let lib=&f.roots["lib"];
    let first=git(lib,&["rev-parse","HEAD"]);
    git(lib,&["commit","-qm","next","--allow-empty"]);
    let main=|repo:&str|Mount{repository:repo.into(),selection:Selection::Branch("main".into())};
    let inputs=Inputs{workspace:WS.into(),root:main("app"),dependencies:BTreeMap::from([
        ("pinned".into(),Mount{repository:"lib".into(),selection:Selection::Commit(first)}),
        ("latest".into(),main("lib")),
    ]),configuration:b"private config".to_vec(),producer:"git".into(),coverage:vec![1]};
    Configuration{inputs,repositories:f.roots.clone()}
}

#[test]
fn peer_grants_isolate_handles_pages_and_revoked_queued_work(){
    let mut f=Fixture::new();
    for role in [Role::Reader,Role::Proposer]{
        assert!(matches!(f.bind(role,WORKSPACE),Err(Error::Forbidden)));
        assert!(matches!(f.bind(role,SETTINGS),Err(Error::Forbidden)));
    }
    assert!(matches!(f.bind(Role::Manager,Caller::Agent),Err(Error::Forbidden)));
    let conf=repositories(&mut f);
    let mut a=f.window(WORKSPACE);
    let mut b=f.window(WORKSPACE);
    let handle=a.session.stage_workspace(conf).unwrap();
    let args=json!({"revision":"0","configuration":handle});
    assert!(matches!(b.send(&f,"workspace_save",args.clone()),Err(Error::Forbidden)));
    assert!(matches!(a.send(&f,"workspace_get",json!({"workspace":"other"})),Err(Error::Forbidden)));
    assert!(matches!(a.send(&f,"diagnostics",json!({})),Err(Error::Forbidden)));
    let queued=a.session.admit(request("workspace_save",args),&f.plan).unwrap();
    assert!(matches!(b.session.execute(&queued,&f.plan,f.grants(),Metrics::default()),Err(Error::Forbidden)));
    a.session.revoke();
    assert!(matches!(a.session.execute(&queued,&f.plan,f.grants(),Metrics::default()),Err(Error::Forbidden)));
    assert!(matches!(b.send(&f,"workspace_get",json!({})),Ok(LocalOutput::WorkspaceGet{revision,configuration})
        if revision=="0"&&configuration=="absent"));
}

#[test]
fn competing_windows_reopen_pinned_slots_and_remove_only_registration(){
    let mut f=Fixture::new();
    let config=repositories(&mut f);
    let barrier=Barrier::new(2);
    let save=|mut window:Window,option:u8|{
        let mut chosen=config.clone();
        chosen.inputs.configuration.push(option);
        let key=window.session.stage_workspace(chosen.clone()).unwrap();
        barrier.wait();
        let result=window.send(&f,"workspace_save",json!({"revision":"0","configuration":key}));
        (result,chosen)
    };
    let a=f.window(WORKSPACE);
    let b=f.window(WORKSPACE);
    let results=thread::scope(|threads|{
        let first=threads.spawn(||save(a,1));
        let second=save(b,2);
        [first.join().unwrap(),second]
    });
    assert_eq!(results.iter().filter(|(out,_)|matches!(out,Err(Error::StaleParent))).count(),1);
    let (_,winner)=results.into_iter().find(|(out,_)|matches!(out,Ok(LocalOutput::WorkspaceSave{revision}) if revision=="1")).unwrap();
    let mut f=f.restart();
    let mut window=f.window(WORKSPACE);
    let LocalOutput::WorkspaceGet{revision,configuration}=window.send(&f,"workspace_get",json!({})).unwrap()
        else{panic!("missing registration")};
    assert_eq!(revision,"1");
    let restored=window.session.workspace_selection(&configuration,&f.roots).unwrap();
    assert_eq!(restored,winner);
    let mut registry=Registry::default();
    for (id,path) in &restored.repositories{registry.grant(id,path).unwrap();}
    let snapshot=bindings::resolve(&registry,restored.inputs,[]).unwrap().snapshot;
    assert_eq!(snapshot.dependency("pinned").unwrap().commit,git(&f.roots["lib"],&["rev-parse","HEAD^"]));
    assert_eq!(snapshot.dependency("latest").unwrap().commit,git(&f.roots["lib"],&["rev-parse","HEAD"]));
    let dep=f.roots.remove("lib").unwrap();
    assert!(matches!(window.send(&f,"workspace_get",json!({})),Err(Error::Forbidden)));
    assert_eq!(window.session.workspace_selection(&configuration,&f.roots),Err(Error::Forbidden));
    f.roots.insert("lib".into(),dep);
    assert!(matches!(window.send(&f,"workspace_remove",json!({"revision":"0"})),Err(Error::StaleParent)));
    assert!(matches!(window.send(&f,"workspace_remove",json!({"revision":"1"})),Ok(LocalOutput::WorkspaceRemove{removed:true})));
    assert!(matches!(window.send(&f,"workspace_save",json!({"revision":"1","configuration":configuration})),Err(Error::StaleParent)));
    drop(window);
    let f=f.restart();
    let mut reopened=f.window(WORKSPACE);
    assert!(matches!(reopened.send(&f,"workspace_get",json!({})),Ok(LocalOutput::WorkspaceGet{revision,configuration})
        if revision=="2"&&configuration=="absent"));
    for path in f.roots.values(){
        assert_eq!(fs::read(path.join("code")).unwrap(),b"private source");
        assert_eq!(git(path,&["status","--porcelain"]),"");
    }
}

#[test]
fn resource_commit_restart_quota_and_diagnostic_redaction(){
    let mut f=Fixture::new();
    let mut first=f.window(SETTINGS);
    let mut stale=f.window(SETTINGS);
    let model=f.policy.models.first().unwrap().clone();
    let selected=Settings{
        directory:f.policy.directories.first().unwrap().clone(),
        capacity_bytes:80,parallelism:3,model:Some(model.clone()),
    };
    let save=|key:&str,rev:&str|json!({"revision":rev,"settings":key});
    let key=first.session.stage_settings(selected.clone()).unwrap();
    let old=stale.session.stage_settings(selected.clone()).unwrap();
    assert_ne!(key,old);
    assert!(matches!(stale.send(&f,"settings_save",save(&key,"0")),Err(Error::Forbidden)));
    assert!(matches!(first.send(&f,"settings_save",save(&key,"0")),
        Ok(LocalOutput::SettingsSave{revision,effective_scope}) if revision=="1"&&effective_scope=="restart"));
    assert!(matches!(stale.send(&f,"settings_save",save(&old,"0")),Err(Error::StaleParent)));
    for invalid in [
        Settings{parallelism:5,..selected.clone()},
        Settings{capacity_bytes:19,..selected.clone()},
        Settings{directory:f.instance.root().into(),..selected.clone()},
        Settings{model:Some(selected.directory.clone()),..selected.clone()},
    ]{
        let key=first.session.stage_settings(invalid).unwrap();
        assert!(matches!(first.send(&f,"settings_save",save(&key,"1")),Err(Error::Forbidden|Error::BadQuery)));
    }
    let next=Settings{parallelism:2,..selected};
    let key=first.session.stage_settings(next.clone()).unwrap();
    assert!(matches!(first.send(&f,"settings_save",save(&key,"1")),
        Ok(LocalOutput::SettingsSave{revision,effective_scope}) if revision=="2"&&effective_scope=="next_job"));
    drop((first,stale));
    f=f.restart();
    let mut live=f.window(SETTINGS);
    assert!(matches!(live.send(&f,"settings_save",save(&key,"2")),Err(Error::Forbidden)));
    let LocalOutput::SettingsGet{revision,settings}=live.send(&f,"settings_get",json!({})).unwrap()
        else{panic!("missing settings")};
    let value=live.session.resource_selection(&settings,&f.policy).unwrap();
    assert_eq!(revision,"2");
    assert_eq!(value,next);
    let quota=Quota{running:2,queued:1,parallelism:value.parallelism as usize,bytes:4096};
    let scheduler=Scheduler::<()>::new(Limits{global:quota,per_client:quota}).unwrap();
    let cost=Cost{parallelism:quota.parallelism,bytes:2048,deadline:Instant::now()+Duration::from_secs(10)};
    let permit=scheduler.try_reserve(Client(1),cost,MAX_FRAME).unwrap();
    assert!(matches!(scheduler.try_reserve(Client(2),cost,MAX_FRAME),Err(Error::Busy)));
    let checked=live.session.admit(request("diagnostics",json!({})),&f.plan).unwrap();
    let reply=live.session.execute(&checked,&f.plan,f.grants(),Metrics{running:1,queued:2,..Metrics::default()}).unwrap();
    let frame=permit.finish(&reply).unwrap();
    let wire=std::str::from_utf8(frame.payload(Instant::now()).unwrap()).unwrap();
    for private in [WS,&settings,"secret-token-onnx","never disclose model bytes","private source",
        value.directory.to_str().unwrap(),model.to_str().unwrap()]{
        assert!(!wire.contains(private));
    }
    let LocalOutput::Diagnostics{report}=live.send(&f,"diagnostics",json!({})).unwrap()
        else{panic!("missing report")};
    assert_eq!(serde_json::from_str::<Value>(&report).unwrap(),json!({
        "revision":"2","capacity_bytes":"80","parallelism":2,"model_configured":true,
        "metrics":{"queued":2,"running":1,"expired":0,"cancelled":0,"failed":0}
    }));
    drop(frame);
    assert_eq!(scheduler.usage(Client(1)).0,Quota::default());
    f.policy.models.clear();
    assert!(matches!(live.send(&f,"settings_get",json!({})),Err(Error::Forbidden)));
    assert_eq!(live.session.resource_selection(&settings,&f.policy),Err(Error::Forbidden));
    live.session.revoke();
    assert!(matches!(live.session.execute(&checked,&f.plan,f.grants(),Metrics::default()),Err(Error::Forbidden)));
}

mod coverage;
