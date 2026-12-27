//! Consumer-side expectations, deliberately independent of the generator.
//! The shape checks here do not mark a live handler as registered.
use crate::{
    coverage::{Caller,Registry},
    jobs::Jobs,
    protocol::{CATALOG,Error,Permission,Request,Response,Scope},
};
use serde_json::{Value,json};
use std::collections::BTreeSet;
use triai_core::plan::Plan;

// A test publishes its own observation set only after all side effects and
// denials have been checked. Never union the expected routes into observed.
fn emit<T>(registry:&Registry<T>,expected:usize){
    let report=registry.export().unwrap();
    let routes=report["endpoints"].as_array().unwrap();
    let consumers=report["consumers"].as_array().unwrap();
    let pending=report["pending"].as_array().unwrap();
    assert_eq!(routes.len(),CATALOG.operations.len());
    assert_eq!(consumers.iter().filter(|row|row["observed"]==true).count(),expected);
    assert_eq!(pending.len()+expected,consumers.len());
    for route in routes{
        let observed=route["observed"].as_array().unwrap();
        for caller in route["required"].as_array().unwrap(){
            let mut matching=consumers.iter().filter(|row|row["op"]==route["op"]&&row["caller"]==*caller
                &&(row["variant"].is_null()||row["variant"]=="summary"));
            let row=matching.next().unwrap();
            assert!(matching.next().is_none());
            assert_eq!(row["observed"],observed.contains(caller));
            assert_eq!(row["permission"],route["permission"]);
            assert_eq!(row["handler"],route["handler"]);
        }
    }
    assert_eq!(report["complete"],registry.complete());
    println!("\n{report}");
}

#[test]
fn malformed_nested_results_never_count_as_handler_coverage(){
    let plan=Plan::embedded().unwrap();
    let grant=Scope{workspace:"fixture",permissions:&BTreeSet::from([Permission::Read,Permission::Replay])};
    let requests:Vec<Value>=serde_json::from_str(include_str!("../../../integrations/v1/requests.json")).unwrap();
    let mut registry=Registry::<Value>::catalog().unwrap();
    let tools=registry.report().filter(|r|r.required.contains(&Caller::Agent)).map(|r|r.op).collect::<Vec<_>>();
    for &op in &tools{
        registry.register(op,|state,_,_|Ok(state.clone()),"reject malformed response").unwrap();
    }
    let mut seen=BTreeSet::new();
    for example in &requests{
        let params=&example["request"]["params"];
        let op=params["name"].as_str().unwrap().strip_prefix("triai_").unwrap();
        seen.insert(op);
        let req=Request{id:"negative".into(),op:op.into(),args:params["arguments"].clone()};
        let mut bad=example["expected"].clone();
        match op{
            "context"=>bad["snapshots"]=json!(["01"]),
            "query" if bad["result"]["op"]=="select"=>bad["result"]["rows"]=json!([["999"]]),
            "query"=>bad["result"]["member"]=json!("true"),
            "explain"=>bad["result"]["args"]=json!(["0","0","2"]),
            "calls"=>bad["items"]=json!([{"caller":"0","callee":"0","honey_id":"h"}]),
            "search"=>bad["items"]=json!([{"entity":"0","kind":"symbol","label":"s","score":"1","source":"exact"}]),
            "trace"=>bad["items"]=json!([{"write":"1","object":"3","relation":"R80","honey_id":"h"}]),
            "impact"=>bad["items"]=json!([{"old_use":1,"honey_id":"h"}]),
            "references"=>bad["items"]=json!([{"reference":"1","honey_id":""}]),
            _=>panic!("unexpected tool"),
        }
        assert!(matches!(registry.dispatch(&mut bad,Caller::Agent,&grant,&req,&plan,|_,_|true),Err(Error::BadFrame)),"{op}");
    }
    assert_eq!(seen,tools.into_iter().collect());
    let replay=Request{id:"r".into(),op:"explain".into(),args:json!({
        "workspace":"fixture","release":"demo-attach","view":"replay","subject":{"honey_id":"private-id"}
    })};
    let mut out=json!({"workspace":"fixture","release":"demo-attach","rule_version":"triai/1",
        "result":{"view":"replay","honey_id":"private-id","part":0,"bytes_base64":"!","next_cursor":null}});
    assert!(matches!(registry.dispatch(&mut out,Caller::Agent,&grant,&replay,&plan,|_,_|true),Err(Error::BadFrame)));
    assert!(matches!(registry.dispatch(&mut out,Caller::Desktop("honey"),&grant,&replay,&plan,|_,_|true),Err(Error::Forbidden)));
    assert!(registry.consumers().values().flatten().all(|entry|!entry.observed));
    assert!(!registry.export().unwrap().to_string().contains("private-id"));
}

