//! A single coordinator owns the ready ring. Workers own non-cloneable
//! permits until they exit. Slow writers keep their byte reservation but
//! never retain a database connection or a worker slot.
use crate::protocol::{Error, MAX_FRAME, Response};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Write},
    sync::{Arc, Mutex},
    time::Instant,
};

/// Assigned by the authenticated service, never taken from the request ID.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Client(pub u64);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Quota {
    pub queued: usize,
    pub running: usize,
    pub parallelism: usize,
    /// Serialized payload bytes. Each frame also has a four-byte header.
    pub bytes: usize,
}

impl Quota {
    fn valid(self) -> bool {
        self.queued != 0 && self.running != 0 && self.parallelism != 0 && self.bytes != 0
    }

    fn fits(self, limit: Self, job: Cost) -> bool {
        self.running < limit.running
            && job.parallelism <= limit.parallelism.saturating_sub(self.parallelism)
            && job.bytes <= limit.bytes.saturating_sub(self.bytes)
    }

    fn reserve(&mut self, job: Cost) {
        self.running += 1;
        self.parallelism += job.parallelism;
        self.bytes += job.bytes;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub global: Quota,
    pub per_client: Quota,
}

#[derive(Clone, Copy, Debug)]
pub struct Cost {
    pub parallelism: usize,
    /// Upper bound, at most the negotiated frame limit.
    pub bytes: usize,
    pub deadline: Instant,
}

#[derive(Default)]
struct Usage {
    global: Quota,
    clients: BTreeMap<Client, Quota>,
}

impl Usage {
    fn update(&mut self, client: Client, apply: impl Fn(&mut Quota)) {
        apply(&mut self.global);
        let entry = self.clients.entry(client).or_default();
        apply(entry);
        if *entry == Quota::default() {
            self.clients.remove(&client);
        }
    }

    fn client(&self, id: Client) -> Quota {
        self.clients.get(&id).copied().unwrap_or_default()
    }
}

/// Pass this permit into the actual blocking worker. Never put it in a
/// timeout waiter that could disappear before the worker has stopped.
pub struct Permit {
    client: Client,
    cost: Cost,
    usage: Arc<Mutex<Usage>>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.usage.lock().unwrap().update(self.client, |q| {
            q.running -= 1;
            q.parallelism -= self.cost.parallelism;
            q.bytes -= self.cost.bytes;
        });
    }
}

impl Permit {
    pub fn parallelism(&self) -> usize {
        self.cost.parallelism
    }

    pub fn remaining(&self, now: Instant) -> Result<std::time::Duration, Error> {
        if now >= self.cost.deadline {
            return Err(Error::Timeout);
        }
        Ok(self.cost.deadline.duration_since(now))
    }

    /// Serialize into the pre-reserved budget, without building a second
    /// unbounded output vector. Failure discards every partial byte.
    pub fn finish(mut self, response: &Response) -> Result<Frame, Error> {
        self.remaining(Instant::now())?;
        let mut payload = Limited {
            data: Vec::with_capacity(self.cost.bytes),
            ceiling: self.cost.bytes,
        };
        serde_json::to_writer(&mut payload, response).map_err(|_| Error::BadFrame)?;
        self.remaining(Instant::now())?;
        let frame = Frame {
            payload: payload.data,
            client: self.client,
            usage: self.usage.clone(),
            deadline: self.cost.deadline,
            reserved: self.cost.bytes,
        };
        self.cost.bytes = 0; // Ownership transferred to the outbound queue.
        Ok(frame)
    }
}

struct Limited {
    data: Vec<u8>,
    ceiling: usize,
}
impl Write for Limited {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.ceiling - self.data.len() {
            return Err(io::Error::other("response exceeds frame budget"));
        }
        self.data.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The writer must still recheck authorization before sending. Dropping a
/// frame (disconnect, timeout or successful send) releases its buffer quota.
pub struct Frame {
    payload: Vec<u8>,
    client: Client,
    usage: Arc<Mutex<Usage>>,
    deadline: Instant,
    reserved: usize,
}

impl Frame {
    pub fn payload(&self, now: Instant) -> Result<&[u8], Error> {
        if now >= self.deadline {
            return Err(Error::Timeout);
        }
        Ok(&self.payload)
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        drop(std::mem::take(&mut self.payload));
        self.usage
            .lock()
            .unwrap()
            .update(self.client, |q| q.bytes -= self.reserved);
    }
}

pub enum Dispatch<T> {
    Run {
        client: Client,
        job: T,
        permit: Permit,
    },
    Expired {
        client: Client,
        job: T,
    },
}

pub struct Scheduler<T> {
    limits: Limits,
    usage: Arc<Mutex<Usage>>,
    ready: VecDeque<Client>,
    queues: BTreeMap<Client, VecDeque<(T, Cost)>>,
}

impl<T> Scheduler<T> {
    pub fn new(limits: Limits) -> Result<Self, Error> {
        if !limits.global.valid() || !limits.per_client.valid() {
            return Err(Error::BadQuery);
        }
        Ok(Self {
            limits,
            usage: Arc::default(),
            ready: VecDeque::new(),
            queues: BTreeMap::new(),
        })
    }

