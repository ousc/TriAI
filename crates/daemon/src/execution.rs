//! Shared execution. The worker alone owns the scheduler permit and release
//! pin. A disconnected connection drops only its subscriptions. Every delivery
//! is authorized under the session coordinator lock after computation ends.
use crate::{protocol::Error, scheduler::Permit};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, Weak},
    time::Instant,
};
use triai_core::session::{Grant, Lease, QueryKey, SessionError, Task, Waiter};

fn failure(error: SessionError) -> Error {
    match error {
        SessionError::Cancelled => Error::Cancelled,
        SessionError::ContextExpired => Error::Timeout,
        _ => Error::Forbidden,
    }
}

struct State {
    task: Task,
    accepting: bool,
}

#[derive(Clone)]
pub struct Join(Weak<Mutex<State>>);

/// One registry per transport connection. Dropping the registry also detaches
/// its active requests. Never re-use a registry after transport shutdown.
#[derive(Default)]
pub struct Subscriptions {
    ids: BTreeMap<String, Waiter>,
    closed: bool,
}
impl Subscriptions {
    fn available(&self, id: &str) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Cancelled);
        }
        if id.is_empty() {
            return Err(Error::BadFrame);
        }
        if self.ids.contains_key(id) {
            return Err(Error::DuplicateRequest);
        }
        Ok(())
    }
    pub fn start(
        &mut self,
        id: String,
        lease: &Lease,
        grant: &Grant,
        key: QueryKey,
        permit: Permit,
    ) -> Result<(Worker, Join), Error> {
        self.available(&id)?;
        permit.remaining(Instant::now())?;
        let (task, waiter) = lease.start(grant, key, Instant::now()).map_err(failure)?;
        let shared = Arc::new(Mutex::new(State {
            task,
            accepting: true,
        }));
        let join = Join(Arc::downgrade(&shared));
        self.ids.insert(id, waiter);
        Ok((Worker { shared, permit, owner_expiry: None }, join))
    }

    pub fn join(
        &mut self,
        id: String,
        lease: &Lease,
        grant: &Grant,
        key: &QueryKey,
        join: &Join,
    ) -> Result<(), Error> {
        self.available(&id)?;
        let shared = join.0.upgrade().ok_or(Error::Cancelled)?;
        let mut state = shared.lock().map_err(|_| Error::Internal)?;
        if !state.accepting {
            return Err(Error::Cancelled);
        }
        let waiter = state
            .task
            .join(grant, lease, key, Instant::now())
            .map_err(failure)?;
        self.ids.insert(id, waiter);
        Ok(())
    }

    pub fn cancel(&mut self, id: &str) -> bool {
        let Some(waiter) = self.ids.remove(id) else {
            return false;
        };
        waiter.cancellation().cancel();
        true
    }

    /// Attach directly to transport::accept's disconnect callback under
    /// the per-connection lock. It is terminal even for not-yet-admitted IDs.
    pub fn disconnect(&mut self, _in_flight: BTreeSet<String>) {
        self.closed = true;
        self.ids.clear();
    }

    pub fn deliver<T>(
        &mut self,
        id: &str,
        lease: &Lease,
        grant: &Grant,
        result: &Completed<T>,
        enqueue: impl FnOnce(&T) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let waiter = self.ids.get(id).ok_or(Error::Cancelled)?;
        result
            .shared
            .lock()
            .map_err(|_| Error::Internal)?
            .task
            .can_deliver(grant, lease, waiter, Instant::now())
            .map_err(failure)?;
        enqueue(&result.value)?;
        self.ids.remove(id);
        Ok(())
    }
}

pub struct Worker {
    shared: Arc<Mutex<State>>,
    permit: Permit,
    // The owner executes the blocking work and cannot also run a waiter
    // loop. Its personal deadline is checked at each cooperative boundary.
    owner_expiry: Option<(Instant, triai_core::session::Cancellation)>,
}
pub struct Completed<T> {
    shared: Arc<Mutex<State>>,
    value: T,
}

