//! Private publication search. No new MCP operation, raw object handle or
//! client-supplied byte interval is accepted.
use crate::protocol::{Error, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub const OP: &str = "publication_search";

pub(crate) fn origin(s: &str) -> bool { matches!(s, "code" | "document" | "runtime") }
fn key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}
pub(crate) fn name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 4096 && !s.contains('\u{fffd}') && !s.chars().any(char::is_control)
}
pub(crate) fn excerpt(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 4096 && !s.contains('\u{fffd}')
        && !s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub workspace: String,
    pub release: String,
    pub text: String,
    pub mode: String,
    pub repository: Option<String>,
    pub origin: Option<String>,
    pub cursor: Option<String>,
}

pub fn parse(req: &Request, workspace: &str) -> Result<Query, Error> {
    if req.op != OP || req.args["workspace"] != workspace { return Err(Error::Forbidden); }
    if !req.args.is_object() || req.args.as_object().is_some_and(|a| a.values().any(Value::is_null)) {
        return Err(Error::BadQuery);
    }
    let query: Query = serde_json::from_value(req.args.clone()).map_err(|_| Error::BadQuery)?;
    if !name(&query.workspace) || !name(&query.release) || !name(&query.text) || query.text.len() > 512
        || !matches!(query.mode.as_str(), "exact" | "hybrid")
        || query.repository.as_deref().is_some_and(|s| !name(s))
        || query.origin.as_deref().is_some_and(|s| !origin(s)) { return Err(Error::BadQuery); }
    if query.cursor.as_deref().is_some_and(|s| !key(s)) { return Err(Error::BadCursor); }
    Ok(query)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hit {
    pub workspace: String,
    pub release: String,
    pub repository: String,
    pub origin: String,
    pub entity: String,
    pub fragment: String,
    pub label: String,
    pub excerpt: String,
    pub reason: String,
    pub score: f64,
    pub channel: String,
    #[serde(skip_serializing_if="Option::is_none")]
    pub generation: Option<String>,
}

fn channels(q:&Query, value:&Value) -> bool {
    if value.as_object().is_none_or(|o| o.len()!=2) {return false}
    for channel in ["text","vector"] {
        let Some(index)=value.get(channel) else{return false};
        if index.is_null() {continue}
        if q.mode!="hybrid" || index["workspace"]!=q.workspace || index["release"]!=q.release
            || index.as_object().is_none_or(|o|o.len()!=if channel=="text"{5}else{8})
            || ["generation","tokenizer","chunker"].iter().any(|&k|!index[k].as_str().is_some_and(name))
            || channel=="vector" && (!index["model"].as_str().is_some_and(name)
                || !index["distance"].as_str().is_some_and(name)
                || !index["dimensions"].as_u64().is_some_and(|d|(1..=9007199254740991).contains(&d)))
        {return false}
    }
    true
}

pub fn checked(req: &Request, value: Value, repository: &str) -> Result<Value, Error> {
    let q = parse(req, req.args["workspace"].as_str().ok_or(Error::BadFrame)?)?;
    if value.as_object().is_none_or(|fields| fields.len() != 6)
        || value["workspace"] != q.workspace || value["release"] != q.release
        || !channels(&q,&value["channels"])
        || value["coverage"] != "partial" && !(value["coverage"]=="unknown"
            && value["items"].as_array().is_some_and(Vec::is_empty) && value["next_cursor"].is_null())
        || value.get("next_cursor").is_none()
    { return Err(Error::BadFrame); }
    let items = value["items"].as_array().ok_or(Error::BadFrame)?;
    if items.len() > 10 || (!value["next_cursor"].is_null() && (items.len() != 10
        || value["next_cursor"].as_str().is_none_or(|s| !key(s) || q.cursor.as_deref() == Some(s)))) {
        return Err(Error::BadFrame);
    }
    let mut seen = BTreeSet::new();
    for item in items {
        let h: Hit = serde_json::from_value(item.clone()).map_err(|_| Error::BadFrame)?;
        if h.workspace != q.workspace || h.release != q.release || h.repository != repository
            || !name(repository) || q.repository.as_ref().is_some_and(|r| r != &h.repository)
            || !origin(&h.origin) || q.origin.as_ref().is_some_and(|s| s != &h.origin)
            || h.entity.is_empty() || (h.entity.len() > 1 && h.entity.starts_with('0'))
            || !h.entity.bytes().all(|b| b.is_ascii_digit()) || !key(&h.fragment)
            || !name(&h.label) || !name(&h.reason) || !excerpt(&h.excerpt)
            || !h.score.is_finite() || h.score<=0.0
            || match h.channel.as_str() {
                "exact"=>!h.excerpt.contains(q.text.as_str()) || h.score!=1.0 || item.get("generation").is_some(),
                ch @ ("text"|"vector")=>h.generation.is_none()
                    || h.generation.as_deref()!=value["channels"][ch]["generation"].as_str(),
                _=>true,
            }
            || !seen.insert(h.fragment) { return Err(Error::BadFrame); }
    }
    Ok(value)
}
