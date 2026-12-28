//! The call witness is an opaque archived selector. No offsets, paths,
//! credentials or arbitrary object IDs can enter through the WebView.
use super::{Error,Operation,Reply,Request,Response,Value};

fn natural(value:&Value)->bool{
    value.as_str().is_some_and(|s|s=="0" || (!s.is_empty() && !s.starts_with('0') &&
        s.bytes().all(|b|b.is_ascii_digit())))
}

pub(super) fn parse(frame:&Value,workspace:&str,repository:&str)->Reply<Operation>{
    let req:Request=serde_json::from_value(frame.clone()).map_err(|_|"BAD_FRAME")?;
    if req.op!="call_source" || !req.valid_id() ||
        !req.id.strip_prefix("source-").is_some_and(crate::policy::request_id){
        return Err("BAD_FRAME")
    }
    let fields=req.args.as_object().ok_or("BAD_FRAME")?;
    if req.args["workspace"]!=workspace || req.args["repository"]!=repository{
        return Err("FORBIDDEN")
    }
    if fields.len()!=5 || ["release","honey_id"].iter().any(|k|
        req.args[*k].as_str().is_none_or(|v|v.trim().is_empty() || v.chars().any(char::is_control))) ||
        !req.args["args"].as_array().is_some_and(|v|v.len()==3 && v.iter().all(natural)){
        return Err("BAD_FRAME")
    }
    Ok(Operation::Source(req))
}

/// Client::source validates the wire ID, canonical base64, decoded byte
/// limit and offset arithmetic. Match the complete selector again before
/// returning any of those bytes across the WebView boundary.
pub(super) fn output(req:&Request,reply:Result<Value,Error>)->Result<Response,Error>{
    let id=req.id.clone();
    match reply{
        Ok(result)=>{
            if !result.as_object().is_some_and(|v|v.len()==7) ||
                !result["offset"].as_str().is_some_and(super::decimal) ||
                !result["chunk"].as_str().is_some_and(|s|(4..=87_384).contains(&s.len()) && s.len()%4==0) ||
                req.args.as_object().ok_or(Error::BadFrame)?.iter().any(|(k,v)|result.get(k)!=Some(v)){
                return Err(Error::BadFrame)
            }
            Ok(Response::Success{id,result})
        }
        Err(e @ (Error::BadFrame|Error::BadProtocol))=>Err(e),
        Err(error)=>Ok(Response::Failure{id,error}),
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use serde_json::json;

    fn frame()->Value{
        json!({"id":"source-1","op":"call_source","args":{"workspace":"w","repository":"r",
            "release":"a","honey_id":"h","args":["0","1","18446744073709551616"]}})
    }

    #[test]
    fn only_archived_call_selectors_enter_the_source_channel(){
        let f=frame();
        assert!(matches!(parse(&f,"w","r"),Ok(Operation::Source(_))));
        assert!(!crate::policy::allows_operation("call_source"));
        assert!(super::super::parse(&f,"w","r").is_err());
        assert!(super::super::parse_task(&f,"w","r").is_err());
        assert!(matches!(parse(&f,"other","r"),Err("FORBIDDEN")));
        assert!(matches!(parse(&f,"w","other"),Err("FORBIDDEN")));
        for (k,value) in [
            ("path",json!("/tmp/a")),("object_id",json!("1")),("offset",json!("0")),
            ("release",json!(" ")),("honey_id",json!("a\n")),("args",json!(["0","1"])),
            ("args",json!(["0",1,"2"])),("args",json!(["0","01","2"])),
        ]{
            let mut other=f.clone();
            other["args"][k]=value;
            assert!(parse(&other,"w","r").is_err());
        }
        for id in ["source-0","source-01","task-1","sync-1"]{
            let mut other=f.clone();
            other["id"]=json!(id);
            assert!(parse(&other,"w","r").is_err());
        }
    }

    #[test]
    fn no_bytes_from_another_call_can_be_returned(){
        let req:Request=serde_json::from_value(frame()).unwrap();
        let mut result=req.args.clone();
        result["offset"]=json!("0");
        result["chunk"]=json!("YQ==");
        assert!(matches!(output(&req,Ok(result.clone())),Ok(Response::Success{..})));
        for k in ["workspace","repository","release","honey_id","args","offset","path"]{
            let mut invalid=result.clone();
            invalid[k]=json!("other");
            assert!(matches!(output(&req,Ok(invalid)),Err(Error::BadFrame)));
        }
    }

    #[test]
    fn bad_source_allows_retry_on_the_same_grant_until_revoked() {
        use super::super::{Binding, Repositories};
        let session = Repositories {
            #[cfg(installed_bootstrap)]
            portable: std::sync::OnceLock::new(),
            binding: Some(Binding {
                workspace: "w".into(), generation: "g".into(), repository: "r".into(), source: true, directory: false, publications: false,
            }),
            retired: std::sync::atomic::AtomicBool::new(false),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            port: None,
        };
        let grant = Some(("w", "g"));
        let attempt = |id: &str, reply: Result<Value, Error>| {
            assert!(session.source_enabled(grant));
            let mut f = frame();
            f["id"] = json!(id);
            let Operation::Source(req) = parse(&f, "w", session.granted(grant).unwrap()).unwrap()
                else { panic!("unexpected source operation") };
            serde_json::to_value(session.finish_exchange(output(&req, reply)).unwrap()).unwrap()
        };
        assert_eq!(attempt("source-1", Err(Error::BadSource)),
            json!({"id":"source-1","error":"BAD_SOURCE"}));
        let mut result = frame()["args"].clone();
        result["offset"] = json!("0");
        result["chunk"] = json!("YQ==");
        assert_eq!(attempt("source-2", Ok(result.clone())),
            json!({"id":"source-2","result":result}));
        assert_eq!(attempt("source-3", Err(Error::Forbidden)),
            json!({"id":"source-3","error":"FORBIDDEN"}));
        assert!(!session.source_enabled(grant));
        assert!(session.granted(grant).is_none());
    }
}
