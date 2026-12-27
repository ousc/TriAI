//! One bounded server-side select cursor, owned by the authenticated session.
//! Pin and enqueue under the workspace coordination lock. Evaluate and fetch
//! from the catalog outside that lock. Drop the pager on expiry/disconnect.
//! Handles identify a position only; they never substitute for the grant.
use crate::protocol::{Error, Permission, Request, Response, Scope, VERSION};
use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
use triai_core::{
    interpreter::EvalError,
    package::Nat,
    plan::Plan,
    query::{self, BoundQuery},
    session::{Grant, Sessions},
};
use triai_store::catalog::{self, Catalog, ReadLease};

/// All fields come from the negotiated connection and server, never JSON.
/// Context includes the selected target and other execution options.
pub struct Reader<'a> {
    pub grant: &'a Grant,
    pub scope: Scope<'a>,
    pub protocol: u16,
    pub context: &'a str,
    pub index_generation: u64,
}

impl Reader<'_> {
    fn authorize(&self, workspace: &str) -> Result<(), Error> {
        if self.protocol != VERSION {
            return Err(Error::BadProtocol);
        }
        if workspace.is_empty()
            || self.scope.workspace != workspace
            || !self.scope.permissions.contains(&Permission::Read)
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
}

fn store_error(error: catalog::Error) -> Error {
    match error {
        catalog::Error::Denied => Error::Forbidden,
        catalog::Error::NoRelease => Error::NoRelease,
        catalog::Error::Expired | catalog::Error::RulesChanged => Error::BadCursor,
        _ => Error::Internal,
    }
}

fn evaluation_error(error: query::Error<EvalError>) -> Error {
    match error {
        query::Error::NoRelease => Error::NoRelease,
        query::Error::BadQuery => Error::BadQuery,
        query::Error::Evaluation(EvalError::Budget) => Error::Timeout,
        query::Error::Evaluation(EvalError::InvalidBase) => Error::InvalidBase,
        query::Error::Evaluation(EvalError::InvalidRule) => Error::Internal,
    }
}

/// Counter is scoped to this daemon process. A restarted connection must
/// start with a cursor-free request and pass a fresh grant check.
fn next_id() -> Result<u64, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
        .map_err(|_| Error::Busy)
}

pub struct Pager<'a> {
    lease: ReadLease,
    workspace: String,
    context: String,
    generation: u64,
    plan: &'a Plan,
    query: Value,
    args: String,
    limit: usize,
    token: Option<String>,
    after: Option<Vec<Nat>>,
    step: Option<u64>,
}

/// Private fields ensure no result is delivered before reauthorization.
pub struct Pending {
    step: u64,
    response: Response,
    next: Option<(u64, String, Vec<Nat>)>,
}

impl<'a> Pager<'a> {
    /// The coordinator supplies the immutable plan and its rule version as
    /// one pair. Select requires an explicit release and never resolves Head.
    pub fn pin(
        sessions: &Sessions,
        reader: &Reader<'_>,
        request: &Request,
        rules: &str,
        plan: &'a Plan,
        expires: Instant,
    ) -> Result<Self, Error> {
        let workspace = request.args["workspace"].as_str().ok_or(Error::BadQuery)?;
        reader.authorize(workspace)?;
        let release = request.args["release"].as_str().ok_or(Error::BadQuery)?;
        let lease =
            ReadLease::pin(sessions, reader.grant, release, rules, expires).map_err(store_error)?;
        request.validate(&reader.scope, |_, r| r == release, plan)?;
        let query = &request.args["request"];
        if request.op != "query" || query["op"] != "select" {
            return Err(Error::BadQuery);
        }
        if query.get("cursor").is_some() {
            return Err(Error::BadCursor);
        }
        // Protocol validation restricts constants to canonical decimal strings.
        // Keep them as raw decimal tokens for core's arbitrary-precision parser.
        let args = query["args"]
            .as_array()
            .ok_or(Error::BadQuery)?
            .iter()
            .map(|v| v.as_str().unwrap_or("null"))
            .collect::<Vec<_>>()
            .join(",");
        Ok(Self {
            lease,
            workspace: workspace.to_owned(),
            context: reader.context.to_owned(),
            generation: reader.index_generation,
            plan,
            query: query.clone(),
            args: format!("[{args}]"),
            limit: query["limit"].as_u64().unwrap_or(100) as usize,
            token: None,
            after: None,
            step: Some(next_id()?),
        })
    }

