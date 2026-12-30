//! Use the offline AR02 adapters over the already authorized tree only.
//! No user-provided path, selected working tree or external package is read.
#![allow(dead_code)]
use super::{Reply, Tree, manifests, records::*};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, BufRead, BufReader, Read, Seek},
    path::Path,
};

#[path = "../../../../../../crates/analysis/src/production/architecture/pipeline/collector.rs"]
mod collector;
#[path = "../../../../../../crates/analysis/src/production/architecture/components.rs"]
mod components;
#[path = "../../../../../../crates/analysis/src/production/architecture/pipeline/examples.rs"]
mod examples;
#[path = "../../../../../../crates/analysis/src/production/architecture/pipeline/hierarchy.rs"]
mod hierarchy;
#[path = "../../../../../../crates/analysis/src/production/architecture/pipeline/live.rs"]
mod live;

type Result<T> = io::Result<T>;
#[derive(Deserialize)]
struct Row {
    file: File,
    offset: Option<u64>,
    size: Option<usize>,
    hash: Option<String>,
}
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_owned())
}
fn sha(bytes: &[u8]) -> String {
    super::sha(bytes)
}
fn save(path: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    fs::write(path.join(name), serde_json::to_vec(value)?)
}

pub(crate) fn architecture(t: &Tree) -> Reply<Value> {
    let mut projection = live::Live::new(&t.name, &t.commit, t.blobs.keys().cloned());
    let files = t
        .blobs
        .iter()
        .filter(|(path, _)| projection.wants(path))
        .collect();
    super::batch(
        t,
        files,
        |path, text| projection.index(path, text).map(|_| ()),
        false,
    )?;
    projection
        .project(|wanted| {
            let files = t
                .blobs
                .iter()
                .filter(|(path, _)| wanted.contains(*path))
                .collect();
            let mut texts = BTreeMap::new();
            super::batch(
                t,
                files,
                |path, text| {
                    texts.insert(path.to_owned(), text.to_owned());
                    Ok(())
                },
                false,
            )
            .map_err(invalid)?;
            Ok(texts)
        })
        .map_err(|_| "STALE")
}
