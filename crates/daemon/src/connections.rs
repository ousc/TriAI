//! A checkout owns one connection. A cancellation callback points to exactly
//! one generation, never to the reusable pool slot. Dropping a checkout
//! without a normal return discards the connection.
use crate::{protocol::Error, scheduler::Permit};
use std::{
    sync::{Arc, Mutex, Weak},
    time::Instant,
};

pub trait Interruptible: Send + Sync {
    fn configure(&mut self, threads: u64, timeout_ms: u64) -> Result<(), Error>;
    fn interrupt(&self) -> Result<(), Error>;
    fn reset(&mut self) -> Result<(), Error>;
}

#[cfg(feature = "native")]
impl Interruptible for lbug::Connection<'_> {
    fn configure(&mut self, threads: u64, timeout_ms: u64) -> Result<(), Error> {
        self.set_query_timeout(timeout_ms);
        self.set_max_num_threads_for_exec(threads);
        if self.get_max_num_threads_for_exec() != threads {
            return Err(Error::Internal);
        }
        Ok(())
    }
    fn interrupt(&self) -> Result<(), Error> {
        lbug::Connection::interrupt(self).map_err(|_| Error::Internal)
    }
    fn reset(&mut self) -> Result<(), Error> {
        self.configure(1, 0)
    }
}

struct Slot<C> {
    connection: C,
    lifecycle: Mutex<Lifecycle>,
}
struct Lifecycle {
    active: bool,
    failed: bool,
    cancelled: bool,
}

pub struct Callback<C>(Weak<Slot<C>>);
impl<C: Interruptible> Callback<C> {
    /// Concurrent interrupts serialize. Cleanup takes this same lock to
    /// disarm and drain callbacks before any configuration can be changed.
    pub fn cancel(&self) -> Result<bool, Error> {
        let Some(slot) = self.0.upgrade() else {
            return Ok(false);
        };
        let mut state = slot.lifecycle.lock().map_err(|_| Error::Internal)?;
        if !state.active {
            return Ok(false);
        }
        state.cancelled = true;
        if let Err(err) = slot.connection.interrupt() {
            state.failed = true;
            return Err(err);
        }
        Ok(true)
    }

