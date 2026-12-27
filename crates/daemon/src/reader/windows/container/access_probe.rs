//! Hosted empty-input diagnostic after a failed policy check. No descriptor
//! is attached to an object. No impersonation, process control or grant.
#![cfg(not(feature = "native"))]

use std::{
    ffi::c_void,
    io::{self, Write},
    mem::size_of_val,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, LocalFree},
    Security::{
        AccessCheck,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        DuplicateTokenEx, EqualSid, GENERIC_MAPPING, GetTokenInformation, PRIVILEGE_SET, PSID,
        SecurityIdentification, TOKEN_APPCONTAINER_INFORMATION, TOKEN_DUPLICATE,
        TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenAppContainerSid, TokenCapabilities,
        TokenImpersonation, TokenIsAppContainer, TokenIsLessPrivilegedAppContainer, TokenUser,
    },
    System::Threading::OpenProcessToken,
};

type Observation<T> = Result<T, &'static str>;
const ALL_PACKAGES: &str = "S-1-15-2-1";

struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: both conversion functions return LocalAlloc allocations.
        unsafe { LocalFree(self.0); }
    }
}

fn identification_token(process: HANDLE) -> Observation<OwnedHandle> {
    let mut primary = null_mut();
    // SAFETY: the caller retains the suspended process handle for this call.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut primary) } == 0 {
        return Err("open token");
    }
    // SAFETY: successful OpenProcessToken transfers one owned handle.
    let primary = unsafe { OwnedHandle::from_raw_handle(primary) };
    let mut copy = null_mut();
    // SAFETY: the source remains open. Request only a non-inheritable,
    // query-only identification token, never install it on a thread.
    if unsafe {
        DuplicateTokenEx(primary.as_raw_handle(), TOKEN_QUERY, std::ptr::null(),
                         SecurityIdentification, TokenImpersonation, &mut copy)
    } == 0 {
        return Err("duplicate token");
    }
    // SAFETY: DuplicateTokenEx transferred an independent handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(copy) })
}

// SAFETY: callers must keep the system-provided SID alive through conversion.
unsafe fn sid_text(sid: PSID) -> Observation<String> {
    let mut text = null_mut();
    // SAFETY: the caller supplied a live SID; output is writable.
    if sid.is_null() || unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 || text.is_null() {
        return Err("convert SID");
    }
    let _allocation = Local(text.cast());
    // SAFETY: the successful conversion returns a terminated UTF-16 string.
    unsafe {
        let mut length = 0;
        while *text.add(length) != 0 { length += 1; }
        String::from_utf16(std::slice::from_raw_parts(text, length)).map_err(|_| "SID encoding")
    }
}

// Match the primary-token query's buffer and length. The returned bytes
// are deliberately neither interpreted nor used to authorize anything.
fn observe_class(token: &OwnedHandle) {
    let mut words = [0usize; 128];
    let mut length = 0;
    let class = TokenIsLessPrivilegedAppContainer;
    // SAFETY: the identification handle is live and the output buffer is
    // aligned and writable for the exact capacity passed to the system.
    let success = unsafe {
        GetTokenInformation(token.as_raw_handle(), class, words.as_mut_ptr().cast(),
                            size_of_val(&words) as u32, &mut length)
    } != 0;
    let error = if success { 0 } else { io::Error::last_os_error().raw_os_error().unwrap_or(-1) };
    let _ = writeln!(io::stderr().lock(),
        "Windows reader: identification class={class} success={success} length={length} win32={error}");
}

