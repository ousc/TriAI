//! Reopen only the installed, bound first publication. READY is a startup
//! signal. The bridge still authenticates the pipe peer and release.
use super::{DENY, ROOTS, assets, process, receipt};
use serde_json::Value;
use std::{
    ffi::OsString,
    io::Read,
    os::windows::{ffi::OsStringExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use triai_daemon::windows_policy::{private_guard, private_stamped, verify_root};
use windows_sys::Win32::System::{
    Pipes::PeekNamedPipe,
    Threading::{CREATE_NO_WINDOW, QueryFullProcessImageNameW},
};

type Reply<T> = Result<T, &'static str>;
const IO: &str = "UNAVAILABLE";
const STALE: &str = "STALE";
const INVALID: &str = "BAD_FRAME";
const READY: &[u8] = b"READY\n";

struct Pending(Option<Child>);

impl Drop for Pending {
    fn drop(&mut self) {
        let Some(child) = self.0.as_mut() else { return };
        if !matches!(child.try_wait(), Ok(Some(_))) && child.kill().is_ok() {
            let _ = child.wait();
        }
    }
}

fn image(child: &Child, expected: &Path) -> Reply<()> {
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    // SAFETY: query the original process handle with a live writable buffer.
    if unsafe {
        QueryFullProcessImageNameW(child.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
    } == 0 || len == 0 || len as usize >= path.len() {
        return Err(DENY);
    }
    let actual = OsString::from_wide(&path[..len as usize]);
    // The installed image and all ancestors stay pinned. Do not follow
    // aliases returned by a fresh canonicalization or a PID lookup.
    if assets::spelling(Path::new(&actual))? != assets::spelling(expected)? {
        return Err(DENY);
    }
    Ok(())
}

fn available(reader: &impl AsRawHandle) -> Reply<usize> {
    let mut count = 0;
    // SAFETY: the parent owns the only stdout reader. Never enter a blocking
    // read for more bytes than the kernel says are available.
    if unsafe {
        PeekNamedPipe(reader.as_raw_handle(), null_mut(), 0, null_mut(), &mut count, null_mut())
    } == 0 {
        return Err(IO);
    }
    Ok(count as usize)
}

fn ready(child: &mut Child, active: &impl Fn() -> bool, deadline: Instant) -> Reply<()> {
    let mut output = child.stdout.take().ok_or(IO)?;
    let mut frame = [0; READY.len()];
    let mut used = 0;
    loop {
        if !active() { return Err(STALE); }
        if Instant::now() >= deadline || child.try_wait().map_err(|_| IO)?.is_some() {
            return Err(IO);
        }
        let n = available(&output)?;
        if n > frame.len() - used { return Err(INVALID); }
        if n != 0 {
            output.read_exact(&mut frame[used..used + n]).map_err(|_| IO)?;
            used += n;
            if !READY.starts_with(&frame[..used]) { return Err(INVALID); }
            if used == READY.len() {
                if available(&output)? != 0 { return Err(INVALID); }
                if child.stdin.is_some() { child.stdout = Some(output); }
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn start(
    expected: &Value, active: impl Fn() -> bool,
) -> Reply<(PathBuf, String, String, Child)> {
    launch(expected, None, active)
}

pub(crate) fn after_build(
    expected: &Value, api_slot: bool, active: impl Fn() -> bool,
) -> Reply<(PathBuf, String, String, Child)> {
    launch(expected, Some(api_slot), active)
}

fn launch(
    expected: &Value, requested: Option<bool>, active: impl Fn() -> bool,
) -> Reply<(PathBuf, String, String, Child)> {
    if !active() { return Err(STALE); }
    let (resources, data) = ROOTS.get().ok_or(DENY)?;
    if crate::setup::initial_available(data)? { return Err(STALE); }
    let store = data.join("initial").join("knowledge");
    let (producer, stage, grammar, _assets) = assets::pin(resources)?;
    let exe = producer.with_file_name("triai-daemon.exe");
    let _root = verify_root(&store).map_err(|_| STALE)?;

    // The caller has already decoded the selection under the desktop lock.
    // Keep the corresponding private files pinned through the user decision,
    // spawn and handoff; never inspect any recorded checkout paths.
    let profile = data.join("selection").join("profile.json");
    let (bytes, stamp, _profile) = private_guard(&profile).map_err(|_| STALE)?;
    if bytes.len() > triai_daemon::selection_binding::MAX_PROFILE || serde_json::from_slice::<Value>(&bytes).as_ref().ok() != Some(expected) {
        return Err(STALE);
    }
    let _marker = private_guard(&store.join("workspace")).map_err(|_| STALE)?;
    let _binding = private_guard(&store.join("selection.sha256")).map_err(|_| STALE)?;
    let _policy = private_guard(&store.join("policy.json")).map_err(|_| STALE)?;
    let (workspace, api_slot, vector) = receipt::published(&store, expected, &grammar)?;
    if requested.is_some_and(|mode| mode != api_slot) { return Err(STALE); }
    let recheck = || {
        if !active() { return Err(STALE); }
        let (current, identity) = private_stamped(&profile).map_err(|_| STALE)?;
        if current != bytes || identity != stamp { return Err(STALE); }
        let (current_workspace, mode, model) = receipt::published(&store, expected, &grammar)?;
        if current_workspace != workspace || mode != api_slot || model != vector { return Err(STALE); }
        if !active() { return Err(STALE); }
        Ok(())
    };
    recheck()?;
    super::super::query_mode::choose(&store, &workspace, || recheck().is_ok());
    recheck()?;
    let _vector = if vector {
        let model = assets::model(&stage)?;
        recheck()?;
        let cache = triai_daemon::windows_policy::prepare_vector_cache(&store, &workspace)
            .map_err(|_| DENY)?;
        recheck()?;
        Some((model, cache))
    } else {
        None
    };

    let system = process::system_path(false)?;
    let windows = process::system_path(true)?;
    let system = OsString::from_wide(&system[..system.len() - 1]);
    let windows = OsString::from_wide(&windows[..windows.len() - 1]);
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut command = Command::new(&exe);
    command
        .env_clear().env("SystemRoot", &windows).env("windir", &windows)
        .env("PATH", &system).current_dir(&system)
        .env("TRIAI_STORE", &store).env("TRIAI_WORKSPACE", &workspace)
        .creation_flags(CREATE_NO_WINDOW);
    super::super::clause_host(&mut command);
    let sources = requested.is_none()
        && super::super::grant::enable(&mut command, &workspace, "first", api_slot);
    let input = if sources { Stdio::piped() } else { Stdio::null() };
    let mut pending = Pending(Some(command
        .stdin(input).stderr(Stdio::null()).stdout(Stdio::piped())
        .spawn().map_err(|_| IO)?));
    let child = pending.0.as_mut().ok_or(IO)?;
    image(child, &exe)?;
    ready(child, &active, deadline)?;
    recheck()?;
    image(child, &exe)?;
    if Instant::now() >= deadline || child.try_wait().map_err(|_| IO)?.is_some() {
        return Err(IO);
    }
    if !active() { return Err(STALE); }
    Ok((store, workspace, "first".into(), pending.0.take().ok_or(IO)?))
}
