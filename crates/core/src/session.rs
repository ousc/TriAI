//! Process-local coordination for one workspace. Serialize transitions (including
//! authorization changes and enqueueing a checked response) under one short lock.
//! Store commits, authenticated IPC, connection interrupts and disk GC are separate.
//! Handles below are server-owned, never IDs accepted directly from a client.

use std::collections::BTreeMap;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    StaleParent,
    DuplicateRelease,
    StaleTarget,
    NoRelease,
    AccessDenied,
    ContextExpired,
    StaleContext,
    FreshnessUnknown,
    InvalidCursor,
    WrongComputation,
    Cancelled,
}

type Result<T> = std::result::Result<T, SessionError>;

/// Fingerprint covers the complete input manifest, including mounted revisions,
/// build options, working tree, documents and review decisions.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Target {
    pub generation: u64,
    pub fingerprint: String,
}

#[derive(Debug)]
pub struct Revision {
    pub id: String,
    pub target: Target,
    pub rules: String,
}

#[derive(Default)]
pub struct Sessions {
    workspace: Arc<()>,
    head: Option<String>,
    desired: Option<Target>,
    // Tombstones prevent reuse after a historical revision is retired.
    releases: BTreeMap<String, Option<Arc<Revision>>>,
}

/// Validated restoration suffix. The exclusive borrow holds the same grant,
/// parent and observed target stable until the coordinator commits or aborts.
/// Dropping the preparation leaves all lookups and outstanding leases intact.
#[must_use]
pub struct Restored<'a> {
    sessions: &'a mut Sessions,
    head: String,
    revisions: BTreeMap<String, Option<Arc<Revision>>>,
}

impl Restored<'_> {
    /// Call only after the corresponding durable transaction has committed.
    pub fn install(self) {
        self.sessions.releases.extend(self.revisions);
        self.sessions.head = Some(self.head);
    }
}

impl Sessions {
    /// Live revision pins, including expired leases not yet released by
    /// their owners. The registry itself owns one reference per revision.
    pub fn live_pins(&self) -> usize {
        self.releases.values().flatten().map(|r| Arc::strong_count(r) - 1).sum()
    }

    /// A delayed observation must not supersede a newer target.
    pub fn observe(&mut self, target: Target) -> Result<()> {
        if let Some(old) = &self.desired {
            if old == &target {
                return Ok(());
            }
            if old.generation >= target.generation {
                return Err(SessionError::StaleTarget);
            }
        }
        self.desired = Some(target);
        Ok(())
    }

    /// In-memory transition only. The real store must perform these same
    /// comparisons in its commit transaction before exposing a new head.
    pub fn publish(&mut self, parent: Option<&str>, revision: Revision) -> Result<()> {
        if self.head.as_deref() != parent {
            return Err(SessionError::StaleParent);
        }
        if self.releases.contains_key(&revision.id) {
            return Err(SessionError::DuplicateRelease);
        }
        if self.desired.as_ref() != Some(&revision.target) {
            return Err(SessionError::StaleTarget);
        }
        self.head = Some(revision.id.clone());
        self.releases
            .insert(revision.id.clone(), Some(Arc::new(revision)));
        Ok(())
    }

