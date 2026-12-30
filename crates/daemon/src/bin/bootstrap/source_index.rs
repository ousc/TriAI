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
    dependencies: &[Selected],
    tool: Arc<Tool>,
    cancelled: &dyn Fn() -> bool,
    selection: Option<&std::path::Path>,
    dirs: &[Vec<String>],
) -> Result<Initial, Failure> {
    use triai_daemon::clause_mailbox::{Grant, producer::Desktop};
    let host = std::env::var_os("TRIAI_CLAUSE_HOST").map(std::path::PathBuf::from);
    let selection = host.as_deref().or(selection);
    let agent=selection.and_then(Grant::open);
    let (initial, verified) = if dirs.iter().any(|d|!d.is_empty()) {
        initial::build_scoped(registry,workspace,release,root,dependencies,tool,cancelled,agent.map(Desktop),dirs)?
    } else if agent.as_ref().is_some_and(|g|g.include_code) || std::env::var("TRIAI_STRUCTURE").as_deref()==Ok("1") {
        initial::build_many_with_structure(
            registry, workspace, release, root, dependencies, tool, cancelled, agent.map(Desktop),
        )?
    } else if let Some(grant) = agent {
        initial::build_many_with_agent(
            registry,
            workspace,
            release,
            root,
            dependencies,
            tool,
            cancelled,
            Desktop(grant),
        )?
    } else {
        initial::build_many_with_index(
            registry,
            workspace,
            release,
            root,
            dependencies,
            tool,
            cancelled,
        )?
    };
    if initial.package.release != release
        || initial.publication.release != release
        || verified.release != release
        || verified.snapshot != initial.publication.target.fingerprint
    {
        return Err(Failure::Build);
    }
    if cancelled() {
        return Err(Failure::Cancelled);
    }
    Ok(initial)
}
