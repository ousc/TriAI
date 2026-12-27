//! Unix-only file identity, private workspace initialization and entropy.
use super::Error;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub(super) fn random_token() -> Result<String, Error> {
    let mut nonce = [0u8; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut nonce))
        .map_err(|_| Error::Internal)?;
    Ok(format!("{:x}", Sha256::digest(nonce)))
}

pub(super) type Stamp = (u64, u64, i64, i64, u64);

pub(super) fn private_stamped(path: &Path) -> Result<(Vec<u8>, Stamp), Error> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Error::Forbidden)?;
    let meta = file.metadata().map_err(|_| Error::Forbidden)?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(Error::Forbidden);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|_| Error::Forbidden)?;
    let stamp = |m: &fs::Metadata| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len());
    let before = stamp(&meta);
    if meta.len() != bytes.len() as u64
        || before != stamp(&file.metadata().map_err(|_| Error::Forbidden)?)
        || before != stamp(&fs::symlink_metadata(path).map_err(|_| Error::Forbidden)?)
    {
        return Err(Error::Forbidden);
    }
    Ok((bytes, before))
}

pub(super) fn prepare_root(root: &Path, workspace: &str) -> Result<PathBuf, Error> {
    if fs::metadata(root).map_err(|_| Error::Forbidden)?.mode() & 0o077 != 0 {
        return Err(Error::Forbidden);
    }
    let marker = root.join("workspace");
    match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&marker) {
        Ok(mut file) => {
            file.write_all(workspace.as_bytes())
                .and_then(|_| file.sync_all())
                .map_err(|_| Error::Internal)?;
            fs::File::open(root).and_then(|dir| dir.sync_all()).map_err(|_| Error::Internal)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if private_stamped(&marker)?.0 != workspace.as_bytes() {
                return Err(Error::Forbidden);
            }
        }
        _ => return Err(Error::Internal),
    }
    let objects = root.join("objects");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&objects).map_err(|_| Error::Internal)?;
    let meta = fs::symlink_metadata(&objects).map_err(|_| Error::Forbidden)?;
    if !meta.is_dir() || meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
        return Err(Error::Forbidden);
    }
    Ok(objects)
}
