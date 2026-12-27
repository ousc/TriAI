//! Archived bridge fixtures, not a live SDK invocation. All attached declarations,
//! lookup coverage and independent decisions have separate explicit inputs.
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};
use triai_analysis::{
    annotations,arkts,cangjie,compiler::{Archive,Export,Invocation,Symbol},
    contract::Language,evolution,projection,runtime,
};
use triai_core::{interpreter::Evaluator,package::{Nat,Row},plan::Plan};

fn report(language:Language,source:&str,names:&[Range<usize>])->Archive{
    let call=Invocation{
        producer:"recorded-bridge".into(),version:"1".into(),target:"debug".into(),
        workspace_fingerprint:"locked".into(),source_key:match language{
            Language::Cangjie=>"example.cj",Language::ArkTs=>"example.ets",
        }.into(),
        source_digest:Sha256::digest(source.as_bytes()).into(),module_roots:vec![],
        options:vec![],sdk:Some("fixture".into()),declarations:BTreeMap::new(),
    };
    let export=Export{
        invocation:call.fingerprint(),success:true,modules:vec![],expansions:vec![],issues:vec![],
        symbols:names.iter().map(|span|Symbol{name:source[span.clone()].into(),
            span:span.clone(),resolved_type:None}).collect(),
    };
    let raw=serde_json::to_vec(&export).unwrap();
    match language{
        Language::Cangjie=>cangjie::compiler::import(&call,source,&raw),
        Language::ArkTs=>arkts::compiler::import(&call,source,&raw),
    }.unwrap()
}

fn sidecar(a:&Archive,events:&[Value])->Vec<u8>{
    serde_json::to_vec(&json!({"invocation":a.invocation.fingerprint(),
        "report":<[u8;32]>::from(Sha256::digest(&a.raw)),"events":events})).unwrap()
}

fn span(text:&str,needle:&str)->Range<usize>{
    let start=text.find(needle).unwrap();
    start..start+needle.len()
}
fn row(name:&str,values:&[u64])->Row{
    (name.to_string(),values.iter().copied().map(Nat::from).collect())
}

fn check(rows:&[Row],cases:&[(&str,&[u64],bool)]){
    let plan=Plan::embedded().unwrap();
    let ids:Vec<_>=(0..=16).map(Nat::from).chain(rows.iter().flat_map(|r|r.1.iter().cloned()))
        .collect::<BTreeSet<_>>().into_iter().collect();
    let ev=Evaluator::new(&plan,&ids,rows,100_000_000).unwrap();
    for (rule,args,expected) in cases{
        assert_eq!(ev.member(rule,&row(rule,args).1),Ok(*expected),"{rule} {args:?}");
    }
}

fn declaration(raw:Value)->runtime::Report{
    let bytes=serde_json::to_vec(&raw).unwrap();
    let header=json!({"producer":"protocol","version":"1","kind":"declaration",
        "build":9,"deployment":1,"lo":0,"hi":bytes.len()});
    runtime::Report::decode(&serde_json::to_vec(&header).unwrap(),bytes.into()).unwrap()
}

