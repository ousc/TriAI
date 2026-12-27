//! Single-use Darwin worker I/O for READY and one request after isolation.
//! The existing directional pipes remain owned by the worker until it exits.
use crate::{protocol::Error, reader::MAX_TRANSFER};
use std::{io, os::fd::RawFd, time::Instant};

const BLOCK: usize = 16 * 1024;
const LIMIT: usize = MAX_TRANSFER as usize;

fn nonblocking(fd: RawFd, direction: i32) -> Result<(), Error> {
    // SAFETY: isolate() checked these two descriptors in the single-threaded
    // worker. Only status flags on the worker's end of each pipe are changed.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || flags & libc::O_ACCMODE != direction {
            return Err(Error::Forbidden);
        }
        if direction == libc::O_WRONLY && libc::fcntl(fd, libc::F_SETNOSIGPIPE, 1) < 0 {
            return Err(Error::Internal);
        }
        if libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(Error::Internal);
        }
    }
    Ok(())
}

fn timely(deadline: Instant) -> Result<(), Error> {
    if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
}

fn wait(fd: RawFd, events: i16, deadline: Instant) -> Result<(), Error> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Error::Timeout);
        }
        let timeout = remaining.as_millis().clamp(1, 1000) as i32;
        let mut pipe = libc::pollfd { fd, events, revents: 0 };
        // SAFETY: a single initialized, writable entry with a live pipe fd.
        let result = unsafe { libc::poll(&mut pipe, 1, timeout) };
        if result < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(Error::Internal);
        }
        if result == 0 {
            continue;
        }
        // A closed writer may leave buffered bytes. Only read(2) can
        // distinguish that state from an actual end of the frame.
        let closed = pipe.revents & libc::POLLHUP != 0;
        if pipe.revents & (libc::POLLNVAL | libc::POLLERR) != 0
            || (closed && events == libc::POLLOUT)
            || (!closed && pipe.revents & events == 0)
        {
            return Err(Error::Internal);
        }
        return timely(deadline);
    }
}

pub(super) fn read_frame(deadline: Instant) -> Result<Vec<u8>, Error> {
    timely(deadline)?;
    let fd = libc::STDIN_FILENO;
    nonblocking(fd, libc::O_RDONLY)?;
    let mut bytes = Vec::new();
    let mut block = [0u8; BLOCK];
    loop {
        timely(deadline)?;
        let remaining = LIMIT - bytes.len();
        // At the limit, probe one extra byte without growing the buffer.
        let count = BLOCK.min(remaining + 1);
        // SAFETY: count is at most the length of this writable block.
        let n = unsafe { libc::read(fd, block.as_mut_ptr().cast(), count) };
        if n < 0 {
            match io::Error::last_os_error().kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => {
                    wait(fd, libc::POLLIN, deadline)?;
                    continue;
                }
                _ => return Err(Error::BadFrame),
            }
        }
        if n == 0 {
            timely(deadline)?;
            return if bytes.is_empty() { Err(Error::BadFrame) } else { Ok(bytes) };
        }
        let n = n as usize;
        if n > remaining {
            return Err(Error::BadFrame);
        }
        if bytes.len() + n > bytes.capacity() {
            let size = (bytes.len() + n).max(BLOCK).next_power_of_two().min(LIMIT);
            bytes.try_reserve_exact(size - bytes.len()).map_err(|_| Error::Internal)?;
        }
        bytes.extend_from_slice(&block[..n]);
    }
}

pub(super) fn write_frame(bytes: &[u8], deadline: Instant) -> Result<(), Error> {
    timely(deadline)?;
    if bytes.is_empty() || bytes.len() > LIMIT {
        return Err(Error::BadFrame);
    }
    let fd = libc::STDOUT_FILENO;
    nonblocking(fd, libc::O_WRONLY)?;
    let mut pending = bytes;
    while !pending.is_empty() {
        timely(deadline)?;
        let count = BLOCK.min(pending.len());
        // SAFETY: the borrowed slice contains at least count readable bytes.
        let n = unsafe { libc::write(fd, pending.as_ptr().cast(), count) };
        if n < 0 {
            match io::Error::last_os_error().kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => {
                    wait(fd, libc::POLLOUT, deadline)?;
                    continue;
                }
                _ => return Err(Error::Internal),
            }
        }
        if n == 0 {
            return Err(Error::Internal);
        }
        pending = &pending[n as usize..];
    }
    timely(deadline)
}
