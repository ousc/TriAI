//! Derived architecture views. These records are not new v1 predicates.
mod records;
pub use records::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
// Each adapter implements scan(file:&File,source:&str,out:&mut Vec<Fact>)
// and resolve(facts:&[Fact],out:&mut Vec<Fact>). Kinds component,member,offer,demand,contract,product,capability,role,deviation.
// subject = component id, object = member path/resource key or target component for edges.
// status = declared|candidate|verified|excluded|conflict|unknown, verified limited to stated scope.
pub mod components;
pub mod contracts;
mod graph;
mod native_links;
pub mod manifests;
mod pipeline;
pub mod products;
pub mod roles;
pub use pipeline::{atlas_index, hierarchy_index, component_tree, component_imports, components_index, contracts_index, project, run};
pub use pipeline::live::Live;
