//! Match the protected owner-only DACL used by the installed workspace.
//! Compare Windows' rendering of both descriptors to handle SID aliases.
use super::{Failure::Unauthorized, Result};
use std::{
    ffi::c_void,
    fs::File,
    mem::size_of_val,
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
        // SAFETY: only successful system conversions allocate these pointers.
        unsafe { LocalFree(self.0); }
    }
}

fn user() -> Result<String> {
    let mut raw = null_mut();
    // SAFETY: the current process pseudo-handle is valid, raw is writable.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(Unauthorized);
    }
    // SAFETY: OpenProcessToken transferred a single owned handle.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut user = [0usize; 128];
    let mut len = 0;
    // SAFETY: aligned buffer, large enough for TOKEN_USER and its inline SID.
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, user.as_mut_ptr().cast(),
        size_of_val(&user) as u32, &mut len) } == 0 || (len as usize) < size_of::<TOKEN_USER>()
    {
        return Err(Unauthorized);
    }
    let mut text = null_mut();
    // SAFETY: token query succeeded, and the SID remains in the live buffer.
    if unsafe { ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) } == 0 {
        return Err(Unauthorized);
    }
    let _sid = Allocation(text.cast());
    // SAFETY: the successful conversion returns a nul-terminated string.
    unsafe {
        let mut n = 0;
        while *text.add(n) != 0 { n += 1; }
        String::from_utf16(std::slice::from_raw_parts(text, n)).map_err(|_| Unauthorized)
    }
}

fn canonical(descriptor: &Allocation) -> Result<Vec<u16>> {
    let mut text = null_mut();
    let mut len = 0;
    // SAFETY: descriptor is live, text and len are writable outputs.
    if unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(
        descriptor.0, SDDL_REVISION_1, INFO, &mut text, &mut len,
    ) } == 0 { return Err(Unauthorized); }
    let _text = Allocation(text.cast());
    // SAFETY: len is the count of WCHARs returned by the conversion.
    Ok(unsafe { std::slice::from_raw_parts(text, len as usize) }.to_vec())
}

pub(super) struct Private {
    descriptor: Allocation,
    expected: Vec<u16>,
}

impl Private {
    pub(super) fn new() -> Result<Self> {
        let sid = user()?;
        let text: Vec<u16> = format!("O:{sid}D:P(A;;FA;;;{sid})").encode_utf16().chain([0]).collect();
        let mut raw = null_mut();
        // SAFETY: terminated SDDL with only the system-provided user SID.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(), SDDL_REVISION_1, &mut raw, null_mut(),
        ) } == 0 { return Err(Unauthorized); }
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

    pub(super) fn check(&self, file: &File) -> Result<()> {
        let mut raw = null_mut();
        // SAFETY: the file handle is live and the descriptor is returned by value.
        if unsafe { GetSecurityInfo(file.as_raw_handle(), SE_FILE_OBJECT, INFO,
            null_mut(), null_mut(), null_mut(), null_mut(), &mut raw) } != 0 || raw.is_null() {
            return Err(Unauthorized);
        }
        if canonical(&Allocation(raw))? != self.expected { return Err(Unauthorized); }
        Ok(())
    }
}