fn names<'a>(fields:impl IntoIterator<Item=&'a String>)->BTreeSet<&'a str>{
    fields.into_iter().map(String::as_str).collect()
}

#[cfg(all(feature="repository-sync",target_os="linux"))]
#[test]
fn management_coverage_is_independent_of_generic_routes(){
    use crate::repository_sync::{Access,Backend,OP,backend::{Manager,Recipe},driver::Driver};
    use std::{env,fs,os::unix::fs::PermissionsExt};
    use triai_analysis::workspace::mirror::GitMirror;
    use triai_core::workspace::{Inputs,Mount,Selection};
    let dir=tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o700)).unwrap();
    let recipe=Recipe{profile:"build".into(),dependencies:"deps".into(),inputs:Inputs{
        workspace:"w".into(),root:Mount{repository:"r".into(),selection:Selection::Branch("main".into())},
        dependencies:Default::default(),configuration:vec![1],producer:"git".into(),coverage:vec![1],
    }};
    let manager=Manager::open(dir.path(),"w","r",60,1,vec![recipe]).unwrap();
    let git=env::split_paths(&env::var_os("PATH").unwrap()).map(|p|p.join("git"))
        .find(|p|p.is_absolute()&&p.is_file()).unwrap();
    let mut driver=Driver::start(manager,GitMirror::new(&git).unwrap(),
        |_,_,_|panic!("paused"),|_,_:()|panic!("paused")).unwrap();
    let mut registry=Registry::<()>::catalog().unwrap();
    let access=Access{repository:"r",profiles:&BTreeSet::from(["build".into()]),dependencies:&BTreeSet::from(["deps".into()])};
    let scope=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read,Permission::Manage])};
    let mut issue=|driver:&mut Driver,op:&str,mut args:Value|{
        let page=if op==OP{
            if args["action"]!="status"{args["revision"]=json!(driver.status().unwrap().revision);}
            "repositories"
        }else{"tasks"};
        args["workspace"]=json!("w");
        args["repository"]=json!("r");
        let request=Request{id:"c".into(),op:op.into(),args};
        let before=registry.export().unwrap();
        assert!(matches!(registry.dispatch_repository(&access,driver,Caller::Agent,&scope,&request),Err(Error::Forbidden)));
        assert_eq!(registry.export().unwrap(),before);
        let Response::Success{result,..}=registry.dispatch_repository(&access,driver,Caller::Desktop(page),&scope,&request).unwrap()
            else{panic!()};
        result
    };
    issue(&mut driver,OP,json!({"action":"status"}));
    issue(&mut driver,OP,json!({"action":"configure","enabled":true,"paused":true,"interval_seconds":60}));
    for (action,branch) in [("track","main"),("rebind","dev")]{
        issue(&mut driver,OP,json!({"action":action,"tracking":"primary","selection":{"branch":branch},
            "profile":"build","dependencies":"deps"}));
    }
    issue(&mut driver,OP,json!({"action":"set_default","tracking":"primary"}));
    issue(&mut driver,OP,json!({"action":"sync"}));
    let jobs=issue(&mut driver,"jobs",json!({}));
    let id=&jobs["job_ids"][0];
    assert!(id.is_string());
    assert_eq!(issue(&mut driver,"job_events",json!({"job_id":id,"after":"0"}))["sequence"],"1");
    assert_eq!(issue(&mut driver,"job_cancel",json!({"job_id":id}))["cancelled"],true);
    assert_ne!(&issue(&mut driver,"job_retry",json!({"job_id":id}))["job_id"],id);
    issue(&mut driver,OP,json!({"action":"cancel"}));
    issue(&mut driver,OP,json!({"action":"untrack","tracking":"primary"}));
    driver.shutdown().unwrap();
    let inventory=registry.consumers();
    assert_eq!(inventory.values().flatten().filter(|entry|entry.observed).count(),12);
    assert!(registry.report().all(|route|route.observed.is_empty()));
    assert!(!registry.complete());
    emit(&registry,12);
}

