//! Give Finder launches a specific explanation before opening any service
//! connection or webview. The actual installation checks remain mandatory.
use std::{
    env,
    ffi::{OsString, c_char, c_void},
    fs,
    io::ErrorKind,
    os::unix::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::Command,
};

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    fn NSUserName() -> *const c_void;
    fn NSHomeDirectoryForUser(name: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetFileSystemRepresentation(
        string: *const c_void, buffer: *mut c_char, capacity: isize,
    ) -> u8;
}

fn account_home() -> Option<PathBuf> {
    // Resolve the account explicitly rather than taking a path from HOME.
    let mut bytes = [0u8; 4096];
    // SAFETY: the borrowed NSStrings are used synchronously. NSString is
    // toll-free bridged to CFString, and the buffer includes space for NUL.
    unsafe {
        let name = NSUserName();
        if name.is_null() { return None; }
        let home = NSHomeDirectoryForUser(name);
        if home.is_null() || CFStringGetFileSystemRepresentation(
            home, bytes.as_mut_ptr().cast(), bytes.len() as isize,
        ) == 0 { return None; }
    }
    let end = bytes.iter().position(|&b| b == 0)?;
    let home = PathBuf::from(OsString::from_vec(bytes[..end].to_vec()));
    if !home.is_absolute() || home.as_os_str() != home.canonicalize().ok()?.as_os_str() {
        return None;
    }
    Some(home)
}

#[derive(PartialEq)]
struct Destination {
    path: PathBuf,
    identity: (u64, u64),
    create_manually: bool,
}

fn destination() -> Option<Destination> {
    let uid = rustix::process::geteuid();
    if uid.as_raw() == 0 || uid != rustix::process::getuid() { return None; }
    let home = account_home()?;
    let personal = |m: &fs::Metadata| {
        m.is_dir() && m.uid() == uid.as_raw() && m.mode() & 0o722 == 0o700
    };
    for parent in home.ancestors().skip(1) {
        let m = fs::symlink_metadata(parent).ok()?;
        if !m.is_dir() || (m.uid() != 0 && m.uid() != uid.as_raw()) || m.mode() & 0o022 != 0 {
            return None;
        }
    }
    let home_meta = fs::symlink_metadata(&home).ok()?;
    if !personal(&home_meta) { return None; }
    let apps = home.join("Applications");
    let (path, meta, create_manually) = match fs::symlink_metadata(&apps) {
        Ok(m) if personal(&m) => (apps, m, false),
        Err(e) if e.kind() == ErrorKind::NotFound => (home, home_meta, true),
        _ => return None,
    };
    Some(Destination { path, identity: (meta.dev(), meta.ino()), create_manually })
}

fn manual_help() {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("请将 triAI 移到个人“应用程序”文件夹")
        .set_description("在访达按 ⇧⌘H，打开或新建 Applications 文件夹，移入 triAI.app 后重新打开。")
        .set_buttons(rfd::MessageButtons::OkCustom("退出".into()))
        .show();
}

const SYSTEM_APP: &str = "/Applications/triAI.app";
const SYSTEM_HOST: &str = "/Applications/triAI.app/Contents/MacOS/triai-desktop";

// Finder's system installation directory is normally root:admin 0775.
// Only this one ancestor of the running app may have that group-write bit.
// App contents, user repositories and private data retain their own rules.
pub(crate) fn system_bundle_ancestor(path: &Path, ancestor: &Path, meta: &fs::Metadata) -> bool {
    if ancestor != Path::new("/Applications") || !path.starts_with(SYSTEM_APP)
        || !meta.is_dir() || meta.uid() != 0 || meta.gid() != 80 || meta.mode() & 0o7777 != 0o775
        || !env::current_exe().is_ok_and(|exe| exe == Path::new(SYSTEM_HOST))
    {
        return false;
    }
    fs::symlink_metadata(SYSTEM_APP).is_ok_and(|app| {
        app.is_dir() && (app.uid() == 0 || app.uid() == rustix::process::geteuid().as_raw())
            && app.mode() & 0o022 == 0
    })
}

pub(super) fn show_location_warning() -> bool {
    let Ok(exe) = env::current_exe() else { return false };
    if exe != Path::new(SYSTEM_HOST) {
        return false;
    }
    let Ok(dir) = fs::symlink_metadata("/Applications") else { return false };
    // Mirror the ancestor rule in setup/bootstrap/unix.rs. An unknown
    // location or unrelated startup error must not trigger relocation advice.
    let owner = dir.uid() == 0 || dir.uid() == rustix::process::geteuid().as_raw();
    if !dir.is_dir() || (owner && dir.mode() & 0o022 == 0)
        || system_bundle_ancestor(&exe, Path::new("/Applications"), &dir)
    {
        return false;
    }
    let Some(target) = destination() else {
        manual_help();
        return true;
    };
    let (label, instruction) = if target.create_manually {
        ("打开个人目录", "请在个人目录中新建 Applications 文件夹，再将 triAI.app 移入并重新打开。")
    } else {
        ("打开文件夹", "移入 triAI.app 后重新打开。")
    };
    let choice = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("请将 triAI 移到个人“应用程序”文件夹")
        .set_description(instruction)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(label.into(), "退出".into()))
        .show();
    if choice == rfd::MessageDialogResult::Custom(label.into()) || choice == rfd::MessageDialogResult::Ok {
        // Recheck after the modal dialog. Never substitute another directory
        // for the one the user chose, even if Applications now exists.
        if destination().as_ref() != Some(&target)
            || !Command::new("/usr/bin/open")
                .env_clear()
                .args(["-a", "/System/Library/CoreServices/Finder.app"])
                .arg(&target.path)
                .status()
                .is_ok_and(|status| status.success())
        {
            manual_help();
        }
    }
    true
}