    /// Trusted replay only. Intermediate historical observations must never
    /// become the live desired target, even temporarily. Ordinary publication
    /// continues to use publish, including its exact target equality check.
    pub fn prepare_recovery(
        &mut self, grant: &Grant, parent: Option<&str>, chain: Vec<Revision>,
    ) -> Result<Restored<'_>> {
        self.authorize(grant)?;
        if parent != self.head.as_deref() {
            return Err(SessionError::StaleParent);
        }
        let last = chain.last().ok_or(SessionError::NoRelease)?;
        if self.desired.as_ref() != Some(&last.target) {
            return Err(SessionError::StaleTarget);
        }
        let head = last.id.clone();
        let mut previous = match parent {
            Some(id) => Some(self.releases.get(id).and_then(Option::as_ref)
                .ok_or(SessionError::NoRelease)?.target.clone()),
            None => None,
        };
        let mut revisions = BTreeMap::new();
        for revision in chain {
            if previous.as_ref().is_some_and(|old| old != &revision.target &&
                old.generation >= revision.target.generation)
            {
                return Err(SessionError::StaleTarget);
            }
            previous = Some(revision.target.clone());
            let id = revision.id.clone();
            if self.releases.contains_key(&id)
                || revisions.insert(id, Some(Arc::new(revision))).is_some()
            {
                return Err(SessionError::DuplicateRelease);
            }
        }
        Ok(Restored { sessions: self, head, revisions })
    }

    /// Only removes the local lookup entry. Historical retention, pending builds
    /// and shared objects must also be checked before deleting durable data.
    pub fn retire(&mut self, id: &str) -> bool {
        if self.head.as_deref() == Some(id) {
            return false;
        }
        let Some(slot) = self.releases.get_mut(id) else {
            return false;
        };
        if slot.as_ref().is_none_or(|r| Arc::strong_count(r) != 1) {
            return false;
        }
        *slot = None;
        true
    }

    /// One grant per authenticated connection. The authority supplies a canonical
    /// scope including all applicable restrictions, never the client's own label.
    pub fn connect(&self, scope: String) -> Grant {
        Grant(Arc::new(Access {
            workspace: self.workspace.clone(),
            scope,
            revoked: AtomicBool::new(false),
        }))
    }

    /// On disconnect or permission change, invalidate all handles. Regranting
    /// equal privileges creates a fresh identity and cannot revive old handles.
    pub fn revoke(&mut self, grant: &Grant) {
        if Arc::ptr_eq(&self.workspace, &grant.0.workspace) {
            grant.0.revoked.store(true, Ordering::Release);
        }
    }

    /// Check a connection even before the workspace has a published revision.
    pub fn authorize(&self, grant: &Grant) -> Result<()> {
        if !Arc::ptr_eq(&self.workspace, &grant.0.workspace) {
            return Err(SessionError::AccessDenied);
        }
        grant.0.check()
    }

    pub fn open(&self, grant: &Grant, id: Option<&str>, expires: Instant) -> Result<Lease> {
        self.authorize(grant)?;
        let id = id.or(self.head.as_deref()).ok_or(SessionError::NoRelease)?;
        let revision = self
            .releases
            .get(id)
            .and_then(Option::as_ref)
            .ok_or(SessionError::NoRelease)?;
        Ok(Lease(Arc::new(Context {
            access: grant.0.clone(),
            revision: revision.clone(),
            expires,
        })))
    }

    /// For strict reads call on entry and again before delivery, passing the
    /// trusted coordinator's observation each time. Pinned reads use Lease::read.
    pub fn strict<'a>(
        &self,
        grant: &Grant,
        lease: &'a Lease,
        observed: Option<&Target>,
        now: Instant,
    ) -> Result<&'a Revision> {
        if !Arc::ptr_eq(&self.workspace, &grant.0.workspace) {
            return Err(SessionError::AccessDenied);
        }
        let revision = lease.read(grant, now)?;
        let target = observed.ok_or(SessionError::FreshnessUnknown)?;
        if self.desired.as_ref() != Some(target)
            || &revision.target != target
            || self.head.as_ref() != Some(&revision.id)
        {
            return Err(SessionError::StaleContext);
        }
        Ok(revision)
    }
}

struct Access {
    workspace: Arc<()>,
    scope: String,
    revoked: AtomicBool,
}

impl Access {
    fn check(&self) -> Result<()> {
        if self.revoked.load(Ordering::Acquire) {
            Err(SessionError::AccessDenied)
        } else {
            Ok(())
        }
    }
}

pub struct Grant(Arc<Access>);

/// A prepared write remembers the exact connection without keeping it alive.
pub struct Binding(Weak<Access>);

impl Grant {
    pub fn binding(&self) -> Binding {
        Binding(Arc::downgrade(&self.0))
    }
}

impl Binding {
    pub fn check(&self, grant: &Grant) -> Result<()> {
        if !self.0.ptr_eq(&Arc::downgrade(&grant.0)) {
            return Err(SessionError::AccessDenied);
        }
        grant.0.check()
    }
}

impl Drop for Grant {
    fn drop(&mut self) {
        self.0.revoked.store(true, Ordering::Release);
    }
}

struct Context {
    access: Arc<Access>,
    revision: Arc<Revision>,
    expires: Instant,
}

impl Context {
    fn check(&self, now: Instant) -> Result<()> {
        self.access.check()?;
        if now >= self.expires {
            return Err(SessionError::ContextExpired);
        }
        Ok(())
    }
}

/// The owning session drops the lease on close, disconnect or expiry. Cursors
/// and cancellation handles never extend its lifetime.
pub struct Lease(Arc<Context>);

/// Canonical request including mode, target, result limits and index generations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryKey {
    pub canonical: String,
    pub index_generation: u64,
}

impl Lease {
    pub fn read(&self, grant: &Grant, now: Instant) -> Result<&Revision> {
        if !Arc::ptr_eq(&self.0.access, &grant.0) {
            return Err(SessionError::AccessDenied);
        }
        self.0.check(now)?;
        Ok(&self.0.revision)
    }