    pub fn usage(&self, client: Client) -> (Quota, Quota) {
        let u = self.usage.lock().unwrap();
        (u.global, u.client(client))
    }

    /// Reserve for an already dequeued request without adding another queue.
    /// Never bypass clients waiting on this scheduler's ready ring.
    pub fn try_reserve(&self, client: Client, cost: Cost, frame: u32) -> Result<Permit, Error> {
        if cost.deadline <= Instant::now() { return Err(Error::Timeout); }
        if cost.bytes == 0 || cost.bytes > frame.min(MAX_FRAME) as usize {
            return Err(Error::BadFrame);
        }
        if cost.parallelism == 0 { return Err(Error::BadQuery); }
        let mut usage = self.usage.lock().map_err(|_| Error::Internal)?;
        if !self.ready.is_empty() || !usage.global.fits(self.limits.global, cost)
            || !usage.client(client).fits(self.limits.per_client, cost)
        {
            return Err(Error::Busy);
        }
        usage.update(client, |q| q.reserve(cost));
        Ok(Permit { client, cost, usage: self.usage.clone() })
    }

    pub fn submit(
        &mut self,
        client: Client,
        job: T,
        cost: Cost,
        negotiated_frame: u32,
    ) -> Result<(), Error> {
        if cost.deadline <= Instant::now() {
            return Err(Error::Timeout);
        }
        if cost.bytes == 0 || cost.bytes > negotiated_frame.min(MAX_FRAME) as usize {
            return Err(Error::BadFrame);
        }
        if cost.parallelism == 0 {
            return Err(Error::BadQuery);
        }
        let mut u = self.usage.lock().unwrap();
        let global = self.limits.global;
        let local = self.limits.per_client;
        if u.global.queued >= global.queued
            || u.client(client).queued >= local.queued
            || !Quota::default().fits(global, cost)
            || !Quota::default().fits(local, cost)
        {
            return Err(Error::Busy);
        }
        let queue = self.queues.entry(client).or_default();
        if queue.is_empty() {
            self.ready.push_back(client);
        }
        queue.push_back((job, cost));
        u.update(client, |q| q.queued += 1);
        Ok(())
    }

    /// Only queued jobs are returned. Running work keeps its permit, even
    /// after the connection has been closed and cancellation signalled.
    pub fn disconnect(&mut self, client: Client) -> Vec<T> {
        let Some(queue) = self.queues.remove(&client) else {
            return Vec::new();
        };
        self.ready.retain(|c| *c != client);
        self.usage
            .lock()
            .unwrap()
            .update(client, |q| q.queued -= queue.len());
        queue.into_iter().map(|(job, _)| job).collect()
    }

