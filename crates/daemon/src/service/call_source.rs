//! A private, connection-scoped capability. A public honey ID identifies a
//! query, not a grant. The installation chooses the repository and release.
use super::{BUDGET,DEADLINE,Error,Grant,Instant,Nat,Policy,RULES,Request,Service,Value,catalog,failure,wire};
use crate::repository_sync::port::SourceReader;
use base64::{Engine,engine::general_purpose::STANDARD};
use std::sync::Arc;
use triai_store::honey::call_source::{self,Error as SourceError};

struct Binding {
    service:Arc<Service<Policy>>,
    repository:String,
    release:String,
    grant:Grant,
    approved:std::collections::BTreeSet<[String;3]>,
}

impl Drop for Binding {
    fn drop(&mut self){let _=self.service.catalog.revoke(&self.grant);}
}

fn archive_error(error:catalog::Error)->Error{
    match error{
        catalog::Error::Storage(_)|catalog::Error::Package(triai_core::package::Error::BadSource)=>Error::BadSource,
        other=>failure(other),
    }
}

fn source_error(error:SourceError)->Error{
    match error{
        SourceError::Forbidden=>Error::Forbidden,
        SourceError::Expired=>Error::BadCursor,
        SourceError::BadSource=>Error::BadSource,
        SourceError::Mismatch=>Error::ReplayMismatch,
        SourceError::Budget=>Error::Timeout,
    }
}

fn validate<'a>(req:&'a Request,workspace:&str,repository:&str,release:&str)->Result<[&'a str;3],Error>{
    let a=&req.args;
    if req.op!="call_source"||!req.valid_id()||a["workspace"]!=workspace
        ||a["repository"]!=repository||a["release"]!=release{
        return Err(Error::Forbidden)
    }
    if a.as_object().is_none_or(|m|m.len()!=5)||a["honey_id"].as_str().is_none_or(|id|id.len()!=64){
        return Err(Error::BadQuery)
    }
    let [target,site,callee]=a["args"].as_array().ok_or(Error::BadQuery)?.as_slice() else{
        return Err(Error::BadQuery)
    };
    fn decimal(value:&Value)->Result<&str,Error>{
        value.as_str().filter(|s|*s=="0"||(!s.is_empty()&&!s.starts_with('0')
            &&s.bytes().all(|b|b.is_ascii_digit()))).ok_or(Error::BadQuery)
    }
    Ok([decimal(target)?,decimal(site)?,decimal(callee)?])
}

fn subject(workspace:&str,release:&str,raw:[&str;3],domain:&[Nat],expected:&Value)->Result<[Nat;3],Error>{
    // Resolve against the approved active domain, without parsing arbitrarily
    // large client strings into integers or truncating identifiers to u64.
    let lookup=|s:&str|domain.iter().find(|n|n.to_string()==s).cloned().ok_or(Error::BadQuery);
    let args=[lookup(raw[0])?,lookup(raw[1])?,lookup(raw[2])?];
    if expected!=&wire::handle(workspace,release,"R18",&args)?{return Err(Error::ReplayMismatch)}
    Ok(args)
}

impl Binding {
    fn snapshot(&self)->Result<catalog::snapshot::Snapshot,Error>{
        self.service.authorize(&self.grant)?;
        let pin=self.service.catalog.snapshot(&self.grant,&self.release,RULES,Instant::now()+DEADLINE)
            .map_err(archive_error)?;
        let p=pin.package(&self.grant).map_err(archive_error)?;
        if p.release!=self.release||p.schema!=RULES||!self.service.policy.allows(p){return Err(Error::Forbidden)}
        self.check(&pin)?;
        Ok(pin)
    }

    fn check(&self,pin:&catalog::snapshot::Snapshot)->Result<(),Error>{
        self.service.authorize(&self.grant)?;
        let revision=pin.lease().revision(&self.grant).map_err(failure)?;
        if revision.id!=self.release||revision.rules!=RULES{return Err(Error::Forbidden)}
        Ok(())
    }

