#[path = "support/detached.rs"]
mod detached;

#[test]
fn redirected_export_and_missing_sdk_revoke_binding() {
    detached::dependency_edit(true);
}
