//! Parent-side Darwin reader identity. The caller supplies pins obtained
//! independently of the installed file. This does not authorize a release
//! or replace the installation's SHA-256 and notarization checks.
use crate::protocol::Error;
use std::{
    ffi::c_void,
    mem::{MaybeUninit, size_of},
    os::unix::{ffi::OsStrExt, fs::{FileExt, MetadataExt}},
    path::Path,
    ptr,
};

type Ref = *const c_void;
const DENIED: Error = Error::Forbidden;

// Security.framework CSCommon.h, SecStaticCode.h and SecCode.h.
const OFFLINE: u32 = 1 << 29;
const STRICT: u32 = 1 << 4;
const ALL_ARCHITECTURES: u32 = 1;
const DYNAMIC_INFO: u32 = 1 << 3;
const RUNTIME: u32 = 0x10000;
const AD_HOC: u32 = 0x2;
const LINKER_SIGNED: u32 = 0x20000;
const VALID: u32 = 1;
const DEBUGGED: u32 = 0x10000000;
const SINT32: isize = 3;
const UTF8: u32 = 0x08000100;

/// Match the single-slice CPU, subtype and MH_EXECUTE checks performed
/// during packaging, on the same descriptor used for the installed digest.
pub(super) fn native_image(file: &std::fs::File) -> Result<(), Error> {
    let (cpu, subtype) = match std::env::consts::ARCH {
        "aarch64" => (0x0100_000cu32, 0),
        "x86_64" => (0x0100_0007u32, 3),
        _ => return Err(DENIED),
    };
    let mut header = [0u8; 32];
    file.read_exact_at(&mut header, 0).map_err(|_| DENIED)?;
    if header[..4] != [0xcf, 0xfa, 0xed, 0xfe] || header[4..8] != cpu.to_le_bytes()
        || header[8..11] != [subtype, 0, 0] || header[12..16] != 2u32.to_le_bytes()
    {
        return Err(DENIED);
    }
    // An Intel daemon running under Rosetta would otherwise appear to
    // match an Intel reader. Native Intel kernels may lack this sysctl.
    #[cfg(target_arch = "x86_64")]
    {
        let mut translated: libc::c_int = -1;
        let mut size = size_of::<libc::c_int>();
        // SAFETY: the kernel writes one integer and the actual byte count.
        // No input buffer or new value is supplied.
        let rc = unsafe {
            libc::sysctlbyname(c"sysctl.proc_translated".as_ptr(),
                (&raw mut translated).cast(), &mut size, ptr::null_mut(), 0)
        };
        if rc == 0 {
            if size != size_of::<libc::c_int>() || translated != 0 { return Err(DENIED); }
        } else if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
            return Err(DENIED);
        }
    }
    Ok(())
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributePid: Ref;
    static kSecCodeInfoFlags: Ref;
    static kSecCodeInfoStatus: Ref;
    static kSecCodeInfoEntitlementsDict: Ref;
    #[cfg(triai_mac_internal_adhoc)]
    fn SecCodeCopySelf(flags: u32, out: *mut Ref) -> i32;
    fn SecRequirementCreateWithString(text: Ref, flags: u32, out: *mut Ref) -> i32;
    fn SecStaticCodeCreateWithPath(url: Ref, flags: u32, out: *mut Ref) -> i32;
    fn SecStaticCodeCheckValidity(code: Ref, flags: u32, requirement: Ref) -> i32;
    fn SecCodeCopyGuestWithAttributes(host: Ref, attrs: Ref, flags: u32, out: *mut Ref) -> i32;
    fn SecCodeCheckValidity(code: Ref, flags: u32, requirement: Ref) -> i32;
    fn SecCodeCopySigningInformation(code: Ref, flags: u32, out: *mut Ref) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: Ref);
    fn CFGetTypeID(object: Ref) -> usize;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: Ref, bytes: *const u8, len: isize, directory: u8,
    ) -> Ref;
    fn CFStringCreateWithBytes(
        allocator: Ref, bytes: *const u8, len: isize, encoding: u32, external: u8,
    ) -> Ref;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: Ref) -> Ref;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> u8;
    fn CFDictionaryCreate(
        allocator: Ref, keys: *const Ref, values: *const Ref, count: isize,
        key_callbacks: Ref, value_callbacks: Ref,
    ) -> Ref;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetCount(dict: Ref) -> isize;
    fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
}