    fn read(&self,req:&Request,missing:Error)->Result<Value,Error>{
        let workspace=&self.service.policy.workspace;
        let raw=validate(req,workspace,&self.repository,&self.release)?;
        if !self.approved.contains(&raw.map(str::to_owned)){return Err(missing)}
        // A retained package could hide a missing or corrupted archive.
        let pin=self.snapshot()?;
        let package=pin.package(&self.grant).map_err(archive_error)?;
        let args=subject(workspace,&self.release,raw,&package.ids,&req.args["honey_id"])?;
        self.check(&pin)?;
        let result=call_source::read(&pin,&self.grant,&args,BUDGET);
        self.check(&pin)?;
        let excerpt=result.map_err(source_error)?;
        if excerpt.bytes.is_empty()||excerpt.bytes.len()>64*1024
            ||excerpt.start.checked_add(excerpt.bytes.len())!=Some(excerpt.end){
            return Err(Error::BadSource)
        }
        let mut reply=req.args.clone();
        reply["offset"]=Value::String(excerpt.start.to_string());
        reply["chunk"]=Value::String(STANDARD.encode(&excerpt.bytes));
        self.check(&pin)?;
        Ok(reply)
    }
}

fn binding(service:Arc<Service<Policy>>,repository:&str,release:&str,
    approved:std::collections::BTreeSet<[String;3]>)->Result<Binding,Error>{
    if approved.is_empty()||!service.policy.approved.contains_key(release){return Err(Error::Forbidden)}
    let grant=service.catalog.connect("desktop-call-source".into()).map_err(failure)?;
    let binding=Binding{service,repository:repository.into(),release:release.into(),grant,approved};
    // This approval is independent of public replay, which stays unchanged.
    binding.snapshot()?;
    Ok(binding)
}

pub(super) fn bind(service:Arc<Service<Policy>>,repository:&str,release:&str,
    approved:std::collections::BTreeSet<[String;3]>)->Result<SourceReader,Error>{
    let grant=binding(service,repository,release,approved)?;
    Ok(Arc::new(move|req|grant.read(req,Error::Forbidden)))
}

pub(super) fn authorized(service:Arc<Service<Policy>>,repository:&str,
    permits:&[crate::repository_sync::registry::CallPermit])->Result<Option<SourceReader>,Error>{
    if permits.is_empty(){return Ok(None)}
    let mut readers=std::collections::BTreeMap::new();
    for permit in permits{
        if service.policy.approved.get(&permit.release)!=Some(&permit.digest){
            return Err(Error::Forbidden)
        }
        let reader=binding(Arc::clone(&service),repository,&permit.release,
            permit.calls.iter().cloned().collect())?;
        readers.insert(permit.release.clone(),reader);
    }
    let repository=repository.to_owned();
    Ok(Some(Arc::new(move |request:&Request|{
        service.initial_policy()?;
        let release=request.args["release"].as_str().ok_or(Error::BadQuery)?;
        // Only a missing selector is local to the current view. A lost grant
        // or an invalid identity must still retire the connection.
        let Some(reader)=readers.get(release) else{
            validate(request,&service.policy.workspace,&repository,release)?;
            return Err(Error::NoRelease)
        };
        reader.read(request,Error::NoRelease)
    })))
}

#[cfg(test)]
mod tests{
    use super::*;
    use serde_json::json;

    #[test]
    fn exact_release_repository_and_r18_subject(){
        let n="18446744073709551619";
        let domain=[Nat::from(0),serde_json::from_str(n).unwrap(),Nat::from(2)];
        let honey=wire::handle("w","a","R18",&domain).unwrap();
        let mut req=Request{id:"1".into(),op:"call_source".into(),
            args:json!({"workspace":"w","repository":"r","release":"a","honey_id":honey,"args":["0",n,"2"]})};
        let parse=|req:&Request|{
            let raw=validate(req,"w","r","a")?;
            subject("w","a",raw,&domain,&req.args["honey_id"])
        };
        assert_eq!(parse(&req).unwrap(),domain);
        for (workspace,repository,release) in [("x","r","a"),("w","x","a"),("w","r","b")]{
            assert_eq!(validate(&req,workspace,repository,release),Err(Error::Forbidden));
        }
        for args in [json!([0,n,"2"]),json!(["00",n,"2"]),json!(["0",n]),json!(["0",n,"3"])]{
            req.args["args"]=args;
            assert_eq!(parse(&req),Err(Error::BadQuery));
        }
        req.args["args"]=json!(["2",n,"0"]);
        assert_eq!(parse(&req),Err(Error::ReplayMismatch));
        req.args["args"]=json!(["0",n,"2"]);
        req.args["honey_id"]=json!(wire::handle("w","a","R14",&domain).unwrap());
        assert_eq!(parse(&req),Err(Error::ReplayMismatch));
        req.args["object_id"]=json!("forged");
        assert_eq!(parse(&req),Err(Error::BadQuery));
    }
}
