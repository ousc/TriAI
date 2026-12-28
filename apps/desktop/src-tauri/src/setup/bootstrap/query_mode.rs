//! Called on the blocking setup worker after publication validation. The
//! daemon independently validates the receipt; absence never enables local reads.
use rfd::{MessageButtons, MessageDialog, MessageDialogResult};
use std::path::Path;

pub(super) fn choose(store: &Path, workspace: &str, active: impl Fn() -> bool) {
    let Some(id) = workspace.strip_prefix("local-") else { return };
    if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return;
    }
    // Failure to save is deliberately not a grant. Keep the existing store usable.
    let _ = super::super::record::query_choice(store, &active, || {
        let answer = MessageDialog::new()
            .set_title("triAI · 工作区查询")
            .set_description("允许本地服务直接查询当前工作区？\n\n是 · 授权模式\n否 · 隔离模式\n取消 · 仅本次隔离")
            .set_buttons(MessageButtons::YesNoCancel)
            .show();
        let mode = match answer {
            MessageDialogResult::Yes => "local",
            MessageDialogResult::No => "isolated",
            _ => return None,
        };
        Some(format!("{mode}\n{workspace}\n"))
    });
}
