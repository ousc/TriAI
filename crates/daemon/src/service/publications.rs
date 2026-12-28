//! One binding owns one catalog grant. The desktop sees only single-use
//! tokens, never native positions or private approval records.
mod comparison;
mod import;
mod review;
mod search;

use super::{DEADLINE, Policy, RULES, Service, TTL, failure, random_token};
use crate::{
    entities::Entities,
    overview::native::{History, Viewer},
    protocol::{
        Error, Permission, Request, Scope,
        local::{LocalInput, LocalOutput},
    },
    repository_sync::port::PublicationReader,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, TryLockError},
    time::Instant,
};
use triai_store::catalog::Catalog;

const PAGE_SIZE: usize = 10;
const MAX_CURSORS: usize = 8;

struct Position {
    history: History,
    internal: String,
    expires: Instant,
}
type Positions = BTreeMap<String, Position>;

fn validate(request: &Request) -> Result<(), Error> {
    if !matches!(request.op.as_str(), "overview" | "history" | "symbol" | "compare"
        | "review_queue" | "review_decide" | "publication_search")
    {
        return Err(Error::Forbidden);
    }
    let serial = request.id.strip_prefix("publication-").ok_or(Error::BadQuery)?;
    if !request.valid_id() || serial.is_empty() || serial.starts_with('0')
        || !serial.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(Error::BadQuery);
    }
    let release = |key: &str| request.args[key].as_str().is_some_and(|s| {
        !s.trim().is_empty() && !s.chars().any(char::is_control)
    });
    if (request.op != "history" && !release("release"))
        || (request.op == "compare" && !release("other_release"))
        || (request.op == "symbol" && request.args["symbol"].as_str().is_none_or(|s| s.len() > 128))
    {
        return Err(Error::BadQuery);
    }
    if let Some(value) = request.args.get("cursor") {
        if !matches!(request.op.as_str(), "history" | "compare" | "review_queue" | "publication_search") {
            return Err(Error::BadQuery);
        }
        if !value.as_str().is_some_and(|s| {
            s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        }) {
            return Err(Error::BadCursor);
        }
    }
    Ok(())
}

fn symbol(
    service: &Service<Policy>,
    viewer: &Viewer<'_, Policy>,
    input: &LocalInput,
    expires: Instant,
) -> Result<LocalOutput, Error> {
    let LocalInput::Symbol { release, .. } = input else {
        return Err(Error::BadQuery);
    };
    (viewer.authorize)()?;
    let lease = viewer.catalog.pin(viewer.grant, release, viewer.rules, expires).map_err(failure)?;
    let mut package = viewer.catalog.read(viewer.grant, &lease).map_err(failure)?;
    if package.release != *release || package.schema != viewer.rules || !service.policy.allows(&package) {
        return Err(Error::Forbidden);
    }
    // Authenticate the full package first. The symbol projection only needs
    // the dictionary and rangeAt rows and never receives archive handles.
    package.objects.clear();
    package.sources.clear();
    package.approvals.clear();
    (viewer.authorize)()?;
    lease.revision(viewer.grant).map_err(failure)?;
    let output = Entities::new(viewer.workspace, &package, &service.plan)
        .symbols(&viewer.scope, std::slice::from_ref(input))?;
    let [row]: [LocalOutput; 1] = output.try_into().map_err(|_| Error::BadFrame)?;
    (viewer.authorize)()?;
    lease.revision(viewer.grant).map_err(failure)?;
    Ok(row)
}

fn page(
    viewer: &Viewer<'_, Policy>,
    positions: &mut Positions,
    workspace: String,
    cursor: Option<String>,
    now: Instant,
) -> Result<(LocalOutput, Instant), Error> {
    // A continuation consumes its token even on read failure. Neither paging
    // nor a retry extends the original lease.
    let (mut history, internal, expires) = if let Some(token) = &cursor {
        let old = positions.remove(token).ok_or(Error::BadCursor)?;
        (old.history, Some(old.internal), old.expires)
    } else {
        if positions.len() >= MAX_CURSORS {
            return Err(Error::Busy);
        }
        let expires = now + TTL;
        (viewer.pin_history(PAGE_SIZE, expires)?, None, expires)
    };
    let input = LocalInput::History { workspace, cursor: internal };
    let LocalOutput::History { releases, next_cursor } = history.page(viewer, input)? else {
        return Err(Error::Internal);
    };
    let next_cursor = if let Some(internal) = next_cursor {
        let token = random_token()?;
        if positions.contains_key(&token) || Some(&token) == cursor.as_ref() {
            return Err(Error::Internal);
        }
        positions.insert(token.clone(), Position { history, internal, expires });
        Some(token)
    } else {
        None
    };
    Ok((LocalOutput::History { releases, next_cursor }, expires))
}

