//! One explicitly approved review queue per private desktop window. Never
//! inherit an actor from the request, a repository grant or a previous window.
use super::{
    Error, LocalInput, LocalOutput, MAX_CURSORS, PAGE_SIZE, Permission, Policy, Request, Scope,
    Service, TTL, Viewer, failure, import, random_token,
};
use crate::review::{Actor, Proposal, persistent::{Rebuild, Session, Submission}};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::Instant,
};
use triai_store::catalog::Catalog;
use triai_core::{package::EvidenceVerifier, session::Grant};

const MAX_CONFIG: u64 = 64 * 1024;

fn valid(s: &str) -> bool {
    s.len() <= 4096 && !s.trim().is_empty() && !s.chars().any(char::is_control)
}

fn hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PolicyFile {
    workspace: String,
    release: String,
    digest: String,
    revision: String,
    reviewer: Option<String>,
    import_sha256: Option<String>,
    #[serde(default)]
    withdrawals: BTreeMap<String,String>,
}

#[derive(PartialEq, Eq)]
struct Permit {
    policy: PolicyFile,
    stamp: (u64, u64, i64, i64),
}

impl Permit {
    fn read<V>(service: &Service<V>) -> Result<Self, Error> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(service.root.join("reviews.json"))
            .map_err(|_| Error::Forbidden)?;
        let meta = file.metadata().map_err(|_| Error::Forbidden)?;
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o7777 != 0o600
            || meta.uid() != rustix::process::geteuid().as_raw() || meta.len() > MAX_CONFIG
        {
            return Err(Error::Forbidden);
        }
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG + 1).read_to_end(&mut bytes).map_err(|_| Error::Forbidden)?;
        if bytes.len() as u64 != meta.len() {
            return Err(Error::Forbidden);
        }
        let policy: PolicyFile = serde_json::from_slice(&bytes).map_err(|_| Error::Forbidden)?;
        if !valid(&policy.workspace) || !valid(&policy.release) || !valid(&policy.revision)
            || policy.workspace != service.policy.workspace || !hex(&policy.digest)
            || service.policy.approved.get(&policy.release) != Some(&policy.digest)
            || policy.reviewer.as_deref().is_some_and(|id| !valid(id))
            || policy.import_sha256.as_deref().is_some_and(|id| !hex(id))
        {
            return Err(Error::Forbidden);
        }
        Ok(Self { policy, stamp: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()) })
    }

    fn check<V>(&self, service: &Service<V>) -> Result<(), Error> {
        if Self::read(service)? != *self {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
}

fn ticket(policy: &PolicyFile, reviewer: &str, proposal: &str, accept: bool) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(&(
        "review-decision/1", &policy.workspace, &policy.release, &policy.revision,
        reviewer, proposal, accept,
    )).map_err(|_| Error::Internal)
}

impl<V: EvidenceVerifier + Send + Sync> Service<V> {
    /// Trusted host only. The server-issued management scope and live catalog
    /// grant stay outside the wire protocol. This reads the durable outbox
    /// without importing proposals, claiming jobs or authorizing publication.
    /// Deduplicate by job_id and separately authorize the full decision bytes.
    pub fn review_rebuilds(
        &self,
        grant: &Grant,
        scope: &Scope<'_>,
        release: &str,
        revision: &str,
    ) -> Result<Vec<(Submission, Rebuild)>, Error> {
        if scope.workspace != self.policy.workspace || !scope.permissions.contains(&Permission::Manage) {
            return Err(Error::Forbidden);
        }
        self.authorize(grant)?;
        let permit = Permit::read(self)?;
        let policy = &permit.policy;
        let reviewer = policy.reviewer.as_deref().ok_or(Error::Forbidden)?;
        if release != policy.release {
            return Err(Error::Forbidden);
        }
        if revision != policy.revision {
            return Err(Error::StaleParent);
        }
        let lease = self.catalog.pin(grant, release, super::RULES, Instant::now() + TTL)
            .map_err(failure)?;
        let check = || {
            self.authorize(grant)?;
            permit.check(self)?;
            lease.revision(grant).map_err(failure)?;
            Ok::<(), Error>(())
        };
        check()?;
        let package = self.catalog.read(grant, &lease).map_err(failure)?;
        if package.release != release || package.schema != super::RULES || !self.policy.allows(&package) {
            return Err(Error::Forbidden);
        }
        drop(package);
        check()?;
        let (dir, heads) = import::paths(&self.root, scope.workspace, release)?;
        let session = Session::open(&dir, &heads, scope.workspace, release, revision,
            Actor::Human(reviewer), &self.plan)?;
        let mut jobs = session.rebuilds(scope)?;
        jobs.retain(|(_, job)| job.decision.reviewer == reviewer);
        for (_, job) in &jobs {
            let vote = &job.decision;
            if job.original != ticket(policy, reviewer, &vote.proposal, vote.accept)? {
                return Err(Error::ReplayMismatch);
            }
        }
        check()?;
        Ok(jobs)
    }
}