#[test]
fn explicit_attachment_and_protocol_config_survive_repeated_names(){
    for language in [Language::Cangjie,Language::ArkTs]{
        let method=if language==Language::Cangjie{"func send() {}"}else{"send() {}"};
        let source=format!("class A {{\r\n// @Wire 普通注释\r\n{method}\r\n}}\nclass B {{\n@Wire\n{method}\n}}");
        let first=span(&source,"send");
        let start=source.rfind("send").unwrap();
        let second=start..start+4;
        let old=report(language,&source,&[first.clone(),second.clone()]);
        let comment=span(&source,"// @Wire 普通注释");
        let attr=source.rfind("@Wire").unwrap();
        let events=[
            json!({"span":comment,"event":{"comment":{"fragment":6,"declaration":first}}}),
            json!({"span":attr..attr+5,"event":{"attribute":{"fragment":7,"declaration":second,"attribute":8}}}),
        ];
        let bytes=sidecar(&old,&events);
        let resolve=|s:&Range<usize>|if s==&first{Some(2.into())}else if s==&second{Some(3.into())}else{None};
        let anchors=annotations::from_export(&old,&source,&bytes,&5.into(),resolve).unwrap();
        assert!(anchors.language.covered.is_empty());
        assert_eq!(anchors.language.diagnostics,old.gaps);
        let mut rows=Vec::new();
        for (fact,range) in anchors.language.facts.iter().chain(&anchors.documents.facts){
            let text=&source[range.clone()];
            if fact.0=="annotation" || fact.1[0]==7.into(){assert_eq!(text,"@Wire");}
            else{assert_eq!(text,"// @Wire 普通注释");}
            rows.push(fact.clone());
        }
        check(&rows,&[("R36",&[6,2],true),("R36",&[7,3],true),
            ("R36",&[7,2],false),("R36",&[6,3],false),("R29",&[3,4,0],false)]);
        let bind=|endpoint:u64|{
            let op=json!({"channel":1,"code":2,"interface":3,"version":1});
            runtime::ipc::project(&declaration(json!({
                "binding":{"instance":1,"endpoint":endpoint,"attribute":8,"operation":4,"direction":"send"},
                "channel_spec":op,"endpoint_spec":op
            }))).unwrap()
        };
        assert_eq!(anchors.protocol(&9.into(),&bind(2)),Err(annotations::Error::MissingAttribute));
        assert_eq!(anchors.protocol(&10.into(),&bind(3)),Err(annotations::Error::WrongBuild));
        rows.extend_from_slice(anchors.protocol(&9.into(),&bind(3)).unwrap());
        let config=|slots:Value|declaration(json!({"records":[{"protocol":10,"group":11,"slots":slots}],
            "sends":[],"mappings":[],"reads":[]}));
        let blank=annotations::fields(&9.into(),&config(json!([]))).unwrap();
        assert_eq!(blank,[row("recordBody",&[10,11])]);
        assert!(annotations::fields(&9.into(),&config(json!([[2,12],[2,13]]))).is_err());
        rows.extend(annotations::fields(&9.into(),&config(json!([[14,12],[2,13]]))).unwrap());
        check(&rows,&[("R29",&[3,4,0],true),("R29",&[2,4,0],false),("R29",&[3,4,1],false),
            ("R30",&[10,12,14],true),("R30",&[10,13,2],true),("R30",&[10,12,0],false)]);
        let partial=annotations::from_export(&old,&source,&bytes,&5.into(),|s|(s==&first).then(||2.into())).unwrap();
        assert!(partial.language.facts.is_empty());
        assert!(partial.language.diagnostics.iter().any(|d|d.span==(attr..attr+5)));
        assert!(partial.documents.facts.iter().all(|r|r.0.1[0]==6.into()));
        let forged=json!({"span":comment,"event":{"attribute":{"fragment":6,"declaration":first,"attribute":8}}});
        assert!(matches!(annotations::from_export(&old,&source,&sidecar(&old,&[forged]),&5.into(),resolve),
            Err(projection::Error::Inconsistent)));
        assert!(matches!(annotations::from_export(&old,&source.replace("普通","其他"),&bytes,&5.into(),resolve),
            Err(projection::Error::Stale)));
    }
}

