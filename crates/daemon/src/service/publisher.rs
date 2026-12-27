//! Explicit Linux supervisor mode. Input is a bounded, already approved package,
//! never a path or an instruction supplied by a reader.
use super::{Arc, Catalog, Error, Policy, RULES, Service, Sha256, Digest, catalog, failure};
use std::io::{self, Read, Write};

pub(super) fn check_pipes() -> Result<(), Error> {
    use std::os::unix::ffi::OsStrExt;
    if std::env::vars_os().any(|(k, _)| k.as_bytes().starts_with(b"TRIAI_")
        && !matches!(k.to_str(), Some("TRIAI_STORE" | "TRIAI_WORKSPACE")))
    {
        return Err(Error::Forbidden);
    }
    for fd in [0, 1] {
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}")).map_err(|_| Error::Forbidden)?;
        if !path.as_os_str().as_bytes().starts_with(b"pipe:[") {
            return Err(Error::Forbidden);
        }
    }
    Ok(())
}

fn publish(service: &Service<Policy>, bytes: &[u8]) -> Result<(), Error> {
    service.initial_policy()?;
    let fingerprint = format!("{:x}", Sha256::digest(bytes));
    // Full validation belongs to stage(), with the committed parent history.
    #[derive(serde::Deserialize)]
    struct Header { release: String, parent: String }
    let header: Header = serde_json::from_slice(bytes).map_err(|_| Error::BadPackage)?;
    if service.policy.approved.get(&header.release) != Some(&fingerprint) {
        return Err(Error::Forbidden);
    }
    let db = &service.catalog;
    let grant = db.connect("supervisor".into()).map_err(failure)?;
    let result = (|| {
        service.authorize(&grant)?;
        let target = db.observe_child(&grant, &header.parent, fingerprint).map_err(failure)?;
        let candidate = db.stage(&grant, bytes, target, RULES).map_err(failure)?;
        if !service.policy.allows(&candidate.package) { return Err(Error::Forbidden); }
        db.publish_checked(&grant, candidate, || {
            // This callback runs inside the catalog lock. Do not re-enter it.
            service.initial_policy().map_err(|_| catalog::Error::Denied)
        }).map_err(failure)?;
        Ok(())
    })();
    let _ = db.revoke(&grant);
    result
}

pub(super) fn start(service: Arc<Service<Policy>>) -> Result<(), Error> {
    std::thread::Builder::new().name("triai-publish".into()).spawn(move || {
        let mut input = io::stdin().lock();
        let mut header = [0; 4];
        while input.read_exact(&mut header).is_ok() {
            let size = u32::from_be_bytes(header) as usize;
            if !(1..=64 * 1024 * 1024).contains(&size) { break; }
            let mut bytes = vec![0; size];
            if input.read_exact(&mut bytes).is_err() { break; }
            let status = if publish(&service, &bytes).is_ok() { "PUBLISHED" } else { "REJECTED" };
            let mut out = io::stdout().lock();
            if writeln!(out, "{status}").and_then(|_| out.flush()).is_err() { break; }
        }
    }).map_err(|_| Error::Internal)?;
    Ok(())
}
