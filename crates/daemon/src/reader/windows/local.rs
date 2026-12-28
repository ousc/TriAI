//! The daemon allocates both first-instance endpoints before creating the
//! LPAC reader. Names are locators only. Each direction is separately bound
//! to the retained process before the host may send any snapshot bytes.
use super::{HostPipes, check_pipe, container::Container, denied};
use crate::{protocol::Error, reader::{Input, MAX_TRANSFER, Operation, READY, evaluate}};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle},
    },
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA,
        PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
        SYNCHRONIZE,
    },
    System::{
        JobObjects::IsProcessInJob,
        Pipes::{CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
            PIPE_REJECT_REMOTE_CLIENTS},
        Threading::{GetCurrentProcess, GetProcessId},
    },
};

pub(super) fn production() -> Result<(), Error> {
    if !cfg!(target_arch = "x86_64") || option_env!("TRIAI_READER_PROBE").is_some()
        || option_env!("TRIAI_WINDOWS_ENV_PROBE").is_some()
        || option_env!("TRIAI_WINDOWS_PROBE_ID").is_some()
    {
        return Err(Error::Forbidden);
    }
    Ok(())
}

pub(super) fn permitted(input: &Input) -> Result<(), Error> {
    let search = matches!(&input.operation, Operation::Wire { request, .. } if request.op == "search");
    // A replay job already required Permission::Replay at preparation.
    if matches!(&input.operation, Operation::Explain { .. }) {
        return Ok(());
    }
    if !input.sources.is_empty() || !input.objects.is_empty() || !input.approvals.is_empty()
        || (!input.dictionary.is_empty() && !search)
    {
        return Err(Error::Forbidden);
    }
    Ok(())
}

#[derive(Default)]
struct Response(Vec<u8>);

impl Write for Response {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_TRANSFER as usize - self.0.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

struct Local(*mut std::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: only successful SID and descriptor conversions are wrapped.
        unsafe { LocalFree(self.0); }
    }
}

fn endpoint(nonce: [u8; 16], request: bool) -> String {
    let direction = if request { "request" } else { "reply" };
    format!(r"\\.\pipe\LOCAL\triAI-reader-{:032x}-{direction}", u128::from_le_bytes(nonce))
}

fn pipe(container: &Container, sid: &str, request: bool) -> io::Result<OwnedHandle> {
    let direction = if request { PIPE_ACCESS_OUTBOUND } else { PIPE_ACCESS_INBOUND };
    let data = if request { FILE_READ_DATA } else { FILE_WRITE_DATA };
    // Owner rights for the creator. The restricting SID gets just this
    // direction, never FILE_CREATE_PIPE_INSTANCE. Mark only the pipe Low.
    let rights = data | SYNCHRONIZE | FILE_READ_ATTRIBUTES;
    let sddl = format!("D:P(A;;GA;;;OW)(A;;0x{rights:08x};;;{sid})S:(ML;;NW;;;LW)");
    let text: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut desc = null_mut();
    // SAFETY: the SID was formatted by Windows. Text and output are valid
    // for this call and the resulting descriptor lives through creation.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(), SDDL_REVISION_1, &mut desc, null_mut(),
        )
    } == 0 || desc.is_null() {
        return Err(denied());
    }
    let _allocation = Local(desc);
    let attrs = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: desc, bInheritHandle: 0,
    };
    let name: Vec<u16> = endpoint(container.nonce(), request).encode_utf16().chain([0]).collect();
    // SAFETY: terminated name, live descriptor, exactly one local instance.
    let raw = unsafe {
        CreateNamedPipeW(name.as_ptr(), direction | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 65536, 1000, &attrs)
    };
    if raw == INVALID_HANDLE_VALUE { return Err(io::Error::last_os_error()); }
    // SAFETY: successful creation transferred one fresh handle.
    let pipe = unsafe { OwnedHandle::from_raw_handle(raw) };
    check_pipe(&pipe, false)?;
    Ok(pipe)
}

