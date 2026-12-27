//! Linux generic tty ABI, not libc's larger userspace termios structure.
//! Only the foreground thread touches the terminal. Signal handlers merely
//! request exit; the ordinary Drop path restores the exact previous settings.
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    os::fd::{AsFd, AsRawFd},
    sync::atomic::{AtomicBool, Ordering},
};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: i32) {
    STOP.store(true, Ordering::Relaxed);
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Modes {
    input: u32,
    output: u32,
    control: u32,
    local: u32,
    line: u8,
    cc: [u8; 19],
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    fn poll(fds: *mut PollFd, count: std::ffi::c_ulong, millis: i32) -> i32;
    fn signal(number: i32, handler: usize) -> usize;
    fn geteuid() -> u32;
}

pub(super) struct Terminal {
    input: File,
    original: Modes,
    previous: Vec<(i32, usize)>,
    alternate: bool,
}

impl Terminal {
    pub fn available() -> bool {
        io::stdin().is_terminal() && io::stderr().is_terminal()
    }

    pub fn open() -> io::Result<Self> {
        // Reject architectures with different ioctl numbers or layouts.
        if !cfg!(any(target_arch="x86", target_arch="x86_64", target_arch="arm",
            target_arch="aarch64", target_arch="riscv64")) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        let fd = input.as_raw_fd();
        let mut original = Modes::default();
        // SAFETY: TCGETS writes exactly one kernel termios into live storage.
        if unsafe { ioctl(fd, 0x5401, &mut original as *mut Modes) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut terminal = Self { input, original, previous: Vec::new(), alternate: false };
        // HUP, INT, QUIT, TERM and TSTP. Do not leave a stopped SSH session
        // in noncanonical mode. No calls to signal-unsafe I/O from stop().
        for number in [1, 2, 3, 15, 20] {
            // SAFETY: static C handler, Linux signal pointers fit one word.
            let prior = unsafe { signal(number, stop as *const () as usize) };
            if prior == usize::MAX {
                return Err(io::Error::last_os_error());
            }
            terminal.previous.push((number, prior));
        }
        let mut mode = original;
        mode.local &= !(0x01 | 0x02 | 0x08 | 0x40 | 0x8000); // ISIG ICANON ECHO ECHONL IEXTEN
        mode.input &= !(0x400 | 0x100); // IXON ICRNL
        mode.cc[5] = 1; // VTIME bounds reads even if the tty changes after poll
        mode.cc[6] = 0;
        // SAFETY: TCSETS reads the initialized structure for this same fd.
        if unsafe { ioctl(fd, 0x5402, &mode as *const Modes) } < 0 {
            return Err(io::Error::last_os_error());
        }
        terminal.alternate = std::env::var_os("TERM").as_deref() != Some(std::ffi::OsStr::new("dumb"));
        if terminal.alternate {
            io::stderr().write_all(b"\x1b[?1049h")?;
        }
        Ok(terminal)
    }

    pub fn uid(&self) -> u32 {
        // SAFETY: geteuid has no arguments or failure conditions.
        unsafe { geteuid() }
    }

    pub fn size(&self) -> (usize, usize) {
        let mut size = [0u16; 4];
        // SAFETY: TIOCGWINSZ fills four native unsigned shorts.
        unsafe { ioctl(self.input.as_raw_fd(), 0x5413, size.as_mut_ptr()); }
        let rows = if size[0] == 0 { 24 } else { size[0] };
        let cols = if size[1] == 0 { 80 } else { size[1] };
        (usize::from(cols.min(512)).saturating_sub(1), usize::from(rows.min(128)))
    }

    pub fn display(&self, lines: &[String]) -> io::Result<()> {
        let mut out = io::stderr().lock();
        if self.alternate {
            out.write_all(b"\x1b[H\x1b[2J")?;
        }
        out.write_all(lines.join("\r\n").as_bytes())?;
        if !self.alternate {
            out.write_all(b"\r\n")?;
        }
        out.flush()
    }

    pub fn read(&mut self, bytes: &mut [u8]) -> io::Result<Option<usize>> {
        if STOP.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut fd = PollFd { fd: self.input.as_raw_fd(), events: 1, revents: 0 };
        // SAFETY: poll borrows exactly one initialized descriptor.
        let result = unsafe { poll(&mut fd, 1, 100) };
        if result < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                return Ok(Some(0));
            }
            return Err(err);
        }
        if fd.revents & (8 | 16 | 32) != 0 {
            return Ok(None);
        }
        if fd.revents & 1 != 0 {
            return self.input.read(bytes).map(Some);
        }
        Ok(Some(0))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: the descriptor and its original kernel settings outlive
        // restoration. Restore before writing to a potentially hung-up tty.
        unsafe { ioctl(self.input.as_raw_fd(), 0x5402, &self.original as *const Modes); }
        if self.alternate {
            let _ = io::stderr().write_all(b"\x1b[?1049l");
        }
        for &(number, previous) in self.previous.iter().rev() {
            // SAFETY: each value came from signal for this same number.
            unsafe { signal(number, previous); }
        }
    }
}
