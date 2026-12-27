//! Windows accepts an existing private catalog only. No implicit bootstrap.
use crate::{protocol::Error, windows_policy::{RootGuard, verify_root}};
use std::{ffi::c_void, path::{Path, PathBuf}, ptr::null_mut};
use sha2::{Digest, Sha256};

pub(super) use crate::windows_policy::{Stamp, private_stamped};

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(provider: *mut c_void, bytes: *mut u8, len: u32, flags: u32) -> i32;
}

pub(super) fn random_token() -> Result<String, Error> {
    let mut nonce = [0u8; 32];
    // SAFETY: BCRYPT_USE_SYSTEM_PREFERRED_RNG takes a null provider. The
    // output points to a writable buffer for the whole synchronous call.
    if unsafe { BCryptGenRandom(null_mut(), nonce.as_mut_ptr(), 32, 2) } != 0 {
        return Err(Error::Internal);
    }
    Ok(format!("{:x}", Sha256::digest(nonce)))
}

pub(super) fn prepare_root(root: &Path, workspace: &str) -> Result<(PathBuf, RootGuard), Error> {
    let guard = verify_root(root)?;
    let (marker, _) = private_stamped(&root.join("workspace"))?;
    if marker != workspace.as_bytes() {
        return Err(Error::Forbidden);
    }
    Ok((root.join("objects"), guard))
}
