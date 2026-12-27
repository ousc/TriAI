//! Linux only. The inherited descriptor belongs to the launcher. Never
//! construct an owning Rust value from an environment-supplied descriptor.
use std::{
    ffi::{c_int,c_short,c_ulong},
    io,
    os::{fd::AsRawFd,unix::net::UnixStream},
};

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

unsafe extern "C" {
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
}

fn protect(fd: c_int) -> io::Result<()> {
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    if fd < 3 { return Ok(()); }
    // SAFETY: Linux F_SETFD accepts one int. This only restricts inheritance,
    // without reading, taking ownership of, or closing a supplied fd.
    if unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Run before GTK or any other child is started, including when the reader
/// grant is unavailable or the build deliberately disables management.
pub fn protect_inherited() -> io::Result<()> {
    if let Some(fd) = std::env::var("TRIAI_REPOSITORY_SYNC_FD").ok().and_then(|v|v.parse().ok()) {
        protect(fd)?;
    }
    Ok(())
}

// Never read or peek at protocol frames. Wait for peer shutdown, including
// the half-close case, or local teardown. Unexpected poll errors fail closed.
pub fn closed(stream: &UnixStream, timeout_ms: c_int) -> bool {
    const POLLRDHUP: c_short = 0x2000;
    let mut item = PollFd { fd: stream.as_raw_fd(), events: POLLRDHUP, revents: 0 };
    loop {
        // SAFETY: one live writable pollfd and a borrowed descriptor. Linux
        // reports hangup, invalid descriptor and errors without a data mask.
        let n = unsafe { poll(&mut item, 1, timeout_ms) };
        if n >= 0 { return n != 0; }
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted { return true; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read,Write},net::Shutdown};

    #[test]
    fn peer_shutdown_is_detected_without_stealing_frames() {
        let (mut client,mut server)=UnixStream::pair().unwrap();
        server.write_all(b"frame").unwrap();
        assert!(!closed(&client,0));
        server.shutdown(Shutdown::Write).unwrap();
        assert!(closed(&client,1000));
        let mut data=[0;5];
        client.read_exact(&mut data).unwrap();
        assert_eq!(&data,b"frame");
    }

    #[test]
    fn protect_retains_the_channel_and_confines_inheritance() {
        const F_GETFD:c_int=1;
        let (a,b)=UnixStream::pair().unwrap();
        let fd=a.as_raw_fd();
        protect(fd).unwrap();
        // SAFETY: F_GETFD takes no third argument, and a remains live.
        assert_eq!(unsafe{fcntl(fd,F_GETFD)},1);
        assert!(!closed(&b,0));
        a.shutdown(Shutdown::Both).unwrap();
        assert!(closed(&a,1000));
    }
}
