//! Accept only SID-authenticated, overlapped server peers.
use super::{DEADLINE, Service};
use crate::{instance::ServerPeer, protocol::Error, scheduler::Client};
use sha2::{Digest, Sha256};
use std::{net::Shutdown, time::Duration};
use triai_core::package::EvidenceVerifier;

impl<V: EvidenceVerifier + Send + Sync> Service<V> {
    pub fn serve_peer(&self, peer: ServerPeer) -> Result<(), Error> {
        let sid = peer.sid().to_owned();
        // All connections for the same account share one budget. This key
        // is only for scheduling. Authorization always uses the full SID.
        let mut quota = Sha256::new();
        quota.update(b"triai/windows/read-quota\0");
        quota.update(sid.as_bytes());
        let mut key = [0; 8];
        key.copy_from_slice(&quota.finalize()[..8]);
        self.serve_connection(sid, Client(u64::from_be_bytes(key)), move || {
            let output = peer.into_stream();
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