    /// At most one visit to each ready client per poll. A blocked writer or
    /// saturated client does not prevent dispatch from another queue.
    pub fn dispatch(&mut self, now: Instant) -> Option<Dispatch<T>> {
        let mut u = self.usage.lock().unwrap();
        for _ in 0..self.ready.len() {
            let client = self.ready.pop_front()?;
            let queue = self.queues.get_mut(&client)?;
            let cost = queue.front()?.1;
            let expired = now >= cost.deadline;
            if !expired
                && (!u.global.fits(self.limits.global, cost)
                    || !u.client(client).fits(self.limits.per_client, cost))
            {
                self.ready.push_back(client);
                continue;
            }
            let (job, _) = queue.pop_front()?;
            if queue.is_empty() {
                self.queues.remove(&client);
            } else {
                self.ready.push_back(client);
            }
            u.update(client, |q| q.queued -= 1);
            if expired {
                return Some(Dispatch::Expired { client, job });
            }
            u.update(client, |q| q.reserve(cost));
            let permit = Permit {
                client,
                cost,
                usage: self.usage.clone(),
            };
            return Some(Dispatch::Run {
                client,
                job,
                permit,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;
    const A: Client = Client(1);
    const B: Client = Client(2);

    fn scheduler() -> Scheduler<u64> {
        Scheduler::new(Limits {
            global: Quota {
                queued: 4,
                running: 2,
                parallelism: 3,
                bytes: 1024,
            },
            per_client: Quota {
                queued: 3,
                running: 2,
                parallelism: 2,
                bytes: 512,
            },
        })
        .unwrap()
    }

    fn cost() -> Cost {
        Cost {
            parallelism: 1,
            bytes: 256,
            deadline: Instant::now() + Duration::from_secs(60),
        }
    }

    fn run(s: &mut Scheduler<u64>, expected: (Client, u64)) -> Permit {
        let Some(Dispatch::Run {
            client,
            job,
            permit,
        }) = s.dispatch(Instant::now())
        else {
            panic!("expected work")
        };
        assert_eq!((client, job), expected);
        permit
    }

    #[test]
    fn round_robin_and_bounded_admission() {
        let mut s = scheduler();
        for n in 0..3 {
            s.submit(A, n, cost(), 256).unwrap();
        }
        assert_eq!(s.submit(A, 3, cost(), 256), Err(Error::Busy));
        s.submit(B, 4, cost(), 256).unwrap();
        assert_eq!(s.submit(B, 5, cost(), 256), Err(Error::Busy));
        let a = run(&mut s, (A, 0));
        let b = run(&mut s, (B, 4));
        assert!(s.dispatch(Instant::now()).is_none());
        assert_eq!(
            s.usage(A).0,
            Quota {
                queued: 2,
                running: 2,
                parallelism: 2,
                bytes: 512
            }
        );
        assert_eq!(s.disconnect(A), vec![1, 2]);
        assert_eq!(s.usage(A).1.running, 1);
        drop((a, b));
        assert_eq!(s.usage(A), (Quota::default(), Quota::default()));
    }

    #[test]
    fn slow_receiver_keeps_bytes_only_and_does_not_block_others() {
        let mut s = scheduler();
        let mut large = cost();
        large.bytes = 512;
        s.submit(A, 1, large, 512).unwrap();
        s.submit(A, 2, cost(), 512).unwrap();
        let reply = Response::Success {
            id: "1".into(),
            result: json!({"items":["one"]}),
        };
        let buffered = run(&mut s, (A, 1)).finish(&reply).unwrap();
        assert_eq!(
            s.usage(A).1,
            Quota {
                queued: 1,
                bytes: 512,
                ..Quota::default()
            }
        );
        assert!(s.dispatch(Instant::now()).is_none());
        s.submit(B, 3, cost(), 512).unwrap();
        drop(run(&mut s, (B, 3)));
        assert_eq!(
            buffered.payload(Instant::now()).unwrap(),
            serde_json::to_vec(&reply).unwrap()
        );
        assert_eq!(buffered.payload(large.deadline), Err(Error::Timeout));
        drop(buffered);
        drop(run(&mut s, (A, 2)));
        assert_eq!(s.usage(A).0, Quota::default());
    }

    #[test]
    fn deadline_and_size_errors_do_not_publish_partial_results() {
        let mut s = scheduler();
        let budget = cost();
        s.submit(A, 1, budget, 256).unwrap();
        assert!(matches!(
            s.dispatch(budget.deadline),
            Some(Dispatch::Expired { client: A, job: 1 })
        ));
        assert_eq!(s.submit(A, 2, budget, 255), Err(Error::BadFrame));
        s.submit(A, 3, budget, 256).unwrap();
        let oversized = Response::Success {
            id: "3".into(),
            result: json!("x".repeat(300)),
        };
        let permit = run(&mut s, (A, 3));
        assert_eq!(permit.remaining(budget.deadline), Err(Error::Timeout));
        assert_eq!(s.usage(A).1.running, 1);
        assert!(matches!(permit.finish(&oversized), Err(Error::BadFrame)));
        assert_eq!(s.usage(A).0, Quota::default());
    }

    #[test]
    fn parallelism_is_reserved_until_worker_exit() {
        let mut s = scheduler();
        let mut heavy = cost();
        heavy.parallelism = 2;
        s.submit(A, 0, heavy, 256).unwrap();
        s.submit(B, 1, heavy, 256).unwrap();
        let permit = run(&mut s, (A, 0));
        assert_eq!(permit.parallelism(), 2);
        assert!(s.dispatch(Instant::now()).is_none());
        assert!(s.disconnect(A).is_empty());
        assert!(s.dispatch(Instant::now()).is_none());
        drop(permit);
        drop(run(&mut s, (B, 1)));
        assert_eq!(s.usage(B).0, Quota::default());
    }
}
