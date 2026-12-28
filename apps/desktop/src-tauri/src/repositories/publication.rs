//! The publication session owns the repository, reviewer identity and leases.
//! The WebView may select an existing proposal, never supply an actor or path.
use super::{Error, LocalInput, Operation, Reply, Request, Response, Value, task_output};
use triai_daemon::repository_sync::port::search;

fn name(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn hex_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn decision(value: &str) -> bool {
    value.split_once(':').is_some_and(|(proposal, verdict)| {
        hex_id(proposal) && matches!(verdict, "confirm" | "reject" | "withdraw")
    })
}

fn symbol_id(value: &str) -> bool {
    value == "0" || ((1..=128).contains(&value.len()) && !value.starts_with('0')
        && value.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn parse(frame: &Value, workspace: &str, _: &str) -> Reply<Operation> {
    let req: Request = serde_json::from_value(frame.clone()).map_err(|_| "BAD_FRAME")?;
    if !matches!(req.op.as_str(), "overview" | "history" | "symbol" | "compare"
        | "review_queue" | "review_decide" | search::OP) || !req.valid_id()
        || !req.id.strip_prefix("publication-").is_some_and(crate::policy::request_id)
    {
        return Err("BAD_FRAME");
    }
    if req.args["workspace"] != workspace { return Err("FORBIDDEN"); }
    if req.op == search::OP {
        search::parse(&req,workspace).map_err(|_|"BAD_FRAME")?;
        return Ok(Operation::Publication(req));
    }
    let tagged = serde_json::json!({"op": &req.op, "data": &req.args});
    let input: LocalInput = serde_json::from_value(tagged.clone()).map_err(|_| "BAD_FRAME")?;
    // The first page omits cursor. Reject explicit null and all extra fields.
    if serde_json::to_value(&input).map_err(|_| "BAD_FRAME")? != tagged {
        return Err("BAD_FRAME");
    }
    match input {
        LocalInput::Overview { release, .. } if name(&release) => {}
        LocalInput::History { cursor, .. } if cursor.as_deref().is_none_or(hex_id) => {}
        LocalInput::Symbol { release, symbol, .. } if name(&release) && symbol_id(&symbol) => {}
        LocalInput::Compare { release, other_release, cursor, .. }
            if name(&release) && name(&other_release) && cursor.as_deref().is_none_or(hex_id) => {}
        LocalInput::ReviewQueue { release, cursor, .. }
            if name(&release) && cursor.as_deref().is_none_or(hex_id) => {}
        LocalInput::ReviewDecide { release, revision, decision: vote, .. }
            if name(&release) && name(&revision) && decision(&vote) => {}
        _ => return Err("BAD_FRAME"),
    }
    Ok(Operation::Publication(req))
}

pub(super) fn output(req: &Request, reply: Result<Value, Error>) -> Result<Response, Error> {
    if req.op == search::OP {
        return match reply {
            Ok(result)=>Ok(Response::Success{id:req.id.clone(),result}),
            Err(e @ (Error::BadFrame | Error::BadProtocol))=>Err(e),
            Err(error)=>Ok(Response::Failure{id:req.id.clone(),error}),
        };
    }
    // The port checked the wire ID and operation-specific payload.
    // local_reply checks the schema and both pinned releases before IPC.
    let output = reply.and_then(|result| {
        req.local_reply(Response::Success { id: req.id.clone(), result })
    });
    let reply=task_output(req.id.clone(), &req.op, output)?;
    #[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
    let reply=crate::honey_file::annotate(req,reply);
    #[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
    let reply=crate::honey_file::enrich_symbol(req,reply);
    #[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
    let reply=crate::honey_file::enrich_history(req,reply);
    Ok(reply)
}
