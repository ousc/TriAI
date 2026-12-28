//! The grammar verifier checks the captured package before policy creation.
//! Detached replay belongs to the reader with an independently approved pin.
use std::sync::Arc;
use triai_analysis::{
    git::repository::Registry,
    grammar::Tool,
    workspace::{
        initial::{self, Initial, Selected},
        sync::Failure,
    },
};

pub(super) fn build(
    registry: &Registry,
    workspace: &str,
    release: &str,
    root: &Selected,
    dependency: Option<&Selected>,
    tool: Arc<Tool>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Initial, Failure> {
    let (initial, verified) = initial::build_with_index(
        registry, workspace, release, root, dependency, tool, cancelled,
    )?;
    if initial.package.release != release
        || initial.publication.release != release
        || verified.release != release
        || verified.snapshot != initial.publication.target.fingerprint
    {
        return Err(Failure::Build);
    }
    if cancelled() { return Err(Failure::Cancelled); }
    Ok(initial)
}
