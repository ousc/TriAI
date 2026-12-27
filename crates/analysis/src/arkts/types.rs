use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::Error,
};

pub fn project(archive: &Archive, source: &str, sidecar: &[u8]) -> Result<Report, Error> {
    crate::types::project(Language::ArkTs, archive, source, sidecar)
}
