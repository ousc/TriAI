//! The compiler bridge supplies a per-import search order and one surface
//! scope per named export. Never expose all names in a module for a named
//! import. Every hop must belong to the same target and pinned workspace.
use crate::{compiler::Archive,contract::{Language,Report},projection::{Error,read,begin,emit,gap}};
use serde::Deserialize;
use triai_core::{package::Nat,workspace::Snapshot};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};

#[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key{
    pub slot:String,
    pub module:String,
    pub name:String,
}
#[derive(Deserialize)]
enum Target{Declaration(Nat),Forward(Key)}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export{
    key:Key,
    revision:String,
    scope:Nat,
    visible:bool,
    public:bool,
    target:Target,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import{
    reference:Nat,
    local_scope:Nat,
    local_name:String,
    dynamic:bool,
    search:Vec<Key>,
    compiler_target:Option<Nat>,
}
#[derive(Deserialize)]
enum Event{Export(Export),Import(Import)}

#[derive(Debug,PartialEq,Eq)]
pub struct Trace{
    pub span:Range<usize>,
    pub reference:Nat,
    pub local_name:String,
    pub path:Vec<Key>,
    pub declaration:Nat,
}
#[derive(Debug,Default,PartialEq,Eq)]
pub struct Resolution{
    pub report:Report,
    pub traces:Vec<Trace>,
}

type Index=BTreeMap<Key,Vec<Export>>;
fn resolve<'a>(query:&Import,table:&'a Index,workspace:&Snapshot,archive:&Archive)->Result<(Vec<&'a Export>,Nat),&'static str>{
    if query.dynamic{return Err("dynamic import")}
    let mut last=None;
    let mut selected=None;
    for key in &query.search{
        let rank=archive.report.modules.iter().position(|n|n==&key.module).ok_or("missing compiler module")?;
        if last.is_some_and(|n|n>=rank){return Err("ambiguous module search order")}
        last=Some(rank);
        if workspace.dependency(&key.slot).is_none(){return Err("missing dependency mount")}
        if table.contains_key(key) && selected.is_none(){selected=Some(key);}
    }
    let mut key=selected.ok_or("unresolved import")?;
    let mut path=Vec::new();
    let mut seen=BTreeSet::new();
    let mut scopes=BTreeSet::from([query.local_scope.clone()]);
    loop{
        if !seen.insert(key.clone()){return Err("re-export cycle")}
        let [item]=table.get(key).ok_or("missing re-export")?.as_slice() else{return Err("ambiguous export")};
        if !item.visible || !item.public{return Err("hidden export")}
        if !archive.report.modules.contains(&key.module) || key.name.trim().is_empty() ||
            workspace.dependency(&key.slot).is_none_or(|r|r.commit!=item.revision){return Err("unselected export revision")}
        if !scopes.insert(item.scope.clone()){return Err("cyclic export scope")}
        path.push(item);
        match &item.target{
            Target::Forward(next)=>key=next,
            Target::Declaration(id)=>{
                if query.compiler_target.as_ref()!=Some(id){return Err("compiler target mismatch")}
                return Ok((path,id.clone()))
            }
        }
    }
}
pub(crate) fn project(language:Language,workspace:&Snapshot,archive:&Archive,source:&str,sidecar:&[u8])->Result<Resolution,Error>{
    if workspace.fingerprint()!=archive.invocation.workspace_fingerprint{return Err(Error::Stale)}
    let mut table=Index::new();
    let mut queries=vec![];
    let mut out=Resolution{report:begin(archive),traces:vec![]};
    for r in read::<Event>(language,archive,source,sidecar)?{
        match r.event{
            Event::Export(item)=>table.entry(item.key.clone()).or_default().push(item),
            Event::Import(query)=>queries.push((r.span,query))
        }
    }
    let mut seen=BTreeSet::new();
    for (span,query) in queries{
        if !seen.insert(query.reference.clone()) || query.local_name.is_empty() || source[span.clone()]!=query.local_name{return Err(Error::Inconsistent)}
        if !archive.gaps.is_empty(){gap(&mut out.report,&span,"incomplete compiler report");continue;}
        match resolve(&query,&table,workspace,archive){
            Err(reason)=>gap(&mut out.report,&span,reason),
            Ok((path,declaration))=>{
                // Preserve the original local spelling. An alias still needs
                // an explicit spelling bridge before R10 can certify it.
                if path.iter().any(|item|item.key.name!=query.local_name){
                    gap(&mut out.report,&span,"alias requires explicit spelling resolution");
                }else{
                    let mut scope=query.local_scope;
                    for item in &path{
                        emit(&mut out.report,&span,"scopeLink",vec![scope,1.into(),item.scope.clone()]);
                        scope=item.scope.clone();
                    }
                }
                out.traces.push(Trace{span,reference:query.reference,local_name:query.local_name,path:path.into_iter().map(|i|i.key.clone()).collect(),declaration});
            }
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::projection::fixture::*;
    use serde_json::json;
    use triai_core::workspace::{Inputs,Revision,Mount,Selection};
    fn snapshot()->Snapshot{
        let mount=|id:&str|Mount{repository:"repo".into(),selection:Selection::Commit(id.repeat(40))};
        Inputs{workspace:"test".into(),root:mount("a"),dependencies:[("v1".into(),mount("b")),("v2".into(),mount("c"))].into(),
            configuration:b"debug".to_vec(),producer:"test".into(),coverage:b"src".to_vec()
        }.resolve(|m|{
            let Selection::Commit(id)=&m.selection else{return None};
            Some(Revision{commit:id.clone(),tree:"d".repeat(40),parents:vec![],changes:BTreeMap::new()})
        }).unwrap()
    }
    #[test]
    fn pinned_exports_and_unresolved_boundaries(){
        let w=snapshot();
        for lang in [Language::Cangjie,Language::ArkTs]{
            let mut a=archive(lang);
            a.invocation.workspace_fingerprint=w.fingerprint();
            a.report.modules=vec!["entry".into(),"api".into()];
            a.invocation.declarations=[("api".into(),"1".into()),("entry".into(),"1".into())].into();
            a.report.invocation=a.invocation.fingerprint();
            a.raw=serde_json::to_vec(&a.report).unwrap();
            let key=|slot:&str,module:&str|json!({"slot":slot,"module":module,"name":"symbol"});
            let one=key("v1","api");
            let two=key("v2","api");
            let entry=key("v1","entry");
            let export=|key:serde_json::Value,rev:&str,scope:u64,target:serde_json::Value|
                json!({"Export":{"key":key,"revision":rev.repeat(40),"scope":scope,"public":true,"visible":true,"target":target}});
            for chosen in [2,3]{
                let lookup=if chosen==2{one.clone()}else{two.clone()};
                let forward=lang==Language::ArkTs;
                let search=if forward{entry.clone()}else{lookup.clone()};
                let base=vec![
                    export(one.clone(),"b",2,json!({"Declaration":2})),export(two.clone(),"c",3,json!({"Declaration":3})),
                    export(entry.clone(),"b",1,json!({"Forward":lookup})),
                    json!({"Import":{"reference":1,"local_scope":0,"local_name":"symbol","dynamic":false,"search":[search],"compiler_target":chosen}}),
                ];
                let run=|events:&[serde_json::Value]|project(lang,&w,&a,SOURCE,&data(&a,events)).unwrap();
                let ok=run(&base);
                assert_eq!(ok.traces[0].declaration,Nat::from(chosen));
                assert!(has(&ok.report,"scopeLink",&[u64::from(forward),1,chosen]));
                assert!(!has(&ok.report,"scopeLink",&[u64::from(forward),1,5-chosen]));
                let selected=chosen as usize-2;
                let mut alias=base.clone();
                alias[selected]["Export"]["key"]["name"]=json!("original");
                if forward{
                    alias[2]["Export"]["target"]["Forward"]["name"]=json!("original");
                }else{
                    alias[3]["Import"]["search"][0]["name"]=json!("original");
                }
                let alias=run(&alias);
                assert_eq!(alias.traces[0].local_name,"symbol");
                assert_eq!(alias.traces[0].path.last().unwrap().name,"original");
                assert!(alias.report.facts.is_empty());
                for case in ["cycle","private","revision","hidden","missing","dynamic","ambiguous","mismatch"]{
                    let mut bad=base.clone();
                    match case{
                        "cycle"=>bad[selected]["Export"]["target"]=json!({"Forward":lookup}),
                        "private"=>bad[selected]["Export"]["public"]=json!(false),
                        "revision"=>bad[selected]["Export"]["revision"]=json!("e".repeat(40)),
                        "hidden"=>bad[selected]["Export"]["visible"]=json!(false),
                        "missing"=>bad[3]["Import"]["search"][0]["slot"]=json!("missing"),
                        "dynamic"=>bad[3]["Import"]["dynamic"]=json!(true),
                        "ambiguous"=>bad.push(bad[selected].clone()),
                        _=>bad[3]["Import"]["compiler_target"]=json!(4)
                    }
                    let result=run(&bad);
                    assert!(result.report.facts.is_empty() && result.traces.is_empty(),"{case}");
                    assert_eq!(result.report.diagnostics.len(),1);
                }
            }
        }
    }
}
