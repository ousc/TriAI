//! Both paths must return a native interruption, never a successful empty result.
#![cfg(feature = "native")]

use lbug::{Connection, Database, Error, SystemConfig, Value};
use std::{sync::Barrier, thread, time::{Duration, Instant}};

const SLOW: &str =
    "UNWIND range(1, 20000) AS i UNWIND range(1, 20000) AS j RETURN sum((i+j) % 7)";

fn short(c: &Connection<'_>) {
    let rows = c.query("RETURN 42").unwrap().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(rows, vec![vec![Value::Int64(42)]]);
}

fn isolate(explicit: bool) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(
        dir.path().join("interrupt.lbug"),
        SystemConfig::default().buffer_pool_size(128 << 20).max_db_size(1 << 34)
            .max_num_threads(2).throw_on_wal_replay_failure(true),
    ).unwrap();
    let slow = Connection::new(&db).unwrap();
    let peer = Connection::new(&db).unwrap();
    short(&slow);
    short(&peer);
    let start = Barrier::new(2);
    slow.set_query_timeout(if explicit { 0 } else { 50 });
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            start.wait();
            match slow.query(SLOW) {
                Err(Error::FailedQuery(msg)) if msg.contains("Interrupted.") => msg,
                Err(other) => panic!("unexpected slow-connection error: {other:?}"),
                Ok(_) => panic!("interrupted query appeared successful"),
            }
        });
        start.wait();
        let began = Instant::now();
        let mut probes = 0;
        let mut interrupts = 0;
        // A request issued before the native query resets its interrupt flag can
        // be lost. Retry only while this connection belongs to the same worker.
        while !worker.is_finished() {
            short(&peer);
            probes += 1;
            if explicit && !worker.is_finished() {
                slow.interrupt().unwrap();
                interrupts += 1;
            }
            if began.elapsed() > Duration::from_secs(15) {
                slow.interrupt().unwrap();
                panic!("cancellation deadline exceeded");
            }
            thread::sleep(Duration::from_millis(2));
        }
        let message = worker.join().unwrap();
        eprintln!("connection=1 explicit={explicit} interrupts={interrupts} error={message}; connection=2 probes={probes}");
        assert!(probes > 0);
        assert_eq!(interrupts > 0, explicit);
    });
    // No outstanding canceller remains when the connection is returned.
    slow.set_query_timeout(0);
    for _ in 0..8 {
        short(&slow);
        short(&peer);
    }
}

#[test]
fn timeout_does_not_interrupt_peer() {
    isolate(false);
}

#[test]
fn explicit_interrupt_does_not_cross_reuse_boundary() {
    isolate(true);
}
