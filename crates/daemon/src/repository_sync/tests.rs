use super::*;
use serde_json::{Value,json};
use triai_analysis::workspace::sync::Scheduler;
use triai_core::workspace::Inputs;

// Isolated test host. Only this target links the analysis adapter.
struct Host(Scheduler);
impl Host{
    fn new()->Self{Self(Scheduler::new("r".into(),300,1).unwrap())}
}
impl Backend for Host{
    fn status(&self)->Result<Status,Error>{
        let s=self.0.state();
        let branches=s.branches.iter().filter(|(_,b)|b.tracked).map(|(id,b)|Branch{
            tracking:id.clone(),
            selection:match &b.inputs.root.selection{
                CoreSelection::Branch(n)=>Selection::Branch(n.clone()),
                CoreSelection::Commit(n)=>Selection::Commit(n.clone()),
            },
            profile:"local".into(),dependencies:"lock".into(),generation:s.generation.to_string(),
            remote_commit:b.observed.clone(),published_commit:b.published.as_ref().map(|p|p.commit.clone()),
            release:b.published.as_ref().map(|p|p.release.clone()),missing:b.disconnected,
            last_success:b.last_success.map(|t|t.to_string()),failure:b.failure.map(|_|Failure::Internal),
        }).collect();
        Ok(Status{workspace:"w".into(),repository:s.repository.clone(),revision:s.revision.to_string(),
            enabled:s.enabled,paused:s.paused,interval_seconds:s.interval_secs,running:s.running,manual_pending:s.manual_pending,
            default_tracking:s.default.clone(),last_success:None,next_sync:(s.enabled&&!s.paused).then(||s.next_sync.to_string()),
            failure:None,branches})
    }
    fn change(&mut self,expected:u64,action:Action)->Result<Status,Error>{
        if self.0.state().revision!=expected{return Err(Error::StaleParent)}
        let inputs=|b:&Binding|->Result<Inputs,Error>{
            Ok(Inputs{workspace:"w".into(),root:b.selection.mount("r")?,dependencies:Default::default(),
                configuration:b"private recipe".to_vec(),producer:"private producer".into(),coverage:vec![1]})
        };
        let now=20;
        match action{
            Action::Status=>return Err(Error::BadQuery),
            Action::Configure{enabled,paused,interval_seconds}=>self.0.configure(enabled,paused,interval_seconds,now),
            Action::Sync=>self.0.manual(now),
            Action::Cancel=>self.0.cancel(now),
            Action::Track(b)=>self.0.track(b.tracking.clone(),inputs(&b)?,now),
            Action::Rebind(b)=>self.0.rebind(&b.tracking,inputs(&b)?,now),
            Action::Untrack{tracking}=>self.0.untrack(&tracking,now),
            Action::SetDefault{tracking}=>self.0.set_default(&tracking),
        }.map_err(|_|Error::BadQuery)?;
        self.status()
    }
}

const PAGE:Caller=Caller::Desktop("repositories");
fn call(host:&mut Host,caller:Caller,permission:Permission,mut args:Value)->Result<Status,Error>{
    let access=Access{repository:"r",profiles:&BTreeSet::from(["local".to_string()]),
        dependencies:&BTreeSet::from(["lock".to_string()])};
    let scope=Scope{workspace:"w",permissions:&BTreeSet::from([permission])};
    args.as_object_mut().unwrap().entry("workspace").or_insert(json!("w"));
    args.as_object_mut().unwrap().entry("repository").or_insert(json!("r"));
    let req=Request{id:"1".into(),op:OP.into(),args};
    let response=access.dispatch(host,caller,&scope,&req)?;
    let Response::Success{id,result}=response else{panic!()};
    assert_eq!(id,"1");
    assert!(!result.to_string().contains("private"));
    Ok(serde_json::from_value(result).unwrap())
}
fn manage(host:&mut Host,mut args:Value)->Status{
    if args["action"]!="status"{args["revision"]=json!(host.0.state().revision.to_string());}
    call(host,PAGE,Permission::Manage,args).unwrap()
}

