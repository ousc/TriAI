//! Author an explicit offline report recipe before resolving the snapshot.
//! The installation's opaque coverage pin and each producer's actual requested
//! and covered inputs are independent. No pin closes a missing declaration.
use super::{Id, authority::installed::tools_digest, intake::Tool};
use crate::compiler::bridge::reports;
use std::collections::BTreeMap;
use triai_core::workspace::{Error, Inputs, Mount};

pub const PRODUCER: &str = reports::PRODUCER;

/// Pass this result to the normal workspace resolver, optionally via
/// workspace::bindings::resolve. Never rewrite an existing snapshot in place.
pub fn inputs(workspace: String, root: Mount, dependencies: BTreeMap<String, Mount>,
    tools: &[Tool], implementations: (Id, Id), coverage: Id) -> Result<Inputs, Error> {
    let digest = tools_digest(tools).map_err(|_| Error::InvalidManifest)?;
    let mut registrations = Vec::with_capacity(tools.len());
    for tool in tools {
        let prepared = tool.manifest.prepare(workspace.clone(), root.clone(), dependencies.clone())?;
        registrations.push((tool.language, tool.producer.as_str(), tool.version.as_str(), prepared.inputs));
    }
    let configuration = reports::encode(coverage, implementations, digest, registrations.into_iter())
        .ok_or(Error::InvalidManifest)?;
    let result = Inputs { workspace, root, dependencies, configuration,
        producer: PRODUCER.into(), coverage: coverage.to_vec() };
    result.validate()?;
    Ok(result)
}

/// Rebuild the full set. A matching single report cannot stand in for another
/// registered producer, implementation or changed toolchain.
pub fn matches(locked: &Inputs, tools: &[Tool], implementations: (Id, Id), coverage: Id) -> bool {
    locked.producer == PRODUCER && locked.coverage.as_slice() == coverage
        && inputs(locked.workspace.clone(), locked.root.clone(), locked.dependencies.clone(),
            tools, implementations, coverage)
            .is_ok_and(|expected| reports::matches(locked, &expected.configuration))
}
