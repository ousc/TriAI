//! Darwin checks for filesystem Unix sockets. Keep the run directory pinned
//! until the listener closes, even if its pathname is replaced during shutdown.
use super::{ENDPOINT, RUN, check_owner, identity, permission_denied};
use rustix::fs::{AtFlags, Mode, OFlags, chmodat, openat, statat, unlinkat};
use std::{
    fs::{self, File},
    io,
    os::unix::{fs::MetadataExt, net::SocketAddr},
    path::Path,
};

// Keep the same pinned private directory and never change cwd. Only the
// socket basename differs when Darwin cannot represent the regular pathname.
pub(super) fn endpoint_name(dir: &Path) -> io::Result<&'static str> {
    if SocketAddr::from_pathname(dir.join(ENDPOINT)).is_ok() { return Ok(ENDPOINT); }
    SocketAddr::from_pathname(dir.join("s"))?;
    Ok("s")
}

#[derive(Debug)]
pub(super) struct Run(File, &'static str);

impl Run {
    pub(super) fn open(root: &File, endpoint: &Path) -> io::Result<Self> {
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
        let dir = endpoint.parent().ok_or_else(permission_denied)?;
        let name = endpoint_name(dir)?;
        if dir.join(name) != endpoint { return Err(permission_denied()); }
        let run = Self(File::from(openat(root, RUN, flags, Mode::empty())?), name);
        run.check_path(endpoint)?;
        Ok(run)
    }

    fn check_path(&self, endpoint: &Path) -> io::Result<()> {
        let pinned = self.0.metadata()?;
        let named = fs::symlink_metadata(endpoint.parent().ok_or_else(permission_denied)?)?;
        check_owner(pinned.uid())?;
        if pinned.mode() & 0o7777 != 0o700
            || !named.is_dir()
            || (pinned.dev(), pinned.ino()) != (named.dev(), named.ino())
        {
            return Err(permission_denied());
        }
        Ok(())
    }

    fn mode(&self, socket: (u64, u64)) -> io::Result<u32> {
        let meta = statat(&self.0, self.1, AtFlags::SYMLINK_NOFOLLOW)?;
        check_owner(meta.st_uid)?;
        if meta.st_mode & libc::S_IFMT != libc::S_IFSOCK
            || meta.st_nlink != 1
            || (meta.st_dev as u64, meta.st_ino) != socket
        {
            return Err(permission_denied());
        }
        Ok(u32::from(meta.st_mode) & 0o7777)
    }

    pub(super) fn secure(&self, endpoint: &Path, socket: (u64, u64)) -> io::Result<()> {
        self.mode(socket)?;
        chmodat(
            &self.0,
            self.1,
            Mode::RUSR | Mode::WUSR,
            AtFlags::SYMLINK_NOFOLLOW,
        )?;
        self.verify(endpoint, socket)
    }

    pub(super) fn verify(&self, endpoint: &Path, socket: (u64, u64)) -> io::Result<()> {
        self.check_path(endpoint)?;
        if self.mode(socket)? != 0o600 || identity(endpoint)? != socket {
            return Err(permission_denied());
        }
        Ok(())
    }

    pub(super) fn remove(&self, socket: (u64, u64)) -> io::Result<()> {
        self.mode(socket)?;
        Ok(unlinkat(&self.0, self.1, AtFlags::empty())?)
    }
}
