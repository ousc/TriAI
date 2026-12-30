//! Local protocol v1. A length-prefixed Hello precedes all other frames.
//! Identity comes from the authenticated local peer, never from request data.
//! Package, patch, log and proposal fields are opaque handles to staged content:
//! the envelope never converts package integers through a JSON floating point value.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use triai_core::plan::Plan;

pub mod local;

pub const VERSION: u16 = 1;
pub const MAX_FRAME: u32 = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Error {
    BadProtocol,
    BadFrame,
    DuplicateRequest,
    Unauthorized,
    Forbidden,
    NoRelease,
    BadQuery,
    BadCursor,
    IndexNotReady,
    Busy,
    Timeout,
    Cancelled,
    BadPackage,
    BadSource,
    InvalidBase,
    StaleParent,
    DuplicateRelease,
    ReplayMismatch,
    Internal,
}
impl Error {
    /// Automatic retry only for reads that were refused before execution.
    pub fn retryable(self, permission: Permission) -> bool {
        permission == Permission::Read && matches!(self, Self::Busy | Self::IndexNotReady)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Read,
    Replay,
    Propose,
    Manage,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub protocol: u16,
    pub max_frame: u32,
}
impl Hello {
    pub fn negotiate(self, authenticated: bool) -> Result<Self, Error> {
        if !authenticated {
            return Err(Error::Unauthorized);
        }
        if self.protocol != VERSION {
            return Err(Error::BadProtocol);
        }
        if self.max_frame < 256 {
            return Err(Error::BadFrame);
        }
        Ok(Self {
            protocol: VERSION,
            max_frame: self.max_frame.min(MAX_FRAME),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub permission: Permission,
    pub input: Vec<String>,
    pub required: Vec<String>,
    pub output: Vec<String>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub protocol: u16,
    pub errors: Vec<Error>,
    pub operations: BTreeMap<String, Operation>,
}
pub static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../protocol.json")).expect("checked local protocol catalog")
});

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: String,
    pub op: String,
    pub args: Value,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Response {
    Success { id: String, result: Value },
    Failure { id: String, error: Error },
}
impl Response {
    pub fn id(&self) -> &str {
        match self {
            Self::Success { id, .. } | Self::Failure { id, .. } => id,
        }
    }
}

/// A server-issued grant for one resolved workspace. Only context may omit
/// workspace and then only after resolving an unambiguous grant.
pub struct Scope<'a> {
    pub workspace: &'a str,
    pub permissions: &'a BTreeSet<Permission>,
}
fn nonempty(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}
fn decimal(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s == "0" || (!s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()))
    })
}
fn fields(v: &Value, required: &[&str], allowed: &[&str]) -> bool {
    v.as_object().is_some_and(|m| {
        required.iter().all(|k| m.contains_key(*k))
            && m.keys().all(|k| allowed.contains(&k.as_str()))
    })
}
fn paging(v: &Value) -> bool {
    v.get("limit")
        .is_none_or(|n| n.as_u64().is_some_and(|n| (1..=100).contains(&n)))
        && v.get("cursor").is_none_or(nonempty)
}
fn relation(plan: &Plan, name: &Value, len: usize) -> bool {
    name.as_str().is_some_and(|s| {
        s.len() == 3
            && s.starts_with('R')
            && s[1..].bytes().all(|c| c.is_ascii_digit())
            && ("R01"..="R85").contains(&s)
            && plan.arity(s) == Some(len)
    })
}
fn expression(v: &Value, depth: u32, slots: u64, p: &Plan) -> bool {
    if depth > 128 {
        return false;
    }
    let Some((tag, x)) = v.as_array().and_then(|a| a.split_first()) else {
        return false;
    };
    match (tag.as_str(), x) {
        (Some("atom"), [name, args @ ..]) => {
            relation(p, name, args.len())
                && args.iter().all(|a| {
                    decimal(a)
                        || a.as_array().is_some_and(|t| {
                            t.len() == 2
                                && t[0] == "var"
                                && t[1].as_u64().is_some_and(|n| n < slots)
                        })
                })
        }
        (Some("both" | "either"), [a, b]) => {
            expression(a, depth + 1, slots, p) && expression(b, depth + 1, slots, p)
        }
        (Some("absent" | "witness"), [a]) => {
            expression(a, depth + 1, slots + u64::from(tag == "witness"), p)
        }
        _ => false,
    }
}
fn atom(v: &Value, p: &Plan, select: bool) -> bool {
    v["args"].as_array().is_some_and(|a| {
        relation(p, &v["relation"], a.len())
            && a.iter().all(|x| decimal(x) || (select && x.is_null()))
    })
}
fn query(v: &Value, p: &Plan) -> bool {
    match v["op"].as_str() {
        Some("ask") => fields(v, &["query"], &["op", "query"]) && expression(&v["query"], 0, 0, p),
        Some("document_relations") => fields(v, &["op"], &["op", "limit", "cursor"]) && paging(v),
        Some("source_symbols") => {
            fields(v, &["op"], &["op", "entity", "limit", "cursor"])
                && v.get("entity").is_none_or(|e| decimal(e) && e.as_str().is_some_and(|s| s.len() <= 128))
                && paging(v)
        }
        Some("select") => {
            fields(
                v,
                &["relation", "args"],
                &["op", "relation", "args", "limit", "cursor"],
            ) && atom(v, p, true)
                && paging(v)
        }
        _ => false,
    }
}
impl Request {
    pub fn valid_id(&self) -> bool {
        !self.id.trim().is_empty() && self.id.len() <= 128 && !self.id.chars().any(char::is_control)
    }
    pub fn validate(
        &self,
        scope: &Scope<'_>,
        exists: impl Fn(&str, &str) -> bool,
        plan: &Plan,
    ) -> Result<(), Error> {
        if !self.valid_id() {
            return Err(Error::BadFrame);
        }
        let op = CATALOG.operations.get(&self.op).ok_or(Error::BadQuery)?;
        let a = &self.args;
        if !scope.permissions.contains(&op.permission)
            || scope.workspace.is_empty()
            || a.get("workspace").is_some_and(|w| w != scope.workspace)
            || (self.op == "explain"
                && a["view"] == "replay"
                && !scope.permissions.contains(&Permission::Replay))
        {
            return Err(Error::Forbidden);
        }
        for r in ["release", "other_release"]
            .iter()
            .filter_map(|k| a.get(*k).and_then(Value::as_str))
        {
            if !exists(scope.workspace, r) {
                return Err(Error::NoRelease);
            }
        }
        let args = a.as_object().ok_or(Error::BadQuery)?;
        if !op.required.iter().all(|key| args.contains_key(key)) || !paging(a) {
            return Err(Error::BadQuery);
        }
        for (k, v) in args {
            if !op.input.contains(k)
                || !match k.as_str() {
                    "run" | "send" | "change" | "target" | "symbol" | "declaration" => decimal(v),
                    "after" | "offset" | "length" => decimal(v),
                    "limit" | "cursor" => true,
                    "mode" => matches!(v.as_str(), Some("exact" | "text" | "vector" | "hybrid")),
                    "direction" => matches!(v.as_str(), Some("incoming" | "outgoing")),
                    "scope" => matches!(v.as_str(), Some("direct" | "reachable")),
                    "view" => matches!(v.as_str(), Some("summary" | "replay")),
                    "subject" => {
                        (fields(v, &["honey_id"], &["honey_id"]) && nonempty(&v["honey_id"]))
                            || (fields(v, &["relation", "args"], &["relation", "args"])
                                && atom(v, plan, false))
                    }
                    "request" => query(v, plan),
                    "request_id" => nonempty(v) && v != &self.id,
                    _ => nonempty(v),
                }
            {
                return Err(Error::BadQuery);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn check(op: &str, args: Value) -> Result<(), Error> {
        let p = Plan::embedded().unwrap();
        Request {
            id: "1".into(),
            op: op.into(),
            args,
        }
        .validate(
            &Scope {
                workspace: "fixture",
                permissions: &BTreeSet::from([Permission::Read, Permission::Replay]),
            },
            |_, r| r == "demo-attach",
            &p,
        )
    }
    #[test]
    fn handshake() {
        assert_eq!(
            Hello {
                protocol: 2,
                max_frame: 1024
            }
            .negotiate(true)
            .unwrap_err(),
            Error::BadProtocol
        );
        assert_eq!(
            Hello {
                protocol: 1,
                max_frame: 1024
            }
            .negotiate(false)
            .unwrap_err(),
            Error::Unauthorized
        );
        assert_eq!(
            Hello {
                protocol: 1,
                max_frame: u32::MAX
            }
            .negotiate(true)
            .unwrap()
            .max_frame,
            MAX_FRAME
        );
        assert_eq!(CATALOG.protocol, VERSION);
        assert!(Error::Busy.retryable(Permission::Read));
        assert!(!Error::Busy.retryable(Permission::Manage));
    }
    #[test]
    fn examples() {
        let samples: Vec<Value> =
            serde_json::from_str(include_str!("../../../integrations/v1/requests.json")).unwrap();
        for sample in samples {
            let req = &sample["request"]["params"];
            let op = req["name"]
                .as_str()
                .unwrap()
                .strip_prefix("triai_")
                .unwrap();
            check(op, req["arguments"].clone()).unwrap();
            let response = Response::Success {
                id: "1".into(),
                result: sample["expected"].clone(),
            };
            let decoded: Response =
                serde_json::from_slice(&serde_json::to_vec(&response).unwrap()).unwrap();
            assert!(matches!(decoded,Response::Success{result,..} if result==sample["expected"]));
        }
        let invalid: Vec<Value> =
            serde_json::from_str(include_str!("../../../integrations/v1/invalid.json")).unwrap();
        for sample in invalid {
            assert!(
                check(
                    sample["name"]
                        .as_str()
                        .unwrap()
                        .strip_prefix("triai_")
                        .unwrap(),
                    sample["arguments"].clone()
                )
                .is_err()
            )
        }
    }
    #[test]
    fn ordered_validation() {
        let mut a = json!({"workspace":"fixture","release":"missing","request":{"op":"select","relation":"R86","args":[null],"limit":101}});
        assert_eq!(check("query", a.clone()), Err(Error::NoRelease));
        a["release"] = json!("demo-attach");
        assert_eq!(check("query", a.clone()), Err(Error::BadQuery));
        a["request"] = json!({"op":"select","relation":"R01","args":["9007199254740993",null,null],"cursor":"opaque","limit":100});
        check("query", a.clone()).unwrap();
        a["request"]["limit"] = json!(101);
        assert_eq!(check("query", a.clone()), Err(Error::BadQuery));
        a["workspace"] = json!("other");
        assert_eq!(check("query", a), Err(Error::Forbidden));
        assert_eq!(check("commit", json!({})), Err(Error::Forbidden));
    }
}

impl Request {
    /// Decode a non-tool operation after checking its workspace and grant.
    pub fn local_input(
        &self,
        scope: &Scope<'_>,
        exists: impl Fn(&str, &str) -> bool,
        plan: &Plan,
    ) -> Result<local::LocalInput, Error> {
        self.validate(scope, exists, plan)?;
        serde_json::from_value(serde_json::json!({"op":self.op,"data":self.args}))
            .map_err(|_| Error::BadQuery)
    }

    pub fn local_reply(&self, response: Response) -> Result<local::LocalOutput, Error> {
        if self.id != response.id() || !self.valid_id() {
            return Err(Error::BadFrame);
        }
        let result = match response {
            Response::Failure { error, .. } => return Err(error),
            Response::Success { result, .. } => result,
        };
        let fields = &CATALOG
            .operations
            .get(&self.op)
            .ok_or(Error::BadFrame)?
            .output;
        if !fields.iter().all(|field| result.get(field).is_some())
            || ["release", "other_release"].iter().any(|k| {
                fields.iter().any(|field|field==*k) && self.args
                    .get(*k)
                    .is_some_and(|value| result.get(*k) != Some(value))
            })
            || result.get("sequence").is_some_and(|v| !decimal(v))
        {
            return Err(Error::BadFrame);
        }
        serde_json::from_value(serde_json::json!({"op":self.op,"data":result}))
            .map_err(|_| Error::BadFrame)
    }
}

#[cfg(test)]
mod local_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_local_pair() {
        let pair: Value = serde_json::from_str(include_str!("../local-pair.json")).unwrap();
        let req: Request = serde_json::from_value(pair["request"].clone()).unwrap();
        let plan = Plan::embedded().unwrap();
        let permissions = BTreeSet::from([Permission::Read]);
        let grant = Scope {
            workspace: "fixture",
            permissions: &permissions,
        };
        let input = req.local_input(&grant, |_, _| true, &plan).unwrap();
        assert!(matches!(input, local::LocalInput::JobEvents { after, .. } if after == req.id));
        let decode = |v| req.local_reply(serde_json::from_value(v).unwrap());
        let output = decode(pair["reply"].clone()).unwrap();
        assert!(
            matches!(output, local::LocalOutput::JobEvents { sequence, .. }
            if sequence == "90071992547409931234568")
        );
        for (field, value) in [("sequence", json!(99)), ("unexpected", json!(true))] {
            let mut bad = pair["reply"].clone();
            bad["result"][field] = value;
            assert_eq!(decode(bad).unwrap_err(), Error::BadFrame);
        }
        assert_eq!(
            decode(json!({"id":"wrong","error":"BUSY"})).unwrap_err(),
            Error::BadFrame
        );
        let bad = Request {
            id: "1".into(),
            op: "propose".into(),
            args: json!({"workspace":"fixture","release":"r","proposal":"p"}),
        };
        assert_eq!(
            bad.local_input(&grant, |_, _| true, &plan).unwrap_err(),
            Error::Forbidden
        );
    }
}
