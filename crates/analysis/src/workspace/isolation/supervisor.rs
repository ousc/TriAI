//! Dedicated Linux supervisor transport. The authority is a connected private
//! stream to a host-selected supervisor, never a path taken from a repository.
//! A guest cannot supply a receipt over stdout. Each attempt uses its own
//! stream, with a fresh challenge and no retry on a broken exchange.
use super::{DigestId, Gap, Invocation, Receipt, Sandbox};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, VecDeque},
    io::{Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::{Duration, Instant},
};

const PROTOCOL: &str = "triai-isolated-run/1";
const MAX_HEADER: usize = 1024 * 1024;
const MAX_BYTES: usize = 128 * 1024 * 1024;

pub struct Supervisor {
    channels: VecDeque<UnixStream>,
    limit: Duration,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attestation {
    protocol: String,
    challenge: DigestId,
    plan: DigestId,
    image: DigestId,
    run: DigestId,
    private_root: bool,
    network_disabled: bool,
    immutable_inputs: bool,
    reads: Vec<String>,
    reads_closed: bool,
    success: bool,
    length: usize,
    output: DigestId,
}

pub(super) fn challenge() -> Result<DigestId, Gap> {
    let mut nonce = [0u8; 32];
    // SAFETY: the destination is writable for exactly the requested length.
    let n = unsafe { libc::getrandom(nonce.as_mut_ptr().cast(), nonce.len(), 0) };
    if n != nonce.len() as isize { return Err(Gap::IsolationUnavailable); }
    Ok(nonce)
}

fn remaining(deadline: Instant) -> Result<Duration, Gap> {
    deadline.checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero()).ok_or(Gap::ExecutionFailed)
}

fn send(io: &mut UnixStream, mut data: &[u8], deadline: Instant) -> Result<(), Gap> {
    while !data.is_empty() {
        io.set_write_timeout(Some(remaining(deadline)?)).map_err(|_| Gap::ExecutionFailed)?;
        let n = io.write(data).map_err(|_| Gap::ExecutionFailed)?;
        if n == 0 { return Err(Gap::ExecutionFailed); }
        data = &data[n..];
    }
    Ok(())
}

fn receive(io: &mut UnixStream, mut bytes: &mut [u8], deadline: Instant) -> Result<(), Gap> {
    while !bytes.is_empty() {
        io.set_read_timeout(Some(remaining(deadline)?)).map_err(|_| Gap::ExecutionFailed)?;
        let n = io.read(bytes).map_err(|_| Gap::ExecutionFailed)?;
        if n == 0 { return Err(Gap::InvalidReceipt); }
        bytes = &mut bytes[n..];
    }
    Ok(())
}

impl Supervisor {
    /// Host retains the authorized supervisor process for both attempts.
    /// Credentials complement the private descriptors, never authorize a
    /// connection selected by the guest. No tool data is sent before checks.
    pub fn attach(
        channels: [UnixStream; 2], pid: u32, uid: u32, limit: Duration,
    ) -> Result<Self, Gap> {
        if pid == 0 || limit.is_zero() || limit > Duration::from_secs(600) {
            return Err(Gap::Unauthorized);
        }
        for channel in &channels {
            let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            // SAFETY: live socket, initialized ucred and matching size.
            let result = unsafe {
                libc::getsockopt(channel.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED,
                    std::ptr::addr_of_mut!(cred).cast(), &mut len)
            };
            if result != 0 || len as usize != std::mem::size_of::<libc::ucred>()
                || u32::try_from(cred.pid) != Ok(pid) || cred.uid != uid
            {
                return Err(Gap::Unauthorized);
            }
        }
        Ok(Self { channels: VecDeque::from(channels), limit })
    }
}

impl Sandbox for Supervisor {
    fn execute(&mut self, inv: Invocation<'_>) -> Result<Receipt, Gap> {
        let mut io = self.channels.pop_front().ok_or(Gap::IsolationUnavailable)?;
        let deadline = Instant::now() + self.limit;
        let nonce = challenge()?;
        let image: DigestId = Sha256::digest(inv.image).into();
        let mut size = inv.image.len();
        let mut files = Vec::new();
        for (name, bytes) in inv.inputs {
            size = size.checked_add(bytes.len()).ok_or(Gap::InvalidBoundary)?;
            if size > MAX_BYTES { return Err(Gap::InvalidBoundary); }
            let hash: DigestId = Sha256::digest(*bytes).into();
            files.push((name, bytes.len(), hash));
        }
        if size > MAX_BYTES { return Err(Gap::InvalidBoundary); }
        // LE u32 header size, canonical JSON tuple, then image and files
        // concatenated in the announced order. No ambient handles transferred.
        let data = serde_json::to_vec(&(PROTOCOL, nonce, inv.plan, inv.kind, image,
            inv.image.len(), inv.arguments, inv.environment, files)).map_err(|_| Gap::Manifest)?;
        if data.len() > MAX_HEADER { return Err(Gap::InvalidBoundary); }
        send(&mut io, &(data.len() as u32).to_le_bytes(), deadline)?;
        send(&mut io, &data, deadline)?;
        send(&mut io, inv.image, deadline)?;
        for bytes in inv.inputs.values() { send(&mut io, bytes, deadline)?; }
        io.shutdown(std::net::Shutdown::Write).map_err(|_| Gap::ExecutionFailed)?;
        let mut length = [0; 4];
        receive(&mut io, &mut length, deadline)?;
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_HEADER { return Err(Gap::InvalidReceipt); }
        let mut header = vec![0; length];
        receive(&mut io, &mut header, deadline)?;
        let proof: Attestation = serde_json::from_slice(&header).map_err(|_| Gap::InvalidReceipt)?;
        if proof.protocol != PROTOCOL || proof.challenge != nonce || proof.plan != inv.plan
            || proof.image != image || proof.length > MAX_BYTES || proof.run == [0; 32]
            || !proof.private_root || !proof.network_disabled || !proof.immutable_inputs
        { return Err(Gap::InvalidReceipt); }
        if !proof.success { return Err(Gap::ExecutionFailed); }
        let mut reads = BTreeSet::new();
        for name in proof.reads {
            if !inv.inputs.contains_key(&name) || !reads.insert(name) {
                return Err(Gap::InvalidReceipt);
            }
        }
        let mut output = vec![0; proof.length];
        receive(&mut io, &mut output, deadline)?;
        let digest: DigestId = Sha256::digest(&output).into();
        if digest != proof.output { return Err(Gap::InvalidReceipt); }
        remaining(deadline)?;
        Ok(Receipt { run: proof.run, plan: proof.plan, image, reads,
            reads_closed: proof.reads_closed, output })
    }
}