// Only Create/Copy results are owned. Dictionary entries are borrowed.
struct Owned(Ref);

impl Owned {
    fn new(value: Ref) -> Result<Self, Error> {
        if value.is_null() { Err(DENIED) } else { Ok(Self(value)) }
    }

    fn copy(call: impl FnOnce(*mut Ref) -> i32) -> Result<Self, Error> {
        let mut out = ptr::null();
        if call(&mut out) != 0 { return Err(DENIED); }
        Self::new(out)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: every owned non-null object has exactly one retained reference.
        unsafe { CFRelease(self.0) };
    }
}

fn requirement(team: Option<&str>, cdhash: &str) -> Result<Owned, Error> {
    // The literal CDHash is the 20-byte CodeDirectory identifier for the
    // signed slice, not the SHA-256 of the Mach-O file. Constrain both
    // interpolations before passing them to Apple's requirement compiler.
    if cdhash.len() != 40 || !cdhash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(DENIED);
    }
    #[cfg(triai_mac_internal_adhoc)]
    let rule = {
        if team.is_some() { return Err(DENIED); }
        format!("identifier \"com.ousc.triai.internal.reader\" and cdhash H\"{cdhash}\"")
    };
    #[cfg(not(triai_mac_internal_adhoc))]
    let rule = {
        let team = team.ok_or(DENIED)?;
        if team.len() != 10 || !team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
            return Err(DENIED);
        }
        format!(
            "anchor apple generic and identifier \"com.ousc.triai.reader\" \
             and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
             and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
             and certificate leaf[subject.OU] = \"{team}\" and cdhash H\"{cdhash}\""
        )
    };
    // SAFETY: CF copies the live UTF-8 input. The requirement compiler
    // borrows that string for the duration of the call only.
    unsafe {
        let text = Owned::new(CFStringCreateWithBytes(
            ptr::null(), rule.as_ptr(), rule.len() as isize, UTF8, 0,
        ))?;
        Owned::copy(|out| SecRequirementCreateWithString(text.0, 0, out))
    }
}

fn hardening(code: &Owned, dynamic: bool) -> Result<(), Error> {
    // SAFETY: SecCodeCopySigningInformation accepts both static and dynamic
    // code. All dictionary values remain borrowed from the live result.
    unsafe {
        let flags = if dynamic { DYNAMIC_INFO } else { 0 };
        let info = Owned::copy(|out| SecCodeCopySigningInformation(code.0, flags, out))?;
        if CFGetTypeID(info.0) != CFDictionaryGetTypeID() { return Err(DENIED); }
        let number = |key: Ref| -> Result<u32, Error> {
            let value = CFDictionaryGetValue(info.0, key);
            let mut bits = 0i32;
            if value.is_null() || CFGetTypeID(value) != CFNumberGetTypeID()
                || CFNumberGetValue(value, SINT32, (&raw mut bits).cast()) == 0
            {
                return Err(DENIED);
            }
            Ok(bits as u32)
        };
        let expected = if cfg!(triai_mac_internal_adhoc) { RUNTIME | AD_HOC } else { RUNTIME };
        if number(kSecCodeInfoFlags)? & (RUNTIME | AD_HOC | LINKER_SIGNED) != expected
            || (dynamic && number(kSecCodeInfoStatus)? & (VALID | DEBUGGED) != VALID)
        {
            return Err(DENIED);
        }
        // This isolated helper has no entitlement needs. In particular it
        // must not inherit debugger, JIT or library-validation exceptions.
        let rights = CFDictionaryGetValue(info.0, kSecCodeInfoEntitlementsDict);
        if !rights.is_null()
            && (CFGetTypeID(rights) != CFDictionaryGetTypeID() || CFDictionaryGetCount(rights) != 0)
        {
            return Err(DENIED);
        }
    }
    Ok(())
}

/// A distribution signer must rebuild the daemon with the Developer ID pins.
/// Re-signing the internal binary must never enable this reader policy.
#[cfg(triai_mac_internal_adhoc)]
pub(super) fn verify_internal_daemon() -> Result<(), Error> {
    if option_env!("TRIAI_MAC_INTERNAL_ADHOC") != Some("1") || cfg!(debug_assertions) {
        return Err(DENIED);
    }
    // SAFETY: the copy returns an owned code handle for this running process.
    // No caller path or process identifier participates in self-validation.
    unsafe {
        let code = Owned::copy(|out| SecCodeCopySelf(0, out))?;
        if SecCodeCheckValidity(code.0, OFFLINE | STRICT, ptr::null()) != 0 {
            return Err(DENIED);
        }
        hardening(&code, true)
    }
}

