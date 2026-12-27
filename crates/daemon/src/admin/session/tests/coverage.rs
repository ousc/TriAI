//! Replay only connection-backed handlers. A successful inventory entry
//! requires a typed, correlated response from an authenticated local peer.
use super::*;
use crate::{coverage::Registry as Routes,protocol::Permission};

const WORK_HANDLER:&str="Session::execute / Admin::workspace";
const SETTINGS_HANDLER:&str="Session::execute / Admin::settings";
const EXPECTED:&[(&str,Caller,&str,&[&str])]=&[
    ("workspace_get",WORKSPACE,WORK_HANDLER,&["revision","configuration"]),
    ("workspace_save",WORKSPACE,WORK_HANDLER,&["revision"]),
    ("workspace_remove",WORKSPACE,WORK_HANDLER,&["removed"]),
    ("settings_get",SETTINGS,SETTINGS_HANDLER,&["revision","settings"]),
    ("settings_save",SETTINGS,SETTINGS_HANDLER,&["revision","effective_scope"]),
    ("diagnostics",SETTINGS,SETTINGS_HANDLER,&["report"]),
];

struct Peer<'a>{
    fixture:&'a Fixture,
    window:Window,
    counter:u64,
}
impl<'a> Peer<'a>{
    fn open(fixture:&'a Fixture,page:Caller)->Self{
        Self{fixture,window:fixture.window(page),counter:0}
    }

    fn exchange(&mut self,scope:&Scope<'_>,req:&Request)->Result<Value,Error>{
        if self.window.session.access.workspace()!=scope.workspace{return Err(Error::Forbidden)}
        match self.window.exchange(self.fixture,req)?{
            Response::Success{result,..}=>Ok(result),
            Response::Failure{error,..}=>Err(error),
        }
    }

    fn invoke(&mut self,routes:&mut Routes<Self>,op:&str,args:Value)->Result<LocalOutput,Error>{
        self.counter+=1;
        let mut req=request(op,args);
        req.id=format!("private-request-{}",self.counter);
        let session=&self.window.session;
        let page=session.page;
        let (workspace,permissions)=session.access.checked(&session.picker_grant,
            |_,scope,_|Ok((scope.workspace.to_owned(),scope.permissions.clone())))?;
        let scope=Scope{workspace:&workspace,permissions:&permissions};
        let fixture=self.fixture;
        let response=routes.dispatch(self,page,&scope,&req,&fixture.plan,|_,_|false)?;
        req.local_reply(response)
    }
}

