//! Query class 46 with exactly one DWORD. Some Windows kernels reject the
//! class itself; a Win32 error alone never identifies that condition.
use super::{Container, access_probe, denied};
use std::{
    ffi::c_void,
    io::{self, Write},
    os::windows::io::{AsRawHandle, OwnedHandle},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_PARAMETER, HANDLE},
    Security::{
        GetTokenInformation, TOKEN_INFORMATION_CLASS, TokenIsLessPrivilegedAppContainer,
        TokenSecurityAttributes,
    },
};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationToken(
        token: HANDLE, class: TOKEN_INFORMATION_CLASS, data: *mut c_void,
        capacity: u32, written: *mut u32,
    ) -> i32;
}

pub(super) fn verify(
    primary: &OwnedHandle, expected: Option<&Container>, diagnostic: bool,
) -> io::Result<()> {
    const INVALID_CLASS: i32 = 0xc000_0003_u32 as i32;
    let mut flag = 0_u32;
    let mut written = 0_u32;
    let size = size_of::<u32>() as u32;
    let class = TokenIsLessPrivilegedAppContainer;
    let token = primary.as_raw_handle();
    // SAFETY: primary owns this handle. Both DWORDs are live, aligned,
    // independent and writable throughout both synchronous queries.
    if unsafe { GetTokenInformation(token, class, (&raw mut flag).cast(), size, &mut written) } != 0 {
        return if written == size && flag == 1 { Ok(()) } else { Err(denied()) };
    }
    let failure = io::Error::last_os_error();
    if diagnostic {
        let _ = writeln!(io::stderr().lock(),
            "Windows reader: token class={class} query failed win32={:?} length={written}",
            failure.raw_os_error());
    }
    if failure.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32) {
        return Err(failure);
    }
    // SAFETY: same bounded query. Neither output from a failed call is evidence.
    let status = unsafe {
        NtQueryInformationToken(token, class, (&raw mut flag).cast(), size, &mut written)
    };
    if diagnostic {
        let _ = writeln!(io::stderr().lock(), "Windows reader: class={class} status={status:#x}");
    }
    if status != INVALID_CLASS || !cfg!(target_arch = "x86_64") {
        return Err(failure);
    }
    // Check both independently, including in the empty-input diagnostic.
    let marker = attribute(token, diagnostic);
    if diagnostic {
        let _ = writeln!(io::stderr().lock(), "Windows reader: LPAC marker verified={} win32={:?}",
            marker.is_ok(), marker.as_ref().err().and_then(io::Error::raw_os_error));
    }
    let access = access_probe::verify(primary, expected, diagnostic);
    marker.and(access)
}

// TOKEN_SECURITY_ATTRIBUTES_INFORMATION / TOKEN_SECURITY_ATTRIBUTE_V1,
// native x64 layout. Decode offsets into the original, bounded reply instead
// of dereferencing embedded pointers or treating names as NUL-terminated.
fn field<const N: usize>(data: &[u8], at: usize) -> io::Result<[u8; N]> {
    data.get(at..at + N).and_then(|v| v.try_into().ok()).ok_or_else(denied)
}

fn region<'a>(data: &'a [u8], pointer: &[u8], size: usize, align: usize) -> io::Result<&'a [u8]> {
    let address = usize::from_ne_bytes(field(pointer, 0)?);
    let start = address.checked_sub(data.as_ptr() as usize).ok_or_else(denied)?;
    if start < 16 || !address.is_multiple_of(align) || size == 0 {
        return Err(denied());
    }
    data.get(start..start.checked_add(size).ok_or_else(denied)?).ok_or_else(denied)
}

fn attribute(token: HANDLE, diagnostic: bool) -> io::Result<()> {
    let mut storage = vec![0_u64; 8192];
    let mut written = 0;
    let capacity = (storage.len() * size_of::<u64>()) as u32;
    // SAFETY: the handle remains open and this initialized, aligned buffer
    // has the exact stated capacity. No unbounded resize on token input.
    if unsafe {
        GetTokenInformation(token, TokenSecurityAttributes, storage.as_mut_ptr().cast(),
                            capacity, &mut written)
    } == 0 {
        return Err(io::Error::last_os_error());
    }
    if !(16..=capacity).contains(&written) {
        return Err(denied());
    }
    // SAFETY: storage stays allocated and unchanged, and the checked byte
    // count is within that allocation. No pointer from the reply is followed.
    let data = unsafe { std::slice::from_raw_parts(storage.as_ptr().cast::<u8>(), written as usize) };
    if u16::from_ne_bytes(field(data, 0)?) != 1 || u16::from_ne_bytes(field(data, 2)?) != 0 {
        return Err(denied());
    }
    let count = u32::from_ne_bytes(field(data, 4)?) as usize;
    let rows = region(data, &data[8..], count.checked_mul(40).ok_or_else(denied)?, 8)?;
    let mut found = false;
    for row in rows.chunks_exact(40) {
        let len = u16::from_ne_bytes(field(row, 0)?) as usize;
        let max = u16::from_ne_bytes(field(row, 2)?) as usize;
        if len > max || !len.is_multiple_of(2) {
            return Err(denied());
        }
        let name = region(data, &row[8..], len, 2)?;
        let words = name.chunks_exact(2).map(|b| u16::from_ne_bytes([b[0], b[1]]));
        if !words.eq("WIN://NOALLAPPPKG".encode_utf16()) {
            continue;
        }
        let kind = u16::from_ne_bytes(field(row, 16)?);
        let reserved = u16::from_ne_bytes(field(row, 18)?);
        let flags = u32::from_ne_bytes(field(row, 20)?);
        let values = u32::from_ne_bytes(field(row, 24)?);
        if diagnostic {
            let _ = writeln!(io::stderr().lock(),
                "Windows reader: LPAC attribute type={kind} flags={flags:#x} count={values}");
        }
        // No disabled, deny-only or ambiguous claims. Only a single
        // UINT64 set to one is recognized by this compatibility policy.
        if found || kind != 2 || reserved != 0 || flags != 0 || values != 1 {
            return Err(denied());
        }
        let value = region(data, &row[32..], 8, 8)?;
        if u64::from_ne_bytes(field(value, 0)?) != 1 {
            return Err(denied());
        }
        found = true;
    }
    if found { Ok(()) } else { Err(denied()) }
}
