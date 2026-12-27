//! One explicitly approved terminal child. Only a trusted running repository
//! installation can attach a live driver to this channel.
use super::*;
use crate::{
    access::{Access, Authority, Policy, Role},
    protocol::Permission,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, IsTerminal, Read},
    os::{fd::AsRawFd, unix::{fs::{MetadataExt, OpenOptionsExt}, process::CommandExt}},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};
use triai_core::{plan::Plan, session::Sessions};

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Grant {
    workspace: String,
    uid: u32,
    cli_sha256: String,
    repository: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Registration {
    grant: Grant,
    stamp: (u64, u64, i64, i64),
}

fn registration(root: &Path, workspace: &str) -> Result<Registration, Error> {
    let dir = root.symlink_metadata().map_err(|_| DENIED)?;
    if !dir.is_dir() || dir.uid() != uid() || dir.mode() & 0o7777 != 0o700 {
        return Err(DENIED);
    }
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join("tui.json")).map_err(|_| DENIED)?;
    let meta = file.metadata().map_err(|_| DENIED)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != uid()
        || meta.mode() & 0o7777 != 0o600 || meta.len() > 4096 {
        return Err(DENIED);
    }
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes).map_err(|_| DENIED)?;
    if bytes.len() as u64 != meta.len() { return Err(DENIED); }
    let grant: Grant = serde_json::from_slice(&bytes).map_err(|_| DENIED)?;
    if grant.uid != uid() || grant.workspace != workspace || workspace.trim() != workspace
        || workspace.is_empty() || workspace.len() > 256 || workspace.chars().any(char::is_control)
        || grant.cli_sha256.len() != 64
        || !grant.cli_sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(DENIED);
    }
    Ok(Registration { grant, stamp: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()) })
}

pub(super) fn checked_image(path: &Path) -> Result<(File, String), Error> {
    if !path.is_absolute() || path.canonicalize().map_err(|_| DENIED)? != path { return Err(DENIED); }
    let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path).map_err(|_| DENIED)?;
    let meta = file.metadata().map_err(|_| DENIED)?;
    if !meta.is_file() || (meta.uid() != 0 && meta.uid() != uid())
        || meta.mode() & 0o6022 != 0 || meta.mode() & 0o111 == 0 {
        return Err(DENIED);
    }
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest).map_err(|_| DENIED)?;
    Ok((file, format!("{:x}", digest.finalize())))
}

fn image(path: &Path, grant: &Grant) -> Result<File, Error> {
    let (file, digest) = checked_image(path)?;
    if digest != grant.cli_sha256 { return Err(DENIED); }
    Ok(file)
}

pub(crate) struct Host {
    root: PathBuf,
    registration: Registration,
    image: File,
    child: Child,
    endpoint: Option<UnixStream>,
    access: Access,
    serial: u64,
    #[cfg(feature="repository-sync")]
    terminal: Option<crate::repository_sync::host::Terminal>,
}

impl Host {
    #[cfg(feature="repository-sync")]
    pub(super) fn preflight(root: &Path, workspace: &str, cli: &Path, repository: &str) -> Result<(), Error> {
        if !io::stdin().is_terminal() || !io::stderr().is_terminal() { return Err(DENIED); }
        let saved = registration(root, workspace)?;
        if saved.grant.repository.as_deref() != Some(repository) { return Err(DENIED); }
        image(cli, &saved.grant)?;
        Ok(())
    }

    pub(crate) fn start(root: &Path, workspace: &str, cli: &Path) -> Result<Self, Error> {
        Self::launch(root, root, workspace, cli, None)
    }

    #[cfg(feature="repository-sync")]
    pub(crate) fn managed(root: &Path, workspace: &str, cli: &Path,
        terminal: crate::repository_sync::host::Terminal) -> Result<Self, Error> {
        terminal.current()?;
        let grants = super::installation::grant_root(root, workspace, &terminal.binding.repository)?;
        // The original worker pins the installation. Recheck after selection
        // so removing a catalog cannot redirect this session to root grants.
        terminal.current()?;
        let mut host = Self::launch(root, &grants, workspace, cli, Some(&terminal.binding.repository))?;
        terminal.current()?;
        host.terminal = Some(terminal);
        Ok(host)
    }

    fn launch(store: &Path, root: &Path, workspace: &str, cli: &Path, repository: Option<&str>) -> Result<Self, Error> {
        if !io::stdin().is_terminal() || !io::stderr().is_terminal() { return Err(DENIED); }
        let saved = registration(root, workspace)?;
        if saved.grant.repository.as_deref() != repository { return Err(DENIED); }
        let image = image(cli, &saved.grant)?;
        let mut authority = Authority::default();
        authority.register(saved.grant.uid, workspace.into(), Policy { role: Role::Manager, replay: false })?;
        let sessions = BTreeMap::from([(workspace.into(), Sessions::default())]);
        let access = authority.open(uid(), Some(workspace), &sessions)?;
        let (socket, inherited) = UnixStream::pair().map_err(|_| DENIED)?;
        configure(&socket)?;
        configure(&inherited)?;
        let fd = inherited.as_raw_fd();
        if fd < 3 || registration(root, workspace)? != saved { return Err(DENIED); }
        let mut cmd = Command::new(format!("/proc/self/fd/{}", image.as_raw_fd()));
        cmd.arg0(cli).arg("tui").current_dir("/").stdout(Stdio::null())
            .env_clear().env(FD, fd.to_string()).env("TRIAI_STORE", store).env("TRIAI_WORKSPACE", workspace);
        for key in ["TERM", "LANG", "NO_COLOR", "LC_ALL", "LC_CTYPE"] {
            if let Some(value) = env::var_os(key) { cmd.env(key, value); }
        }
        // SAFETY: fcntl is async-signal-safe. Pass only this socket from our
        // CLOEXEC descriptors to the approved executable.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) < 0 { return Err(io::Error::last_os_error()); }
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(|_| DENIED)?;
        Ok(Self { root: root.into(), registration: saved, image, child,
            endpoint: Some(socket), access, serial: 0,
            #[cfg(feature="repository-sync")]
            terminal: None })
    }

