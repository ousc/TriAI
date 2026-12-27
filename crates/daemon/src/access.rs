//! Connection-local grants. All transitions run under the workspace's short
//! coordination lock. Queue work with a Checked handle, never a copied ACL.
//! Recheck before starting a lease, resuming pages, and enqueueing each reply.
use crate::protocol::{Error, Permission, Request, Scope};
use crate::scheduler::{Client,Cost,Dispatch,Limits,Permit,Scheduler};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};
use triai_core::{
    plan::Plan,
    session::{Grant, Sessions},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Reader,
    Proposer,
    Manager,
}

#[derive(Clone)]
pub struct Policy {
    /// Assigned by the host for this authenticated endpoint; never supplied
    /// in a handshake or tool argument. Agent endpoints cannot be managers.
    pub role: Role,
    pub replay: bool,
}

impl Policy {
    fn permissions(&self) -> BTreeSet<Permission> {
        let mut rights = BTreeSet::from([Permission::Read]);
        match self.role {
            Role::Reader => {}
            Role::Proposer => {
                rights.insert(Permission::Propose);
            }
            Role::Manager => {
                rights.insert(Permission::Manage);
            }
        }
        if self.replay {
            rights.insert(Permission::Replay);
        }
        rights
    }
}

#[derive(Default)]
pub struct Authority {
    // A listener receives its own allowlist. Same-user CLI and desktop
    // connections must not inherit the same capabilities by default.
    policies: BTreeMap<(u32, String), Policy>,
    #[cfg(windows)]
    sid_policies:BTreeMap<(String,String),Policy>,
}

impl Authority {
    pub fn register(&mut self, uid: u32, workspace: String, policy: Policy) -> Result<(), Error> {
        if workspace.trim().is_empty() {
            return Err(Error::BadQuery);
        }
        self.policies.insert((uid, workspace), policy);
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn bind(
        &self,
        peer: &crate::instance::Peer,
        workspace: Option<&str>,
        sessions: &BTreeMap<String, Sessions>,
    ) -> Result<Access, Error> {
        self.open(peer.uid(), workspace, sessions)
    }

    /// Windows ACLs retain the complete account SID. There is no numeric
    /// fallback and a Unix uid registration cannot grant Windows access.
    #[cfg(windows)]
    pub fn register_sid(&mut self,sid:&str,workspace:String,policy:Policy)->Result<(),Error>{
        if !sid.starts_with("S-1-")||workspace.trim().is_empty(){return Err(Error::BadQuery)}
        self.sid_policies.insert((sid.to_owned(),workspace),policy);
        Ok(())
    }

    #[cfg(windows)]
    pub fn bind(&self,peer:&crate::instance::Peer,workspace:Option<&str>,sessions:&BTreeMap<String,Sessions>)->Result<Access,Error>{
        Self::resolve(&self.sid_policies,&peer.sid().to_owned(),workspace,sessions)
    }

    #[cfg(any(not(windows),test))]
    pub(crate) fn open(
        &self,
        uid: u32,
        workspace: Option<&str>,
        sessions: &BTreeMap<String, Sessions>,
    ) -> Result<Access, Error> {
        Self::resolve(&self.policies,&uid,workspace,sessions)
    }

    fn resolve<K:serde::Serialize+Eq>(
        policies:&BTreeMap<(K,String),Policy>, uid:&K,workspace:Option<&str>,
        sessions:&BTreeMap<String,Sessions>,
    )->Result<Access,Error>{
        let mut allowed = policies.iter().filter(|((owner, name), _)| {
            owner == uid && sessions.contains_key(name) && workspace.is_none_or(|w| w == name)
        });
        let ((_, name), policy) = allowed.next().ok_or(Error::Forbidden)?;
        if allowed.next().is_some() {
            return Err(Error::BadQuery);
        }
        let rights = policy.permissions();
        let scope = serde_json::to_string(&(uid, name, &rights)).map_err(|_| Error::Internal)?;
        Ok(Access {
            workspace: name.clone(),
            permissions: rights,
            grant: Some(sessions[name].connect(scope)),
            identity: Arc::new(()),
        })
    }
}

// Neither handle implements Debug: request bodies, credentials and source
// contents never appear in the rejection path.
pub struct Access {
    workspace: String,
    permissions: BTreeSet<Permission>,
    grant: Option<Grant>,
    identity: Arc<()>,
}
pub struct Checked {
    identity: Weak<()>,
    request: Request,
}

/// Own this queue under the same short lock as publication and revocation.
/// The caller allocates a connection-specific Client once at handshake.
pub struct Inbox {
    sessions:BTreeMap<Client,(Access,u32)>,
    ready:Scheduler<Checked>,
}

pub struct Running {
    client:Client,
    request:Checked,
    pub permit:Permit,
}
pub type Admission = Result<Running,(Client,String,Error)>;

impl Inbox {
    pub fn new(limits:Limits)->Result<Self,Error>{
        Ok(Self{sessions:BTreeMap::new(),ready:Scheduler::new(limits)?})
    }
    pub fn attach(&mut self,id:Client,access:Access,frame_limit:u32)->Result<(),Error>{
        if self.sessions.contains_key(&id){return Err(Error::DuplicateRequest)}
        if !(256..=crate::protocol::MAX_FRAME).contains(&frame_limit){return Err(Error::BadFrame)}
        self.sessions.insert(id,(access,frame_limit));
        Ok(())
    }
    pub fn submit(&mut self,id:Client,request:Request,cost:Cost,exists:impl Fn(&str,&str)->bool,plan:&Plan)->Result<(),Error>{
        let (access,limit)=self.sessions.get(&id).ok_or(Error::Forbidden)?;
        self.ready.submit(id,access.admit(request,exists,plan)?,cost,*limit)
    }
    pub fn dispatch(&mut self,now:std::time::Instant)->Option<Admission>{
        Some(match self.ready.dispatch(now)?{
            Dispatch::Expired{client,job}=>Err((client,job.request.id,Error::Timeout)),
            Dispatch::Run{client,job,permit}=>Ok(Running{client,request:job,permit}),
        })
    }
    pub fn checked<T>(&self,running:&Running,action:impl FnOnce(&Grant,Scope<'_>,&Request)->Result<T,Error>)->Result<T,Error>{
        let (access,_)=self.sessions.get(&running.client).ok_or(Error::Forbidden)?;
        running.permit.remaining(std::time::Instant::now())?;
        access.checked(&running.request,action)
    }
    pub fn disconnect(&mut self,client:Client)->Vec<String>{
        if let Some((mut access,_))=self.sessions.remove(&client){access.revoke();}
        self.ready.disconnect(client).into_iter().map(|job|job.request.id).collect()
    }
}

impl Access {
    pub fn workspace(&self) -> &str {
        &self.workspace
    }