struct Position {
    digest: [u8; 32],
    offset: usize,
    expires: Instant,
}

pub(super) struct Window {
    permit: Option<Permit>,
    positions: BTreeMap<String, Position>,
}

fn vote(value: &str) -> Result<(&str, Option<bool>), Error> {
    match value.split_once(':') {
        Some((id, action @ ("confirm" | "reject"))) if hex(id) => Ok((id, Some(action == "confirm"))),
        Some((id, "withdraw")) if hex(id) => Ok((id, None)),
        _ => Err(Error::BadQuery),
    }
}

impl Window {
    pub(super) fn bind(service: &Service<Policy>) -> Self {
        // A missing or invalid opt-in only disables the review operations.
        Self { permit: Permit::read(service).ok(), positions: BTreeMap::new() }
    }

    pub(super) fn check(&self, service: &Service<Policy>) -> Result<(), Error> {
        self.permit.as_ref().ok_or(Error::Forbidden)?.check(service)
    }

    pub(super) fn input(&self, service: &Service<Policy>, request: &Request) -> Result<LocalInput, Error> {
        self.check(service)?;
        let policy = &self.permit.as_ref().ok_or(Error::Forbidden)?.policy;
        if request.args["release"] != policy.release || request.args["workspace"] != policy.workspace {
            return Err(Error::Forbidden);
        }
        if request.op == "review_decide" {
            if policy.reviewer.is_none() {
                return Err(Error::Forbidden);
            }
            vote(request.args["decision"].as_str().ok_or(Error::BadQuery)?)?;
        } else if request.op != "review_queue" {
            return Err(Error::Forbidden);
        }
        let rights = BTreeSet::from([Permission::Manage]);
        let scope = Scope { workspace: &policy.workspace, permissions: &rights };
        request.local_input(&scope, |_, release| release == policy.release, &service.plan)
    }

