//! A read-only projection fed from committed catalog records. A build target
//! may move without moving the published head. History cursors are held by
//! the connection and never recompute their upper bound from the live Head.
use crate::protocol::{
    Error, Permission, Scope,
    local::{LocalInput, LocalOutput},
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
use triai_core::session::{Grant, Sessions, Target};
use triai_store::catalog::{self, ReadLease};

#[cfg(feature = "native")]
pub mod native;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Unknown,
    Partial,
    Complete,
}

#[derive(Debug, Clone)]
pub struct Summary {
    pub release: String,
    pub rules: String,
    pub target: Target,
    pub repositories: u64,
    pub coverage: Coverage,
    pub failures: u64,
    pub candidates: u64,
    pub index_ready: bool,
}

impl Summary {
    fn output(&self, head: &str, published: &Target, desired: Option<&Target>) -> LocalOutput {
        let summary = serde_json::json!({
            "active_release":head,
            "published_generation":published.generation.to_string(),
            "target_generation":desired.map(|t|t.generation.to_string()),
            "pending":desired.is_some_and(|t|t!=published),
            "rule_version":self.rules,"repositories":self.repositories.to_string(),
            "coverage":self.coverage,"failures":self.failures.to_string(),
            "candidates":self.candidates.to_string(),"index_ready":self.index_ready
        });
        LocalOutput::Overview {
            release: self.release.clone(),
            summary: summary.to_string(),
        }
    }
}

pub struct Overview {
    workspace: String,
    order: Vec<String>,
    records: BTreeMap<String, Summary>,
    desired: Option<Target>,
}

pub struct Viewer<'a> {
    pub scope: Scope<'a>,
    pub grant: &'a Grant,
    pub sessions: &'a Sessions,
}

fn auth_error(error: catalog::Error) -> Error {
    match error {
        catalog::Error::NoRelease => Error::NoRelease,
        catalog::Error::Expired | catalog::Error::RulesChanged => Error::BadCursor,
        _ => Error::Forbidden,
    }
}

impl Viewer<'_> {
    fn authorize(&self, workspace: &str, expected: &str) -> Result<(), Error> {
        if workspace.is_empty()
            || workspace != expected
            || workspace != self.scope.workspace
            || !self.scope.permissions.contains(&Permission::Read)
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
    fn pin(&self, s: &Summary, expires: Instant) -> Result<ReadLease, Error> {
        let lease = ReadLease::pin(self.sessions, self.grant, &s.release, &s.rules, expires)
            .map_err(auth_error)?;
        if lease.revision(self.grant).map_err(auth_error)?.target != s.target {
            return Err(Error::BadCursor);
        }
        Ok(lease)
    }
}

impl Overview {
    pub fn new(workspace: String) -> Self {
        Self {
            workspace,
            order: Vec::new(),
            records: BTreeMap::new(),
            desired: None,
        }
    }
    /// Caller supplies the verified parent chain, never uncommitted input.
    pub fn append(&mut self, parent: Option<&str>, summary: Summary) -> Result<(), Error> {
        if self.order.last().map(String::as_str) != parent {
            return Err(Error::StaleParent);
        }
        if summary.release.is_empty() || summary.rules.trim().is_empty() {
            return Err(Error::BadPackage);
        }
        if self.records.contains_key(&summary.release) {
            return Err(Error::DuplicateRelease);
        }
        self.order.push(summary.release.clone());
        self.records.insert(summary.release.clone(), summary);
        Ok(())
    }
    pub fn observe(&mut self, target: Target) -> Result<(), Error> {
        if self
            .desired
            .as_ref()
            .is_some_and(|old| old != &target && old.generation >= target.generation)
        {
            return Err(Error::StaleParent);
        }
        self.desired = Some(target);
        Ok(())
    }
    pub fn set_index(
        &mut self,
        release: &str,
        rules: &str,
        target: &Target,
        ready: bool,
    ) -> Result<(), Error> {
        let summary = self.records.get_mut(release).ok_or(Error::NoRelease)?;
        if summary.rules != rules || summary.target != *target {
            return Err(Error::StaleParent);
        }
        summary.index_ready = ready;
        Ok(())
    }

    pub fn overview(
        &self,
        viewer: &Viewer<'_>,
        request: LocalInput,
        expires: Instant,
    ) -> Result<LocalOutput, Error> {
        let LocalInput::Overview { workspace, release } = request else {
            return Err(Error::BadQuery);
        };
        viewer.authorize(&workspace, &self.workspace)?;
        let s = self.records.get(&release).ok_or(Error::NoRelease)?;
        let lease = viewer.pin(s, expires)?;
        let head = self
            .order
            .last()
            .and_then(|id| self.records.get(id))
            .ok_or(Error::NoRelease)?;
        let output=s.output(&head.release,&head.target,self.desired.as_ref());
        lease.revision(viewer.grant).map_err(auth_error)?;
        Ok(output)
    }

