//! Create private objects with a protected, single-user DACL from the start.
//! Never repair permissions on a pre-existing directory or receipt.
use super::{Reply, profile::IO};
use std::{
    ffi::c_void,
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
            SDDL_REVISION_1, SE_FILE_OBJECT,
        },
        DACL_SECURITY_INFORMATION, GetTokenInformation, OWNER_SECURITY_INFORMATION,
        SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

const INFO: u32 = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;

struct Allocation(*mut c_void);
impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: all constructors receive LocalAlloc-owned output from Win32.
        unsafe { LocalFree(self.0); }
    }
}

fn current_sid() -> Reply<String> {
    let mut handle = null_mut();
    // SAFETY: the pseudo-handle is live and handle is writable.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) } == 0 {
        return Err(IO);
    }
    // SAFETY: OpenProcessToken transferred this handle.
    let token = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut size = 0;
    // SAFETY: size query with no destination buffer.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size); }
    if (size as usize) < size_of::<TOKEN_USER>() { return Err(IO); }
    let mut words = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    // SAFETY: the buffer is pointer-aligned, at least size bytes and lives through SID conversion.
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, words.as_mut_ptr().cast(),
                                   size, &mut size) } == 0 { return Err(IO); }
    let mut text = null_mut();
    // SAFETY: successful TokenUser returns a valid SID in the buffer.
    if unsafe { ConvertSidToStringSidW((*words.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) } == 0 {
        return Err(IO);
    }
    let _text = Allocation(text.cast());
    // SAFETY: the successful conversion returned a nul-terminated wide string.
    unsafe {
        let mut n = 0;
        while *text.add(n) != 0 { n += 1; }
        String::from_utf16(std::slice::from_raw_parts(text, n)).map_err(|_| IO)
    }
}

// Use the same system serializer for both descriptors, including SID aliases,
// the DACL protection bit and all ACEs. Omit the unrelated primary group.
fn canonical(descriptor: &Allocation) -> Reply<Vec<u16>> {
    let mut output = null_mut();
    let mut len = 0;
    // SAFETY: descriptor owns a valid self-relative descriptor for the entire call.
    if unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(
        descriptor.0, SDDL_REVISION_1, INFO, &mut output, &mut len,
    ) } == 0 { return Err(IO); }
    let _output = Allocation(output.cast());
    // SAFETY: the system provided the number of UTF-16 units in this allocation.
    Ok(unsafe { std::slice::from_raw_parts(output, len as usize) }.to_vec())
}

pub(super) struct Private {
    descriptor: Allocation,
    expected: Vec<u16>,
}

impl Private {
    pub(super) fn new() -> Reply<Self> {
        Self::owner(false)
    }

    pub(super) fn imports() -> Reply<Self> {
        Self::owner(true)
    }

    fn owner(inherit: bool) -> Reply<Self> {
        let sid = current_sid()?;
        let flags = if inherit { "OICI" } else { "" };
        let sddl: Vec<u16> = format!("O:{sid}D:P(A;{flags};FA;;;{sid})").encode_utf16().chain([0]).collect();
        let mut raw = null_mut();
        // SAFETY: sddl is terminated and contains only a system-generated SID.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(), SDDL_REVISION_1, &mut raw, null_mut(),
        ) } == 0 { return Err(IO); }
        let descriptor = Allocation(raw);
        Ok(Self { expected: canonical(&descriptor)?, descriptor })
    }

    pub(super) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.descriptor.0,
            bInheritHandle: 0,
        }
    }

    pub(super) fn check(&self, file: &File) -> Reply<()> {
        let mut raw = null_mut();
        // SAFETY: GetSecurityInfo returns the entire descriptor for the open handle.
        let status = unsafe { GetSecurityInfo(file.as_raw_handle(), SE_FILE_OBJECT, INFO,
            null_mut(), null_mut(), null_mut(), null_mut(), &mut raw) };
        if status != 0 || raw.is_null() { return Err(IO); }
        if canonical(&Allocation(raw))? != self.expected { return Err(IO); }
        Ok(())
    }
}
