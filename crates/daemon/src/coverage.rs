//! Contract audit at the live dispatch boundary. Only successful, correlated
//! calls to a registered handler count. No request payloads enter the report.
use crate::protocol::{CATALOG,Error,Permission,Request,Response,Scope};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap,BTreeSet};
use triai_core::plan::Plan;
use crate::repository_sync::{self,Access,Backend};
use base64::{Engine,engine::general_purpose::STANDARD};

mod desktop;

const AGENT:&[&str]=&["context","search","references","calls","trace","impact","query","explain"];
const DESKTOP:&[(&str,&[&str])]=&[
    ("overview",&["overview","history"]),
    ("repositories",&["workspace_get","workspace_save","workspace_remove","build","query","explain"]),
    ("knowledge",&["symbol","references","query"]),
    ("search",&["search"]),
    ("calls",&["calls","trace"]),
    ("impact",&["impact"]),
    ("compare",&["compare","query","explain"]),
    ("honey",&["explain","source"]),
    ("review",&["review_queue","review_decide","query","explain"]),
    ("integrations",&[]),
    ("tasks",&["jobs","job_cancel","job_retry","job_events","query","explain"]),
    ("settings",&["settings_get","settings_save","diagnostics"]),
];

#[derive(Clone,Copy,Debug,Ord,PartialOrd,Eq,PartialEq,Serialize)]
pub enum Caller { Agent,Desktop(&'static str),Publication,Proposal,Transport }

fn expected()->BTreeMap<&'static str,BTreeSet<Caller>>{
    let mut out=BTreeMap::<_,BTreeSet<_>>::new();
    for &name in AGENT {out.entry(name).or_default().insert(Caller::Agent);}
    for &(page,ops) in DESKTOP{
        // App resolves a pinned context on entry, including deep links.
        out.entry("context").or_default().insert(Caller::Desktop(page));
        for &name in ops {out.entry(name).or_default().insert(Caller::Desktop(page));}
    }
    for op in ["init","commit","restore"]{out.entry(op).or_default().insert(Caller::Publication);}
    out.entry("propose").or_default().insert(Caller::Proposal);
    out.entry("cancel").or_default().insert(Caller::Transport);
    out
}

fn text(v:&Value)->bool{v.as_str().is_some_and(|s|!s.trim().is_empty())}
fn nat(v:&Value)->bool{
    v.as_str().is_some_and(|s|s=="0"||(!s.is_empty()&&!s.starts_with('0')&&s.bytes().all(|b|b.is_ascii_digit())))
}
fn size(v:&Value,n:usize)->bool{v.as_object().is_some_and(|m|m.len()==n)}
fn page(args:&Value,out:&Value,count:usize)->bool{
    (count as u64)<=args["limit"].as_u64().unwrap_or(100)
        &&out.get("next_cursor").is_some_and(|next|next.is_null()||(text(next)&&Some(next)!=args.get("cursor")))
}

// Validate the nested payload independently of the CLI. In particular a
// matching top-level shape does not establish that a replay was authorized.
fn read_reply(req:&Request,out:&Value,plan:&Plan)->bool{
    let a=&req.args;
    let r=&out["result"];
    match req.op.as_str(){
        "context"=>out["rule_version"]=="triai/1" && ["targets","snapshots","changes"].iter()
            .all(|k|out[*k].as_array().is_some_and(|xs|xs.iter().all(nat))),
        "query"=>{
            let q=&a["request"];
            if r["op"]!=q["op"]{return false}
            if r["op"]=="ask"{return size(r,2)&&r["member"].is_boolean()}
            let (Some(rows),Some(args))=(r["rows"].as_array(),q["args"].as_array()) else{return false};
            size(r,3)&&page(q,r,rows.len())&&rows.iter().all(|row|row.as_array().is_some_and(|items|
                items.len()==args.len()&&items.iter().zip(args).all(|(v,k)|nat(v)&&(k.is_null()||k==v))))
        }
        "explain"=>{
            let subject=&a["subject"];
            if out["rule_version"]!="triai/1"||!size(r,5)||r["view"]!=a["view"]||!text(&r["honey_id"])
                ||subject.get("honey_id").is_some_and(|id|id!=&r["honey_id"]){return false}
            if r["view"]=="replay"{
                return page(a,r,1)&&r["part"].as_u64().is_some_and(|n|(n==0)==a.get("cursor").is_none())
                    &&r["bytes_base64"].as_str().is_some_and(|s|!s.is_empty()&&STANDARD.decode(s).is_ok())
            }
            let (Some(rel),Some(args))=(r["relation"].as_str(),r["args"].as_array())else{return false};
            r["member"].is_boolean()&&rel.len()==3&&("R01"..="R85").contains(&rel)
                &&plan.arity(rel)==Some(args.len())&&args.iter().all(nat)
                &&(subject.get("relation").is_none()||(subject["relation"]==rel&&subject["args"]==r["args"]))
        }
        op=>{
            let Some(items)=out["items"].as_array()else{return false};
            let mut writes=BTreeSet::new();
            page(a,out,items.len())&&matches!(out["coverage"].as_str(),Some("complete"|"partial"|"unknown"))
                &&items.iter().all(|item|{
                    if op!="search"&&!text(&item["honey_id"]){return false}
                    match op{
                        "search"=>size(item,5)&&nat(&item["entity"])&&text(&item["label"])&&text(&item["kind"])
                            &&item["score"].is_number()&&matches!(item["source"].as_str(),Some("exact"|"text"|"vector"|"hybrid"))
                            &&(a["mode"]=="hybrid"||a["mode"]==item["source"]),
                        "references"=>size(item,2)&&nat(&item["reference"]),
                        "impact"=>size(item,2)&&nat(&item["old_use"]),
                        "trace"=>size(item,4)&&nat(&item["write"])&&nat(&item["object"])
                            &&matches!(item["relation"].as_str(),Some("R81"|"R82"))
                            &&writes.insert((item["write"].as_str(),item["object"].as_str())),
                        "calls"=>{
                            let endpoint=if a["direction"]=="incoming"{"callee"}else{"caller"};
                            nat(&item["caller"])&&nat(&item["callee"])&&item[endpoint]==a["symbol"]
                                &&if a["scope"]=="direct"{size(item,4)&&nat(&item["site"])}else{size(item,3)}
                        }
                        _=>false,
                    }
                })
        }
    }
}

#[derive(Serialize)]
pub struct Route {
    pub op:&'static str,
    pub handler:Option<&'static str>,
    pub permission:Permission,
    pub response_fields:Vec<String>,
    pub required:BTreeSet<Caller>,
    pub observed:BTreeSet<Caller>,
}

type Handler<T>=fn(&mut T,&Scope<'_>,&Request)->Result<Value,Error>;

pub struct Registry<T>{
    routes:BTreeMap<&'static str,Route>,
    handlers:BTreeMap<&'static str,Handler<T>>,
    dedicated:BTreeSet<&'static str>,
    desktop:BTreeSet<desktop::Read>,
    replay:bool,
}

const SYNC:&[&str]=&["status","configure","sync","cancel","track","untrack","set_default","rebind"];
const TASKS:&[&str]=&["jobs","job_events","job_cancel","job_retry"];

#[derive(Serialize)]
pub struct Entry{
    pub caller:Caller,
    pub op:&'static str,
    pub variant:Option<&'static str>,
    pub permission:Permission,
    pub additional_permission:Option<Permission>,
    pub handler:Option<&'static str>,
    pub response:&'static str,
    pub observed:bool,
}

impl<T> Registry<T>{
    pub fn catalog()->Result<Self,Error>{
        let mut routes=BTreeMap::new();
        for (op,required) in expected(){
            let entry=CATALOG.operations.get(op).ok_or(Error::BadProtocol)?;
            if required.contains(&Caller::Agent)&&entry.permission!=Permission::Read{return Err(Error::BadProtocol)}
            routes.insert(op,Route{op,handler:None,permission:entry.permission,response_fields:entry.output.clone(),
                required,observed:BTreeSet::new()});
        }
        if routes.len()!=CATALOG.operations.len(){return Err(Error::BadProtocol)}
        Ok(Self{routes,handlers:BTreeMap::new(),dedicated:BTreeSet::new(),desktop:BTreeSet::new(),replay:false})
    }

    /// The function and the exported type name come from the same registration.
    pub fn register(&mut self,op:&'static str,handler:Handler<T>,name:&'static str)->Result<(),Error>{
        let route=self.routes.get_mut(op).ok_or(Error::BadProtocol)?;
        if name.trim().is_empty()||route.handler.is_some(){return Err(Error::BadProtocol)}
        self.handlers.insert(op,handler);
        route.handler=Some(name);
        Ok(())
    }

    /// Caller is assigned by the host integration. It is never decoded from
    /// an Agent or WebView argument. Endpoint-specific validation still runs
    /// inside the handler and in the independent desktop and Agent decoders.
    pub fn dispatch(&mut self,state:&mut T,caller:Caller,scope:&Scope<'_>,request:&Request,
        plan:&Plan,exists:impl Fn(&str,&str)->bool)->Result<Response,Error>{
        let route=self.routes.get_mut(request.op.as_str()).ok_or(Error::BadQuery)?;
        if !route.required.contains(&caller){return Err(Error::Forbidden)}
        if route.op=="explain"&&request.args["view"]=="replay"&&caller!=Caller::Agent{
            return Err(Error::Forbidden)
        }
        request.validate(scope,&exists,plan)?;
        let handler=self.handlers.get(route.op).ok_or(Error::Internal)?;
        let result=handler(state,scope,request)?;
        let fields=result.as_object().ok_or(Error::BadFrame)?;
        if fields.len()!=route.response_fields.len()||
           !route.response_fields.iter().all(|k|fields.contains_key(k)){return Err(Error::BadFrame)}
        if AGENT.contains(&route.op){
            if result["workspace"]!=scope.workspace || !text(&result["release"])
                ||request.args.get("release").is_some_and(|r|r!=&result["release"])
                ||!read_reply(request,&result,plan){
                return Err(Error::BadFrame)
            }
            if route.op=="context"&&!exists(scope.workspace,result["release"].as_str().ok_or(Error::BadFrame)?){
                return Err(Error::NoRelease)
            }
        }else{
            request.local_reply(Response::Success{id:request.id.clone(),result:result.clone()})?;
        }
        if route.op=="explain"&&request.args["view"]=="replay"&&caller==Caller::Agent{
            // A first chunk alone does not cover a complete export. The
            // native probe also verifies the assembled proof against its pin.
            self.replay|=result["result"]["next_cursor"].is_null();
        }else{
            route.observed.insert(caller);
        }
        Ok(Response::Success{id:request.id.clone(),result})
    }

    /// Dedicated management capability, never advertised by the read service.
    /// An in-memory Jobs::handle replay cannot count as a desktop port call.
    pub fn dispatch_repository(&mut self,access:&Access<'_>,backend:&mut impl Backend,caller:Caller,
        scope:&Scope<'_>,request:&Request)->Result<Response,Error>{
        let name=if request.op==repository_sync::OP{
            let action=request.args["action"].as_str().ok_or(Error::BadQuery)?;
            SYNC.iter().copied().find(|&op|op==action)
        }else{TASKS.iter().copied().find(|&op|op==request.op)}.ok_or(Error::BadQuery)?;
        let response=access.dispatch(backend,caller,scope,request)?;
        let Response::Success{id,result}=&response else{return Err(Error::BadFrame)};
        if id!=&request.id{return Err(Error::BadFrame)}
        if request.op!=repository_sync::OP{
            request.local_reply(Response::Success{id:id.clone(),result:result.clone()})?;
        }
        self.dedicated.insert(name);
        Ok(response)
    }

    /// Inverse of report(), including transport-specific routes and grants.
    /// Only names and success flags are exported, never IDs or payloads.
    pub fn consumers(&self)->BTreeMap<Caller,Vec<Entry>>{
        let mut rows=BTreeMap::<Caller,Vec<Entry>>::new();
        for r in self.report(){
            for &caller in &r.required{
                let agent=AGENT.contains(&r.op);
                let tasks=TASKS.contains(&r.op);
                let entries=rows.entry(caller).or_default();
                entries.push(Entry{caller,op:r.op,variant:(r.op=="explain").then_some("summary"),
                    permission:r.permission,additional_permission:None,handler:r.handler,
                    response:if agent{"outputSchema"}else{"LocalOutput"},observed:r.observed.contains(&caller)});
                if caller==Caller::Agent&&r.op=="explain"{
                    entries.push(Entry{caller,op:r.op,variant:Some("replay"),permission:r.permission,
                        additional_permission:Some(Permission::Replay),handler:r.handler,response:"outputSchema",observed:self.replay});
                }
                if tasks{
                    entries.push(Entry{caller,op:r.op,variant:Some("repository"),permission:r.permission,
                        additional_permission:None,handler:Some("Access::dispatch / Backend::jobs"),response:"LocalOutput",
                        observed:self.dedicated.contains(r.op)});
                }
            }
        }
        let caller=Caller::Desktop("repositories");
        for &name in SYNC{
            rows.entry(caller).or_default().push(Entry{caller,op:repository_sync::OP,variant:Some(name),
                permission:Permission::Manage,additional_permission:None,handler:Some("Access::dispatch"),
                response:"Status",observed:self.dedicated.contains(name)});
        }
        for route in desktop::Read::ALL {
            let entry = route.entry(self.desktop.contains(&route));
            rows.entry(entry.caller).or_default().push(entry);
        }
        rows
    }

    pub fn report(&self)->impl Iterator<Item=&Route>{self.routes.values()}
    pub fn export(&self)->Result<Value,Error>{
        let endpoints=self.report().collect::<Vec<_>>();
        let consumers=self.consumers().into_values().flatten().collect::<Vec<_>>();
        let pending=consumers.iter().filter(|entry|entry.handler.is_none()||!entry.observed).map(|entry|
            serde_json::json!({"caller":entry.caller,"op":entry.op,"variant":entry.variant,
                "reason":if entry.handler.is_none(){"unregistered"}else{"unobserved"}})).collect::<Vec<_>>();
        Ok(serde_json::json!({
            "complete":pending.is_empty(),
            "pending":pending,
            "endpoints":serde_json::to_value(endpoints).map_err(|_|Error::Internal)?,
            "consumers":serde_json::to_value(consumers).map_err(|_|Error::Internal)?
        }))
    }
    pub fn complete(&self)->bool{
        self.consumers().values().flatten().all(|e|e.handler.is_some()&&e.observed)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{jobs::Jobs,protocol::local::LocalInput};
    use serde_json::json;
    fn jobs(state:&mut Jobs,scope:&Scope<'_>,request:&Request)->Result<Value,Error>{
        let input=LocalInput::Jobs{workspace:request.args["workspace"].as_str().ok_or(Error::BadQuery)?.to_owned()};
        let reply=state.handle(scope,input)?;
        let value=serde_json::to_value(reply).map_err(|_|Error::Internal)?;
        Ok(value["data"].clone())
    }

    #[test]
    fn detect_unregistered_forbidden_and_mismatched_routes(){
        let mut registry=Registry::<Jobs>::catalog().unwrap();
        let mut state=Jobs::new("w".into(),1,8).unwrap();
        let id=state.create("v1".into()).unwrap();
        let plan=Plan::embedded().unwrap();
        let scope=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
        let request=Request{id:"a".into(),op:"jobs".into(),args:json!({"workspace":"w"})};
        let dispatch=|r:&mut Registry<Jobs>,s:&mut Jobs,caller|r.dispatch(s,caller,&scope,&request,&plan,|_,_|true);
        let page=Caller::Desktop("tasks");
        assert!(matches!(dispatch(&mut registry,&mut state,page),Err(Error::Internal)));
        registry.register("jobs",jobs,"Jobs::handle").unwrap();
        assert!(matches!(dispatch(&mut registry,&mut state,Caller::Agent),Err(Error::Forbidden)));
        let Response::Success{result,..}=dispatch(&mut registry,&mut state,page).unwrap()else{panic!()};
        assert_eq!(result["job_ids"][0],id);
        assert!(registry.register("jobs",jobs,"other").is_err());
        let mut drift=Registry::<Jobs>::catalog().unwrap();
        drift.register("jobs",|_,_,_|Ok(json!({"job_ids":[1]})),"bad").unwrap();
        assert!(matches!(dispatch(&mut drift,&mut state,page),Err(Error::BadFrame)));
        assert!(!registry.complete());
        let pages=include_str!("../../../apps/desktop/src/navigation/routes.ts");
        let actual=pages.split_once("export const pages = {").unwrap().1.split_once("} as const").unwrap().0
            .split(',').filter_map(|entry|entry.split_once(':').map(|(name,_)|name.trim())).collect::<BTreeSet<_>>();
        assert_eq!(actual.len(),12);
        assert_eq!(actual,DESKTOP.iter().map(|(name,_)|*name).collect());
        let tools=include_str!("../../../crates/cli/src/client.rs");
        let actual=tools.split_once("pub const TOOLS:").unwrap().1.split_once('=').unwrap().1
            .split_once(';').unwrap().0.split('"').skip(1).step_by(2).collect::<Vec<_>>();
        assert_eq!(actual.as_slice(),AGENT);
        assert_eq!(registry.report().count(),CATALOG.operations.len());
    }
}
