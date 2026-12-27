use crate::{
    contract::{Language, Report},
    symbols::{Key, collect},
    syntax::{Error, Parsed},
};
use triai_core::package::Nat;

pub fn extract(
    parsed: &Parsed,
    file: Nat,
    intern: impl FnMut(Key) -> Nat,
) -> Result<Report, Error> {
    Ok(collect(
        parsed,
        super::syntax::extract(parsed)?,
        Language::Cangjie,
        file,
        intern,
    ))
}
