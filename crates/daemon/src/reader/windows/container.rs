//! One disposable low-privilege AppContainer identity per reader. Derive
//! only the SID. Never create a profile, grant a directory ACL or add a
//! network capability to make a failing launch succeed.
use super::{Attributes, denied};
#[cfg(not(feature = "native"))]
mod access_probe;
use std::{
    io::{self, Error},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::{
        EqualSid, FreeSid, GetTokenInformation, PSID, SECURITY_CAPABILITIES,
        TOKEN_APPCONTAINER_INFORMATION, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
        TokenAppContainerSid, TokenCapabilities, TokenIsAppContainer,
        TokenIsLessPrivilegedAppContainer,
    },
    System::Threading::{
        OpenProcessToken, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
        PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, UpdateProcThreadAttribute,
    },
};

#[link(name = "userenv")]
unsafe extern "system" {
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut PSID) -> i32;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(provider: HANDLE, bytes: *mut u8, len: u32, flags: u32) -> i32;
}

pub(super) struct Container {
    capabilities: SECURITY_CAPABILITIES,
    nonce: [u8; 16],
    opt_out: u32,
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: the SID was allocated by DeriveAppContainerSidFromAppContainerName.
        unsafe { FreeSid(self.capabilities.AppContainerSid) };
    }
}

impl Container {
    pub(super) fn new() -> io::Result<Self> {
        let mut id = [0u8; 16];
        // SAFETY: BCRYPT_USE_SYSTEM_PREFERRED_RNG requires a null provider.
        if unsafe { BCryptGenRandom(null_mut(), id.as_mut_ptr(), 16, 2) } != 0 {
            return Err(denied());
        }
        // Only the hosted empty-input diagnostic reuses an identity between
        // its two launches. No runtime override or profile API in the reader.
        #[cfg(not(feature = "native"))]
        if option_env!("TRIAI_READER_PROBE") == Some("1")
            && option_env!("TRIAI_WINDOWS_ENV_PROBE") == Some("1")
        {
            if option_env!("GITHUB_ACTIONS") != Some("true")
                || option_env!("RUNNER_ENVIRONMENT") != Some("github-hosted")
                || option_env!("GITHUB_WORKFLOW") != Some("Restricted reader startup")
            {
                return Err(denied());
            }
            let hex = option_env!("TRIAI_WINDOWS_PROBE_ID").ok_or_else(denied)?;
            if hex.len() != 32 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                return Err(denied());
            }
            id = u128::from_str_radix(hex, 16).map_err(|_| denied())?.to_le_bytes();
        }
        Self::derive(id)
    }

    pub(super) fn nonce(&self) -> [u8; 16] {
        self.nonce
    }

    pub(super) fn sid(&self) -> PSID {
        self.capabilities.AppContainerSid
    }

    fn derive(id: [u8; 16]) -> io::Result<Self> {
        let name: Vec<u16> = format!("triAI.reader.{:032x}", u128::from_le_bytes(id))
            .encode_utf16().chain([0]).collect();
        let mut sid = null_mut();
        // SAFETY: name is nul-terminated and the writable result starts null.
        if unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) } != 0
            || sid.is_null()
        {
            return Err(denied());
        }
        Ok(Self {
            capabilities: SECURITY_CAPABILITIES { AppContainerSid: sid, ..Default::default() },
            nonce: id,
            opt_out: 1, // PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT
        })
    }

    /// # Safety
    /// Self must remain unmoved and alive until the attribute list is dropped.
    pub(super) unsafe fn apply(&self, list: &Attributes) -> io::Result<()> {
        for (key, address, length) in [
            (PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
             (&raw const self.capabilities).cast(), size_of::<SECURITY_CAPABILITIES>()),
            (PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
             (&raw const self.opt_out).cast(), size_of::<u32>()),
        ] {
            // SAFETY: the caller keeps both fields and the SID live.
            if unsafe {
                UpdateProcThreadAttribute(list.0, 0, key as usize, address, length, null_mut(), null())
            } == 0 {
                return Err(Error::last_os_error());
            }
        }
        Ok(())
    }
}

// Retain the host-generated identity, never a pointer into a token query
// buffer or a SID supplied by the child. Match it again after resume.
pub(super) fn recheck(process: HANDLE, nonce: [u8; 16]) -> io::Result<()> {
    let expected = Container::derive(nonce)?;
    verify(process, Some(&expected))
}

pub(super) fn verify(process: HANDLE, expected: Option<&Container>) -> io::Result<()> {
    // Report only fixed information class numbers, lengths and OS status
    // in the diagnostic host. Never print the token, SID or capabilities.
    let diagnostic = expected.is_some() && option_env!("TRIAI_READER_PROBE") == Some("1");
    let mut raw = null_mut();
    // SAFETY: the host owns the process or the worker uses its own pseudo-handle.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: OpenProcessToken transferred one token handle.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut words = [0usize; 128];
    let query = |class: TOKEN_INFORMATION_CLASS, words: &mut [usize; 128]| -> io::Result<usize> {
        let mut written = 0;
        // SAFETY: pointer-aligned storage for each fixed or bounded response.
        // Unexpectedly large responses, including capability lists, fail closed.
        if unsafe {
            GetTokenInformation(token.as_raw_handle(), class, words.as_mut_ptr().cast(),
                                size_of::<[usize; 128]>() as u32, &mut written)
        } == 0 {
            let error = Error::last_os_error();
            if diagnostic {
                eprintln!("Windows reader: token class={class} query failed win32={:?} length={written}",
                          error.raw_os_error());
            }
            return Err(error);
        }
        if written < 4 || written as usize > size_of::<[usize; 128]>() {
            if diagnostic {
                eprintln!("Windows reader: token class={class} invalid length={written}");
            }
            return Err(denied());
        }
        Ok(written as usize)
    };
    for class in [TokenIsAppContainer, TokenCapabilities, TokenIsLessPrivilegedAppContainer] {
        let result = query(class, &mut words);
        #[cfg(not(feature = "native"))]
        if diagnostic && class == TokenIsLessPrivilegedAppContainer
            && option_env!("TRIAI_WINDOWS_ENV_PROBE") == Some("1")
            && result.as_ref().is_err_and(|e| e.raw_os_error() == Some(87))
        {
            // Observe the suspended control token, then propagate the original
            // error. No result of the observation authorizes resumption.
            if let Some(container) = expected {
                access_probe::observe(process, container);
            }
        }
        let len = result?;
        // In TOKEN_GROUPS the first DWORD is GroupCount.
        let value = words[0] as u32;
        if (class == TokenCapabilities && value != 0)
            || (class != TokenCapabilities && (len != 4 || value != 1))
        {
            if diagnostic {
                eprintln!("Windows reader: token class={class} policy mismatch length={len}");
            }
            return Err(denied());
        }
    }
    if let Some(expected) = expected {
        if query(TokenAppContainerSid, &mut words)? < size_of::<TOKEN_APPCONTAINER_INFORMATION>() {
            return Err(denied());
        }
        // SAFETY: GetTokenInformation returned a complete structure, its SID
        // and the expected SID both remain live for the comparison.
        let sid = unsafe { (*words.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer };
        if sid.is_null() || unsafe { EqualSid(sid, expected.capabilities.AppContainerSid) } == 0 {
            if diagnostic { eprintln!("Windows reader: container identity mismatch"); }
            return Err(denied());
        }
    }
    Ok(())
}