    fn check(&self, reader: &Reader<'_>) -> Result<(&str, u64), Error> {
        reader.authorize(&self.workspace)?;
        let revision = self.lease.revision(reader.grant).map_err(store_error)?;
        if reader.context != self.context || reader.index_generation != self.generation {
            return Err(Error::BadCursor);
        }
        Ok((&revision.id, self.step.ok_or(Error::BadCursor)?))
    }

    pub fn compute(
        &self,
        reader: &Reader<'_>,
        request: &Request,
        store: &impl Catalog,
        budget: usize,
    ) -> Result<Pending, Error> {
        let (release, step) = self.check(reader)?;
        if request.args["release"] != release {
            return Err(Error::BadCursor);
        }
        request.validate(&reader.scope, |_, r| r == release, self.plan)?;
        let mut query = request.args["request"].clone();
        if request.op != "query" || query["cursor"].as_str() != self.token.as_deref() {
            return Err(Error::BadCursor);
        }
        query
            .as_object_mut()
            .ok_or(Error::BadQuery)?
            .remove("cursor");
        if query != self.query {
            return Err(Error::BadCursor);
        }
        let package = store.read(reader.grant, &self.lease).map_err(store_error)?;
        let bound = BoundQuery::new(release, Some(&package), self.plan, budget)
            .map_err(evaluation_error)?;
        let page = bound
            .select_page(
                self.query["relation"].as_str().ok_or(Error::BadQuery)?,
                &self.args,
                self.after.as_deref(),
                self.limit,
            )
            .map_err(evaluation_error)?;
        let rows: Vec<Vec<String>> = page
            .rows
            .iter()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect();
        let next = match page.next {
            Some(position) => {
                let id = next_id()?;
                Some((id, format!("p{id}"), position))
            }
            None => None,
        };
        let response = Response::Success {
            id: request.id.clone(),
            result: json!({"workspace": self.workspace, "release": release,
                "result":{"op":"select","rows":rows,
                "next_cursor":next.as_ref().map(|(_, token, _)|token)}}),
        };
        Ok(Pending {
            step,
            response,
            next,
        })
    }

