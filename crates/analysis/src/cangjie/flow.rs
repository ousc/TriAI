use crate::{compiler::Archive, contract::Report, projection::Error};
pub fn project(archive: &Archive, source: &str, sidecar: &[u8]) -> Result<Report, Error> {
    crate::flow::project(crate::contract::Language::Cangjie, archive, source, sidecar)
}