    pub fn cursor(&self, key: QueryKey, position: Vec<u8>, expires: Instant) -> Cursor {
        Cursor {
            lease: Arc::downgrade(&self.0),
            key,
            position,
            expires: expires.min(self.0.expires),
        }
    }

    pub fn start(&self, grant: &Grant, key: QueryKey, now: Instant) -> Result<(Task, Waiter)> {
        self.read(grant, now)?;
        let waiter = Waiter::new(self);
        let task = Task {
            revision: self.0.revision.clone(),
            scope: grant.0.scope.clone(),
            key,
            waiters: vec![Arc::downgrade(&waiter.0)],
        };
        Ok((task, waiter))
    }
}

pub struct Cursor {
    lease: Weak<Context>,
    key: QueryKey,
    position: Vec<u8>,
    expires: Instant,
}

impl Cursor {
    pub fn resume(
        &self,
        grant: &Grant,
        lease: &Lease,
        key: &QueryKey,
        now: Instant,
    ) -> Result<&[u8]> {
        lease.read(grant, now)?;
        if !self.lease.ptr_eq(&Arc::downgrade(&lease.0)) || &self.key != key || now >= self.expires
        {
            return Err(SessionError::InvalidCursor);
        }
        Ok(&self.position)
    }
}

struct Request {
    lease: Weak<Context>,
    cancelled: AtomicBool,
}

impl Request {
    fn active(&self, now: Instant) -> bool {
        !self.cancelled.load(Ordering::Acquire)
            && self
                .lease
                .upgrade()
                .is_some_and(|ctx| ctx.check(now).is_ok())
    }
}

pub struct Waiter(Arc<Request>);

impl Waiter {
    fn new(lease: &Lease) -> Self {
        Self(Arc::new(Request {
            lease: Arc::downgrade(&lease.0),
            cancelled: AtomicBool::new(false),
        }))
    }

    pub fn cancellation(&self) -> Cancellation {
        Cancellation(Arc::downgrade(&self.0))
    }
}

/// A late callback can only affect the original request, even when a client
/// reuses a request number. This handle never interrupts a database connection.
#[derive(Clone)]
pub struct Cancellation(Weak<Request>);

impl Cancellation {
    pub fn cancel(&self) {
        if let Some(request) = self.0.upgrade() {
            request.cancelled.store(true, Ordering::Release);
        }
    }
}

/// The executor owns this pin until actual worker exit, even after cancellation.
pub struct Task {
    revision: Arc<Revision>,
    scope: String,
    key: QueryKey,
    waiters: Vec<Weak<Request>>,
}

impl Task {
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    pub fn should_stop(&self, now: Instant) -> bool {
        !self
            .waiters
            .iter()
            .any(|w| w.upgrade().is_some_and(|r| r.active(now)))
    }

    pub fn join(
        &mut self,
        grant: &Grant,
        lease: &Lease,
        key: &QueryKey,
        now: Instant,
    ) -> Result<Waiter> {
        lease.read(grant, now)?;
        if !Arc::ptr_eq(&self.revision, &lease.0.revision)
            || self.scope != grant.0.scope
            || &self.key != key
        {
            return Err(SessionError::WrongComputation);
        }
        self.waiters
            .retain(|w| w.upgrade().is_some_and(|r| r.active(now)));
        if self.waiters.is_empty() {
            return Err(SessionError::Cancelled);
        }
        let waiter = Waiter::new(lease);
        self.waiters.push(Arc::downgrade(&waiter.0));
        Ok(waiter)
    }

