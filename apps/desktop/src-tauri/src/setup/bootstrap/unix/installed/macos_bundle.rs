//! Resolve the running application, including user-local installations.
//! Never search for a bundle by name or identifier: another copy may be
//! mounted or installed at the same time.
use super::{DENY, Reply, checked};
use std::{
    ffi::{OsString, c_void},
    os::unix::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
};

type Ref = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFBundleGetMainBundle() -> Ref;
    fn CFBundleGetIdentifier(bundle: Ref) -> Ref;
    fn CFBundleCopyBundleURL(bundle: Ref) -> Ref;
    fn CFBundleCopyExecutableURL(bundle: Ref) -> Ref;
    fn CFBundleCopyResourcesDirectoryURL(bundle: Ref) -> Ref;
    fn CFStringCreateWithBytes(
        allocator: Ref, bytes: *const u8, len: isize, encoding: u32, external: u8,
    ) -> Ref;
    fn CFEqual(first: Ref, second: Ref) -> u8;
    fn CFURLGetFileSystemRepresentation(url: Ref, resolve: u8, bytes: *mut u8, len: isize) -> u8;
    fn CFRelease(object: Ref);
}

// Accept only a Copy function, so every returned URL has exactly one
// reference owned here. Resolve relative bundle URLs against their own base.
fn bundle_path(copy: unsafe extern "C" fn(Ref) -> Ref) -> Reply<PathBuf> {
    let mut bytes = vec![0u8; 4097];
    // SAFETY: the borrowed main bundle survives these synchronous calls.
    // The output buffer stays live and the owned URL is released on failure too.
    let ok = unsafe {
        let bundle = CFBundleGetMainBundle();
        if bundle.is_null() { return Err(DENY); }
        let url = copy(bundle);
        if url.is_null() { return Err(DENY); }
        let ok = CFURLGetFileSystemRepresentation(url, 1, bytes.as_mut_ptr(), bytes.len() as isize);
        CFRelease(url);
        ok
    };
    if ok == 0 { return Err(DENY); }
    let len = bytes.iter().position(|byte| *byte == 0).ok_or(DENY)?;
    bytes.truncate(len);
    // Core Foundation can mark directory URLs with a final separator.
    // Do not normalize interior components or follow aliases.
    if bytes.last() == Some(&b'/') { bytes.pop(); }
    let path = PathBuf::from(OsString::from_vec(bytes));
    if !path.is_absolute() { return Err(DENY); }
    Ok(path)
}

fn verify_identifier() -> Reply<()> {
    let id = b"com.ousc.triai";
    // SAFETY: both Get results are borrowed. Only the copied UTF-8 literal
    // is owned, and neither reference escapes this comparison.
    unsafe {
        let bundle = CFBundleGetMainBundle();
        if bundle.is_null() { return Err(DENY); }
        let actual = CFBundleGetIdentifier(bundle);
        if actual.is_null() { return Err(DENY); }
        let expected = CFStringCreateWithBytes(ptr::null(), id.as_ptr(), id.len() as isize, 0x08000100, 0);
        if expected.is_null() { return Err(DENY); }
        let matches = CFEqual(actual, expected);
        CFRelease(expected);
        if matches == 0 { return Err(DENY); }
    }
    Ok(())
}

pub(super) fn resolve(exe: &Path, bin: &Path, store: &Path) -> Reply<PathBuf> {
    verify_identifier()?;
    let app = bundle_path(CFBundleCopyBundleURL)?;
    let executable = bundle_path(CFBundleCopyExecutableURL)?;
    let resources = bundle_path(CFBundleCopyResourcesDirectoryURL)?;
    // The same layout is checked on the read-only image before release.
    // Keep all existing path, owner and mode checks on the native URLs too.
    let root = checked(&app, true)?;
    checked(&executable, false)?;
    checked(&resources, true)?;
    let contents = app.join("Contents");
    if !app.ends_with("triAI.app")
        || executable != contents.join("MacOS/triai-desktop")
        || resources != contents.join("Resources")
        || executable != exe || bin != contents.join("MacOS")
        || store.starts_with(&app) || app.starts_with(store)
    {
        return Err(DENY);
    }
    // A case-insensitive volume can spell a path differently. Check the
    // existing ancestors as objects even before the private store exists.
    for ancestor in store.ancestors() {
        match ancestor.symlink_metadata() {
            Ok(meta) if meta.is_dir() && (meta.dev(), meta.ino()) != (root.dev(), root.ino()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(DENY),
        }
    }
    Ok(resources)
}