    pub(super) fn handle(
        &mut self, service: &Service<Policy>, viewer: &Viewer<'_, Policy>, input: LocalInput, now: Instant,
    ) -> Result<(LocalOutput, Instant), Error> {
        let permit = self.permit.as_ref().ok_or(Error::Forbidden)?;
        let policy = &permit.policy;
        self.positions.retain(|_, position| position.expires > now);
        let previous = match &input {
            LocalInput::ReviewQueue { cursor: Some(token), .. } => {
                Some(self.positions.remove(token).ok_or(Error::BadCursor)?)
            }
            LocalInput::ReviewQueue { .. } => None,
            LocalInput::ReviewDecide { revision, .. } if revision == &policy.revision => None,
            LocalInput::ReviewDecide { .. } => return Err(Error::StaleParent),
            _ => return Err(Error::Forbidden),
        };
        let expires = previous.as_ref().map_or(now + TTL, |pos| pos.expires);
        let lease = viewer.catalog.pin(viewer.grant, &policy.release, viewer.rules, expires)
            .map_err(failure)?;
        let check = || {
            (viewer.authorize)()?;
            permit.check(service)?;
            lease.revision(viewer.grant).map_err(failure)?;
            Ok(())
        };
        check()?;
        let package = viewer.catalog.read(viewer.grant, &lease).map_err(failure)?;
        if package.release != policy.release || package.schema != viewer.rules
            || !service.policy.allows(&package)
        {
            return Err(Error::Forbidden);
        }
        check()?;
        let rights = BTreeSet::from([Permission::Manage]);
        let scope = Scope { workspace: &policy.workspace, permissions: &rights };
        let (dir, heads) = import::paths(&service.root, &policy.workspace, &policy.release)?;
        let output = match input {
            LocalInput::ReviewQueue { workspace, release, cursor } => {
                if let Some(digest) = &policy.import_sha256 {
                    import::proposals(&service.root, &workspace, &release, &policy.revision,
                        digest, &service.plan, &check)?;
                }
                check()?;
                let rows = Session::read_candidates(&dir, &heads, &workspace, &release,
                    &policy.revision, &service.plan, &scope)?;
                page(&mut self.positions, policy, &rows, previous, cursor.as_deref(), expires)?
            }
            LocalInput::ReviewDecide { workspace, release, revision, decision } => {
                let reviewer = policy.reviewer.as_deref().ok_or(Error::Forbidden)?;
                let (proposal, accept) = vote(&decision)?;
                let mut session = Session::open(&dir, &heads, &workspace, &release, &revision,
                    Actor::Human(reviewer), &service.plan)?;
                // The persistent writer also calls check before switching its protected head.
                let job_id = match (accept,policy.withdrawals.get(proposal)) {
                    (Some(accept),None) => session.decide(&scope,proposal,accept,
                        ticket(policy,reviewer,proposal,accept)?,&check)?,
                    (None,Some(previous)) => session.withdraw(&scope,proposal,previous,&package,&check)?,
                    _ => return Err(Error::Forbidden),
                };
                self.positions.clear();
                LocalOutput::ReviewDecide { job_id }
            }
            _ => return Err(Error::Forbidden),
        };
        check()?;
        Ok((output, expires))
    }
}

fn page(
    positions: &mut BTreeMap<String, Position>,
    policy: &PolicyFile,
    rows: &[(String, Proposal, String)],
    previous: Option<Position>,
    old_token: Option<&str>,
    expires: Instant,
) -> Result<LocalOutput, Error> {
    // A vote or newly staged item must not move the position of an existing page.
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, rows).map_err(|_| Error::Internal)?;
    let digest: [u8; 32] = hash.finalize().into();
    let offset = match previous {
        Some(p) if p.digest == digest && p.offset < rows.len() => p.offset,
        Some(_) => return Err(Error::BadCursor),
        None => 0,
    };
    let end = (offset + PAGE_SIZE).min(rows.len());
    let mut candidates = Vec::with_capacity(end - offset);
    for (proposal, row, status) in &rows[offset..end] {
        if !hex(proposal) || row.revision != policy.revision
            || [&row.task, &row.fragment, &row.claim, &row.item].iter().any(|s| !valid(s))
            || !matches!(status.as_str(), "pending" | "confirmed" | "rejected" | "conflict" | "withdrawn")
        {
            return Err(Error::BadSource);
        }
        let mut candidate=serde_json::json!({
            "proposal":proposal, "revision":row.revision, "fragment":row.fragment,
            "claim":row.claim, "item":row.item, "task":row.task, "status":status,
            "writable":policy.reviewer.is_some() && status == "pending",
        });
        if let Some(previous)=policy.withdrawals.get(proposal) {
            candidate["withdrawal"]=serde_json::Value::String(previous.clone());
        }
        candidates.push(candidate.to_string());
    }
    let next_cursor = if end < rows.len() {
        if positions.len() >= MAX_CURSORS {
            return Err(Error::Busy);
        }
        let token = random_token()?;
        if positions.contains_key(&token) || old_token == Some(token.as_str()) {
            return Err(Error::Internal);
        }
        positions.insert(token.clone(), Position { digest, offset: end, expires });
        Some(token)
    } else {
        None
    };
    Ok(LocalOutput::ReviewQueue { release: policy.release.clone(), candidates, next_cursor })
}