    fn current(&self) -> Result<(), Error> {
        #[cfg(feature="repository-sync")]
        if let Some(terminal) = &self.terminal { terminal.current()?; }
        let image = self.image.metadata().map_err(|_| DENIED)?;
        let live = fs::metadata(format!("/proc/{}/exe", self.child.id())).map_err(|_| DENIED)?;
        if (image.dev(), image.ino()) != (live.dev(), live.ino())
            || registration(&self.root, self.access.workspace())? != self.registration {
            return Err(DENIED);
        }
        Ok(())
    }

    fn poll(&mut self, plan: &Plan, policy: impl Fn() -> bool) -> Result<(), Error> {
        let Some(socket) = &self.endpoint else { return Ok(()) };
        self.current()?;
        let mut event = libc::pollfd { fd: socket.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one live poll descriptor, no blocking wait.
        let count = unsafe { libc::poll(&mut event, 1, 0) };
        if count == 0 { return Ok(()); }
        if count < 0 || event.revents != libc::POLLIN || !policy() { return Err(DENIED); }
        let mut input = Sender { socket, pid: self.child.id() };
        let Frame { probe, request: command } = read_frame(&mut input, LIMIT)?;
        if probe.protocol != VERSION || probe.workspace != self.access.workspace()
            || self.serial.checked_add(1) != Some(probe.serial)
            || (self.serial == 0 && command.is_some()) { return Err(DENIED); }
        let request = Request { id: probe.serial.to_string(), op: "workspace_get".into(),
            args: json!({"workspace":probe.workspace}) };
        let checked = self.access.admit(request, |_, _| false, plan)?;
        let (binding, response) = self.access.checked(&checked, |_, scope, _| {
            if !scope.permissions.contains(&Permission::Manage) { return Err(DENIED); }
            #[cfg(feature="repository-sync")]
            if let Some(terminal) = &self.terminal {
                let live = || {
                    self.current()?;
                    if !policy() { return Err(DENIED); }
                    Ok(())
                };
                live()?;
                let response = command.as_ref().map(|r| {
                    terminal.dispatch(&scope, r, &live).unwrap_or_else(|error|
                        Response::Failure { id: r.id.clone(), error })
                });
                return Ok((Some(terminal.binding.clone()), response));
            }
            if command.is_some() { return Err(DENIED); }
            Ok((None, None))
        })?;
        self.current()?;
        if !policy() { return Err(DENIED); }
        self.serial = probe.serial;
        let mut output = socket;
        write_frame(&mut output, &Authorized { probe, uid: uid(), binding, response }, LIMIT)
    }

    pub(crate) fn tick(&mut self, plan: &Plan, policy: impl Fn() -> bool) -> Result<bool, Error> {
        if let Some(status) = self.child.try_wait().map_err(|_| Error::Internal)? {
            return if status.success() { Ok(true) } else { Err(Error::Internal) };
        }
        if self.poll(plan, policy).is_err() {
            self.access.revoke();
            if let Some(socket) = self.endpoint.take() { let _ = socket.shutdown(Shutdown::Both); }
        }
        Ok(false)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.access.revoke();
        if let Some(socket) = self.endpoint.take() { let _ = socket.shutdown(Shutdown::Both); }
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn registration_is_private_local_and_cannot_be_reused_after_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
        let path = root.join("tui.json");
        let value = json!({"workspace":"w","uid":uid(),"cli_sha256":"a".repeat(64)});
        let write = |value: &serde_json::Value| {
            fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        };
        write(&value);
        let original = registration(root, "w").unwrap();
        assert!(registration(root, "other").is_err());
        fs::rename(&path, root.join("old")).unwrap();
        assert!(registration(root, "w").is_err());
        symlink(root.join("old"), &path).unwrap();
        assert!(registration(root, "w").is_err());
        fs::remove_file(&path).unwrap();
        write(&value);
        assert!(registration(root, "w").unwrap() != original);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(registration(root, "w").is_err());
        for (key, replacement) in [
            ("cli_sha256", json!("A".repeat(64))), ("uid", json!(uid() ^ 1)),
            ("desktop_sha256", json!("a".repeat(64))), ("role", json!("manager")),
        ] {
            let mut invalid = value.clone();
            invalid[key] = replacement;
            write(&invalid);
            assert!(registration(root, "w").is_err());
        }
    }
}
