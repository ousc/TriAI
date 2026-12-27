//! Two independent Git repositories, two mounts of the library, one advancing
//! branch. Query and replay use only archived publication bytes.
use std::{collections::BTreeSet,time::{Duration,Instant}};
#[path="support/git_slots.rs"]
mod git_slots;
use git_slots::{Repo,scan};
use triai_analysis::{
    git::repository::Registry,
    workspace::{capture::Capture,target::{Coordinator,Error},watch::{Trigger,Watch}}
};
use triai_core::{
    honey::{explain,Honey},
    package::{History,Nat,ObjectId,Package,identity_key},
    workspace::{Snapshot,Target,snapshot::Publication}
};


fn identity(kind:&str,key:&str)->(String,String){
    (kind.into(),identity_key(&["w",key]))
}

struct Saved {
    publication:Publication,
    package:Vec<u8>,
    queries:Vec<(Vec<Nat>,Vec<u8>,bool)>,
}

fn save(capture:&Capture,registry:&Registry,coordinator:&mut Coordinator,
        history:&mut History,release:&str)->Saved{
    let snapshot=capture.snapshot();
    let inputs=snapshot.inputs();
    let build=coordinator.dispatch(inputs.clone(),|m|registry.resolve(m).ok()).unwrap();
    assert_eq!(snapshot.fingerprint(),build.target().fingerprint);
    let publication=Publication{release:release.into(),review_manifest:"empty/1".into(),runs:BTreeSet::new(),
        target:Target{generation:build.target().generation,fingerprint:build.target().fingerprint.clone()}};
    let manifest=snapshot.archive(&publication).unwrap();
    let mut keys=vec![identity("workspace","w"),identity("package","library"),identity("repository","lib")];
    for slot in ["compat","live"] {
        let rev=snapshot.dependency(slot).unwrap();
        keys.extend([identity("module",slot),identity("request",slot),identity("selector",slot),
            identity("revision",&rev.commit),identity("tree",&rev.tree)]);
    }
    let mut dictionary=history.allocate(keys).unwrap();
    dictionary.sort();
    let lookup=|kind:&str,key:&str|{
        let (k,s)=identity(kind,key);
        dictionary.iter().find(|entry|entry.1==k && entry.2==s).unwrap().0.clone()
    };
    let workspace=lookup("workspace","w");
    let package=lookup("package","library");
    let repo=lookup("repository","lib");
    let mut rows=vec![("packageRepo".to_string(),vec![package.clone(),repo.clone()])];
    let mut cases=Vec::new();
    for (slot,other) in [("compat","live"),("live","compat")]{
        let rev=snapshot.dependency(slot).unwrap();
        let revision=lookup("revision",&rev.commit);
        let request=lookup("request",slot);
        let module=lookup("module",slot);
        rows.extend([
            ("rootModule".into(),vec![workspace.clone(),module.clone()]),
            ("requires".into(),vec![module.clone(),request.clone(),package.clone()]),
            ("picked".into(),vec![workspace.clone(),request,revision.clone()]),
            ("refAt".into(),vec![workspace.clone(),lookup("selector",slot),repo.clone(),revision.clone()]),
            ("treeOf".into(),vec![revision.clone(),lookup("tree",&rev.tree)]),
        ]);
        let wrong=lookup("revision",&snapshot.dependency(other).unwrap().commit);
        for (candidate,want) in [(revision,true),(wrong,false)]{
            cases.push((vec![workspace.clone(),module.clone(),package.clone(),candidate],want));
        }
    }
    rows.sort();rows.dedup();
    let object=ObjectId::Name(format!("manifest-{release}"));
    let sources=rows.iter().map(|r|(r.clone(),object.clone(),0.into(),Nat::from(manifest.len() as u64),
        "workspace/1".into())).collect();
    let ids=(0..=4).map(Nat::from).chain(dictionary.iter().map(|entry|entry.0.clone())).collect();
    let p=Package{schema:"triai/1".into(),release:release.into(),parent:history.head().map(str::to_owned),
        dictionary,ids,rows,sources,approvals:vec![],objects:vec![(object,manifest)]};
    let raw=serde_json::to_vec(&p).unwrap();
    coordinator.deliver(build,inputs.clone(),|m|registry.resolve(m).ok(),|target|{
        assert_eq!(target.fingerprint,publication.target.fingerprint);
        history.accept(&raw)
    }).unwrap().unwrap();
    let queries=cases.into_iter().map(|(args,want)|{
        let out=explain(&p,"R02",&args,2_000_000).unwrap();
        assert_eq!(out.projection().member,want);
        (args,out.encode().unwrap(),want)
    }).collect();
    Saved{publication,package:raw,queries}
}

#[test]
fn only_live_slot_advances_and_both_releases_replay_offline(){
    let (before,after,stable,first,second)={
        let app=Repo::new("app");
        let lib=Repo::new("lib");
        app.commit("app");
        let stable=lib.commit("legacy");
        let first=lib.commit("new");
        let mut registry=Registry::default();
        registry.grant("app",&app.0).unwrap();
        registry.grant("lib",&lib.0).unwrap();
        let now=Instant::now();
        let mut watch=Watch::poll_only(Duration::from_secs(5));
        let mut coordinator=Coordinator::recover("w".into(),0);
        let mut history=History::default();
        let old=watch.poll(now,|reason|{
            assert_eq!(reason,Trigger::Startup);
            Ok::<_,()>(scan(&registry,&stable))
        }).unwrap().unwrap();
        let before=save(&old,&registry,&mut coordinator,&mut history,"old");
        let slow=coordinator.dispatch(old.snapshot().inputs().clone(),|m|registry.resolve(m).ok()).unwrap();
        let second=lib.commit("current");
        // No change event is sent.
        let new=watch.poll(now+Duration::from_secs(6),|reason|{
            assert_eq!(reason,Trigger::Periodic);
            Ok::<_,()>(scan(&registry,&stable))
        }).unwrap().unwrap();
        assert_eq!(old.snapshot().root(),new.snapshot().root());
        assert_eq!(old.source(Some("live"),b"api"),Some(b"new".as_slice()));
        assert_eq!(new.source(Some("live"),b"api"),Some(b"current".as_slice()));
        assert_eq!(new.source(Some("compat"),b"api"),Some(b"legacy".as_slice()));
        assert_eq!(new.source(Some("invalid"),b"api"),None);
        let after=save(&new,&registry,&mut coordinator,&mut history,"new");
        assert_eq!(coordinator.deliver(slow,new.snapshot().inputs().clone(),|m|registry.resolve(m).ok(),
            |_|panic!("late build accepted")),Err::<(),_>(Error::Stale));
        assert_eq!(history.head(),Some("new"));
        (before,after,stable,first,second)
    }; // Both repositories, the coordinator and all in-memory captures are gone.
    let mut offline=History::default();
    for (saved,expected) in [(before,first),(after,second)]{
        let p=offline.accept(&saved.package).unwrap();
        let restored=Snapshot::restore(&p.objects[0].1,&saved.publication).unwrap();
        assert_eq!(restored.dependency("compat").unwrap().commit,stable);
        assert_eq!(restored.dependency("live").unwrap().commit,expected);
        for (args,bytes,want) in saved.queries {
            let honey=Honey::decode(&bytes).unwrap();
            assert_eq!(honey.verify_against(&p,"R02",&args,2_000_000),Ok(want));
            assert!(honey.projection().sources.iter().all(|s|s.1==p.objects[0].0));
        }
    }
}