    pub fn pin_history(
        &self,
        viewer: &Viewer<'_>,
        limit: usize,
        expires: Instant,
    ) -> Result<History, Error> {
        viewer.authorize(viewer.scope.workspace, &self.workspace)?;
        if !(1..=100).contains(&limit) {
            return Err(Error::BadQuery);
        }
        let id = self.order.last().ok_or(Error::NoRelease)?;
        let lease = viewer.pin(&self.records[id], expires)?;
        Ok(History {
            workspace: self.workspace.clone(),
            lease,
            limit,
            upper: self.order.len(),
            remaining: self.order.len(),
            cursor: None,
        })
    }
}

pub struct History {
    workspace: String,
    lease: ReadLease,
    upper: usize,
    remaining: usize,
    limit: usize,
    cursor: Option<String>,
}

impl History {
    /// Both the connection grant and the original catalog prefix must match.
    pub fn page(
        &mut self,
        view: &Overview,
        viewer: &Viewer<'_>,
        input: LocalInput,
    ) -> Result<LocalOutput, Error> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let LocalInput::History { workspace, cursor } = input else {
            return Err(Error::BadQuery);
        };
        viewer.authorize(&workspace, &self.workspace)?;
        let revision = self.lease.revision(viewer.grant).map_err(auth_error)?;
        if self.remaining == 0
            || self.cursor != cursor
            || view.workspace != self.workspace
            || view.order.get(self.upper - 1) != Some(&revision.id)
        {
            return Err(Error::BadCursor);
        }
        let start = self.remaining.saturating_sub(self.limit);
        let releases = view.order[start..self.remaining]
            .iter()
            .rev()
            .cloned()
            .collect();
        let next_cursor = if start == 0 {
            None
        } else {
            let n = NEXT
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| Error::Busy)?;
            Some(format!("h{n}"))
        };
        self.lease.revision(viewer.grant).map_err(auth_error)?;
        self.cursor = next_cursor.clone();
        self.remaining = start;
        Ok(LocalOutput::History {
            releases,
            next_cursor,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, time::Duration};
    use triai_core::session::Revision;
    fn append(
        ws: &mut Sessions,
        v: &mut Overview,
        generation: u64,
        id: &str,
        parent: Option<&str>,
    ) {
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
                target: target.clone(),
            },
        )
        .unwrap();
        v.observe(target.clone()).unwrap();
        v.append(
            parent,
            Summary {
                release: id.into(),
                rules: "triai/1".into(),
                target,
                repositories: 3,
                coverage: Coverage::Unknown,
                failures: 1,
                candidates: u64::MAX,
                index_ready: false,
            },
        )
        .unwrap();
    }
    #[test]
    fn registry_overview_and_history_use_pinned_sessions() {
        use crate::{
            coverage::{Caller, Registry},
            protocol::Request,
        };
        use serde_json::{Value, json};
        use triai_core::plan::Plan;

        struct Host {
            sessions: Sessions,
            grant: Grant,
            view: Overview,
            history: Option<History>,
            plan: Plan,
        }
        fn handle(host: &mut Host, scope: &Scope<'_>, req: &Request) -> Result<Value, Error> {
            let input = req.local_input(scope, |w,id| w==host.view.workspace && host.view.records.contains_key(id), &host.plan)?;
            let viewer = Viewer {
                scope: Scope {workspace:scope.workspace,permissions:scope.permissions},
                grant: &host.grant,
                sessions:&host.sessions,
            };
            let expires=Instant::now()+Duration::from_secs(60);
            let reply=match &input {
                LocalInput::Overview{..}=>host.view.overview(&viewer,input,expires)?,
                LocalInput::History{cursor,..}=>{
                    if cursor.is_none() {
                        host.history=Some(host.view.pin_history(&viewer,1,expires)?);
                    }
                    host.history.as_mut().ok_or(Error::BadCursor)?.page(&host.view,&viewer,input)?
                }
                _=>return Err(Error::BadQuery),
            };
            Ok(serde_json::to_value(reply).map_err(|_|Error::BadFrame)?["data"].clone())
        }
        let mut sessions=Sessions::default();
        let mut view=Overview::new("w".into());
        append(&mut sessions,&mut view,1,"a",None);
        append(&mut sessions,&mut view,2,"b",Some("a"));
        let mut host=Host {
            grant:sessions.connect("overview".into()),
            sessions,view,history:None,plan:Plan::embedded().unwrap(),
        };
        let plan=Plan::embedded().unwrap();
        let mut registry=Registry::<Host>::catalog().unwrap();
        let page=Caller::Desktop("overview");
        let read=Scope{workspace:"w",permissions:&BTreeSet::from([Permission::Read])};
        let denied=Scope{workspace:"w",permissions:&BTreeSet::new()};
        let send=|r:&mut Registry<Host>, h:&mut Host, caller,scope:&Scope<'_>,req:&Request| {
            let releases=h.view.order.clone();
            r.dispatch(h,caller,scope,req,&plan,|w,id|w=="w"&&releases.iter().any(|r|r==id))
        };
        let overview=Request{id:"overview".into(),op:"overview".into(),args:json!({"workspace":"w","release":"a"})};
        let mut history=Request{id:"history".into(),op:"history".into(),args:json!({"workspace":"w"})};
        for (op,req,name) in [("overview",&overview,"Overview::overview"),("history",&history,"Overview::pin_history / History::page")] {
            registry.register(op,handle,name).unwrap();
            for (caller,scope) in [(Caller::Agent,&read),(Caller::Desktop("compare"),&read),(page,&denied)] {
                assert!(matches!(send(&mut registry,&mut host,caller,scope,req),Err(Error::Forbidden)));
            }
        }
        assert!(registry.report().all(|r|r.observed.is_empty()));
        assert!(host.history.is_none());
        let response=send(&mut registry,&mut host,page,&read,&overview).unwrap();
        let LocalOutput::Overview{release,summary}=overview.local_reply(response).unwrap() else {panic!()};
        assert_eq!(release,"a");
        let body:Value=serde_json::from_str(&summary).unwrap();
        assert_eq!(body["active_release"],"b");
        assert_eq!(body["published_generation"],"2");
        assert_eq!(body["repositories"],"3");

        let response=send(&mut registry,&mut host,page,&read,&history).unwrap();
        let LocalOutput::History{releases,next_cursor}=history.local_reply(response).unwrap() else {panic!()};
        assert_eq!(releases,["b"]);
        history.id="page2".into();
        history.args["cursor"]=json!(next_cursor.unwrap());
        append(&mut host.sessions,&mut host.view,3,"c",Some("b"));
        let owner=std::mem::replace(&mut host.grant,host.sessions.connect("overview".into()));
        assert!(matches!(send(&mut registry,&mut host,page,&read,&history),Err(Error::Forbidden)));
        host.grant=owner;
        let response=send(&mut registry,&mut host,page,&read,&history).unwrap();
        let LocalOutput::History{releases,next_cursor}=history.local_reply(response).unwrap() else {panic!()};
        assert_eq!(releases,["a"]);
        assert_eq!(next_cursor,None);
        host.sessions.revoke(&host.grant);
        assert!(matches!(send(&mut registry,&mut host,page,&read,&overview),Err(Error::Forbidden)));
        let consumers=registry.consumers();
        let observed:Vec<_>=consumers[&page].iter().filter(|e|e.observed).map(|e|e.op).collect();
        assert_eq!(observed,["history","overview"]);
        println!("{}", registry.export().unwrap());
    }

    #[test]
    fn pending_target_does_not_replace_active_release_or_expand_history() {
        let mut ws = Sessions::default();
        let mut view = Overview::new("w".into());
        append(&mut ws, &mut view, 1, "a", None);
        append(&mut ws, &mut view, 2, "b", Some("a"));
        view.observe(Target {
            generation: 3,
            fingerprint: "c".into(),
        })
        .unwrap();
        let rights = BTreeSet::from([Permission::Read]);
        let grant = ws.connect("scope".into());
        let expires = Instant::now() + Duration::from_secs(60);
        let history = |cursor| LocalInput::History {
            workspace: "w".into(),
            cursor,
        };
        let viewer = Viewer {
            grant: &grant,
            sessions: &ws,
            scope: Scope {
                workspace: "w",
                permissions: &rights,
            },
        };
        let LocalOutput::Overview { summary, .. } = view
            .overview(
                &viewer,
                LocalInput::Overview {
                    workspace: "w".into(),
                    release: "b".into(),
                },
                expires,
            )
            .unwrap()
        else {
            panic!()
        };
        let body: serde_json::Value = serde_json::from_str(&summary).unwrap();
        assert_eq!(body["coverage"], "unknown");
        assert_eq!(body["active_release"], "b");
        assert_eq!(body["pending"], true);
        assert_eq!(body["candidates"], u64::MAX.to_string());
        let mut cursor = view.pin_history(&viewer, 1, expires).unwrap();
        let LocalOutput::History {
            releases,
            next_cursor,
        } = cursor.page(&view, &viewer, history(None)).unwrap()
        else {
            panic!()
        };
        assert_eq!(releases, ["b"]);
        append(&mut ws, &mut view, 3, "c", Some("b"));
        let other = ws.connect("scope".into());
        let foreign = Viewer {
            grant: &other,
            sessions: &ws,
            scope: Scope {
                workspace: "w",
                permissions: &rights,
            },
        };
        assert!(matches!(
            cursor.page(&view, &foreign, history(next_cursor.clone())),
            Err(Error::Forbidden)
        ));
        let owner = Viewer {
            grant: &grant,
            sessions: &ws,
            scope: Scope {
                workspace: "w",
                permissions: &rights,
            },
        };
        let LocalOutput::History {
            releases,
            next_cursor,
        } = cursor.page(&view, &owner, history(next_cursor)).unwrap()
        else {
            panic!()
        };
        assert_eq!(releases, ["a"]);
        assert_eq!(next_cursor, None);
    }
}