#[test]
fn registered_repository_tracks_branches_and_pins_independently(){
    let mut host=Host::new();
    assert_eq!(manage(&mut host,json!({"action":"status"})).revision,"1");
    let state=manage(&mut host,json!({"action":"configure","interval_seconds":120,"enabled":true,"paused":false}));
    assert_eq!(state.interval_seconds,120);
    let mut track=json!({"action":"track","tracking":"稳定","selection":{"branch":"main"},"profile":"local","dependencies":"lock"});
    let first=manage(&mut host,track.clone());
    assert_eq!(first.default_tracking.as_deref(),Some("稳定"));
    let fixed=json!({"action":"track","tracking":"pinned","selection":{"commit":"a".repeat(40)},"profile":"local","dependencies":"lock"});
    assert_eq!(manage(&mut host,fixed).branches.len(),2);
    manage(&mut host,json!({"action":"set_default","tracking":"pinned"}));
    track["action"]=json!("rebind");
    track["selection"]=json!({"branch":"topic/one"});
    let changed=manage(&mut host,track);
    assert_eq!(changed.default_tracking.as_deref(),Some("pinned"));
    assert_eq!(changed.branches.iter().find(|b|b.tracking=="稳定").unwrap().selection,Selection::Branch("topic/one".into()));
    assert!(manage(&mut host,json!({"action":"sync"})).manual_pending);
    let _job=host.0.begin(20).unwrap().unwrap();
    assert!(manage(&mut host,json!({"action":"status"})).running);
    assert!(!manage(&mut host,json!({"action":"cancel"})).running);
    let after=manage(&mut host,json!({"action":"untrack","tracking":"pinned"}));
    assert_eq!(after.branches.len(),1);
    assert!(after.default_tracking.is_none());
    let mut restored=Host(Scheduler::restore(&host.0.save().unwrap()).unwrap());
    assert_eq!(manage(&mut restored,json!({"action":"status"})),after);
}

#[test]
fn rejects_foreign_unauthorized_stale_and_malformed_before_mutation(){
    let mut host=Host::new();
    let before=host.0.save().unwrap();
    for (caller,permission) in [(Caller::Agent,Permission::Manage),(Caller::Desktop("settings"),Permission::Manage),
        (PAGE,Permission::Read),(PAGE,Permission::Replay),(PAGE,Permission::Propose)]{
        assert_eq!(call(&mut host,caller,permission,json!({"action":"status"})),Err(Error::Forbidden));
    }
    for (args,error) in [
        (json!({"action":"status","workspace":"other"}),Error::Forbidden),
        (json!({"action":"status","repository":"other"}),Error::Forbidden),
        (json!({"action":"status","revision":"1"}),Error::BadQuery),
        (json!({"action":"sync","revision":"1","force":true}),Error::BadQuery),
        (json!({"action":"cancel","revision":"01"}),Error::BadQuery),
        (json!({"action":"sync","revision":"0"}),Error::StaleParent),
        (json!({"action":"sync","revision":1}),Error::BadQuery),
        (json!({"action":"configure","revision":"1","interval_seconds":0,"paused":false,"enabled":true}),Error::BadQuery),
        (json!({"action":"configure","revision":"1","interval_seconds":31536001,"paused":false,"enabled":true}),Error::BadQuery),
        (json!({"action":"untrack","revision":"1","tracking":"unknown"}),Error::BadQuery),
        (json!({"action":"set_default","revision":"1","tracking":"unknown"}),Error::BadQuery),
    ]{assert_eq!(call(&mut host,PAGE,Permission::Manage,args),Err(error))}
    let track=json!({"action":"track","revision":"1","tracking":"a","profile":"local","dependencies":"lock","selection":{"branch":"main"}});
    for (key,value,error) in [
        ("selection",json!({"branch":"refs/heads/main"}),Error::BadQuery),
        ("selection",json!({"branch":"HEAD"}),Error::BadQuery),
        ("selection",json!({"branch":"main","commit":"a".repeat(40)}),Error::BadQuery),
        ("selection",json!({"commit":"deadbeef"}),Error::BadQuery),
        ("selection",json!({"commit":"A".repeat(64)}),Error::BadQuery),
        ("tracking",json!("../escape"),Error::BadQuery),
        ("profile",json!("other"),Error::Forbidden),
        ("dependencies",json!("other"),Error::Forbidden),
        ("path",json!("/tmp"),Error::BadQuery),
        ("credentials",json!("not-allowed"),Error::BadQuery),
    ]{
        let mut bad=track.clone();
        bad[key]=value;
        assert_eq!(call(&mut host,PAGE,Permission::Manage,bad),Err(error));
    }
    assert_eq!(host.0.save().unwrap(),before);
    let mut wrong=host.status().unwrap();
    wrong.default_tracking=Some("ghost".into());
    assert_eq!(wrong.check("w","r"),Err(Error::BadFrame));
}
