//! Lifetime of a macOS service started by a single desktop process.
//! Register before creating threads or launching workers. This watches
//! parent lifetime only; the IPC peer and workspace still need authorization.
#![cfg(target_os = "macos")]

use rustix::{
    io::{FdFlags, fcntl_setfd},
    process::getppid,
};
use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
};

struct Owner {
    queue: OwnedFd,
    pid: u64,
}

fn denied() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

impl Owner {
    fn register(pid: u64) -> io::Result<Self> {
        // SAFETY: kqueue takes no arguments and returns a new descriptor.
        let raw = unsafe { libc::kqueue() };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the successful kqueue call transferred sole ownership.
        let queue = unsafe { OwnedFd::from_raw_fd(raw) };
        fcntl_setfd(&queue, FdFlags::CLOEXEC)?;
        let owner = Self { queue, pid };
        let change = libc::kevent64_s {
            ident: pid,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT | libc::EV_RECEIPT,
            fflags: libc::NOTE_EXIT | libc::NOTE_EXEC,
            data: 0,
            udata: 0,
            ext: [0; 2],
        };
        // EV_RECEIPT returns EV_ERROR with data zero for a successful add.
        // Do not start on a lost receipt, including an interrupted registration.
        let receipt = owner.event(Some(&change), libc::KEVENT_FLAG_IMMEDIATE)?.ok_or_else(denied)?;
        if receipt.flags & libc::EV_ERROR == 0 || receipt.data != 0 {
            return Err(denied());
        }
        Ok(owner)
    }

    fn event(
        &self,
        change: Option<&libc::kevent64_s>,
        flags: libc::c_uint,
    ) -> io::Result<Option<libc::kevent64_s>> {
        let mut output = std::mem::MaybeUninit::uninit();
        // SAFETY: the input is either one borrowed change or a null pointer
        // with count zero. The output has room for exactly one kevent64_s.
        // The owned descriptor and both buffers remain live across the wait.
        let count = unsafe {
            libc::kevent64(
                self.queue.as_raw_fd(),
                change.map_or(ptr::null(), ptr::from_ref),
                i32::from(change.is_some()),
                output.as_mut_ptr(),
                1,
                flags,
                ptr::null(),
            )
        };
        match count {
            -1 => Err(io::Error::last_os_error()),
            0 => Ok(None),
            1 => {
                // SAFETY: kevent64 returned one initialized record.
                let event = unsafe { output.assume_init() };
                if event.ident != self.pid || event.filter != libc::EVFILT_PROC {
                    return Err(denied());
                }
                Ok(Some(event))
            }
            _ => Err(denied()),
        }
    }

    fn wait(self) -> io::Result<()> {
        loop {
            match self.event(None, 0) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
                Ok(Some(event)) if event.flags & libc::EV_ERROR == 0
                    && event.fflags & libc::NOTE_EXEC == 0
                    && event.fflags & libc::NOTE_EXIT != 0 => return Ok(()),
                // An exec can retain the PID but cannot inherit the session.
                _ => return Err(denied()),
            }
        }
    }
}

/// Independent services omit TRIAI_OWNER_PID. An invalid supplied value or
/// a monitoring failure must abort startup before the service announces READY.
pub(crate) fn supervise_owner() -> io::Result<()> {
    let Some(expected) = std::env::var_os("TRIAI_OWNER_PID") else { return Ok(()) };
    let parent = getppid().ok_or_else(denied)?;
    let raw = parent.as_raw_nonzero().get();
    if raw <= 1 || expected.to_str() != Some(raw.to_string().as_str()) {
        return Err(denied());
    }
    let owner = Owner::register(raw as u64)?;
    // Reparenting while registering must not bind us to a recycled PID.
    // A later departure remains queued even before the waiter starts.
    if getppid() != Some(parent) || owner.event(None, libc::KEVENT_FLAG_IMMEDIATE)?.is_some() {
        return Err(denied());
    }
    std::thread::Builder::new().name("desktop-owner".into()).spawn(move || {
        std::process::exit(if owner.wait().is_ok() { 0 } else { 1 });
    })?;
    Ok(())
}