    /// Ladybug resets the interrupt flag when a prepared plan enters
    /// execution. A notification racing planning may need redelivery.
    /// Run on a cancellation worker, never on the service coordinator.
    pub fn cancel_until_stopped(&self, deadline: Instant) -> Result<(), Error> {
        while self.cancel()? {
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Ok(())
    }
}

pub struct Pool<C> {
    idle: Mutex<Vec<C>>,
}

impl<C: Interruptible> Pool<C> {
    pub fn new(connections: Vec<C>) -> Self {
        Self {
            idle: Mutex::new(connections),
        }
    }
    pub fn checkout<'a>(&'a self, permit: &'a Permit) -> Result<Checkout<'a, C>, Error> {
        let mut connection = self
            .idle
            .lock()
            .map_err(|_| Error::Internal)?
            .pop()
            .ok_or(Error::Busy)?;
        let slot = Slot {
            connection: {
                let ms = permit
                    .remaining(Instant::now())?
                    .as_millis()
                    .clamp(1, u64::MAX as u128) as u64;
                connection.configure(permit.parallelism() as u64, ms)?;
                connection
            },
            lifecycle: Mutex::new(Lifecycle {
                active: true,
                failed: false,
                cancelled: false,
            }),
        };
        Ok(Checkout {
            pool: self,
            slot: Arc::new(slot),
            permit,
        })
    }
}

pub struct Checkout<'a, C> {
    pool: &'a Pool<C>,
    slot: Arc<Slot<C>>,
    permit: &'a Permit,
}
impl<C: Interruptible> Checkout<'_, C> {
    pub fn callback(&self) -> Callback<C> {
        Callback(Arc::downgrade(&self.slot))
    }
    /// The worker materializes the result inside the callback. Unwinding,
    /// poisoned locks and uncertain cleanup all prevent connection reuse.
    pub fn run<T>(self, execute: impl FnOnce(&C) -> Result<T, Error>) -> Result<T, Error> {
        let before = self.permit.remaining(Instant::now());
        let cancelled = self
            .slot
            .lifecycle
            .lock()
            .map_err(|_| Error::Internal)?
            .cancelled;
        let result = if cancelled {
            Err(Error::Cancelled)
        } else {
            before.and_then(|_| execute(&self.slot.connection))
        };
        let cancelled = {
            let mut state = self.slot.lifecycle.lock().map_err(|_| Error::Internal)?;
            state.active = false;
            if state.failed {
                return Err(Error::Internal);
            }
            state.cancelled
        };
        // If a callback upgraded before disarm but did not yet reach the
        // mutex, its strong reference prevents unwrapping. Quarantine by drop.
        if let Ok(mut slot) = Arc::try_unwrap(self.slot) {
            slot.connection.reset()?;
            self.pool
                .idle
                .lock()
                .map_err(|_| Error::Internal)?
                .push(slot.connection);
        }
        if cancelled {
            return Err(Error::Cancelled);
        }
        self.permit.remaining(Instant::now())?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{Client, Cost, Dispatch, Limits, Quota, Scheduler};
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };
    fn permit() -> Permit {
        let q = Quota {
            queued: 1,
            running: 1,
            parallelism: 1,
            bytes: 256,
        };
        let mut sched = Scheduler::new(Limits {
            global: q,
            per_client: q,
        })
        .unwrap();
        sched
            .submit(
                Client(1),
                (),
                Cost {
                    parallelism: 1,
                    bytes: 256,
                    deadline: Instant::now() + Duration::from_secs(15),
                },
                256,
            )
            .unwrap();
        let Some(Dispatch::Run { permit, .. }) = sched.dispatch(Instant::now()) else {
            panic!()
        };
        permit
    }
    struct Stub(Arc<AtomicUsize>, bool);
    impl Interruptible for Stub {
        fn configure(&mut self, n: u64, ms: u64) -> Result<(), Error> {
            assert_eq!(n, 1);
            assert!(ms > 0);
            Ok(())
        }
        fn interrupt(&self) -> Result<(), Error> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn reset(&mut self) -> Result<(), Error> {
            if self.1 { Err(Error::Internal) } else { Ok(()) }
        }
    }
    #[test]
    fn stale_callbacks_and_reset_failure() {
        let p = permit();
        let calls = Arc::new(AtomicUsize::new(0));
        let pool = Pool::new(vec![Stub(calls.clone(), false)]);
        let first = pool.checkout(&p).unwrap();
        let old = first.callback();
        assert_eq!(old.cancel(), Ok(true));
        assert_eq!(first.run::<()>(|_| panic!()), Err(Error::Cancelled));
        let second = pool.checkout(&p).unwrap();
        assert_eq!(old.cancel(), Ok(false));
        assert_eq!(second.run(|_| Ok(42)), Ok(42));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let bad = Pool::new(vec![Stub(calls, true)]);
        assert_eq!(
            bad.checkout(&p).unwrap().run(|_| Ok(())),
            Err(Error::Internal)
        );
        assert!(matches!(bad.checkout(&p), Err(Error::Busy)));
    }

    #[cfg(feature = "native")]
    #[test]
    fn only_the_selected_native_connection_is_interrupted() {
        use lbug::{Connection, Database, SystemConfig, Value};
        let db = Database::in_memory(
            SystemConfig::default()
                .max_num_threads(2)
                .buffer_pool_size(128 << 20)
                .max_db_size(1 << 34),
        )
        .unwrap();
        let pool = Pool::new(vec![
            Connection::new(&db).unwrap(),
            Connection::new(&db).unwrap(),
        ]);
        let (p1, p2) = (permit(), permit());
        let slow = pool.checkout(&p1).unwrap();
        let other = pool.checkout(&p2).unwrap();
        let old = slow.callback();
        let check = |c: &Connection<'_>| {
            let rows = c
                .query("RETURN 42")
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(rows, vec![vec![Value::Int64(42)]]);
            Ok(())
        };
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let (result_tx, result_rx) = std::sync::mpsc::channel();
            let worker=scope.spawn(move||slow.run(|c|{
                let mut prepared=c.prepare("UNWIND range(1, 20000) AS i UNWIND range(1, 20000) AS j RETURN sum((i+j) % 7)").expect("prepare interrupt workload");
                tx.send(()).unwrap();
                let result=c.execute(&mut prepared,vec![]);
                result_tx.send(result.map(drop).map_err(|e|format!("{e:?}"))).unwrap();
                Ok(())
            }));
            rx.recv().unwrap();
            old.cancel_until_stopped(Instant::now() + Duration::from_secs(5))
                .unwrap();
            other.run(check).unwrap();
            let outcome = worker.join().unwrap();
            let native = result_rx.recv().unwrap();
            assert!(
                matches!(&native,Err(m) if m.contains("Interrupted.")),
                "expected native interrupt, got {native:?}, worker result {outcome:?}"
            );
            assert_eq!(outcome, Err(Error::Cancelled));
        });
        let next = pool.checkout(&p1).unwrap();
        assert!(!old.cancel().unwrap());
        next.run(check).unwrap();
    }
}