    /// Check under the coordinator lock for every response, page and chunk.
    pub fn can_deliver(
        &self,
        grant: &Grant,
        lease: &Lease,
        waiter: &Waiter,
        now: Instant,
    ) -> Result<()> {
        lease.read(grant, now)?;
        if !waiter.0.lease.ptr_eq(&Arc::downgrade(&lease.0))
            || !self
                .waiters
                .iter()
                .any(|w| w.ptr_eq(&Arc::downgrade(&waiter.0)))
        {
            return Err(SessionError::WrongComputation);
        }
        if waiter.0.cancelled.load(Ordering::Acquire) {
            return Err(SessionError::Cancelled);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SessionError::*;
    use std::time::Duration;

    fn target(generation: u64, fingerprint: &str) -> Target {
        Target {
            generation,
            fingerprint: fingerprint.to_owned(),
        }
    }

    fn revision(id: &str, generation: u64) -> Revision {
        Revision {
            id: id.into(),
            target: target(generation, id),
            rules: "rules-1".into(),
        }
    }

    fn setup() -> (Sessions, Grant, Instant, Instant) {
        let mut sessions = Sessions::default();
        sessions.observe(target(1, "A")).unwrap();
        sessions.publish(None, revision("A", 1)).unwrap();
        let grant = sessions.connect("read".into());
        let now = Instant::now();
        (sessions, grant, now, now + Duration::from_secs(10))
    }

    fn key() -> QueryKey {
        QueryKey {
            canonical: "calls(T1,f)".into(),
            index_generation: 8,
        }
    }

    #[test]
    fn disconnect_ends_interest_even_if_lease_is_still_held() {
        let (table, grant, now, end) = setup();
        let lease = table.open(&grant, None, end).unwrap();
        let (task, _waiter) = lease.start(&grant, key(), now).unwrap();
        assert!(!task.should_stop(now));
        drop(grant);
        assert!(task.should_stop(now));
    }

    #[test]
    fn same_parent_race_has_one_winner() {
        use std::sync::{Barrier, Mutex};
        let (mut table, _, _, _) = setup();
        table.observe(target(2, "B")).unwrap();
        let shared = Mutex::new(table);
        let ready = Barrier::new(2);
        std::thread::scope(|scope| {
            let publish = || {
                ready.wait();
                shared.lock().unwrap().publish(Some("A"), revision("B", 2))
            };
            let first = scope.spawn(publish);
            let second = scope.spawn(publish);
            let results = [first.join().unwrap(), second.join().unwrap()];
            assert!(results.contains(&Ok(())));
            assert!(results.contains(&Err(StaleParent)));
        });
    }

    #[test]
    fn publication_preserves_old_pages_but_not_strict_freshness() {
        let (mut table, grant, now, end) = setup();
        let a = table.open(&grant, None, end).unwrap();
        let page = a.cursor(key(), vec![3], end);
        assert!(table.strict(&grant, &a, Some(&target(1, "A")), now).is_ok());
        assert_eq!(
            table.strict(&grant, &a, None, now).unwrap_err(),
            FreshnessUnknown
        );
        assert_eq!(
            table
                .strict(&grant, &a, Some(&target(1, "different-dependency")), now)
                .unwrap_err(),
            StaleContext
        );
        table.observe(target(2, "B")).unwrap();
        assert_eq!(
            table
                .strict(&grant, &a, Some(&target(2, "B")), now)
                .unwrap_err(),
            StaleContext
        );
        table.publish(Some("A"), revision("B", 2)).unwrap();
        let b = table.open(&grant, None, end).unwrap();
        assert_eq!(b.read(&grant, now).unwrap().id, "B");
        assert_eq!(a.read(&grant, now).unwrap().id, "A");
        assert_eq!(page.resume(&grant, &a, &key(), now), Ok([3].as_slice()));
        assert_eq!(page.resume(&grant, &b, &key(), now), Err(InvalidCursor));
        let history = table.open(&grant, Some("A"), end).unwrap();
        assert_eq!(history.read(&grant, now).unwrap().id, "A");
        assert_eq!(
            page.resume(&grant, &history, &key(), now),
            Err(InvalidCursor)
        );
        assert!(matches!(
            table.open(&grant, Some("missing"), end),
            Err(NoRelease)
        ));
    }

    #[test]
    fn publish_rechecks_parent_then_identity_then_generation_and_fingerprint() {
        let (mut table, grant, now, end) = setup();
        table.observe(target(2, "B")).unwrap();
        table.observe(target(3, "C")).unwrap();
        assert_eq!(table.observe(target(2, "B")), Err(StaleTarget));
        assert_eq!(table.observe(target(3, "B")), Err(StaleTarget));
        assert_eq!(table.publish(Some("A"), revision("B", 2)), Err(StaleTarget));
        assert_eq!(table.publish(Some("A"), revision("B", 3)), Err(StaleTarget));
        assert_eq!(
            table.publish(Some("A"), revision("A", 3)),
            Err(DuplicateRelease)
        );
        assert_eq!(
            table
                .open(&grant, None, end)
                .unwrap()
                .read(&grant, now)
                .unwrap()
                .id,
            "A"
        );
        table.publish(Some("A"), revision("C", 3)).unwrap();
        assert_eq!(table.publish(Some("A"), revision("C", 3)), Err(StaleParent));
        assert!(table.retire("A"));
        assert!(!table.retire("C"));
        table.observe(target(4, "A")).unwrap();
        assert_eq!(
            table.publish(Some("C"), revision("A", 4)),
            Err(DuplicateRelease)
        );
    }

    #[test]
    fn cursor_checks_workspace_grant_query_index_and_both_expiries() {
        let (table, grant, now, end) = setup();
        let other = table.connect("read".into());
        assert!(matches!(
            Sessions::default().open(&grant, None, end),
            Err(AccessDenied)
        ));
        let lease = table.open(&grant, None, end).unwrap();
        let cursor = lease.cursor(key(), vec![], end - Duration::from_secs(1));
        assert_eq!(
            cursor.resume(&other, &lease, &key(), now),
            Err(AccessDenied)
        );
        assert_eq!(
            cursor.resume(
                &grant,
                &lease,
                &QueryKey {
                    index_generation: 9,
                    ..key()
                },
                now
            ),
            Err(InvalidCursor)
        );
        assert_eq!(
            cursor.resume(
                &grant,
                &lease,
                &QueryKey {
                    canonical: "calls(T2,f)".into(),
                    ..key()
                },
                now
            ),
            Err(InvalidCursor)
        );
        assert_eq!(
            cursor.resume(&grant, &lease, &key(), end - Duration::from_secs(1)),
            Err(InvalidCursor)
        );
        assert_eq!(
            cursor.resume(&grant, &lease, &key(), end),
            Err(ContextExpired)
        );
    }

    #[test]
    fn revoke_stops_only_that_waiter_and_new_grant_does_not_revive_it() {
        let (mut table, grant, now, end) = setup();
        let other = table.connect("read".into());
        let a = table.open(&grant, None, end).unwrap();
        let b = table.open(&other, None, end).unwrap();
        let page = a.cursor(key(), vec![], end);
        let (mut task, first) = a.start(&grant, key(), now).unwrap();
        let second = task.join(&other, &b, &key(), now).unwrap();
        table.revoke(&grant);
        assert_eq!(page.resume(&grant, &a, &key(), now), Err(AccessDenied));
        assert_eq!(task.can_deliver(&grant, &a, &first, now), Err(AccessDenied));
        assert_eq!(task.can_deliver(&other, &a, &first, now), Err(AccessDenied));
        assert_eq!(
            task.can_deliver(&other, &b, &first, now),
            Err(WrongComputation)
        );
        assert!(task.can_deliver(&other, &b, &second, now).is_ok());
        assert!(!task.should_stop(now));
        assert!(task.should_stop(end));
        assert_eq!(
            task.can_deliver(&other, &b, &second, end),
            Err(ContextExpired)
        );
    }

    #[test]
    fn late_cancellation_cannot_hit_a_reused_request_slot() {
        let (table, grant, now, end) = setup();
        let lease = table.open(&grant, None, end).unwrap();
        let (mut task, a) = lease.start(&grant, key(), now).unwrap();
        let b = task.join(&grant, &lease, &key(), now).unwrap();
        let late = a.cancellation();
        late.cancel();
        assert_eq!(task.can_deliver(&grant, &lease, &a, now), Err(Cancelled));
        assert!(!task.should_stop(now));
        drop(a);
        drop(b);
        assert!(task.should_stop(now));
        assert!(matches!(
            task.join(&grant, &lease, &key(), now),
            Err(Cancelled)
        ));
        let (next, c) = lease.start(&grant, key(), now).unwrap();
        late.cancel();
        assert!(next.can_deliver(&grant, &lease, &c, now).is_ok());
        assert_eq!(
            task.can_deliver(&grant, &lease, &c, now),
            Err(WrongComputation)
        );
    }

    #[test]
    fn no_coalescing_across_scopes_or_releases_and_worker_pins_until_exit() {
        let (mut table, grant, now, end) = setup();
        let other = table.connect("private".into());
        let a = table.open(&grant, None, end).unwrap();
        let (mut task, waiter) = a.start(&grant, key(), now).unwrap();
        let private = table.open(&other, None, end).unwrap();
        assert!(matches!(
            task.join(&other, &private, &key(), now),
            Err(WrongComputation)
        ));
        drop(private);
        table.observe(target(2, "B")).unwrap();
        table.publish(Some("A"), revision("B", 2)).unwrap();
        let b = table.open(&grant, None, end).unwrap();
        assert!(matches!(
            task.join(&grant, &b, &key(), now),
            Err(WrongComputation)
        ));
        drop(a);
        assert!(task.should_stop(now));
        assert!(!table.retire("A"));
        assert_eq!(task.revision().id, "A");
        drop(task);
        assert!(table.retire("A"));
        drop(waiter);
    }
}