    pub fn admit(
        &self,
        request: Request,
        exists: impl Fn(&str, &str) -> bool,
        plan: &Plan,
    ) -> Result<Checked, Error> {
        self.grant.as_ref().ok_or(Error::Forbidden)?;
        request.validate(&self.scope(), exists, plan)?;
        Ok(Checked {
            identity: Arc::downgrade(&self.identity),
            request,
        })
    }

    fn scope(&self) -> Scope<'_> {
        Scope {
            workspace: &self.workspace,
            permissions: &self.permissions,
        }
    }

    /// Use for short in-memory transitions only. A revoked session cannot be
    /// revived by granting the same permissions to a new connection.
    pub fn checked<T>(
        &self,
        handle: &Checked,
        action: impl FnOnce(&Grant, Scope<'_>, &Request) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let grant = self.grant.as_ref().ok_or(Error::Forbidden)?;
        if !handle.identity.ptr_eq(&Arc::downgrade(&self.identity)) {
            return Err(Error::Forbidden);
        }
        action(grant, self.scope(), &handle.request)
    }

    pub fn revoke(&mut self) {
        // Dropping the core grant invalidates even live leases and waiters.
        drop(self.grant.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};
    use triai_core::session::{Revision, Target};

    fn request(op: &str, args: serde_json::Value) -> Request {
        Request {
            id: "1".into(),
            op: op.into(),
            args,
        }
    }
    #[test]
    fn scope_resolution_and_role_matrix() {
        let plan = Plan::embedded().unwrap();
        let sessions = BTreeMap::from([
            ("a".into(), Sessions::default()),
            ("b".into(), Sessions::default()),
        ]);
        let mut acl = Authority::default();
        acl.register(
            1,
            "a".into(),
            Policy {
                role: Role::Proposer,
                replay: false,
            },
        )
        .unwrap();
        assert!(matches!(
            acl.open(2, None, &sessions),
            Err(Error::Forbidden)
        ));
        let agent = acl.open(1, None, &sessions).unwrap();
        assert_eq!(agent.workspace(), "a");
        acl.register(
            1,
            "b".into(),
            Policy {
                role: Role::Manager,
                replay: true,
            },
        )
        .unwrap();
        assert!(matches!(acl.open(1, None, &sessions), Err(Error::BadQuery)));
        let op = acl.open(1, Some("b"), &sessions).unwrap();
        agent
            .admit(request("context", json!({})), |_, _| true, &plan)
            .unwrap();
        agent
            .admit(
                request(
                    "propose",
                    json!({"workspace":"a","release":"r","proposal":"h"}),
                ),
                |_, _| true,
                &plan,
            )
            .unwrap();
        op.admit(
            request("init", json!({"workspace":"b","package":"p"})),
            |_, _| true,
            &plan,
        )
        .unwrap();
        for bad in [
            request("context", json!({"workspace":"b"})),
            request("context", json!({"permission":"manage"})),
            request("init", json!({"workspace":"a","package":"p"})),
            request(
                "explain",
                json!({"workspace":"a","release":"r","subject":{"honey_id":"h"},"view":"replay"}),
            ),
        ] {
            assert!(agent.admit(bad, |_, _| true, &plan).is_err())
        }
    }
    #[test]
    fn disconnect_removes_queue_and_blocks_late_delivery_after_reconnect(){
        let mut authority=Authority::default();
        authority.register(9,"w".into(),Policy{role:Role::Reader,replay:false}).unwrap();
        let sessions=BTreeMap::from([("w".into(),Sessions::default())]);
        let limits=crate::scheduler::Quota{queued:2,running:1,parallelism:1,bytes:256};
        let mut inbox=Inbox::new(Limits{global:limits,per_client:limits}).unwrap();
        let client=Client(1);
        inbox.attach(client,authority.open(9,None,&sessions).unwrap(),256).unwrap();
        let plan=Plan::embedded().unwrap();
        for id in ["one","two"]{
            let mut req=request("context",json!({}));
            req.id=id.into();
            inbox.submit(client,req,Cost{parallelism:1,bytes:256,deadline:Instant::now()+Duration::from_secs(30)},|_,_|true,&plan).unwrap();
        }
        let running=inbox.dispatch(Instant::now()).unwrap().unwrap();
        assert_eq!(inbox.checked(&running,|_,_,req|Ok(req.id.clone())),Ok("one".into()));
        assert_eq!(inbox.disconnect(client),["two"]);
        assert!(inbox.dispatch(Instant::now()).is_none());
        inbox.attach(client,authority.open(9,None,&sessions).unwrap(),256).unwrap();
        assert_eq!(inbox.checked::<()>(&running,|_,_,_|panic!()),Err(Error::Forbidden));
    }
    #[test]
    fn revoke_before_start_resume_and_delivery() {
        let mut ws = Sessions::default();
        let target = Target {
            generation: 1,
            fingerprint: "f".into(),
        };
        ws.observe(target.clone()).unwrap();
        ws.publish(
            None,
            Revision {
                id: "r".into(),
                target,
                rules: "triai/1".into(),
            },
        )
        .unwrap();
        let sessions = BTreeMap::from([("a".into(), ws)]);
        let mut authority = Authority::default();
        authority
            .register(
                1,
                "a".into(),
                Policy {
                    role: Role::Reader,
                    replay: false,
                },
            )
            .unwrap();
        let mut access = authority.open(1, None, &sessions).unwrap();
        let req = access
            .admit(
                request("context", json!({})),
                |_, _| true,
                &Plan::embedded().unwrap(),
            )
            .unwrap();
        let lease = access
            .checked(&req, |grant, _, _| {
                sessions["a"]
                    .open(grant, Some("r"), Instant::now() + Duration::from_secs(30))
                    .map_err(|_| Error::Forbidden)
            })
            .unwrap();
        let (task, _waiter) = access
            .checked(&req, |g, _, _| {
                lease
                    .start(
                        g,
                        triai_core::session::QueryKey {
                            canonical: "q".into(),
                            index_generation: 0,
                        },
                        Instant::now(),
                    )
                    .map_err(|_| Error::Forbidden)
            })
            .unwrap();
        access.revoke();
        assert!(task.should_stop(Instant::now()));
        let replacement = authority.open(1, None, &sessions).unwrap();
        for session in [&access, &replacement] {
            assert_eq!(
                session.checked::<()>(&req, |_, _, _| panic!()),
                Err(Error::Forbidden)
            );
        }
    }
}
