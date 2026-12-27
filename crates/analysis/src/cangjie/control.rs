use crate::{
    compiler::Archive,
    contract::{Language, Report},
    projection::Error,
};
use triai_core::package::Nat;

pub fn project(
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
    target: Nat,
    file: Nat,
) -> Result<Report, Error> {
    crate::control::project(Language::Cangjie, archive, source, sidecar, target, file)
}