impl Worker {
    /// Check between finite batches and before submitting database work.
    pub fn check(&self) -> Result<(), Error> {
        let now = Instant::now();
        self.permit.remaining(now)?;
        if let Some((expires, owner)) = &self.owner_expiry {
            if now >= *expires { owner.cancel(); }
        }
        if self
            .shared
            .lock()
            .map_err(|_| Error::Internal)?
            .task
            .should_stop(now)
        {
            return Err(Error::Cancelled);
        }
        Ok(())
    }
    pub fn run<T>(
        self,
        work: impl FnOnce(&Worker, &Permit) -> Result<T, Error>,
    ) -> Result<Completed<T>, Error> {
        let outcome = self.check().and_then(|()| work(&self, &self.permit));
        self.shared.lock().map_err(|_| Error::Internal)?.accepting = false;
        let value = outcome?;
        self.check()?;
        Ok(Completed {
            shared: self.shared,
            value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{Client, Cost, Dispatch, Limits, Quota, Scheduler};
    use std::time::Duration;
    use triai_core::session::{Revision, Sessions, Target};

    #[test]
    fn share_only_matching_computations_and_release_at_worker_exit() {
        let mut sessions = Sessions::default();
        let target = Target {
            generation: 1,
            fingerprint: "first".into(),
        };
        sessions.observe(target.clone()).unwrap();
        sessions
            .publish(
                None,
                Revision {
                    id: "a".into(),
                    target,
                    rules: "r".into(),
                },
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let a = sessions.connect("read".into());
        let b = sessions.connect("read".into());
        let c = sessions.connect("restricted".into());
        let lease = |g| sessions.open(g, Some("a"), deadline).unwrap();
        let (la, lb, lc) = (lease(&a), lease(&b), lease(&c));
        let key = QueryKey {
            canonical: "q".into(),
            index_generation: 1,
        };
        let q = Quota {
            queued: 2,
            running: 1,
            parallelism: 1,
            bytes: 256,
        };
        let mut scheduler = Scheduler::new(Limits {
            global: q,
            per_client: q,
        })
        .unwrap();
        for _ in 0..2 {
            scheduler
                .submit(
                    Client(1),
                    (),
                    Cost {
                        parallelism: 1,
                        bytes: 256,
                        deadline,
                    },
                    256,
                )
                .unwrap()
        }
        let mut first = Subscriptions::default();
        let mut second = Subscriptions::default();
        let Some(Dispatch::Run { permit, .. }) = scheduler.dispatch(Instant::now()) else {
            panic!()
        };
        let (worker, join) = first
            .start("1".into(), &la, &a, key.clone(), permit)
            .unwrap();
        assert_eq!(
            second.join("1".into(), &lc, &c, &key, &join),
            Err(Error::Forbidden)
        );
        let mut changed = key.clone();
        changed.index_generation += 1;
        assert_eq!(
            second.join("1".into(), &lb, &b, &changed, &join),
            Err(Error::Forbidden)
        );
        second.join("1".into(), &lb, &b, &key, &join).unwrap();
        first.disconnect(BTreeSet::from(["1".into()]));
        let value = worker
            .run(|worker, _| {
                worker.check()?;
                Ok(42)
            })
            .unwrap();
        assert_eq!(
            first.deliver("1", &la, &a, &value, |_| panic!()),
            Err(Error::Cancelled)
        );
        second
            .deliver("1", &lb, &b, &value, |v| {
                assert_eq!(*v, 42);
                Ok(())
            })
            .unwrap();
        let Some(Dispatch::Run { permit, .. }) = scheduler.dispatch(Instant::now()) else {
            panic!()
        };
        let (worker, _) = second.start("2".into(), &lb, &b, key, permit).unwrap();
        assert!(second.cancel("2"));
        assert_eq!(worker.check(), Err(Error::Cancelled));
        assert_eq!(scheduler.usage(Client(1)).0.running, 1);
        assert!(matches!(
            worker.run::<()>(|_, _| panic!()),
            Err(Error::Cancelled)
        ));
        assert_eq!(scheduler.usage(Client(1)).0.running, 0);
    }
}

/// Coalesce only in-flight, closed membership queries. Registry entries
/// never survive completion, including timeouts and negative answers.
pub mod membership {
    use super::*;
    use crate::scheduler::{Client, Cost, Scheduler};
    use std::{
        sync::{Condvar, atomic::{AtomicBool, AtomicUsize, Ordering}},
        time::Duration,
    };
    use triai_core::session::Cancellation;

    /// A request may be cancelled before or after attaching its waiter.
    /// Disconnect never needs the computation lock or the registry lock.
    #[derive(Default)]
    pub struct Stop {
        stopped: AtomicBool,
        waiter: Mutex<Option<(Cancellation, Arc<AtomicUsize>)>>,
    }

    struct Attachment<'a>(&'a Stop);
    impl Drop for Attachment<'_> {
        fn drop(&mut self) { self.0.detach(); }
    }

    impl Stop {
        fn detach(&self) {
            if let Some((waiter, count)) = self.waiter.lock().unwrap_or_else(|p| p.into_inner()).take() {
                waiter.cancel();
                count.fetch_sub(1, Ordering::AcqRel);
            }
        }
        pub fn cancel(&self) -> bool {
            let first = !self.stopped.swap(true, Ordering::AcqRel);
            self.detach();
            first
        }
        pub fn check(&self, deadline: Instant) -> Result<(), Error> {
            if self.stopped.load(Ordering::Acquire) { return Err(Error::Cancelled); }
            if Instant::now() >= deadline { return Err(Error::Timeout); }
            Ok(())
        }
        fn attach(&self, waiter: Cancellation, count: Arc<AtomicUsize>) -> Attachment<'_> {
            let mut slot = self.waiter.lock().unwrap_or_else(|p| p.into_inner());
            if self.stopped.load(Ordering::Acquire) {
                waiter.cancel();
            } else {
                count.fetch_add(1, Ordering::AcqRel);
                *slot = Some((waiter,count));
            }
            Attachment(self)
        }
    }

    pub struct Read<'a> {
        pub id: &'a str,
        pub grant: &'a Grant,
        pub lease: &'a Lease,
        pub client: Client,
        pub cost: Cost,
        /// Individual deadline from original queue admission. The permit's
        /// fixed execution limit is never renewed by later subscribers.
        pub deadline: Instant,
        pub frame: u32,
        pub stop: &'a Stop,
    }

