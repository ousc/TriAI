//! An explicit host manifest connects a module to a target and occurrence.
//! R06 and R07 alone cannot establish this binding. Never infer it from a path.
use super::{BUDGET,Deserialize,Digest,Nat,PathBuf,Sha256,Value,json,package,stamp};
use std::collections::BTreeSet;
use triai_core::{interpreter::Evaluator,package::ObjectId,plan::Plan};
use triai_daemon::protocol::{Request,Response};
mod documents;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    workspace:String,release:String,package_sha256:String,packages:Vec<PathBuf>,
    workspace_id:String,bindings:Vec<Binding>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    symbol:String,target:String,scope:String,module:String,
    signature:Option<Signature>,
    #[serde(default)]
    documents:Vec<documents::Grant>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Signature {start:usize,end:usize,sha256:String}

fn number(value:&str)->Option<Nat>{
    if value.len()>128{return None;}
    let n:Nat=serde_json::from_str(value).ok()?;
    (value==n.to_string()).then_some(n)
}
pub(crate) fn enrich_symbol(request:&Request,mut reply:Response)->Response{
    if request.op=="symbol"{
        if let Response::Success{result,..}=&mut reply{
            if let Some(location)=project(request,result){result["location"]=Value::String(location);}
        }
    }
    reply
}
fn project(request:&Request,result:&Value)->Option<String>{
    let raw=std::env::var("TRIAI_SYMBOL_HOST").ok()?;
    if raw.len()>65536||!raw.trim_start().starts_with('{'){return None;}
    let grant:Manifest=serde_json::from_str(&raw).ok()?;
    let id=request.args["symbol"].as_str()?;
    if request.args["workspace"]!=grant.workspace||request.args["release"]!=grant.release||
        result["release"]!=grant.release||grant.bindings.len()>256||
        !grant.bindings.iter().any(|b|b.symbol==id){return None;}
    let policy=PathBuf::from(std::env::var_os("TRIAI_STORE")?).join("policy.json");
    let active=||stamp(&policy,&grant.workspace,&grant.release,&grant.package_sha256);
    let before=active().ok()?;
    let p=package(&grant.packages,&grant.release,&grant.package_sha256,&||Ok(())).ok()?;
    let plan=Plan::embedded().ok()?;
    let eval=Evaluator::new(&plan,&p.ids,&p.rows,BUDGET).ok()?;
    let occ=number(id)?;
    let workspace=number(&grant.workspace_id)?;
    let mut location:Value=serde_json::from_str(result["location"].as_str()?).ok()?;
    let file=number(location["file"].as_str()?)?;
    let start=number(location["start"].as_str()?)?;
    let end=number(location["end"].as_str()?)?;
    if !p.dictionary.iter().any(|(entity,_,key)|entity==&occ&&result["label"].as_str()==Some(key.as_str()))||
        p.rows.binary_search(&("rangeAt".into(),vec![occ.clone(),file.clone(),start.clone(),end.clone()])).is_err(){
        return None;
    }
    let mut seen=BTreeSet::new();
    let mut rows=Vec::new();
    let mut remaining=96*1024usize;
    for b in grant.bindings.iter().filter(|b|b.symbol==id){
        let target=number(&b.target)?;
        let scope=number(&b.scope)?;
        if !seen.insert((&b.target,&b.scope))||rows.len()>=32||
            !eval.member("R06",&[workspace.clone(),number(&b.module)?]).ok()?||
            !eval.member("R07",&[target,scope.clone(),occ.clone()]).ok()?{return None;}
        let role=|flag:u64|p.rows.binary_search(&("lexical".into(),vec![occ.clone(),scope.clone(),flag.into()])).is_ok();
        let kind=match (role(0),role(1)){
            (true,false)=>"declaration",(false,true)=>"reference",_=>return None,
        };
        let signature=if let Some(range)=&b.signature{
            if kind!="declaration"||range.end.checked_sub(range.start)?>4096||
                Nat::from(range.start as u64)>start||Nat::from(range.end as u64)<end{return None;}
            let mut blobs=p.rows.iter().filter_map(|(name,fields)|match fields.as_slice(){
                [_,f,_,blob] if name=="fileIn"&&f==&file=>Some(blob),_=>None,
            });
            let blob=blobs.next()?;
            if blobs.any(|other|other!=blob){return None;}
            let key=ObjectId::Number(blob.clone());
            let bytes=p.objects.iter().find(|(id,_)|id==&key)?.1.get(range.start..range.end)?;
            if format!("{:x}",Sha256::digest(bytes))!=range.sha256{return None;}
            let text=std::str::from_utf8(bytes).ok()?;
            if text.trim().is_empty()||text.chars().any(|c|c.is_control()&&!matches!(c,'\n'|'\r'|'\t')){return None;}
            Some(text)
        }else{None};
        let docs=documents::project(&p,&eval,&occ,&b.documents,&mut remaining);
        rows.push(json!([b.target,b.scope,b.module,kind,signature,docs]));
    }
    if active().ok()?!=before{return None;}
    location["bindings"]=Value::String(serde_json::to_string(&rows).ok()?);
    Some(location.to_string())
}
