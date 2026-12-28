//! The launcher hands off ownership of exactly one READY child. Its socket
//! must independently identify that child before receiving even a Hello.
use super::*;
#[cfg(unix)]
use rustix::process::{Pid, Signal, kill_process_group};
use std::process::Child;

pub(super) struct Daemon(Child);
pub(super) type Owner = Arc<Mutex<Option<Daemon>>>;

pub(super) fn live_pid(owner: &Owner) -> Reply<u32> {
    let mut guard = owner.lock().map_err(|_| DENIED)?;
    let child = &mut guard.as_mut().ok_or(DENIED)?.0;
    if child.try_wait().map_err(|_| OFFLINE)?.is_some() {
        return Err(OFFLINE);
    }
    Ok(child.id())
}

#[cfg(target_os = "macos")]
fn peer_pid(socket: &UnixStream) -> Reply<u32> {
    use std::os::fd::AsRawFd;
    // Darwin sys/un.h: LOCAL_PEERPID returns pid_t at SOL_LOCAL.
    const SOL_LOCAL: i32 = 0;
    const LOCAL_PEERPID: i32 = 2;
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut std::ffi::c_void,
                      size: *mut u32) -> i32;
    }
    let mut pid = 0i32;
    let expected = size_of::<i32>() as u32;
    let mut len = expected;
    // SAFETY: the borrowed stream remains open, the buffer is a writable
    // pid_t and len gives its exact size as Darwin's socklen_t.
    let rc = unsafe {
        getsockopt(socket.as_raw_fd(), SOL_LOCAL, LOCAL_PEERPID,
                   (&raw mut pid).cast(), &mut len)
    };
    if rc != 0 || len != expected || pid <= 0 { return Err(DENIED); }
    Ok(pid as u32)
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return;
        }
        // The launcher creates a private process group for any reader workers.
        #[cfg(unix)]
        if let Some(pid) = Pid::from_raw(self.0.id() as i32) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Session {
    pub(super) fn stop_owned(&self) {
        if let Some(pipe) = &self.position {
            pipe.close();
        }
        if let Some(owner) = &self.owned {
            let process = owner.lock().unwrap_or_else(|e| e.into_inner()).take();
            drop(process);
        }
    }

    pub(super) fn live_pid(&self) -> Reply<u32> {
        live_pid(self.owned.as_ref().ok_or(DENIED)?)
    }

    #[cfg(unix)]
    pub(super) fn verify_peer(&self, socket: &UnixStream) -> Reply<()> {
        if self.owned.is_some() {
            #[cfg(target_os = "linux")]
            let pid = rustix::net::sockopt::socket_peercred(socket)
                .map_err(|_| DENIED)?.pid.as_raw_pid() as u32;
            #[cfg(target_os = "macos")]
            let pid = peer_pid(socket)?;
            if pid != self.live_pid()? {
                return Err(DENIED);
            }
        }
        Ok(())
    }

    fn probe(&self, release: &str) -> Reply<()> {
        // Keep the probe outside the JS safe-integer request counter.
        let request = self.register(json!({
            "id":"18446744073709551615","op":"context",
            "args":{"workspace":self.workspace,"release":release}
        }))?;
        let reply = self.run(request)?;
        let result = &reply["result"];
        if result["workspace"] != self.workspace || result["release"] != release
            || result["rule_version"] != "triai/1"
            || !context_ids(result)
        {
            return Err(DENIED);
        }
        self.live_pid()?;
        Ok(())
    }
}

impl Bridge {
    pub(crate) fn activate(
        &self,
        root: PathBuf,
        workspace: String,
        release: &str,
        process: Child,
    ) -> Reply<()> {
        let mut process = Daemon(process);
        #[cfg(any(target_os = "macos", windows))]
        if crate::service::unsupported_grant(|key| std::env::var_os(key).is_some())
            || std::env::var_os("TRIAI_STORE").is_some()
            || std::env::var_os("TRIAI_WORKSPACE").is_some()
            || workspace.trim() != workspace || workspace.len() > 255
        {
            return Err(DENIED);
        }
        if !Self::valid(&root, &workspace) || release.trim().is_empty()
            || release.len() > 255 || release.chars().any(char::is_control)
        {
            return Err(DENIED);
        }
        let mut session = Session::new(root, workspace);
        session.position = position_pipe::Pipe::take(&mut process.0, release)?;
        session.owned = Some(Arc::new(Mutex::new(Some(process))));
        let session = Arc::new(session);
        {
            let mut route = self.route.lock().map_err(|_| DENIED)?;
            if *route != Route::Empty {
                return Err(DENIED);
            }
            self.session.set(session.clone()).map_err(|_| DENIED)?;
            *route = Route::Starting;
        }
        // No route lock across the handshake. Disconnect can interrupt even
        // an incomplete frame, but no page can borrow this session yet.
        if let Err(error) = session.probe(release) {
            self.disconnect();
            return Err(error);
        }
        let mut route = self.route.lock().map_err(|_| DENIED)?;
        if *route != Route::Starting {
            return Err(DENIED);
        }
        *route = Route::Ready;
        Ok(())
    }
}