    struct Flight {
        join: Join,
        readers: Arc<AtomicUsize>,
        result: Mutex<Option<Result<Completed<bool>, Error>>>,
        changed: Condvar,
    }

    type Key = (String, u64);
    pub struct Shared {
        scheduler: Scheduler<()>,
        active: Mutex<BTreeMap<Key, Arc<Flight>>>,
    }

    struct Leader<'a> {
        shared: &'a Shared,
        key: Key,
        flight: &'a Arc<Flight>,
    }
    impl Drop for Leader<'_> {
        fn drop(&mut self) {
            let mut active = self.shared.active.lock().unwrap_or_else(|p| p.into_inner());
            if active.get(&self.key).is_some_and(|f| Arc::ptr_eq(f, self.flight)) {
                active.remove(&self.key);
            }
            drop(active);
            let mut slot = self.flight.result.lock().unwrap_or_else(|p| p.into_inner());
            // On unwind a follower must not wait indefinitely or see false.
            slot.get_or_insert(Err(Error::Internal));
            self.flight.changed.notify_all();
        }
    }

    impl Shared {
        pub fn new(scheduler: Scheduler<()>) -> Self {
            Self { scheduler, active: Mutex::default() }
        }

        /// Waiters still attached, excluding a cancelled owner whose
        /// blocking worker may be finishing on behalf of others.
        pub fn readers(&self) -> usize {
            self.active.lock().unwrap_or_else(|p| p.into_inner()).values()
                .map(|flight| flight.readers.load(Ordering::Acquire)).sum()
        }

        pub fn run(&self, read: Read<'_>, key: QueryKey,
            compute: impl FnOnce(&Worker) -> Result<bool, Error>) -> Result<bool, Error>
        {
            let deadline = read.deadline.min(read.cost.deadline);
            read.stop.check(deadline)?;
            let mut subscriptions = Subscriptions::default();
            let lookup = (key.canonical.clone(), key.index_generation);
            let mut active = self.active.lock().map_err(|_| Error::Internal)?;
            // Task::join checks exact revision identity, query and server scope.
            // A closing or incompatible task must never answer this request.
            let joined = active.get(&lookup).filter(|entry| subscriptions.join(
                read.id.into(), read.lease, read.grant, &key, &entry.join,
            ).is_ok()).cloned();
            let (flight, worker) = if let Some(flight) = joined {
                (flight, None)
            } else {
                let permit = self.scheduler.try_reserve(read.client, read.cost, read.frame)?;
                let (worker, join) = subscriptions.start(read.id.into(), read.lease, read.grant, key, permit)?;
                let flight = Arc::new(Flight { join, readers: Arc::default(), result: Mutex::default(), changed: Condvar::new() });
                // A worker displaced by an incompatible scope still finishes
                // for its own attached readers. Its cleanup cannot remove us.
                active.insert(lookup.clone(), flight.clone());
                (flight, Some(worker))
            };
            let _attached=read.stop.attach(subscriptions.ids[read.id].cancellation(),flight.readers.clone());
            drop(active);

            if let Some(mut worker) = worker {
                let guard = Leader { shared:self, key:lookup, flight:&flight };
                worker.owner_expiry=Some((deadline,subscriptions.ids[read.id].cancellation()));
                let result = worker.run(|worker,_| compute(worker));
                *flight.result.lock().map_err(|_| Error::Internal)? = Some(result);
                drop(guard);
            }

            let mut slot = flight.result.lock().map_err(|_| Error::Internal)?;
            loop {
                read.stop.check(deadline)?;
                if let Some(result) = slot.as_ref() {
                    let completed = result.as_ref().map_err(|e| *e)?;
                    let mut answer = None;
                    subscriptions.deliver(read.id, read.lease, read.grant, completed, |value| {
                        answer = Some(*value);
                        Ok(())
                    })?;
                    return answer.ok_or(Error::Internal);
                }
                // Timed wake checks local cancellation even while another
                // connection is blocked preparing its catalog snapshot.
                let wait = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(10));
                slot = flight.changed.wait_timeout(slot, wait).map_err(|_| Error::Internal)?.0;
            }
        }
    }
}
