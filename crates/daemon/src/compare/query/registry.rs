use super::{BoundQuery, Error, Nat, change_archive, differences};
use crate::{
    compare::{Comparison, map_error},
    coverage::{Caller, Registry},
    protocol::{Permission, Request, Response, Scope, local::{LocalInput,LocalOutput}},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use triai_core::{
    plan::Plan,
    session::{Grant, Revision, Sessions, Target},
};

struct Host<'a> {
    sessions: Sessions,
    grants: [Grant; 2],
    snapshots: &'a BTreeMap<&'static str, Nat>,
    plan: &'a Plan,
    query: BoundQuery<'a>,
    pages: Option<Comparison>,
}

fn handle(host: &mut Host<'_>, scope: &Scope<'_>, req: &Request) -> Result<Value, Error> {
    let input = req.local_input(scope, |w, id| w == "w" && host.snapshots.contains_key(id), host.plan)?;
    let grants = host.grants.each_ref();
    if let LocalInput::Compare { cursor: None, .. } = &input {
        let expires = Instant::now() + Duration::from_secs(60);
        host.pages = Some(Comparison::pin(&host.sessions, grants, scope, &input, expires, |a,b| {
            let old = host.snapshots.get(a.id.as_str()).ok_or(Error::NoRelease)?;
            let new = host.snapshots.get(b.id.as_str()).ok_or(Error::NoRelease)?;
            differences(&host.query, &0.into(), [old,new], || {
                for g in grants {
                    host.sessions.authorize(g).map_err(map_error)?;
                }
                Ok(())
            })
        })?);
    }
    let result = host.pages.as_mut().ok_or(Error::BadCursor)?.page(grants,scope,input,1)?;
    Ok(serde_json::to_value(result).map_err(|_|Error::BadFrame)?["data"].clone())
}

fn send<'a>(registry:&mut Registry<Host<'a>>, host:&mut Host<'a>, caller:Caller, scope:&Scope<'_>, req:&Request) -> Result<Response, Error> {
    let snapshots=host.snapshots;
    let plan=host.plan;
    registry.dispatch(host, caller, scope, req, plan, |w,id|w=="w"&&snapshots.contains_key(id))
}

#[test]
fn registry_compare_projects_real_changes_and_rechecks_both_grants() {
    let plan = Plan::embedded().unwrap();
    let package = change_archive();
    let snapshots = BTreeMap::from([("left", Nat::from(0)), ("right", Nat::from(1))]);
    let mut sessions = Sessions::default();
    for (id, generation, parent) in [("left",1,None),("right",2,Some("left"))] {
        let target = Target { generation, fingerprint: id.into() };
        sessions.observe(target.clone()).unwrap();
        sessions.publish(parent,Revision { id:id.into(), target, rules:"triai/1".into() }).unwrap();
    }
    let mut host = Host {
        grants: ["left","right"].map(|id| sessions.connect(id.into())),
        sessions, snapshots:&snapshots, plan:&plan,
        query:BoundQuery::new("demo",Some(&package),&plan,4_000_000).unwrap(),
        pages:None,
    };
    let page=Caller::Desktop("compare");
    let read=Scope{workspace:"w", permissions:&BTreeSet::from([Permission::Read])};
    let denied=Scope{workspace:"w", permissions:&BTreeSet::new()};
    let mut registry=Registry::<Host<'_>>::catalog().unwrap();
    registry.register("compare",handle,"Comparison::pin / differences / Comparison::page").unwrap();
    let mut request=Request{id:"compare-1".into(),op:"compare".into(),
        args:json!({"workspace":"w","release":"left","other_release":"right"})};
    for (caller,scope) in [(Caller::Agent,&read),(Caller::Desktop("overview"),&read),(page,&denied)] {
        assert!(matches!(send(&mut registry,&mut host,caller,scope,&request),Err(Error::Forbidden)));
    }
    request.args["other_release"]=json!("unpublished");
    assert!(matches!(send(&mut registry,&mut host,page,&read,&request),Err(Error::NoRelease)));
    assert!(host.pages.is_none());
    assert!(registry.report().all(|r|r.observed.is_empty()));
    request.args["other_release"]=json!("right");
    for (n,expected) in ["1","2"].into_iter().enumerate() {
        request.id=format!("compare-{}",n+1);
        let response=send(&mut registry,&mut host,page,&read,&request).unwrap();
        let LocalOutput::Compare{differences,next_cursor,..}=
            request.local_reply(response).unwrap() else {panic!()};
        assert_eq!(differences.len(),1);
        let row:Value=serde_json::from_str(&differences[0]).unwrap();
        assert_eq!(row,json!({"relation":"R50","arguments_after_change":["0",expected]}));
        request.args["cursor"]=json!(next_cursor.unwrap());
    }
    request.id="compare-3".into();
    host.sessions.revoke(&host.grants[1]);
    assert!(matches!(send(&mut registry,&mut host,page,&read,&request),Err(Error::Forbidden)));
    let consumers=registry.consumers();
    let observed:Vec<_>=consumers[&page].iter().filter(|e|e.observed).map(|e|e.op).collect();
    assert_eq!(observed,["compare"]);
    println!("{}", registry.export().unwrap());
}
