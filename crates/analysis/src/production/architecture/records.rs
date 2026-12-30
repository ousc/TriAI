//! Derived architecture views. These records are not new v1 predicates.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct File {
    pub repo: String,
    pub commit: String,
    pub path: String,
    pub config: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Evidence {
    pub file: File,
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub text: String,
}
impl Evidence {
    pub fn at(file: &File, source: &str, start: usize, end: usize) -> Self {
        Self {
            file: file.clone(),
            start,
            end,
            line: source.as_bytes()[..start]
                .iter()
                .filter(|b| **b == 10)
                .count()
                + 1,
            text: source[start..end].to_owned(),
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fact {
    pub stage: String,
    pub kind: String,
    pub repo: String,
    pub subject: String,
    pub object: String,
    pub target_repo: String,
    pub status: String,
    pub condition: String,
    pub gap: String,
    pub evidence: Vec<Evidence>,
    pub attrs: BTreeMap<String, String>,
}
pub fn digest<T: Serialize>(v: &T) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(v).unwrap()))
}
impl Fact {
    pub fn id(&self) -> String {
        digest(self)
    }
}
