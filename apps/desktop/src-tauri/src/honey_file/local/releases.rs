//! Optional history inventory. Only enrich the releases the private catalog
//! just returned. Never consult the current workspace, branch or Git checkout.
use super::{Deserialize,Digest,History,LIMIT,Nat,Package,PathBuf,Sha256,Value,json,read,stamp};
use std::collections::BTreeMap;
use triai_core::{package::identity_key,workspace::{Snapshot,snapshot::Publication}};
use triai_daemon::protocol::{Request,Response};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {workspace:String,packages:Vec<PathBuf>}
#[derive(Deserialize)]
struct Header {publication:Publication}

pub(crate) fn enrich_history(req:&Request,mut reply:Response)->Response{
    if req.op=="history"{
        if let Response::Success{id,result}=&mut reply{
            if *id==req.id{
                if let Some(details)=details(req,result){result["details"]=details;}
            }
        }
    }
    reply
}

fn details(req:&Request,result:&Value)->Option<Value>{
    let raw=std::env::var("TRIAI_HISTORY_HOST").ok()?;
    if raw.len()>32768||!raw.trim_start().starts_with('{'){return None;}
    let grant:Grant=serde_json::from_str(&raw).ok()?;
    let ids=result["releases"].as_array()?;
    if req.args["workspace"]!=grant.workspace||ids.is_empty()||ids.len()>10||
        !(1..=64).contains(&grant.packages.len()){return None;}
    let policy=PathBuf::from(std::env::var_os("TRIAI_STORE")?).join("policy.json");
    let mut history=History::default();
    let mut records=BTreeMap::new();
    let mut remaining=LIMIT;
    let mut before=None;
    for path in grant.packages{
        let bytes=read(&path,remaining).ok()?;
        remaining-=bytes.len();
        let p=history.accept(&bytes).ok()?;
        if !ids.iter().any(|id|id.as_str()==Some(p.release.as_str())){continue;}
        let mut sum=Sha256::new();
        serde_json::to_writer(&mut sum,&p).ok()?;
        let digest=format!("{:x}",sum.finalize());
        let mark=stamp(&policy,&grant.workspace,&p.release,&digest).ok()?;
        if before.is_some_and(|prior|prior!=mark){return None;}
        before=Some(mark);
        if let Some(info)=inventory(&p,&grant.workspace){
            records.insert(p.release,(info,digest));
        }
    }
    let (release,(_,digest))=records.first_key_value()?;
    if before!=Some(stamp(&policy,&grant.workspace,release,digest).ok()?){return None;}
    let items=records.into_iter().map(|(release,(detail,_))|json!([release,detail])).collect();
    Some(Value::Array(items))
}

fn inventory(p:&Package,workspace:&str)->Option<Value>{
    let producer=identity_key(&["inventory","1"]);
    let mut fixed:Option<Snapshot>=None;
    for ((table,_),object,lo,hi,origin) in &p.sources{
        if table!="validTarget"||origin!=&producer{continue;}
        let (_,raw)=p.objects.iter().find(|(id,_)|id==object)?;
        let header:Header=serde_json::from_slice(raw).ok()?;
        if *lo!=Nat::from(0)||*hi!=Nat::from(raw.len() as u64)||header.publication.release!=p.release{return None;}
        let snapshot=Snapshot::restore(raw,&header.publication).ok()?;
        if snapshot.inputs().workspace!=workspace||fixed.as_ref().is_some_and(|v|v!=&snapshot){return None;}
        fixed=Some(snapshot);
    }
    let fixed=fixed?;
    let inputs=fixed.inputs();
    if inputs.dependencies.len()>128||inputs.root.repository.len()>255{return None;}
    let mut dependencies=Vec::new();
    for (slot,mount) in &inputs.dependencies{
        if slot.len()>255||mount.repository.len()>255{return None;}
        let dependency=fixed.dependency(slot)?;
        dependencies.push(json!([slot,mount.repository,dependency.commit,!dependency.changes.is_empty()]));
    }
    // Configuration bytes can contain paths and private build options.
    let profile=format!("{:x}",Sha256::digest(&inputs.configuration));
    Some(json!([inputs.root.repository,fixed.root().commit,!fixed.root().changes.is_empty(),profile,dependencies]))
}