/// Check the host-selected absolute file before spawn. A valid static
/// signature alone cannot identify the image subsequently executed.
pub(crate) fn verify_file(path: &Path, team: Option<&str>, cdhash: &str) -> Result<(), Error> {
    let rule = requirement(team, cdhash)?;
    let stamp = || {
        let meta = path.symlink_metadata().map_err(|_| DENIED)?;
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o6022 != 0
            || meta.mode() & 0o111 == 0
            || path.canonicalize().map_err(|_| DENIED)?.as_os_str() != path.as_os_str()
        {
            return Err(DENIED);
        }
        Ok((meta.dev(), meta.ino(), meta.len(), meta.ctime(), meta.ctime_nsec()))
    };
    let bytes = path.as_os_str().as_bytes();
    if !path.is_absolute() || !path.ends_with("triai-reader") || bytes.contains(&0) {
        return Err(DENIED);
    }
    let before = stamp()?;
    // SAFETY: the non-directory URL copies the exact file-system bytes.
    // The rule, URL and static code stay live through their uses.
    unsafe {
        let url = Owned::new(CFURLCreateFromFileSystemRepresentation(
            ptr::null(), bytes.as_ptr(), bytes.len() as isize, 0,
        ))?;
        let code = Owned::copy(|out| SecStaticCodeCreateWithPath(url.0, 0, out))?;
        if SecStaticCodeCheckValidity(code.0, OFFLINE | STRICT | ALL_ARCHITECTURES, rule.0) != 0 {
            return Err(DENIED);
        }
        hardening(&code, false)?;
    }
    if before != stamp()? { return Err(DENIED); }
    Ok(())
}

fn child_stamp(pid: i32, expected: &Path) -> Result<(u64, u64), Error> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: a live writable buffer of the documented size. Guard against
    // failed or truncated paths before comparing raw filesystem bytes.
    let count = unsafe {
        libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32)
    };
    if count <= 0 || count as usize >= path.len() || path[count as usize] != 0
        || &path[..count as usize] != expected.as_os_str().as_bytes()
    {
        return Err(DENIED);
    }
    let mut record = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: proc_pidinfo fills the integer record; require its exact size.
    let info = unsafe {
        if libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, record.as_mut_ptr().cast(), size) != size {
            return Err(DENIED);
        }
        record.assume_init()
    };
    if info.pbi_pid != pid as u32 || info.pbi_ppid != std::process::id()
        || info.pbi_uid != rustix::process::geteuid().as_raw()
    {
        return Err(DENIED);
    }
    Ok((info.pbi_start_tvsec, info.pbi_start_tvusec))
}

/// The launcher must own the unreaped child throughout verification. Check
/// while suspended, then again after READY and before sending any snapshot.
pub(crate) fn verify_pid(pid: u32, path: &Path, team: Option<&str>, cdhash: &str) -> Result<(), Error> {
    let pid = i32::try_from(pid).map_err(|_| DENIED)?;
    if pid <= 1 { return Err(DENIED); }
    let rule = requirement(team, cdhash)?;
    let before = child_stamp(pid, path)?;
    // SAFETY: null callbacks borrow the static CFString key and our CFNumber
    // by pointer identity. Both outlive the one-entry attributes dictionary.
    // A null host asks the kernel for the running guest, not a file URL.
    unsafe {
        let number = Owned::new(CFNumberCreate(ptr::null(), SINT32, (&raw const pid).cast()))?;
        let key = kSecGuestAttributePid;
        let attrs = Owned::new(CFDictionaryCreate(
            ptr::null(), &key, &number.0, 1, ptr::null(), ptr::null(),
        ))?;
        let code = Owned::copy(|out| SecCodeCopyGuestWithAttributes(ptr::null(), attrs.0, 0, out))?;
        if SecCodeCheckValidity(code.0, OFFLINE | STRICT, rule.0) != 0 {
            return Err(DENIED);
        }
        hardening(&code, true)?;
    }
    if before != child_stamp(pid, path)? { return Err(DENIED); }
    Ok(())
}