struct Session {
    service: Arc<Service<Policy>>,
    grant: triai_core::session::Grant,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.service.catalog.revoke(&self.grant);
    }
}

pub(super) fn bind(service: Arc<Service<Policy>>,
    permits: &[crate::repository_sync::registry::CallPermit], repository:&str) -> Result<PublicationReader, Error> {
    let calls = permits.iter().map(|p| (p.release.clone(), p.calls.iter().cloned().collect()))
        .collect::<BTreeMap<String, BTreeSet<[String; 3]>>>();
    let grant = service.catalog.connect("desktop-publications".into()).map_err(failure)?;
    let session = Session { service, grant };
    session.service.authorize(&session.grant)?;
    let rights = BTreeSet::from([Permission::Read]);
    let reviews = review::Window::bind(&session.service);
    let searches = Mutex::new(search::Window::bind(&session.service,repository));
    let positions = Mutex::new((Positions::new(), comparison::Positions::default(), reviews));
    Ok(Arc::new(move |request| {
        let Session {service, grant} = &session;
        let now = Instant::now();
        let deadline = now + DEADLINE;
        let check = || {
            service.authorize(grant)?;
            if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
        };
        check()?;
        validate(request)?;
        let workspace = service.policy.workspace.as_str();
        let viewer = Viewer {
            catalog: &service.catalog,
            workspace,
            scope: Scope { workspace, permissions: &rights },
            grant,
            rules: RULES,
            approved: &service.policy.approved,
            authorize: &check,
        };
        if request.op=="publication_search" {
            let mut window=searches.try_lock().map_err(|error| match error {
                TryLockError::WouldBlock => Error::Busy,
                TryLockError::Poisoned(_) => Error::Internal,
            })?;
            return window.page(service,&viewer,request,now);
        }
        let mut state = positions.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => Error::Busy,
            TryLockError::Poisoned(_) => Error::Internal,
        })?;
        let (sessions, comparisons, reviews) = &mut *state;
        sessions.retain(|_, pos| pos.expires > now);
        let reviewing = matches!(request.op.as_str(), "review_queue" | "review_decide");
        let input = if reviewing {
            reviews.input(service, request)?
        } else {
            request.local_input(
                &viewer.scope,
                |_, release| viewer.approved.contains_key(release),
                &service.plan,
            )?
        };
        let (output, expires) = match input {
            LocalInput::Overview { .. } => {
                let expires = now + TTL;
                (viewer.overview_with_index(input, expires, None, |release| {
                    service.search.as_ref().is_some_and(|p| p.text_ready(workspace,release))
                })?, expires)
            }
            LocalInput::History { workspace, cursor } => {
                page(&viewer, sessions, workspace, cursor, now)?
            }
            LocalInput::Symbol { .. } => {
                let expires = now + TTL;
                (symbol(service, &viewer, &input, expires)?, expires)
            }
            LocalInput::Compare { .. } => {
                comparison::page(service, &viewer, comparisons, input, now, &calls)?
            }
            LocalInput::ReviewQueue { .. } | LocalInput::ReviewDecide { .. } => {
                reviews.handle(service, &viewer, input, now)?
            }
            _ => return Err(Error::Forbidden),
        };
        let mut envelope = serde_json::to_value(output).map_err(|_| Error::Internal)?;
        if envelope["op"] != request.op || !envelope["data"].is_object() {
            return Err(Error::Internal);
        }
        check()?;
        if reviewing {
            reviews.check(service)?;
        }
        if Instant::now() >= expires {
            return Err(Error::BadCursor);
        }
        Ok(envelope["data"].take())
    }))
}
