//! Private descriptor only. The installed host supplies every identity except
//! the virtual directory name and a one-use, connection-local cursor.
use super::{DEADLINE, Error, Grant, Instant, Policy, RULES, Request, Service, TTL, failure, random_token};
use crate::repository_sync::port::DirectoryReader;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, mpsc},
    thread,
};
use triai_core::workspace::snapshot::Publication;
use triai_store::catalog::{self, directory::{Cursor, Directory}};

mod authorization;

pub(super) fn authorized(
    service: Arc<Service<Policy>>,
    repository: &str,
) -> Result<Option<DirectoryReader>, Error> {
    authorization::open(service, repository)
}

struct Query {
    path: String,
    cursor: Option<String>,
}

fn validate(req: &Request, workspace: &str, repository: &str, release: &str) -> Result<Query, Error> {
    let a = &req.args;
    if req.op != "list_directory" || a["workspace"] != workspace
        || a["repository"] != repository || a["release"] != release
    {
        return Err(Error::Forbidden);
    }
    let number = req.id.strip_prefix("directory-").ok_or(Error::BadFrame)?;
    if !req.valid_id() || number.is_empty() || number.len() > 118 || number.starts_with('0')
        || !number.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(Error::BadFrame);
    }
    if a.as_object().is_none_or(|fields| fields.len() != 5) {
        return Err(Error::BadQuery);
    }
    let path = a["path"].as_str().ok_or(Error::BadQuery)?;
    if path.len() > 4096 || (!path.is_empty() && path.split('/').any(|part| {
        matches!(part, "" | "." | "..") || part.len() > 255 || part.eq_ignore_ascii_case(".git")
            || part.contains(['\\', ':', '\u{fffd}']) || part.chars().any(char::is_control)
    })) {
        return Err(Error::BadQuery);
    }
    let cursor = match a.get("cursor") {
        Some(Value::Null) => None,
        Some(Value::String(token)) if token.len() == 64 &&
            token.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) => Some(token.clone()),
        _ => return Err(Error::BadCursor),
    };
    Ok(Query { path: path.into(), cursor })
}

struct Binding {
    service: Arc<Service<Policy>>,
    repository: String,
    publication: Publication,
    commit: String,
    grant: Grant,
}

impl Drop for Binding {
    fn drop(&mut self) {
        let _ = self.service.catalog.revoke(&self.grant);
    }
}

type Positions = BTreeMap<String, (String, Cursor)>;
type Reply = Result<Value, Error>;
type Job = (Query, mpsc::SyncSender<Reply>);

impl Binding {
    fn open(&self, expires: Instant) -> Result<catalog::snapshot::Snapshot, Error> {
        self.service.authorize(&self.grant)?;
        let pin = self.service.catalog.snapshot(
            &self.grant, &self.publication.release, RULES, expires,
        ).map_err(failure)?;
        let package = pin.package(&self.grant).map_err(failure)?;
        if package.schema != RULES || package.release != self.publication.release
            || !self.service.policy.allows(package)
        {
            return Err(Error::Forbidden);
        }
        Ok(pin)
    }

    fn page(&self, view: &Directory<'_>, positions: &mut Positions, query: Query) -> Reply {
        self.service.authorize(&self.grant)?;
        let cursor = match query.cursor {
            Some(token) => {
                if positions.get(&token).is_none_or(|(path, _)| path != &query.path) {
                    return Err(Error::BadCursor);
                }
                Some(positions.remove(&token).ok_or(Error::BadCursor)?.1)
            }
            None => {
                // A fresh first page retires abandoned cursors for this path.
                positions.retain(|_, (path, _)| path != &query.path);
                None
            }
        };
        let page = view.list(&query.path, cursor.as_ref(), 64).map_err(failure)?;
        let entries: Vec<_> = page.entries.into_iter()
            .map(|e| json!({"name":e.name, "directory":e.directory})).collect();
        let next = if let Some(cursor) = page.next {
            if positions.len() >= 64 {
                return Err(Error::Busy);
            }
            let token = random_token()?;
            positions.insert(token.clone(), (query.path.clone(), cursor));
            Some(token)
        } else {
            None
        };
        Ok(json!({
            "workspace":self.service.policy.workspace,"repository":self.repository,
            "release":self.publication.release,"commit":self.commit,
            "path":query.path,"entries":entries,"next":next
        }))
    }

    // A Directory borrows the pin and the grant. Keep them on one bounded
    // worker, never leak references or rebuild the index for every page.
    fn serve(&self, ready: &mpsc::SyncSender<Result<(),Error>>, jobs: mpsc::Receiver<Job>) -> Result<(),Error> {
        let mut pending: Option<Job> = None;
        loop {
            let expires = Instant::now() + TTL;
            let pin = self.open(expires)?;
            let view = pin.directory(&self.grant, &self.publication, &self.service.policy.workspace,
                                     &self.repository, &self.commit).map_err(failure)?;
            self.service.authorize(&self.grant)?;
            if pending.is_none() && ready.send(Ok(())).is_err() {
                return Ok(());
            }
            let mut positions = Positions::new();
            while Instant::now() < expires {
                let (query, reply) = match pending.take() {
                    Some(job) => job,
                    None => match jobs.recv_timeout(expires.saturating_duration_since(Instant::now())) {
                        Ok(job) => job,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                    }
                };
                let result = self.page(&view, &mut positions, query).and_then(|value| {
                    self.service.authorize(&self.grant)?;
                    pin.lease().revision(&self.grant).map_err(failure)?;
                    Ok(value)
                });
                let _ = reply.send(result);
            }
            // Release the expired snapshot while idle. Reopen the same fixed
            // release only, with no inherited position or lookup of latest.
            drop(positions);
            drop(view);
            drop(pin);
            pending = pending.or_else(|| jobs.recv().ok());
            if pending.is_none() {
                return Ok(());
            }
        }
    }
}

