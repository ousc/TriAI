use crate::{compiler::Archive, imports::Resolution, projection::Error};
use triai_core::workspace::Snapshot;
pub fn project(
    workspace: &Snapshot,
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
) -> Result<Resolution, Error> {
    crate::imports::project(
        crate::contract::Language::Cangjie,
        workspace,
        archive,
        source,
        sidecar,
    )
}
