//! One main window owns one connection. No service process, catalog or workspace
//! is owned by this guard. Relaunching creates a fresh guard and a fresh peer.
use std::sync::{Arc, Mutex};

pub fn attach<R: tauri::Runtime>(
    window: &tauri::WebviewWindow<R>,
    bridge: Arc<crate::service::Bridge>,
    repositories: Arc<crate::repositories::Repositories>,
) {
    let lease = WindowLease::open(move || {
        repositories.disconnect();
        bridge.disconnect();
    });
    window.on_window_event(move |event| {
        // CloseRequested may still be vetoed. Wait until the actual native
        // window disappears, even if its WebView has already stopped running.
        if matches!(event, tauri::WindowEvent::Destroyed) {
            lease.finish();
        }
    });
}

struct WindowLease<F: FnOnce()> {
    disconnect: Mutex<Option<F>>,
}

impl<F: FnOnce()> WindowLease<F> {
    fn open(disconnect: F) -> Self {
        Self {
            disconnect: Mutex::new(Some(disconnect)),
        }
    }

    fn finish(&self) {
        let disconnect = self.disconnect.lock().unwrap_or_else(|e| e.into_inner()).take();
        // No lock held while retiring in-flight requests. A late destroy or
        // application teardown must never touch a replacement connection.
        if let Some(disconnect) = disconnect {
            disconnect();
        }
    }
}

impl<F: FnOnce()> Drop for WindowLease<F> {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn destroy_and_explicit_exit_retire_the_same_connection_once() {
        let retired = AtomicUsize::new(0);
        let lease = WindowLease::open(|| {
            retired.fetch_add(1, Ordering::SeqCst);
        });
        std::thread::scope(|threads| {
            threads.spawn(|| lease.finish());
            threads.spawn(|| lease.finish());
        });
        drop(lease);
        assert_eq!(retired.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn teardown_without_destroy_also_releases_the_window() {
        let mut freed = false;
        {
            let _lease = WindowLease::open(|| freed = true);
        }
        assert!(freed);
    }

    #[cfg(unix)]
    #[test]
    fn reopening_does_not_interrupt_a_second_reader() {
        use std::io::{Read, Write};
        use std::net::Shutdown;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        fn pair() -> (UnixStream, UnixStream) {
            let (reader, server) = UnixStream::pair().unwrap();
            for peer in [&reader, &server] {
                peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                peer.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            }
            (reader, server)
        }
        fn check(reader: &mut UnixStream, server: &mut UnixStream) {
            server.write_all(b"instance-1:r2").unwrap();
            let mut bytes = [0; 13];
            reader.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"instance-1:r2");
        }

        let (mut agent, mut agent_peer) = pair();
        let (mut window, mut window_peer) = pair();
        check(&mut agent, &mut agent_peer);
        check(&mut window, &mut window_peer);
        let old = WindowLease::open(move || window.shutdown(Shutdown::Both).unwrap());
        old.finish();
        assert_eq!(window_peer.read(&mut [0]).unwrap(), 0);
        check(&mut agent, &mut agent_peer);

        let (mut reopened, mut reopened_peer) = pair();
        let handle = reopened.try_clone().unwrap();
        let fresh = WindowLease::open(move || handle.shutdown(Shutdown::Both).unwrap());
        drop(old);
        check(&mut reopened, &mut reopened_peer);
        fresh.finish();
        assert_eq!(reopened_peer.read(&mut [0]).unwrap(), 0);
        check(&mut agent, &mut agent_peer);
    }
}