struct Worker {
    jobs: Option<mpsc::SyncSender<Job>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub(super) fn bind(
    service: Arc<Service<Policy>>, repository: &str, release: &str,
    publication: Publication, commit: &str,
) -> Result<DirectoryReader, Error> {
    if publication.release != release || !service.policy.approved.contains_key(release) {
        return Err(Error::Forbidden);
    }
    let workspace = service.policy.workspace.clone();
    let grant = service.catalog.connect("desktop-directory".into()).map_err(failure)?;
    let binding = Binding {service, repository:repository.into(), publication, commit:commit.into(), grant};
    let (sender, jobs) = mpsc::sync_channel(1);
    let (ready, wait) = mpsc::sync_channel(1);
    let handle = thread::Builder::new().name("triai-directory".into()).spawn(move || {
        if let Err(error) = binding.serve(&ready, jobs) {
            let _ = ready.try_send(Err(error));
        }
    }).map_err(|_| Error::Internal)?;
    let worker = Worker {jobs: Some(sender), handle: Some(handle)};
    wait.recv_timeout(DEADLINE).map_err(|_| Error::Timeout)??;
    let (repository, release) = (repository.to_owned(), release.to_owned());
    Ok(Arc::new(move |req| {
        let query = validate(req, &workspace, &repository, &release)?;
        let (reply, result) = mpsc::sync_channel(1);
        worker.jobs.as_ref().ok_or(Error::Internal)?.try_send((query, reply)).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => Error::Busy,
            mpsc::TrySendError::Disconnected(_) => Error::Forbidden,
        })?;
        result.recv_timeout(DEADLINE).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => Error::Timeout,
            mpsc::RecvTimeoutError::Disconnected => Error::Forbidden,
        })?
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            id: "directory-1".into(),
            op: "list_directory".into(),
            args: json!({
                "workspace":"w","repository":"app","release":"first",
                "path":"","cursor":null
            }),
        }
    }

    fn check(req: &Request) -> Result<Query, Error> {
        validate(req, "w", "app", "first")
    }

    #[test]
    fn only_the_granted_repository_and_release() {
        for key in ["workspace", "repository", "release"] {
            let mut req = request();
            req.args[key] = json!("other");
            assert_eq!(check(&req).err(), Some(Error::Forbidden));
        }
        let mut req = request();
        req.op = "call_source".into();
        assert_eq!(check(&req).err(), Some(Error::Forbidden));
        for key in ["commit", "limit", "target"] {
            let mut req = request();
            req.args[key] = json!(42);
            assert_eq!(check(&req).err(), Some(Error::BadQuery));
        }
    }

    #[test]
    fn relative_utf8_paths_and_byte_limits() {
        let mut req = request();
        let root = check(&req).unwrap();
        assert!(root.path.is_empty() && root.cursor.is_none());
        req.args["path"] = json!("目录/源代码");
        assert_eq!(check(&req).unwrap().path, "目录/源代码");
        for bad in ["/a", "a/", "a//b", "a/.", "..", "a/../b", "a:b", "a\\b", "a\n", ".GiT"] {
            req.args["path"] = json!(bad);
            assert_eq!(check(&req).err(), Some(Error::BadQuery));
        }
        req.args["path"] = json!("蜜".repeat(86));
        assert_eq!(check(&req).err(), Some(Error::BadQuery));
        req.args["path"] = json!("abcd/".repeat(819) + "x");
        assert!(check(&req).is_ok());
        req.args["path"] = json!("abcd/".repeat(819) + "xy");
        assert_eq!(check(&req).err(), Some(Error::BadQuery));
    }

    #[test]
    fn exact_frame_id_and_cursor_format() {
        let mut req = request();
        req.id = format!("directory-{}", "9".repeat(118));
        let token = "af".repeat(32);
        req.args["cursor"] = json!(token);
        assert_eq!(check(&req).unwrap().cursor, Some(token));
        for bad in ["directory-", "directory-0", "directory-01", "directory-+1", "source-1"] {
            req.id = bad.into();
            assert_eq!(check(&req).err(), Some(Error::BadFrame));
        }
        req.id = format!("directory-{}", "1".repeat(119));
        assert_eq!(check(&req).err(), Some(Error::BadFrame));
        let mut req = request();
        for bad in [json!(0), json!("a".repeat(63)), json!("A".repeat(64)), json!("g".repeat(64))] {
            req.args["cursor"] = bad;
            assert_eq!(check(&req).err(), Some(Error::BadCursor));
        }
    }
}