pub(super) fn listen(container: &Container) -> io::Result<HostPipes> {
    let mut text = null_mut();
    // SAFETY: the container owns the derived SID for this entire call.
    if unsafe { ConvertSidToStringSidW(container.sid(), &mut text) } == 0 || text.is_null() {
        return Err(denied());
    }
    let _allocation = Local(text.cast());
    // SAFETY: the conversion returned a terminated UTF-16 allocation.
    let sid = unsafe {
        let mut len = 0;
        while *text.add(len) != 0 { len += 1; }
        String::from_utf16(std::slice::from_raw_parts(text, len)).map_err(|_| denied())?
    };
    Ok(HostPipes {
        write_request: pipe(container, &sid, true)?,
        read_reply: pipe(container, &sid, false)?,
    })
}

pub(super) fn connected(
    child: BorrowedHandle<'_>, input: &OwnedHandle, reply: &File,
) -> io::Result<bool> {
    // SAFETY: the original process is retained across both endpoint checks.
    let expected = unsafe { GetProcessId(child.as_raw_handle()) };
    if expected == 0 { return Err(denied()); }
    for pipe in [input.as_raw_handle(), reply.as_raw_handle()] {
        let mut pid = 0;
        // A client may open an already-created pipe before ConnectNamedPipe.
        // Poll rather than enter a synchronous accept with no cancellation.
        // SAFETY: both single-instance handles and output remain live.
        if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) } == 0 || pid == 0 {
            return Ok(false);
        }
        if pid != expected { return Err(denied()); }
    }
    Ok(true)
}

fn connect(parent: u32, nonce: [u8; 16], request: bool) -> Result<File, Error> {
    let data = if request { FILE_READ_DATA } else { FILE_WRITE_DATA };
    let pipe = OpenOptions::new().access_mode(data | SYNCHRONIZE | FILE_READ_ATTRIBUTES)
        .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
        .share_mode(0).open(endpoint(nonce, request)).map_err(|_| Error::Forbidden)?;
    let mut pid = 0;
    // SAFETY: a connected file handle and writable DWORD for this query.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 || pid != parent {
        return Err(Error::Forbidden);
    }
    Ok(pipe)
}

pub(in crate::reader) fn worker() -> Result<(), Error> {
    let mut args = std::env::args_os().skip(1);
    let Some(flag) = args.next() else { return super::isolate(false); };
    if flag == "--probe-empty-reader" && args.next().is_none() {
        return super::isolate(true);
    }
    production()?;
    if flag != "--local-reader" { return Err(Error::Forbidden); }
    let (Some(pid), Some(key), None) = (args.next(), args.next(), args.next()) else {
        return Err(Error::Forbidden);
    };
    let pid = pid.to_str().ok_or(Error::Forbidden)?;
    let parent: u32 = pid.parse().map_err(|_| Error::Forbidden)?;
    let key = key.to_str().ok_or(Error::Forbidden)?;
    if parent == 0 || pid != parent.to_string() || key.len() != 32
        || !key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(Error::Forbidden);
    }
    let nonce = u128::from_str_radix(key, 16).map_err(|_| Error::Forbidden)?.to_le_bytes();
    // SAFETY: current process pseudo-handle and writable membership flag.
    let process = unsafe { GetCurrentProcess() };
    let mut member = 0;
    if unsafe { IsProcessInJob(process, null_mut(), &mut member) } == 0 || member == 0 {
        return Err(Error::Forbidden);
    }
    super::container::recheck(process, nonce).map_err(|_| Error::Forbidden)?;
    let mut input = connect(parent, nonce, true)?;
    let mut output = connect(parent, nonce, false)?;
    if super::available(input.as_raw_handle()).ok() != Some(0) { return Err(Error::Forbidden); }
    output.write_all(READY).map_err(|_| Error::Forbidden)?;
    let mut bytes = Vec::new();
    let mut block = [0; 16384];
    loop {
        match input.read(&mut block) {
            Ok(0) => break,
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => break,
            Ok(n) if n <= MAX_TRANSFER as usize - bytes.len() => bytes.extend_from_slice(&block[..n]),
            _ => return Err(Error::BadFrame),
        }
    }
    if bytes.is_empty() { return Err(Error::Forbidden); }
    let frame = serde_json::from_slice::<Input>(&bytes).map_err(|_| Error::BadFrame)?;
    drop(bytes);
    permitted(&frame)?;
    let result = evaluate(frame);
    let mut reply = Response::default();
    serde_json::to_writer(&mut reply, &result).map_err(|_| Error::BadFrame)?;
    output.write_all(&reply.0).map_err(|_| Error::Internal)
}