#[test]
fn every_consumer_is_bound_to_an_independent_permission_and_wire_type(){
    let registry=Registry::<()>::catalog().unwrap();
    let plan=Plan::embedded().unwrap();
    let desktop=include_str!("../../../apps/desktop/src/api/local.generated.ts");
    let outputs=desktop.split_once("export const localOutputs = {").unwrap().1;
    let mut seen=BTreeSet::new();
    let definitions=[
        include_str!("../../../integrations/v1/tools/context.json"),
        include_str!("../../../integrations/v1/tools/query.json"),
        include_str!("../../../integrations/v1/tools/search.json"),
        include_str!("../../../integrations/v1/tools/explain.json"),
        include_str!("../../../integrations/v1/tools/references.json"),
        include_str!("../../../integrations/v1/tools/calls.json"),
        include_str!("../../../integrations/v1/tools/impact.json"),
        include_str!("../../../integrations/v1/tools/trace.json"),
    ];
    for raw in definitions{
        let tool:Value=serde_json::from_str(raw).unwrap();
        let name=tool["name"].as_str().unwrap().strip_prefix("triai_").unwrap();
        let route=registry.report().find(|r|r.op==name).unwrap();
        assert!(route.required.contains(&Caller::Agent));
        let entry=&CATALOG.operations[name];
        assert!(seen.insert(name.to_owned()));
        assert_eq!(tool["annotations"]["readOnlyHint"],true);
        assert_eq!(names(&entry.input),names(tool["inputSchema"]["properties"].as_object().unwrap().keys()));
        assert_eq!(names(&entry.output),names(tool["outputSchema"]["properties"].as_object().unwrap().keys()));
        for (schema,expected) in [("inputSchema",&entry.required),("outputSchema",&entry.output)]{
            assert_eq!(tool[schema]["additionalProperties"],false);
            let actual=tool[schema]["required"].as_array().unwrap().iter()
                .map(|v|v.as_str().unwrap()).collect::<BTreeSet<_>>();
            assert_eq!(actual,names(expected),"{name} {schema}");
        }
    }
    let empty=BTreeSet::new();
    for route in registry.report(){
        let op=route.op;
        let permission=match op{
            "init"|"commit"|"restore"|"workspace_get"|"workspace_save"|"workspace_remove"|"build"|
            "job_cancel"|"job_retry"|"review_queue"|"review_decide"|"settings_get"|"settings_save"|"diagnostics"=>Permission::Manage,
            "propose"=>Permission::Propose,
            "source"=>Permission::Replay,
            "cancel"|"jobs"|"job_events"|"overview"|"history"|"symbol"|"compare"=>Permission::Read,
            _ if seen.contains(op)=>Permission::Read,
            _=>panic!("no reviewed consumer for {op}"),
        };
        assert_eq!(permission,route.permission,"{op}");
        let mut request=Request{id:"client-id".into(),op:op.into(),args:json!({})};
        let none=Scope{workspace:"w",permissions:&empty};
        assert_eq!(request.validate(&none,|_,_|true,&plan),Err(Error::Forbidden));
        if seen.contains(op){continue}
        let grant=Scope{workspace:"w",permissions:&BTreeSet::from([permission])};
        for field in &CATALOG.operations[op].required{
            request.args[field.as_str()]=match field.as_str(){
                "workspace"=>json!("w"),
                "release"=>json!("a"),
                "other_release"=>json!("b"),
                _=>json!("1"),
            };
        }
        let typed=request.local_input(&grant,|_,_|true,&plan).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(),json!({"op":op,"data":request.args}));
        let prefix=format!("{op}: ");
        let line=outputs.lines().find_map(|s|s.trim().strip_prefix(&prefix)).unwrap();
        let types:Value=serde_json::from_str(line.trim_end_matches(',')).unwrap();
        assert_eq!(names(types.as_object().unwrap().keys()),names(&route.response_fields));
        let mut data=json!({});
        for (key,ty) in types.as_object().unwrap(){
            data[key.as_str()]=match ty.as_str().unwrap(){
                "string"=>request.args.get(key.as_str()).cloned().unwrap_or(json!("1")),
                "strings"=>json!(["1"]),
                "nullable"=>Value::Null,
                "boolean"=>json!(true),
                _=>panic!("unreviewed field type"),
            };
        }
        let response=|result|Response::Success{id:request.id.clone(),result};
        let typed=request.local_reply(response(data.clone())).unwrap_or_else(|e|panic!("{op}: {e:?}"));
        assert_eq!(serde_json::to_value(typed).unwrap(),json!({"op":op,"data":data}));
        for key in &route.response_fields{
            let mut wrong=data.clone();
            if matches!(key.as_str(),"release"|"other_release") && request.args.get(key).is_some(){
                wrong[key.as_str()]=json!("foreign");
                assert!(matches!(request.local_reply(response(wrong.clone())),Err(Error::BadFrame)),"{op}.{key} wrong pin");
            }
            wrong[key.as_str()]=json!({"unexpected":true});
            assert!(matches!(request.local_reply(response(wrong)),Err(Error::BadFrame)),"{op}.{key}");
        }
        if matches!(op,"propose"|"review_decide"){
            let mut unexpected=data.clone();
            unexpected["release"]=json!("foreign");
            assert!(matches!(request.local_reply(response(unexpected)),Err(Error::BadFrame)),"{op} unexpected release");
        }
    }
    assert_eq!(seen.len(),8);
    assert!(!registry.complete());
}

