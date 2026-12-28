//! Accept only SID-authenticated, overlapped server peers.
use super::{DEADLINE, Policy, Service};
use crate::{
    instance::{Instance, ServerPeer, ServerPipe},
    protocol::Error,
    scheduler::Client,
};
use sha2::{Digest, Sha256};
use std::{
    io::{ErrorKind, Write}, net::Shutdown, path::Path, sync::Arc, thread::{self, JoinHandle},
    time::Duration,
};
use triai_core::package::EvidenceVerifier;

impl<V: EvidenceVerifier + Send + Sync> Service<V> {
    pub fn serve_peer(&self, peer: ServerPeer) -> Result<(), Error> {
        self.serve_authenticated(peer.sid().to_owned(), peer.into_stream())
    }

    fn serve_authenticated(&self, sid: String, output: ServerPipe) -> Result<(), Error> {
        // All connections for the same account share one budget. This key
        // is only for scheduling. Authorization always uses the full SID.
        let mut quota = Sha256::new();
        quota.update(b"triai/windows/read-quota\0");
        quota.update(sid.as_bytes());
        let mut key = [0; 8];
        key.copy_from_slice(&quota.finalize()[..8]);
        self.serve_connection(sid, Client(u64::from_be_bytes(key)), move || {
            // Like the Unix transport, leave time for deadline delivery
            // while the input side is already awaiting the next frame.
            output.set_read_timeout(Some(DEADLINE + Duration::from_secs(5)))
                .map_err(|_| Error::Internal)?;
            output.set_write_timeout(Some(DEADLINE)).map_err(|_| Error::Internal)?;
            let input = output.clone();
            let stop = output.clone();
            Ok((input, output, move || {
                let _ = stop.shutdown(Shutdown::Both);
            }))
        })
    }
}

// Keep the instance lock until all sessions have cancelled their in-flight
// reads and relinquished the database. A pipe shutdown wakes both directions.
#[derive(Default)]
struct Peers(Vec<(ServerPipe, JoinHandle<()>)>);

impl Peers {
    fn reap(&mut self) -> Result<(), Error> {
        for index in (0..self.0.len()).rev() {
            if self.0[index].1.is_finished() {
                let (_, worker) = self.0.swap_remove(index);
                worker.join().map_err(|_| Error::Internal)?;
            }
        }
        Ok(())
    }
}

impl Drop for Peers {
    fn drop(&mut self) {
        for (pipe, _) in &self.0 {
            let _ = pipe.shutdown(Shutdown::Both);
        }
        for (_, worker) in self.0.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Service<Policy> {
    /// Windows read service for an existing private root. Reader startup
    /// diagnostics by themselves cannot satisfy either readiness check.
    pub fn launch_windows(root: &Path, workspace: &str) -> Result<(), Error> {
        if !root.is_absolute() || workspace.trim().is_empty() {
            return Err(Error::Forbidden);
        }
        let worker = std::env::current_exe().map_err(|_| Error::Internal)?
            .with_file_name("triai-reader.exe");
        let guard = crate::windows_policy::verify_root(root)?;
        let policy = Policy::read(root, workspace)?;
        #[cfg(feature="search-text")]
        let positions = super::position_pipe::configured(&policy)?;
        #[cfg(not(feature="search-text"))]
        if std::env::var_os("TRIAI_POSITION_GRANT").is_some() { return Err(Error::Forbidden); }
        let listener = Instance::acquire_overlapped(root).map_err(|_| Error::Forbidden)?;
        let host = Arc::new(Self::open(&listener, policy.clone(), policy, worker)?);
        drop(guard);
        if host.watch.1.is_none() {
            crate::reader::WindowsReader::verify_installed_pair().map_err(|_| Error::Forbidden)?;
        }
        #[cfg(feature="repository-sync")]
        let _fleet = host.installed_repositories()?;
        host.check_worker()?;
        host.initial_policy()?;
        {
            let mut out = std::io::stdout().lock();
            out.write_all(b"READY\n").and_then(|()| out.flush()).map_err(|_| Error::Internal)?;
        }
        #[cfg(feature="search-text")]
        if let Some(pipe) = positions { pipe.start(Arc::clone(&host))?; }
        let mut peers = Peers::default();
        loop {
            peers.reap()?;
            host.initial_policy()?;
            let peer = match listener.accept_timeout(Duration::from_secs(1)) {
                Ok(peer) => peer,
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted
                    | ErrorKind::PermissionDenied | ErrorKind::BrokenPipe
                    | ErrorKind::ConnectionReset) => continue,
                Err(_) => return Err(Error::Internal),
            };
            peers.reap()?;
            if peers.0.len() >= 32 { continue; }
            let sid = peer.sid().to_owned();
            let stream = peer.into_stream();
            let stop = stream.clone();
            let service = Arc::clone(&host);
            let task = thread::Builder::new().name("triai-pipe".into()).spawn(move || {
                let _ = service.serve_authenticated(sid, stream);
            }).map_err(|_| Error::Busy)?;
            peers.0.push((stop, task));
        }
    }
}
