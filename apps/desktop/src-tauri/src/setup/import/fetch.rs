use super::{BAD, IO, Path, Pending, Remote, Reply};
use std::{process::{Command, Stdio}, time::{Duration, Instant}};

pub(super) fn download(path: &Path, remote: Remote<'_>, pick: &Pending, target: Option<&super::Pin>) -> Reply<()> {
    // A new, empty worktree for every attempt: no templates, inherited
    // remotes, checkout filters, hooks or submodules.
    let mut init = command(path)?;
    init.args(["init", "--quiet", "--template=", "--initial-branch=main"]);
    if target.is_some_and(|pin| pin.commit.len() == 64) {
        init.arg("--object-format=sha256");
    }
    run(init, pick)?;
    let mut fetch = command(path)?;
    if remote.ssh {
        // This string is constant. Git passes the validated host and path
        // separately. Never enroll a new host key or forward an agent.
        fetch.env("GIT_ALLOW_PROTOCOL", "ssh")
            .env("GIT_SSH_VARIANT", "ssh")
            .env("GIT_SSH_COMMAND", concat!(
                "ssh -F none -o BatchMode=yes -o StrictHostKeyChecking=yes ",
                "-o UpdateHostKeys=no -o ForwardAgent=no -o ClearAllForwardings=yes ",
                "-o PermitLocalCommand=no -o ConnectTimeout=15 -o PreferredAuthentications=publickey"
            ));
        #[cfg(unix)]
        if let Some(socket) = std::env::var_os("SSH_AUTH_SOCK").filter(|p| Path::new(p).is_absolute()) {
            fetch.env("SSH_AUTH_SOCK", socket);
        }
    } else {
        // Curl must not discover credentials from the user's .netrc.
        fetch.env("GIT_ALLOW_PROTOCOL", "https").env("HOME", path).env("USERPROFILE", path);
    }
    let refspec = match target {
        Some(pin) => format!("+refs/heads/{0}:refs/heads/{0}", pin.branch),
        None => "+refs/heads/*:refs/heads/*".to_owned(),
    };
    fetch.args(["fetch", "--atomic", "--quiet", "--no-tags",
        "--no-write-fetch-head", "--no-recurse-submodules", "--no-auto-maintenance",
        "--update-head-ok", "--", remote.url, &refspec]);
    run(fetch, pick)?;
    if let Some(url) = super::safe_origin(remote.url) {
        save_origin(path, url)?;
    }
    Ok(())
}

// Restrict the PR to a commit reachable from its named head. This directory
// is private to this import; never move a ref in a previously indexed clone.
pub(super) fn pin(path: &Path, pin: &super::Pin, pick: &Pending) -> Reply<()> {
    let offered = super::refs::inspect(path).map_err(|_| BAD)?;
    let head = offered["branches"].as_array().ok_or(BAD)?.iter()
        .find(|row| row["name"] == pin.branch)
        .and_then(|row| row["commit"].as_str()).ok_or("STALE")?;
    if head.len() != pin.commit.len() { return Err("STALE"); }
    if head == pin.commit { return Ok(()); }
    let mut ancestry = command(path)?;
    ancestry.env("GIT_NO_LAZY_FETCH", "1")
        .args(["merge-base", "--is-ancestor", &pin.commit, head]);
    run(ancestry, pick).map_err(|e| if e == BAD { "STALE" } else { e })?;
    let mut update = command(path)?;
    update.args(["update-ref", "--no-deref", &format!("refs/heads/{}", pin.branch),
        &pin.commit, head]);
    run(update, pick)
}

pub(in crate::setup) fn save_origin(path: &Path, url: &str) -> Reply<()> {
    let url = super::safe_origin(url).ok_or(BAD)?;
    for (key, value) in [
        ("remote.origin.url", url),
        ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
    ] {
        if !command(path)?
            .args(["config", "--local", "--no-includes", "--replace-all", key, value])
            .status().map_err(|_| IO)?.success()
        {
            return Err(IO);
        }
    }
    Ok(())
}

pub(in crate::setup) fn command(path: &Path) -> Reply<Command> {
    #[cfg(unix)]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let mut cmd = Command::new("/usr/bin/git");
        cmd.env_clear().env("PATH", "/usr/bin:/bin").process_group(0);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        // Do not consult a user-controlled PATH or use a command wrapper.
        let mut cmd = Command::new(r"C:\Program Files\Git\cmd\git.exe");
        let system = std::env::var_os("SystemRoot").ok_or(IO)?;
        if !Path::new(&system).is_absolute() { return Err(IO); }
        cmd.env_clear().env("SystemRoot", system)
            .env("PATH", r"C:\Program Files\Git\usr\bin;C:\Program Files\Git\mingw64\bin;C:\Windows\System32")
            .creation_flags(CREATE_NO_WINDOW);
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|p| Path::new(p).is_absolute()) {
            cmd.env("USERPROFILE", &profile).env("HOME", profile);
        }
        cmd
    };
    #[cfg(not(any(unix, windows)))]
    let mut cmd: Command = return Err(IO);
    cmd.current_dir(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .env("GIT_DIR", ".git").env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_ATTR_NOSYSTEM", "1").env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0").env("GIT_PROTOCOL_FROM_USER", "0")
        .env("LC_ALL", "C")
        .args(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" },
            "-c", "credential.helper=", "-c", "protocol.allow=never", "-c", "core.fsmonitor=false",
            "-c", "http.followRedirects=false", "-c", "http.sslVerify=true",
            "-c", "fetch.fsckObjects=true", "-c", "transfer.fsckObjects=true",
            "-c", "fetch.unpackLimit=1", "-c", "gc.auto=0", "-c", "maintenance.auto=false"]);
    Ok(cmd)
}

fn run(mut cmd: Command, pick: &Pending) -> Reply<()> {
    drop(pick.current()?);
    let mut child = cmd.spawn().map_err(|_| IO)?;
    #[cfg(windows)]
    let _job = match job(&child) {
        Ok(job) => job,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(IO);
        }
    };
    let start = Instant::now();
    let error = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                drop(pick.current()?);
                return if status.success() { Ok(()) } else { Err(BAD) };
            }
            Err(_) => break IO,
            Ok(None) => {}
        }
        if pick.current().is_err() { break "FORBIDDEN"; }
        if start.elapsed() >= Duration::from_secs(120) { break IO; }
        std::thread::sleep(Duration::from_millis(75));
    };
    #[cfg(unix)]
    {
        use rustix::process::{kill_process_group, Pid, Signal};
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
    }
    #[cfg(windows)]
    drop(_job);
    let _ = child.kill();
    let _ = child.wait();
    Err(error)
}

#[cfg(windows)]
fn job(child: &std::process::Child) -> Reply<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    // SAFETY: create a fresh unnamed non-inheritable job and take ownership
    // exactly once. Both handles outlive the synchronous Win32 calls.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() { return Err(IO); }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(raw, JobObjectExtendedLimitInformation,
            (&raw const limits).cast(), std::mem::size_of_val(&limits) as u32) == 0
            || (AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
                && windows_sys::Win32::System::Threading::WaitForSingleObject(child.as_raw_handle(), 0)
                    != windows_sys::Win32::Foundation::WAIT_OBJECT_0)
        { return Err(IO); }
        Ok(job)
    }
}
