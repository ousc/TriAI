//! Offline candidate retrieval. The query engine remains independent of search.
use sha2::{Digest, Sha256};
use triai_core::search::Scope;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn scope_id(s: &Scope) -> String {
    digest(
        &serde_json::to_vec(&[&s.workspace, &s.release, &s.rules, &s.build, &s.manifest]).unwrap(),
    )
}

pub mod catalog;
pub mod chunks;
pub mod embedding;
pub mod retrieve;
pub mod review;

#[cfg(feature = "text")]
pub mod text;
