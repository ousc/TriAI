//! Shared MCP/CLI read-only dispatch. The daemon always rechecks the live
//! grant. The host supplies this session's routing allowlist, never the model.
mod changes;
mod discovery;
pub mod evidence;
mod symbols;

use crate::client::{Client, ClientError, TOOLS};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
};
use triai_core::plan::Plan;
use triai_daemon::protocol::{CATALOG, Error, Permission, Request, Scope};

pub trait Exchange {
    fn send(&mut self, op: &str, args: Value) -> Result<Value, ClientError>;
}
impl<S: Read + Write> Exchange for Client<S> {
    fn send(&mut self, op: &str, args: Value) -> Result<Value, ClientError> {
        self.call(op, args)
    }
}

pub struct Tools {
    plan: Plan,
    grants: BTreeMap<String, BTreeSet<Permission>>,
    pinned: BTreeMap<String, String>,
}
const BAD: ClientError = ClientError::Protocol(Error::BadFrame);
fn decimal(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s == "0" || (!s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()))
    })
}
fn text(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}
fn shape(v: &Value, n: usize) -> bool {
    v.as_object().is_some_and(|o| o.len() == n)
}
fn page(args: &Value, out: &Value) -> bool {
    let c = &out["next_cursor"];
    out.get("next_cursor").is_some() && (c.is_null() || (text(c) && args.get("cursor") != Some(c)))
}
impl Tools {
    pub(crate) fn resolve(
        connection: &mut impl Exchange,
        args: Value,
    ) -> Result<Value, ClientError> {
        let valid = args
            .as_object()
            .is_some_and(|fields| fields.iter().all(|(k, v)| k == "release" && text(v)));
        if !valid {
            return Err(ClientError::Tool(Error::BadQuery));
        }
        let result = connection.send("context", args.clone())?;
        let fields = &CATALOG.operations.get("context").ok_or(BAD)?.output;
        if !shape(&result, fields.len())
            || !fields.iter().all(|k| result.get(k).is_some())
            || !text(&result["workspace"])
            || !text(&result["release"])
            || args
                .get("release")
                .is_some_and(|release| *release != result["release"])
            || !discovery::valid("context", &args, &result)
        {
            return Err(BAD);
        }
        Ok(result)
    }
    pub fn new(grants: BTreeMap<String, BTreeSet<Permission>>) -> Result<Self, ClientError> {
        Ok(Self {
            plan: Plan::embedded().map_err(|_| ClientError::Protocol(Error::Internal))?,
            grants,
            pinned: BTreeMap::new(),
        })
    }
    pub fn call(
        &mut self,
        connection: &mut impl Exchange,
        name: &str,
        mut args: Value,
    ) -> Result<Value, ClientError> {
        let invalid = ClientError::Tool(Error::BadQuery);
        let op = name.strip_prefix("triai_").unwrap_or(name);
        if !TOOLS.contains(&op) || !args.is_object() {
            return Err(invalid);
        }
        let workspace = match args.get("workspace") {
            Some(value) => value.as_str().ok_or(invalid)?.to_owned(),
            None if op == "context" && self.grants.len() == 1 => {
                self.grants.keys().next().ok_or(invalid)?.clone()
            }
            _ => return Err(invalid),
        };
        let permissions = self
            .grants
            .get(&workspace)
            .ok_or(ClientError::Tool(Error::Forbidden))?;
        if op == "context" {
            args["workspace"] = Value::String(workspace.clone());
            if args.get("release").is_none() {
                if let Some(pin) = self.pinned.get(&workspace) {
                    args["release"] = Value::String(pin.clone());
                }
            }
        }
        let request = Request {
            id: "validate".into(),
            op: op.into(),
            args,
        };
        if let Err(error) = request.validate(
                &Scope {
                    workspace: &workspace,
                    permissions,
                },
                |_, _| true,
                &self.plan,
            ) {
            // The local shape check cannot know which releases exist. On an
            // invalid expression, check the exact version before reporting a
            // syntax error. Unknown envelope fields (including assertions of
            // authority) must fail locally without even a context lookup.
            if error == Error::BadQuery && matches!(op, "query" | "explain")
                && text(&request.args["workspace"]) && text(&request.args["release"])
                && CATALOG.operations.get(op).is_some_and(|spec|
                    request.args.as_object().is_some_and(|args|
                        args.keys().all(|key| spec.input.contains(key))))
            {
                let scope = serde_json::json!({
                    "workspace": workspace,
                    "release": request.args["release"],
                });
                let context = connection.send("context", scope.clone())?;
                let fields = &CATALOG.operations.get("context").ok_or(BAD)?.output;
                if !shape(&context, fields.len())
                    || !fields.iter().all(|key| context.get(key).is_some())
                    || context["workspace"] != scope["workspace"]
                    || context["release"] != scope["release"]
                    || !discovery::valid("context", &scope, &context)
                {
                    return Err(BAD);
                }
            }
            return Err(ClientError::Tool(error));
        }
        let args = &request.args;
        let out = connection.send(op, args.clone())?;
        let fields = &CATALOG.operations.get(op).ok_or(BAD)?.output;
        if !shape(&out, fields.len())
            || !fields.iter().all(|k| out.get(k).is_some())
            || out["workspace"] != workspace
            || !text(&out["release"])
            || args.get("release").is_some_and(|r| r != &out["release"])
        {
            return Err(BAD);
        }
        if let Some(items) = out.get("items") {
            let items = items.as_array().ok_or(BAD)?;
            if !page(args, &out)
                || items.len() > args["limit"].as_u64().unwrap_or(100) as usize
                || !matches!(
                    out["coverage"].as_str(),
                    Some("complete" | "partial" | "unknown")
                )
            {
                return Err(BAD);
            }
        }
        let valid = match op {
            "context" | "search" => discovery::valid(op, args, &out),
            "references" | "calls" => symbols::valid(op, args, &out),
            "trace" | "impact" => changes::valid(op, &out),
            "query" | "explain" => evidence::valid(op, args, &out, &self.plan),
            _ => false,
        };
        if !valid {
            return Err(BAD);
        }
        if op == "context" {
            // An explicit read of another revision does not move the session default.
            self.pinned
                .entry(workspace)
                .or_insert(out["release"].as_str().ok_or(BAD)?.to_owned());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    pub(super) struct Stub(pub Vec<(String, Value)>, pub Value);
    impl Exchange for Stub {
        fn send(&mut self, op: &str, args: Value) -> Result<Value, ClientError> {
            self.0.push((op.into(), args));
            Ok(self.1.clone())
        }
    }
    pub(super) fn session() -> Tools {
        Tools::new(BTreeMap::from([(
            "fixture".into(),
            BTreeSet::from([Permission::Read]),
        )]))
        .unwrap()
    }
    #[test]
    fn packaged_requests_use_typed_dispatch_and_refuse_extra_authority() {
        let mut tools = session();
        let pairs: Vec<Value> =
            serde_json::from_str(include_str!("../../../../integrations/v1/requests.json"))
                .unwrap();
        for pair in pairs {
            let params = &pair["request"]["params"];
            let mut stub = Stub(vec![], pair["expected"].clone());
            let name = params["name"].as_str().unwrap();
            let mut args = params["arguments"].clone();
            assert_eq!(
                tools.call(&mut stub, name, args.clone()).unwrap(),
                pair["expected"]
            );
            args["authorized"] = json!(true);
            assert!(tools.call(&mut stub, name, args).is_err());
            assert_eq!(stub.0.len(), 1);
        }
    }
}
