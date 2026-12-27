//! Give Finder launches a specific explanation before opening any service
//! connection or webview. The actual installation checks remain mandatory.
use std::{env, fs, os::unix::fs::MetadataExt, path::Path};

pub(super) fn show_location_warning() -> bool {
    let Ok(exe) = env::current_exe() else { return false };
    if exe != Path::new("/Applications/triAI.app/Contents/MacOS/triai-desktop") {
        return false;
    }
    let Ok(dir) = fs::symlink_metadata("/Applications") else { return false };
    // Mirror the ancestor rule in setup/bootstrap/unix.rs. An unknown
    // location or unrelated startup error must not trigger relocation advice.
    let owner = dir.uid() == 0 || dir.uid() == rustix::process::geteuid().as_raw();
    let sticky = dir.uid() == 0 && dir.mode() & 0o1000 != 0;
    if !dir.is_dir() || (owner && (dir.mode() & 0o022 == 0 || sticky)) {
        return false;
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("请将 triAI 移到个人“应用程序”文件夹")
        .set_description(
            "系统“应用程序”文件夹的权限不符合 triAI 的安全要求。\n\n在访达中按 ⇧⌘G，输入 ~/Applications，将 triAI.app 移到该文件夹后重新打开。",
        )
        .set_buttons(rfd::MessageButtons::OkCustom("退出".into()))
        .show();
    true
}
