#[path = "support/detached.rs"]
mod detached;

#[test]
fn switched_package_and_unknown_macro_preserve_old_projection() {
    detached::dependency_edit(false);
}
