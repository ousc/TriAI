//! Decimal strings at the client boundary, integer literals for the core.
mod claims;
use super::{Error,Package,Plan,BoundQuery,EvalError,Nat,Reply,query};
use crate::protocol::{Permission,Request,Scope};
use serde_json::{Value,json};
use std::collections::BTreeSet;
use sha2::{Digest,Sha256};

pub(crate) fn handle(workspace:&str,release:&str,relation:&str,args:&[Nat])->Result<String,Error>{
    let data=serde_json::to_vec(&(workspace,release,relation,args)).map_err(|_|Error::BadQuery)?;
    Ok(format!("{:x}",Sha256::digest(data)))
}

fn expression(v:&Value)->Result<String,Error>{
    let fields=v.as_array().ok_or(Error::BadQuery)?;
    let mut out=Vec::new();
    for x in fields{
        if let Some(n)=x.as_str().filter(|s|s.bytes().all(|b|b.is_ascii_digit())){
            out.push(n.to_owned());
        }else if x.is_array(){
            out.push(expression(x)?);
        }else{
            out.push(x.to_string());
        }
    }
    Ok(format!("[{}]",out.join(",")))
}

fn error(e:query::Error<EvalError>)->Error{
    match e{
        query::Error::Evaluation(EvalError::Budget)=>Error::Timeout,
        query::Error::Evaluation(_)=>Error::InvalidBase,
        query::Error::BadQuery=>Error::BadQuery,
        query::Error::NoRelease=>Error::NoRelease,
    }
}

// Cancellation and replay require separate host authorization. In particular
// a caller with broader privileges cannot pass those operations via Wire.
pub(super) fn validate(workspace:&str,release:&str,req:&Request,after:Option<&[Nat]>,plan:&Plan)->Result<(),Error>{
    if !matches!(req.op.as_str(),"context"|"search"|"query"|"references"|"calls"|"trace"|"impact") {
        return Err(Error::Forbidden);
    }
    let scope=Scope{workspace,permissions:&BTreeSet::from([Permission::Read])};
    req.validate(&scope,|_,id|id==release,plan)?;
    let query=&req.args["request"];
    // Only the service retains the approved package and its derived indexes.
    if req.op == "query" && matches!(query["op"].as_str(), Some("source_symbols" | "document_relations")) {
        return Err(Error::IndexNotReady);
    }
    if matches!(req.op.as_str(),"references"|"calls"|"trace"|"impact"){
        let invalid=|p:&[Nat]|match req.op.as_str(){
            "trace"=>!matches!(p.len(),3|5),
            "impact"=>p.len()!=4,
            "calls" if req.args["scope"]=="direct"=>p.len()!=6,
            _=>p.len()!=3,
        };
        if after.is_some()!=req.args.get("cursor").is_some()
            || after.is_some_and(invalid){return Err(Error::BadCursor)}
        return Ok(());
    }
    if after.is_some()!=query.get("cursor").is_some() ||
        after.is_some_and(|position| req.op!="query" || query["op"]!="select" ||
            query["args"].as_array().is_none_or(|args|args.len()!=position.len())) {
        return Err(Error::BadCursor);
    }
    Ok(())
}

// R01(w, repo, rev) = exists branch, tree. refAt(w, branch, repo, rev)
// and treeOf(rev, tree). A full repository listing need not enumerate the
// Cartesian cube of all IDs merely to establish that the last page is final.
fn revisions(p:&Package,after:Option<&[Nat]>,limit:usize,budget:usize)->Result<query::Page,Error>{
    if p.rows.len()>budget/2 {return Err(Error::Timeout)}
    let known=|id:&Nat|p.ids.binary_search(id).is_ok();
    if after.is_some_and(|a|a.len()!=3 || !a.iter().all(known)){return Err(Error::BadCursor)}
    let trees=p.rows.iter().filter_map(|(name,row)|match row.as_slice(){
        [rev,tree] if name=="treeOf" && known(tree)=>Some(rev),
        _=>None,
    }).collect::<BTreeSet<_>>();
    let mut matches=BTreeSet::new();
    for (name,row) in &p.rows {
        let [workspace,_,repo,rev]=row.as_slice() else {continue};
        if name!="refAt" || !trees.contains(rev) || !row.iter().all(known){continue}
        let key=[workspace,repo,rev];
        if after.is_some_and(|a|key.iter().copied().cmp(a.iter()).is_le()){continue}
        matches.insert(key);
        if matches.len()>limit+1 {matches.pop_last();}
    }
    let more=matches.len()>limit;
    let rows:Vec<_>=matches.into_iter().take(limit)
        .map(|row|row.into_iter().cloned().collect::<Vec<_>>()).collect();
    let next=if more{rows.last().cloned()}else{None};
    Ok(query::Page{rows,next})
}

