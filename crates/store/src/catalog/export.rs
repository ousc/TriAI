//! A caller pins a committed manifest and restores all immutable objects
//! before checking that physical projections encode exactly the same package.
use super::{Error, Result, identity, schema, sources, staging::Staged};
use lbug::Connection;
use triai_core::package::{History, Package};

/// Advance only an isolated replay history. Discard it on any mismatch.
pub(super) fn checked(
    c: &Connection<'_>,
    staged: &Staged,
    history: &mut History,
) -> Result<Package> {
    let trusted = &staged.package;
    let rows = schema::native::read(c, &trusted.release)?;
    let (records, index) = sources::native::read(c, &trusted.release, &rows)?;
    if rows != trusted.rows || records != trusted.sources || index != staged.sources {
        return Err(Error::ReplayMismatch);
    }
    let bytes = serde_json::to_vec(trusted).map_err(|e| Error::Storage(Box::new(e)))?;
    let mut rebuilt = history.accept(&bytes)?;
    let identities = identity::native::read(c, &rebuilt, history)?;
    if identities != staged.identity
        || identities.dictionary().iter().any(|(n, kind, key)| {
            identities.number(kind, key) != Some(n) || identities.identity(n).is_none()
        })
    {
        return Err(Error::ReplayMismatch);
    }
    rebuilt.ids = identities.ids().to_vec();
    rebuilt.dictionary = identities.dictionary().to_vec();
    rebuilt.rows = rows;
    rebuilt.sources = records;
    if &rebuilt != trusted {
        return Err(Error::ReplayMismatch);
    }
    Ok(rebuilt)
}
