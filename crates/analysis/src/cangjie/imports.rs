use crate::{compiler::Archive, imports::Resolution, projection::Error};
use triai_core::workspace::Snapshot;
mod modules;
pub use modules::{collect_modules, Directory, Evidence, Import, Modules, Origin};
pub use modules::targets::{collect_exports, verify_calls, Exports, Target, VerifiedCalls};
pub use modules::targets::{NamedContext, project_named};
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