/// This branch runs inside the same confined worker even on a cache hit.
/// A matching predecessor produces an equality receipt, never a caller-
/// supplied answer. The private receipt is stripped by the service.
pub(super) fn membership(
    workspace: &str,
    package: &Package,
    req: &Request,
    budget: usize,
    previous: Option<[u8; 32]>,
) -> Result<Reply, Error> {
    use triai_core::incremental::Footprint;
    let plan = Plan::embedded().map_err(|_| Error::Internal)?;
    let release = &package.release;
    validate(workspace, release, req, None, &plan)?;
    let q = &req.args["request"];
    if req.op != "query" || q["op"] != "ask" {
        return Err(Error::BadQuery);
    }
    let expression = expression(&q["query"])?;
    let bound = BoundQuery::new(release, Some(package), &plan, budget).map_err(error)?;
    let question = query::Snapshot::new(release, Some(package))
        .map_err(|_| Error::NoRelease)?
        .parse(&expression, |name| plan.arity(name)).map_err(|_| Error::BadQuery)?;
    let reads = Footprint::from_atoms(question.atoms()).map_err(|_| Error::BadQuery)?;
    // Include every syntactic input (even empty tables and branches skipped
    // by short circuiting), the ordered domain, and the actual compiled plan.
    // Stream rows so digesting does not duplicate a large request.
    let mut hash = Sha256::new();
    hash.update(b"triai/isolated-membership/1");
    hash.update(Sha256::digest(include_bytes!("../../../../tools/rules/plan.json")));
    serde_json::to_writer(&mut hash, &(
        workspace, &package.schema, budget, &expression, &package.ids, reads.tables(),
    )).map_err(|_| Error::Internal)?;
    for row in &package.rows {
        if reads.tables().contains(row.0.as_str()) {
            serde_json::to_writer(&mut hash, row).map_err(|_| Error::Internal)?;
        }
    }
    let digest: [u8; 32] = hash.finalize().into();
    let member = if previous == Some(digest) {
        None
    } else {
        Some(bound.ask(&expression).map_err(error)?)
    };
    let value = json!({"workspace":workspace, "release":release,
        "result":{"op":"ask","inputs":digest,"member":member}});
    Ok(Reply::Wire { value, next: None, issued: Vec::new() })
}

pub(super) fn evaluate(workspace:&str,package:&Package,req:&Request,after:Option<&[Nat]>,budget:usize)->Result<Reply,Error>{
    let plan=Plan::embedded().map_err(|_|Error::Internal)?;
    let mut issued=Vec::new();
    let mut next=None;
    let release=&package.release;
    let scope=Scope{workspace,permissions:&BTreeSet::from([Permission::Read])};
    validate(workspace,release,req,after,&plan)?;
    let value=match req.op.as_str(){
        "context"=>{
            let ids=|name:&str|package.rows.iter().filter(|row|row.0==name)
                .filter_map(|row|row.1.first()).collect::<BTreeSet<_>>().into_iter()
                .map(ToString::to_string).collect::<Vec<_>>();
            json!({"workspace":workspace,"release":release,"rule_version":package.schema,
                "targets":ids("validTarget"),"snapshots":ids("manifestAt"),"changes":ids("baseline")})
        }
        "query"=>{
            let q=&req.args["request"];
            let bound=BoundQuery::new(release,Some(package),&plan,budget).map_err(error)?;
            let result=if q["op"]=="ask"{
                json!({"op":"ask","member":bound.ask(&expression(&q["query"])?).map_err(error)?})
            }else{
                let limit=q["limit"].as_u64().unwrap_or(100) as usize;
                let page=if q["relation"]=="R01" && q["args"]==json!([null,null,null]){
                    revisions(package,after,limit,budget)?
                }else if q["relation"]=="R51" && q["args"][1].is_null() && q["args"][2].is_null(){
                    let args:Vec<Option<Nat>>=serde_json::from_str(&expression(&q["args"])?).map_err(|_|Error::BadQuery)?;
                    if args.len()!=3{return Err(Error::BadQuery)}
                    claims::page(package,args[0].clone(),after,limit,budget)?
                }else{
                    bound.select_page(q["relation"].as_str().ok_or(Error::BadQuery)?,
                        &expression(&q["args"])?,after,limit).map_err(error)?
                };
                next=page.next;
                let rows=page.rows.iter().map(|r|r.iter().map(ToString::to_string).collect::<Vec<_>>()).collect::<Vec<_>>();
                json!({"op":"select","rows":rows,"next_cursor":null})
            };
            json!({"workspace":workspace,"release":release,"result":result})
        }
        "references"|"calls"|"trace"|"impact"=>{
            let (out,position)=crate::entities::Entities::new(workspace,package,&plan)
                .page(&scope,req,after,budget,||Ok(()),|relation,args|{
                let id=handle(workspace,release,relation,args)?;
                issued.push((id.clone(),relation.to_owned(),args.to_owned()));
                Ok(id)
            })?;
            next=position;
            out
        }
        "search"=>{
            if req.args["mode"]!="exact"{return Err(Error::IndexNotReady)}
            if req.args.get("cursor").is_some(){return Err(Error::BadCursor)}
            // This fallback covers canonical dictionary identities only.
            let limit=req.args["limit"].as_u64().unwrap_or(100) as usize;
            let items=package.dictionary.iter().filter(|(_,_,key)|req.args["text"]==*key).take(limit)
                .map(|(id,kind,key)|json!({"entity":id.to_string(),"kind":kind,"label":key,"score":1.0,"source":"exact"}))
                .collect::<Vec<_>>();
            json!({"workspace":workspace,"release":release,"items":items,"coverage":"partial","next_cursor":null})
        }
        _=>return Err(Error::Forbidden)
    };
    Ok(Reply::Wire{value,next,issued})
}
