//! Opt-in only. The ordinary test suite never executes a host-supplied binary.
use super::*;
use crate::git::repository::{Registry, tests::Fixture};
use std::{collections::BTreeMap,env,fs};
use triai_core::workspace::{Inputs,Mount,Selection};

#[test]
#[ignore="requires a trusted, precompiled dual grammar bundle"]
fn pinned_native_grammar(){
    let directory=PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").expect("trusted native bundle"));
    let pin=env::var("TRIAI_GRAMMAR_SHA256").expect("manifest SHA-256 from build receipt");
    let tool=Tool::bundle(&directory,&pin).unwrap();
    let fixture=Fixture::new();
    let samples=[
        ("before.cj",include_bytes!("../../../../fixtures/languages/cangjie/before.cj").as_slice(),[45..51,94..101,133..139,133..143]),
        ("after.cj",include_bytes!("../../../../fixtures/languages/cangjie/after.cj").as_slice(),[45..53,96..103,135..143,135..147]),
        ("before.ets",include_bytes!("../../../../fixtures/languages/arkts/before.ets").as_slice(),[41..47,102..109,141..147,141..151]),
        ("after.ets",include_bytes!("../../../../fixtures/languages/arkts/after.ets").as_slice(),[41..49,104..111,143..151,143..155]),
    ];
    for (name,bytes,_) in &samples{
        fs::write(fixture.0.join(name),bytes).unwrap();
        fixture.git(&["add",name]);
    }
    fixture.git(&["commit","-q","-m","grammar corpus"]);
    let mut registry=Registry::default();
    registry.grant("app",&fixture.0).unwrap();
    let snapshot=Inputs{
        workspace:"w".into(),root:Mount{repository:"app".into(),selection:Selection::Branch("main".into())},
        dependencies:BTreeMap::new(),configuration:b"test".to_vec(),coverage:b"src".to_vec(),producer:"test".into(),
    }.resolve(|m|registry.resolve(m).ok()).unwrap();
    let workspace=Capture::from_snapshot(&registry,snapshot).unwrap();
    let mut ids=BTreeMap::new();
    for (i,(name,bytes,ranges)) in samples.into_iter().enumerate(){
        let file=Source{slot:None,path:name.as_bytes().to_vec()};
        let id=Nat::from(i as u64+1);
        let mut intern=|key|{
            let next=Nat::from(256+ids.len() as u64);
            ids.entry(key).or_insert(next).clone()
        };
        assert_eq!(tool.analyze(&workspace,&file,"host",id.clone(),&mut intern,||false),Err(Error::Unauthorized));
        let result=tool.analyze(&workspace,&file,"host",id.clone(),&mut intern,||true).unwrap();
        assert!(result.report().diagnostics.is_empty());
        assert_eq!(result.origin().version,tool.sha256);
        let spans=result.report().facts.iter().filter(|((name,_),_)|name=="rangeAt").map(|((_,args),span)|{
            assert_eq!(args[1],id);
            assert_eq!(args[2],Nat::from(span.start as u64));
            assert_eq!(args[3],Nat::from(span.end as u64));
            span.clone()
        }).collect::<Vec<_>>();
        assert_eq!(spans,ranges);
        assert_eq!(bytes[spans[0].clone()],bytes[spans[2].clone()]);
        assert!(!result.report().facts.iter().any(|((name,_),_)|name=="completeScope"));
    }
    assert_eq!(ids.len(),16);
}