fn identities(token: &OwnedHandle, expected: &super::Container) -> Observation<(String, String)> {
    let mut words = [0usize; 128];
    let query = |class: TOKEN_INFORMATION_CLASS, buffer: &mut [usize; 128]| {
        let mut size = 0;
        let capacity = size_of_val(buffer) as u32;
        // SAFETY: pointer-aligned storage for each bounded token response.
        if unsafe {
            GetTokenInformation(token.as_raw_handle(), class, buffer.as_mut_ptr().cast(),
                                capacity, &mut size)
        } == 0 || !(4..=capacity).contains(&size) {
            return Err("query identification token");
        }
        Ok(size as usize)
    };
    let app = query(TokenIsAppContainer, &mut words)? == 4 && words[0] as u32 == 1;
    let _ = writeln!(io::stderr().lock(), "Windows reader: identification app_container={app}");
    if !app {
        return Err("not AppContainer");
    }
    query(TokenCapabilities, &mut words)?;
    let empty = words[0] as u32 == 0;
    let _ = writeln!(io::stderr().lock(), "Windows reader: identification empty_capabilities={empty}");
    if !empty {
        return Err("unexpected capabilities");
    }
    if query(TokenAppContainerSid, &mut words)? < size_of::<TOKEN_APPCONTAINER_INFORMATION>() {
        return Err("short package record");
    }
    // SAFETY: complete TokenAppContainerSid response; both SIDs remain live
    // until conversion, before the next query reuses the buffer.
    let package = unsafe {
        let sid = (*words.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer;
        let pinned = expected.capabilities.AppContainerSid;
        let matched = !sid.is_null() && !pinned.is_null() && EqualSid(sid, pinned) != 0;
        let _ = writeln!(io::stderr().lock(), "Windows reader: identification package_matches={matched}");
        if !matched {
            return Err("unexpected package");
        }
        sid_text(sid)?
    };
    if query(TokenUser, &mut words)? < size_of::<TOKEN_USER>() {
        return Err("short user record");
    }
    // SAFETY: the complete TokenUser response is live throughout conversion.
    let user = unsafe { sid_text((*words.as_ptr().cast::<TOKEN_USER>()).User.Sid)? };
    if user == package || user == ALL_PACKAGES || package == ALL_PACKAGES {
        return Err("ambiguous principals");
    }
    Ok((user, package))
}

fn allows(token: &OwnedHandle, user: &str, package: &str) -> Observation<bool> {
    // Supply the same user half of both checks. Only the package ACE changes.
    let sddl: Vec<u16> = format!("O:SYG:SYD:P(A;;0x1;;;{user})(A;;0x1;;;{package})")
        .encode_utf16().chain([0]).collect();
    let mut raw = null_mut();
    // SAFETY: terminated SDDL contains only system-generated or constant SIDs.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(), SDDL_REVISION_1, &mut raw, null_mut(),
        )
    } == 0 || raw.is_null() {
        return Err("convert descriptor");
    }
    let descriptor = Local(raw);
    let mut mapping = GENERIC_MAPPING {
        GenericRead: 1, GenericWrite: 2, GenericExecute: 4, GenericAll: 7,
    };
    let mut privileges = [0usize; 128];
    let mut size = size_of_val(&privileges) as u32;
    let mut granted = 0;
    let mut allowed = 0;
    // SAFETY: the descriptor and token remain live, the privilege buffer is
    // aligned and bounded, and each output has independent writable storage.
    if unsafe {
        AccessCheck(descriptor.0, token.as_raw_handle(), 1, &raw mut mapping,
                    privileges.as_mut_ptr().cast::<PRIVILEGE_SET>(), &mut size,
                    &mut granted, &mut allowed)
    } == 0 {
        return Err("AccessCheck");
    }
    if size as usize > size_of_val(&privileges) || size < 4 || privileges[0] as u32 != 0 {
        return Err("unexpected privilege result");
    }
    match (allowed != 0, granted) {
        (true, 1) => Ok(true),
        (false, 0) => Ok(false),
        _ => Err("inconsistent mask"),
    }
}

pub(super) fn observe(process: HANDLE, expected: &super::Container) {
    if option_env!("TRIAI_READER_PROBE") != Some("1")
        || option_env!("TRIAI_WINDOWS_ENV_PROBE") != Some("1")
    {
        return;
    }
    let result = (|| {
        let token = identification_token(process)?;
        observe_class(&token);
        let (user, package) = identities(&token, expected)?;
        let exact = allows(&token, &user, &package)?;
        let all = allows(&token, &user, ALL_PACKAGES)?;
        Ok::<_, &'static str>((exact, all))
    })();
    // Diagnostic output must never change the policy result or abort cleanup.
    let mut log = io::stderr().lock();
    match result {
        Ok((true, all)) => {
            let _ = writeln!(log, "Windows reader: memory DACL package=true all_packages={all}");
        }
        Ok((false, all)) => {
            let _ = writeln!(log, "Windows reader: memory DACL inconclusive package=false all_packages={all}");
        }
        Err(stage) => {
            let _ = writeln!(log, "Windows reader: memory DACL inconclusive stage={stage}");
        }
    }
}
