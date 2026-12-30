//! Called on the blocking setup worker after publication validation. The
//! daemon independently validates the receipt; absence never enables local reads.
use std::path::Path;

pub(super) fn choose(store: &Path, workspace: &str, active: impl Fn() -> bool) {
    let Some(id) = workspace.strip_prefix("local-") else { return };
    if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return;
    }
    // Failure to save is deliberately not a grant. Keep the existing store usable.
    let _ = super::super::record::query_choice(store, &active, || {
        let mode = crate::approval::choose(workspace)?;
        Some(format!("{mode}\n{workspace}\n"))
    });
}
