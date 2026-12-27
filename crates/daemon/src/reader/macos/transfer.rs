//! One bounded exchange on an authenticated reader's existing pipes.
//! The installation probe checks EOF without entering the data exchange.
use super::spawn::Running;
use crate::{
    protocol::Error,
    reader::{MAX_TRANSFER, require_verified_reader},
};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

const BLOCK: usize = 16 * 1024;
const POLL_MS: i32 = 10;

fn nonblocking(pipe: &File, direction: i32) -> Result<(), Error> {
    let fd = pipe.as_raw_fd();
    // SAFETY: the caller owns this end of the pipe for the entire exchange.
    // The opposite end in the child has independent file status flags.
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

/// READY has already been consumed. Once the exact child has exited, any
/// data or a surviving writer invalidates the empty-input diagnostic.
pub(in crate::reader) fn verify_empty_eof(child: &mut Running) -> Result<(), Error> {
    if child.stdin.is_some()
        || child.try_wait().map_err(|_| Error::Internal)?.and_then(|s| s.code()) != Some(65)
    {
        return Err(Error::Forbidden);
    }
    let mut output = child.stdout.take().ok_or(Error::Forbidden)?;
    nonblocking(&output, libc::O_RDONLY)?;
    match output.read(&mut [0u8; 1]) {
        Ok(0) => Ok(()),
        _ => Err(Error::Forbidden),
    }
}

// Wait only when an operation would block. HUP may accompany buffered
// output, so the next nonblocking read must distinguish data from EOF.
fn wait_for_progress(output: &File, input: Option<&File>) -> Result<(), Error> {
    let mut pipes = [
        libc::pollfd { fd: output.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd {
            fd: input.map_or(-1, AsRawFd::as_raw_fd),
            events: libc::POLLOUT,
            revents: 0,
        },
    ];
    let count = if input.is_some() { 2 } else { 1 };
    // SAFETY: both pollfd entries are initialized, and their owners stay live.
    let result = unsafe { libc::poll(pipes.as_mut_ptr(), count, POLL_MS) };
    if result < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
        return Err(Error::Internal);
    }
    if result > 0 && pipes.iter().any(|p| p.revents & libc::POLLNVAL != 0) {
        return Err(Error::Internal);
    }
    Ok(())
}

pub(in crate::reader) fn exchange(
    mut child: Running,
    data: &[u8],
    check: impl Fn() -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let authorized = || {
        require_verified_reader()?;
        check()?;
        if Instant::now() >= deadline { Err(Error::Timeout) } else { Ok(()) }
    };
    authorized()?;
    if data.is_empty() || data.len() > MAX_TRANSFER as usize {
        return Err(Error::BadFrame);
    }
    let mut input = child.stdin.take();
    let mut output = child.stdout.take().ok_or(Error::Forbidden)?;
    nonblocking(input.as_ref().ok_or(Error::Forbidden)?, libc::O_WRONLY)?;
    nonblocking(&output, libc::O_RDONLY)?;
    let mut sent = 0;
    let mut bytes = Vec::new();
    let mut block = [0u8; BLOCK];
    enum End {
        Eof,
        Broken,
    }
    let mut end = None;
    loop {
        authorized()?;
        let status = child.try_wait().map_err(|_| Error::Internal)?;
        if let Some(exit) = status {
            if !exit.success() {
                return Err(match exit.code() {
                    Some(77) => Error::Forbidden,
                    Some(65) => Error::BadFrame,
                    _ => Error::Internal,
                });
            }
            if sent != data.len() {
                return Err(Error::BadFrame);
            }
        }
        if let Some(reason) = &end {
            // A reader may close a pipe just before exiting with a refusal.
            // Stop sending, but keep polling its status under the same guard.
            drop(input.take());
            if status.is_some() {
                authorized()?;
                if matches!(reason, End::Broken) || bytes.is_empty() {
                    return Err(Error::BadFrame);
                }
                return Ok(bytes);
            }
            std::thread::sleep(Duration::from_millis(POLL_MS as u64));
            continue;
        }

        // Check for premature output before each write. At the size limit,
        // one extra byte distinguishes a full response from an oversized one.
        let remaining = MAX_TRANSFER as usize - bytes.len();
        match output.read(&mut block[..BLOCK.min(remaining + 1)]) {
            Ok(0) => {
                end = Some(End::Eof);
                continue;
            }
            Ok(n) if input.is_some() || n > remaining => return Err(Error::BadFrame),
            Ok(n) => {
                bytes.try_reserve(n).map_err(|_| Error::Internal)?;
                bytes.extend_from_slice(&block[..n]);
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                end = Some(End::Broken);
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                // The worker has been reaped. Another live writer would
                // violate the single-owner pipe contract.
                if status.is_some() {
                    return Err(Error::BadFrame);
                }
            }
            Err(_) => return Err(Error::Internal),
        }
        if let Some(writer) = input.as_mut() {
            authorized()?;
            match writer.write(&data[sent..data.len().min(sent + BLOCK)]) {
                Ok(0) => {
                    end = Some(End::Broken);
                    continue;
                }
                Ok(n) => {
                    sent += n;
                    if sent == data.len() {
                        drop(input.take());
                    }
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                    end = Some(End::Broken);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Err(Error::Internal),
            }
        }
        wait_for_progress(&output, input.as_ref())?;
    }
}