#[test]
fn tasks_page_uses_real_jobs_and_never_grants_management_to_agent(){
    fn handler(jobs:&mut Jobs,scope:&Scope<'_>,req:&Request)->Result<Value,Error>{
        let plan=Plan::embedded().map_err(|_|Error::Internal)?;
        let input=req.local_input(scope,|_,_|false,&plan)?;
        Ok(serde_json::to_value(jobs.handle(scope,input)?).map_err(|_|Error::BadFrame)?["data"].clone())
    }
    let mut registry=Registry::<Jobs>::catalog().unwrap();
    let mut jobs=Jobs::new("w".into(),1,8).unwrap();
    let id=jobs.create("1".into()).unwrap();
    let plan=Plan::embedded().unwrap();
    let page=Caller::Desktop("tasks");
    let all=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read,Permission::Manage])};
    let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
    for (op,args) in [
        ("jobs",json!({"workspace":"w"})),
        ("job_cancel",json!({"workspace":"w","job_id":id})),
        ("job_events",json!({"workspace":"w","job_id":id,"after":"0"})),
        ("job_retry",json!({"workspace":"w","job_id":id})),
    ]{
        registry.register(op,handler,"Jobs::handle").unwrap();
        let request=Request{id:op.into(),op:op.into(),args};
        let before=registry.export().unwrap();
        assert!(matches!(registry.dispatch(&mut jobs,Caller::Agent,&all,&request,&plan,|_,_|false),Err(Error::Forbidden)));
        let foreign=Scope{workspace:"foreign",permissions:all.permissions};
        assert!(matches!(registry.dispatch(&mut jobs,page,&foreign,&request,&plan,|_,_|false),Err(Error::Forbidden)));
        if matches!(op,"job_cancel"|"job_retry"){
            assert!(matches!(registry.dispatch(&mut jobs,page,&read,&request,&plan,|_,_|false),Err(Error::Forbidden)));
        }
        if op=="job_events"{
            let mut args=request.args.clone();
            args["after"]=json!("999");
            let bad=Request{id:"late".into(),op:op.into(),args};
            assert!(matches!(registry.dispatch(&mut jobs,page,&read,&bad,&plan,|_,_|false),Err(Error::BadCursor)));
        }
        assert_eq!(before,registry.export().unwrap());
        let Response::Success{result,..}=registry.dispatch(&mut jobs,page,&all,&request,&plan,|_,_|false).unwrap() else {panic!()};
        match op{
            "jobs"=>assert_eq!(result["job_ids"],json!([id])),
            "job_cancel"=>assert_eq!(result["cancelled"],true),
            "job_events"=>{
                let events=result["events"].as_array().unwrap();
                assert_eq!(events.len(),2);
                for (i,phase) in ["queued","cancelled"].iter().enumerate(){
                    let row:Value=serde_json::from_str(events[i].as_str().unwrap()).unwrap();
                    assert_eq!(row,json!({"sequence":(i+1).to_string(),"phase":phase,"revision":"1","reset":false}));
                }
                let resume=Request{id:"resume".into(),op:op.into(),args:json!({"workspace":"w","job_id":id,"after":"2"})};
                let Response::Success{result,..}=registry.dispatch(&mut jobs,page,&read,&resume,&plan,|_,_|false).unwrap()
                    else{panic!()};
                assert_eq!(result,json!({"sequence":"2","gap":false,"events":[]}));
            }
            "job_retry"=>{
                let new_id=result["job_id"].as_str().unwrap();
                assert_ne!(new_id,id);
                assert_eq!(jobs.state(new_id),Ok(("1",crate::jobs::Phase::Queued)));
                assert_eq!(jobs.state(&id),Ok(("1",crate::jobs::Phase::Cancelled)));
            }
            _=>unreachable!(),
        }
    }
    let tasks=registry.report().filter(|r|r.observed.contains(&page)).count();
    assert_eq!(tasks,4);
    assert!(!registry.complete());
    emit(&registry,4);
}

