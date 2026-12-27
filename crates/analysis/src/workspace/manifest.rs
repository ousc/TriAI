//! Canonical, local build inputs. Coverage describes an observation and does
//! not authorize a producer or substitute for a completeness certificate.

use std::collections::{BTreeMap, BTreeSet};
use triai_core::workspace::{Error, Inputs, Mount};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Manifest {
    /// Pinned toolchain identity, including its version.
    pub toolchain: String,
    /// Only order-independent options belong here.
    pub options: BTreeMap<String, String>,
    /// Preserve argument order, duplicates and empty arguments exactly.
    pub arguments: Vec<String>,
    /// Logical input name to immutable content reference.
    pub external: BTreeMap<String, String>,
    /// Parser or report producer, including its version.
    pub producer: String,
    /// Local and external input names requested by this build.
    pub requested: BTreeSet<String>,
    pub covered: BTreeSet<String>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Prepared {
    pub inputs: Inputs,
    pub uncovered: BTreeSet<String>,
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.chars().any(char::is_control)
}

impl Manifest {
    pub fn prepare(
        &self,
        workspace: String,
        root: Mount,
        dependencies: BTreeMap<String, Mount>,
    ) -> Result<Prepared, Error> {
        if !valid_id(&self.toolchain)
            || !valid_id(&self.producer)
            || self.requested.is_empty()
            || !self.covered.is_subset(&self.requested)
            || self.requested.iter().any(|id| !valid_id(id))
            || self
                .external
                .iter()
                .any(|(name, content)| !self.requested.contains(name) || !valid_id(content))
            || self.options.keys().any(|key| !valid_id(key))
            || self.arguments.iter().any(|arg| arg.contains('\0'))
        {
            return Err(Error::InvalidManifest);
        }
        let configuration = serde_json::to_vec(&(
            "triai-build/1",
            &self.toolchain,
            &self.options,
            &self.arguments,
            &self.external,
        ))
        .map_err(|_| Error::InvalidManifest)?;
        let coverage = serde_json::to_vec(&("triai-coverage/1", &self.requested, &self.covered))
            .map_err(|_| Error::InvalidManifest)?;
        let inputs = Inputs {
            workspace,
            root,
            dependencies,
            configuration,
            producer: self.producer.clone(),
            coverage,
        };
        inputs.validate()?;
        Ok(Prepared {
            inputs,
            uncovered: self.requested.difference(&self.covered).cloned().collect(),
        })
    }
}