#[test]
fn split_and_renamed_declarations_do_not_certify_lost_use_sites(){
    for language in [Language::Cangjie,Language::ArkTs]{
        let prefix=if language==Language::Cangjie{"func "}else{""};
        let old=format!("class Box {{\n{prefix}run() {{ go() }}\n{prefix}caller() {{ run() }}\n}}");
        let new=format!("class Box {{\n{prefix}left() {{ go() }}\n{prefix}right() {{ go() }}\n{prefix}run() {{ stop() }}\n{prefix}third() {{ go() }}\n{prefix}caller() {{ left() }}\n}}");
        let mut keys=BTreeMap::new();
        let mut intern=|content|{
            let next=Nat::from(20+keys.len() as u64);
            keys.entry(content).or_insert(next).clone()
        };
        let mut extract=|source:&str,snapshot:u64,decls:&[(&str,u64,bool)],used:&str,r:u64|{
            let mut names=Vec::new();
            let mut events=Vec::new();
            for &(word,id,include_body) in decls{
                let name=span(source,word);
                let start=name.start-prefix.len();
                let body=start+source[start..].find('{').unwrap();
                let end=body+source[body..].find('}').unwrap()+1;
                events.push(json!({"span":start..end,"event":{"declaration":{"id":id,"decl_kind":1,
                    "name":name,"signature":start..body,"body":include_body.then_some(body..end),
                    "scope":[span(source,"Box")]}}}));
                names.push(name);
            }
            let offset=source.rfind(used).unwrap();
            let use_span=offset..offset+used.len();
            names.push(use_span.clone());
            events.push(json!({"span":use_span,"event":{"use":{"id":r}}}));
            let archive=report(language,source,&names);
            let data=sidecar(&archive,&events);
            let projected=evolution::from_export(&archive,source,&data,&snapshot.into(),&mut intern).unwrap();
            assert_eq!(projected.diagnostics,archive.gaps);
            assert!(projected.covered.is_empty());
            assert!(projected.facts.iter().all(|(fact,_)|matches!(fact.0.as_str(),"declKind"|"feature"|"occurrenceKey")));
            assert!(projected.facts.contains(&(row("occurrenceKey",&[snapshot,r]),use_span.clone())));
            events.last_mut().unwrap()["event"]=json!({"completeOccurrenceMap":{"id":r}});
            assert!(matches!(evolution::from_export(&archive,source,&sidecar(&archive,&events),
                &snapshot.into(),&mut intern),Err(projection::Error::InvalidBytes)));
            (projected,use_span)
        };
        let (before,used)=extract(&old,0,&[("run",2,true)],"run",3);
        let (after,_)=extract(&new,1,&[("left",4,true),("right",5,true),
            ("run",6,true),("third",7,false)],"left",8);
        let expected:BTreeSet<(Nat,Nat)>=[(2.into(),4.into()),(2.into(),5.into()),(2.into(),6.into())].into();
        assert_eq!(evolution::candidates(&before,&after),expected);
        assert!(!after.facts.iter().any(|((n,args),_)|n=="feature" && args[..2]==[7.into(),1.into()]));
        let mut rows:Vec<_>=before.facts.iter().chain(&after.facts).map(|r|r.0.clone()).collect();
        rows.extend([row("baseline",&[9,0]),row("proposed",&[9,1]),
            row("manifestAt",&[0,0]),row("manifestAt",&[1,1]),row("weights",&[9,1,1,1,2])]);
        check(&rows,&[("R50",&[9,2,4],true),("R50",&[9,2,5],true),
            ("R50",&[9,2,6],true),("R50",&[9,2,7],false),
            ("R49",&[9,2,4,1],false),("R70",&[9,3],false)]);

        // Independent scope fixture for the old target. Without completeScope
        // even an exact lexical match does not establish the previous binding.
        let range=|id:u64,s:Range<usize>|row("rangeAt",&[id,0,s.start as u64,s.end as u64]);
        rows.extend([row("validTarget",&[0]),row("targetUnit",&[0,0]),row("memberOf",&[0,0]),
            row("buildPath",&[0,0,0]),row("fileIn",&[0,0,0,0]),row("byteSize",&[0,old.len() as u64]),
            row("scopeFile",&[0,0]),row("lexical",&[2,0,0]),row("lexical",&[3,0,1]),
            row("spelling",&[2,0,0]),row("spelling",&[3,0,0]),
            range(2,span(&old,"run")),range(3,used)]);
        check(&rows,&[("R11",&[0,2,3],false)]);
        rows.push(row("completeScope",&[0,3]));
        check(&rows,&[("R11",&[0,2,3],true),("R70",&[9,3],false)]);
        rows.push(row("completeOccurrenceMap",&[9]));
        check(&rows,&[("R70",&[9,3],true)]);
        rows.extend([row("asOf",&[1,1,1]),row("envelope",&[10,0,2,0,2]),
            row("judgement",&[10,0,3,1,8,1])]);
        check(&rows,&[("R49",&[9,3,8,1],true),("R70",&[9,3],false)]);
        rows.retain(|r|r.0!="occurrenceKey" || r.1[0]!=Nat::from(1));
        check(&rows,&[("R70",&[9,3],true)]);
    }
}