#[test]
fn workspace_and_settings_pages_dispatch_persistent_admin_handlers(){
    use crate::admin::{Admin,Configuration,Handles,resources::{Settings,Policy,Metrics}};
    use std::collections::BTreeMap;
    use triai_core::workspace::{Mount,Selection,Inputs,Tracker,Revision};
    struct Staged<T>(T);
    impl<T:Clone+Eq> Handles<T> for Staged<T>{
        fn resolve(&self,scope:&Scope<'_>,key:&str)->Result<T,Error>{
            if scope.workspace!="w"||key!="picked"{return Err(Error::Forbidden)}
            Ok(self.0.clone())
        }
        fn issue(&mut self,scope:&Scope<'_>,value:T)->Result<String,Error>{
            if scope.workspace!="w"||value!=self.0{return Err(Error::Forbidden)}
            Ok("picked".into())
        }
    }
    struct Host{
        admin:Admin,
        policy:Policy,
        config:Staged<Configuration>,
        settings:Staged<Settings>,
        tracker:Tracker,
        allocations:usize,
    }
    fn handler(host:&mut Host,scope:&Scope<'_>,req:&Request)->Result<Value,Error>{
        let plan=Plan::embedded().map_err(|_|Error::Internal)?;
        let input=req.local_input(scope,|_,_|false,&plan)?;
        let reply=if req.op=="build"{
            // Resolve the saved workspace and generate the target on the
            // coordinator. The request supplies only the expected revision.
            let (_,saved)=host.admin.configuration(scope)?;
            let config=saved.ok_or(Error::StaleParent)?;
            let (target,_)=host.tracker.rescan(config.inputs,|mount|{
                (mount.repository=="r"&&mount.selection==Selection::Branch("main".into())).then(||Revision{
                    commit:"a".repeat(40),tree:"b".repeat(40),parents:vec![],changes:BTreeMap::new(),
                })
            }).map_err(|_|Error::BadSource)?;
            host.admin.enqueue_build(scope,input,target,None,||{
                host.allocations+=1;
                Ok(format!("admitted-{}",host.allocations))
            })?
        }else if req.op.starts_with("workspace_"){
            let roots=host.config.0.repositories.clone();
            host.admin.workspace(scope,input,&mut host.config,&roots)?
        }else{
            host.admin.settings(scope,input,&mut host.settings,&host.policy,Metrics::default())?
        };
        Ok(serde_json::to_value(reply).map_err(|_|Error::BadFrame)?["data"].clone())
    }
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path().canonicalize().unwrap();
    let inputs=Inputs{
        workspace:"w".into(),root:Mount{repository:"r".into(),selection:Selection::Branch("main".into())},
        dependencies:BTreeMap::new(),configuration:vec![1],coverage:vec![1],producer:"compiler".into(),
    };
    let mut host=Host{
        admin:Admin::open(&root,"w").unwrap(),
        policy:Policy{directories:BTreeSet::from([root.clone()]),models:BTreeSet::new(),
            occupied_bytes:1,maximum_bytes:100,max_parallelism:2},
        config:Staged(Configuration{inputs,repositories:BTreeMap::from([("r".into(),root.clone())])}),
        settings:Staged(Settings{capacity_bytes:10,parallelism:1,directory:root.clone(),model:None}),
        tracker:Tracker::default(),allocations:0,
    };
    let mut registry=Registry::<Host>::catalog().unwrap();
    let plan=Plan::embedded().unwrap();
    let grant=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Manage])};
    let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
    for (op,fields,key,expected) in [
        ("workspace_save",json!({"revision":"0","configuration":"picked"}),"revision",json!("1")),
        ("workspace_get",json!({}),"configuration",json!("picked")),
        ("build",json!({"revision":"1"}),"job_id",json!("admitted-1")),
        ("workspace_remove",json!({"revision":"1"}),"removed",json!(true)),
        ("settings_save",json!({"revision":"0","settings":"picked"}),"effective_scope",json!("restart")),
        ("settings_get",json!({}),"settings",json!("picked")),
        ("diagnostics",json!({}),"report",Value::Null),
    ]{
        let workspace=op.starts_with("workspace_")||op=="build";
        let page=Caller::Desktop(if workspace{"repositories"}else{"settings"});
        registry.register(op,handler,if op=="build"{"Admin::enqueue_build"}else if workspace{"Admin::workspace"}else{"Admin::settings"}).unwrap();
        let mut request=Request{id:op.into(),op:op.into(),args:fields};
        request.args["workspace"]=json!("w");
        let before=registry.export().unwrap();
        for (caller,rights) in [(Caller::Agent,&grant),(page,&read)]{
            assert!(matches!(registry.dispatch(&mut host,caller,rights,&request,&plan,|_,_|false),Err(Error::Forbidden)));
        }
        if op=="build"{
            let stale=Request{id:"old".into(),op:op.into(),args:json!({"workspace":"w","revision":"0"})};
            assert!(matches!(registry.dispatch(&mut host,page,&grant,&stale,&plan,|_,_|false),Err(Error::StaleParent)));
            assert_eq!(host.allocations,0);
        }
        assert_eq!(before,registry.export().unwrap());
        let Response::Success{result,..}=registry.dispatch(&mut host,page,&grant,&request,&plan,|_,_|false).unwrap()
            else{panic!()};
        if op=="diagnostics"{
            let report:Value=serde_json::from_str(result[key].as_str().unwrap()).unwrap();
            assert_eq!(report["capacity_bytes"],"10");
            assert!(report.get("directory").is_none());
        }else{assert_eq!(result[key],expected)}
        host.admin=Admin::open(&root,"w").unwrap();
        if op=="build"{
            request.id="resubmit".into();
            let Response::Success{result:again,..}=registry.dispatch(&mut host,page,&grant,&request,&plan,|_,_|false).unwrap()
                else{panic!()};
            assert_eq!(again,result);
            assert_eq!(host.allocations,1);
            let id=result["job_id"].as_str().unwrap();
            assert_eq!(host.admin.cancel_build(&read,id),Err(Error::Forbidden));
            assert_eq!(host.admin.cancel_build(&grant,id),Ok(true));
            assert_eq!(host.admin.cancel_build(&grant,id),Ok(false));
        }
    }
    assert_eq!(host.admin.configuration(&grant).unwrap(),("2".into(),None));
    assert_eq!(registry.report().filter(|r|!r.observed.is_empty()).count(),7);
    emit(&registry,7);
}