#[test]
fn authorized_admin_routes_observe_real_peer_round_trips(){
    let mut f=Fixture::new();
    let configuration=repositories(&mut f);
    let settings=Settings{directory:f.policy.directories.first().unwrap().clone(),
        capacity_bytes:80,parallelism:2,model:f.policy.models.first().cloned()};
    let mut workspace=Peer::open(&f,WORKSPACE);
    let mut resources=Peer::open(&f,SETTINGS);
    let mut registry=Routes::<Peer<'_>>::catalog().unwrap();
    assert!(matches!(workspace.invoke(&mut registry,"workspace_get",json!({})),Err(Error::Internal)));
    for &(op,_,name,_) in EXPECTED{
        registry.register(op,Peer::exchange,name).unwrap();
    }

    // A wrong page, workspace, expired token or stale write cannot count.
    assert!(matches!(resources.invoke(&mut registry,"workspace_get",json!({})),Err(Error::Forbidden)));
    assert!(matches!(workspace.invoke(&mut registry,"settings_get",json!({})),Err(Error::Forbidden)));
    assert!(matches!(resources.invoke(&mut registry,"diagnostics",json!({"workspace":"other"})),Err(Error::Forbidden)));
    let token=workspace.window.session.stage_workspace(configuration.clone()).unwrap();
    let chosen=resources.window.session.stage_settings(settings.clone()).unwrap();
    assert!(matches!(workspace.invoke(&mut registry,"workspace_save",
        json!({"revision":"1","configuration":token})),Err(Error::StaleParent)));
    assert!(matches!(resources.invoke(&mut registry,"settings_save",
        json!({"revision":"0","settings":token})),Err(Error::Forbidden)));
    assert!(registry.consumers().values().flatten().all(|entry|!entry.observed));

    assert!(matches!(workspace.invoke(&mut registry,"workspace_save",
        json!({"revision":"0","configuration":token})),Ok(LocalOutput::WorkspaceSave{revision}) if revision=="1"));
    assert!(matches!(resources.invoke(&mut registry,"settings_save",
        json!({"revision":"0","settings":chosen})),Ok(LocalOutput::SettingsSave{revision,effective_scope})
        if revision=="1"&&effective_scope=="restart"));
    drop((workspace,resources));

    // Fresh authenticated sessions reopen the records with empty picker tables.
    let mut workspace=Peer::open(&f,WORKSPACE);
    let mut resources=Peer::open(&f,SETTINGS);
    let LocalOutput::WorkspaceGet{revision,configuration:issued}=workspace.invoke(
        &mut registry,"workspace_get",json!({})).unwrap() else{panic!("workspace response drift")};
    assert_eq!(revision,"1");
    assert_ne!(token,issued);
    assert_eq!(workspace.window.session.workspace_selection(&issued,&f.roots).unwrap(),configuration);
    let LocalOutput::SettingsGet{revision:version,settings:handle}=resources.invoke(
        &mut registry,"settings_get",json!({})).unwrap() else{panic!("settings response drift")};
    assert_eq!(version,"1");
    assert_ne!(chosen,handle);
    assert_eq!(resources.window.session.resource_selection(&handle,&f.policy).unwrap(),settings);
    let LocalOutput::Diagnostics{report}=resources.invoke(
        &mut registry,"diagnostics",json!({})).unwrap() else{panic!("diagnostics response drift")};
    assert_eq!(serde_json::from_str::<Value>(&report).unwrap(),json!({
        "revision":"1","capacity_bytes":"80","parallelism":2,"model_configured":true,
        "metrics":{"queued":2,"running":1,"expired":0,"cancelled":0,"failed":0}
    }));
    assert!(matches!(workspace.invoke(&mut registry,"workspace_remove",json!({"revision":revision})),
        Ok(LocalOutput::WorkspaceRemove{removed:true})));
    assert!(matches!(workspace.invoke(&mut registry,"workspace_get",json!({})),
        Ok(LocalOutput::WorkspaceGet{revision,configuration}) if revision=="2"&&configuration=="absent"));

    let inverse=registry.consumers();
    assert_eq!(registry.report().filter(|r|!r.observed.is_empty()).count(),EXPECTED.len());
    assert_eq!(inverse.values().flatten().filter(|e|e.observed).count(),EXPECTED.len());
    for &(op,page,handler,fields) in EXPECTED{
        let route=registry.report().find(|route|route.op==op).unwrap();
        assert_eq!(route.required,BTreeSet::from([page]));
        assert_eq!(route.observed,route.required);
        assert_eq!(route.handler,Some(handler));
        assert_eq!(route.permission,Permission::Manage);
        assert_eq!(route.response_fields.iter().map(String::as_str).collect::<BTreeSet<_>>(),
            fields.iter().copied().collect::<BTreeSet<_>>());
        let entry=inverse[&page].iter().find(|entry|entry.op==op).unwrap();
        assert!(entry.observed&&entry.variant.is_none());
        assert_eq!(entry.caller,page);
        assert_eq!(entry.handler,route.handler);
        assert_eq!(entry.permission,route.permission);
        assert_eq!(entry.response,"LocalOutput");
        assert!(entry.additional_permission.is_none());
    }
    assert!(!registry.complete());
    let manifest=registry.export().unwrap().to_string();
    for private in [WS,"private-request-","secret-token-onnx","private source","private config",
        &token,&chosen,&issued,&handle,f.instance.root().to_str().unwrap()]{
        assert!(!manifest.contains(private));
    }
    println!("{manifest}");
}