    /// The callback must only enqueue, never perform blocking socket I/O.
    /// A full output queue leaves the old position valid for retry.
    pub fn enqueue(
        &mut self,
        reader: &Reader<'_>,
        pending: Pending,
        send: impl FnOnce(Response) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.check(reader)?.1 != pending.step {
            return Err(Error::BadCursor);
        }
        send(pending.response)?;
        match pending.next {
            Some((step, token, position)) => {
                self.step = Some(step);
                self.token = Some(token);
                self.after = Some(position);
            }
            None => {
                self.step = None;
                self.token = None;
                self.after = None;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, time::Duration};
    use triai_core::{
        package::Package,
        session::{Revision, Target},
    };
    use triai_store::catalog::Candidate;

    struct Fixture(Package);
    impl Catalog for Fixture {
        type Staged = ();
        fn stage(&self, _: &Grant, _: &[u8], _: Target, _: &str) -> catalog::Result<Candidate<()>> {
            unreachable!()
        }
        fn commit(&mut self, _: &Grant, _: Candidate<()>) -> catalog::Result<String> {
            unreachable!()
        }
        fn read(&self, grant: &Grant, lease: &ReadLease) -> catalog::Result<Package> {
            assert_eq!(lease.revision(grant)?.id, "a");
            Ok(self.0.clone())
        }
    }

    fn fixture() -> Fixture {
        let mut package = Package::parse(br#"{"schema":"triai/1","release":"a","parent":null,
          "ids":[0,1,2,3,4,10],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        for (branch, rev) in [(0, 2), (1, 2), (2, 3), (3, 10)] {
            package
                .rows
                .push(("refAt".into(), [0, branch, 1, rev].map(Nat::from).to_vec()));
        }
        for rev in [2, 3, 10] {
            package
                .rows
                .push(("treeOf".into(), [rev, 0].map(Nat::from).to_vec()));
        }
        Fixture(package)
    }

    fn publish(ws: &mut Sessions, id: &str, parent: Option<&str>, generation: u64) {
        let target = Target {
            generation,
            fingerprint: id.into(),
        };
        ws.observe(target.clone()).unwrap();
        ws.publish(
            parent,
            Revision {
                id: id.into(),
                rules: "triai/1".into(),
                target,
            },
        )
        .unwrap();
    }

    fn read<'a>(grant: &'a Grant, permissions: &'a BTreeSet<Permission>) -> Reader<'a> {
        Reader {
            grant,
            scope: Scope {
                workspace: "ws",
                permissions,
            },
            protocol: VERSION,
            context: "main",
            index_generation: 1,
        }
    }

    fn request() -> Request {
        Request {
            id: "1".into(),
            op: "query".into(),
            args: json!({
                "workspace":"ws","release":"a",
                "request":{"op":"select","relation":"R01","args":["0","1",null],"limit":1}
            }),
        }
    }

    #[test]
    fn pages_remain_pinned_and_advance_only_after_enqueue() {
        let mut ws = Sessions::default();
        publish(&mut ws, "a", None, 1);
        let grant = ws.connect("read".into());
        let permissions = BTreeSet::from([Permission::Read]);
        let reader = read(&grant, &permissions);
        let plan = Plan::embedded().unwrap();
        let store = fixture();
        let mut req = request();
        let mut cursor = Pager::pin(
            &ws,
            &reader,
            &req,
            "triai/1",
            &plan,
            Instant::now() + Duration::from_secs(60),
        )
        .unwrap();
        publish(&mut ws, "b", Some("a"), 2);
        assert!(!ws.retire("a"));
        let expected = BoundQuery::new("a", Some(&store.0), &plan, 100_000)
            .unwrap()
            .select("R01", "[0,1,null]")
            .unwrap();
        let pending = cursor.compute(&reader, &req, &store, 100_000).unwrap();
        assert_eq!(
            cursor.enqueue(&reader, pending, |_| Err(Error::Busy)),
            Err(Error::Busy)
        );
        let mut all = Vec::<Vec<String>>::new();
        for n in 0..3 {
            let pending = cursor.compute(&reader, &req, &store, 100_000).unwrap();
            cursor
                .enqueue(&reader, pending, |reply| {
                    let Response::Success { result, .. } = reply else {
                        panic!()
                    };
                    assert_eq!(result["release"], "a");
                    let body = &result["result"];
                    all.extend(
                        serde_json::from_value::<Vec<Vec<String>>>(body["rows"].clone()).unwrap(),
                    );
                    assert_eq!(body["next_cursor"].is_null(), n == 2);
                    req.args["request"]["cursor"] = body["next_cursor"].clone();
                    Ok(())
                })
                .unwrap();
            if n == 0 {
                req.args["request"]["limit"] = json!(2);
                assert!(matches!(
                    cursor.compute(&reader, &req, &store, 100_000),
                    Err(Error::BadCursor)
                ));
                req.args["request"]["limit"] = json!(1);
            }
        }
        assert_eq!(all.len(), 3);
        assert_eq!(
            all,
            expected
                .iter()
                .map(|row| row.iter().map(ToString::to_string).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );
        assert!(matches!(
            cursor.compute(&reader, &req, &store, 100_000),
            Err(Error::BadCursor)
        ));
        drop(cursor);
        assert!(ws.retire("a"));
    }

    #[test]
    fn reject_wrong_grant_expiry_context_and_revoke_before_delivery() {
        let mut ws = Sessions::default();
        publish(&mut ws, "a", None, 1);
        let grant = ws.connect("read".into());
        let other = ws.connect("read".into());
        let permissions = BTreeSet::from([Permission::Read]);
        let reader = read(&grant, &permissions);
        let plan = Plan::embedded().unwrap();
        let store = fixture();
        let req = request();
        let expires = Instant::now() + Duration::from_secs(60);
        let mut bad = request();
        bad.args["release"] = json!("missing");
        bad.args["request"] = json!({});
        assert!(matches!(
            Pager::pin(&ws, &reader, &bad, "triai/1", &plan, expires),
            Err(Error::NoRelease)
        ));
        assert!(matches!(
            Pager::pin(&ws, &reader, &req, "triai/1", &plan, Instant::now()),
            Err(Error::BadCursor)
        ));
        assert!(matches!(
            Pager::pin(&ws, &reader, &req, "other", &plan, expires),
            Err(Error::BadCursor)
        ));
        let mut cursor = Pager::pin(&ws, &reader, &req, "triai/1", &plan, expires).unwrap();
        let mut wrong = read(&grant, &permissions);
        wrong.protocol += 1;
        assert!(matches!(
            cursor.compute(&wrong, &req, &store, 100_000),
            Err(Error::BadProtocol)
        ));
        wrong.protocol = VERSION;
        wrong.index_generation += 1;
        assert!(matches!(
            cursor.compute(&wrong, &req, &store, 100_000),
            Err(Error::BadCursor)
        ));
        assert!(matches!(
            cursor.compute(&read(&other, &permissions), &req, &store, 100_000),
            Err(Error::Forbidden)
        ));
        let pending = cursor.compute(&reader, &req, &store, 100_000).unwrap();
        ws.revoke(&grant);
        assert_eq!(
            cursor.enqueue(&reader, pending, |_| panic!()),
            Err(Error::Forbidden)
        );
    }
}
