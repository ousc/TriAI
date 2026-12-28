//! Recovery readback stays inside the transaction, before publishing Head.
use super::{Error, Result, Staged, schema, sources};
use lbug::{Connection, Value};

/// Rebuild both directions of provenance from the actual fact/keyed tables
/// and this partition's contribution record. No query of Head or reuse of
/// the parent projection, including when the replacement is empty.
pub(super) fn verify_partition(c: &Connection<'_>, staged: &Staged) -> Result<()> {
    let package = staged.package();
    let release = &package.release;
    let rows = schema::native::read(c, release)?;
    let (records, index) = sources::native::read(c, release, &rows)?;
    if rows != package.rows || records != package.sources || index != staged.sources {
        return Err(Error::ReplayMismatch);
    }

    // The archive readback already reconstructed the allocation frame against
    // the exact historical prefix. Compare the physical frame byte for byte
    // instead of replaying old releases while holding the writer lock.
    let expected = staged.identity.encode()?;
    let mut statement = c.prepare("MATCH (i:IdentityFrame) WHERE i.rev=$rev RETURN i.payload")?;
    let mut result = c.execute(&mut statement, vec![("rev", Value::String(release.clone()))])?;
    let record = result.next().ok_or(Error::ReplayMismatch)?.map_err(lbug::Error::from)?;
    if !matches!(record.as_slice(), [Value::String(raw)] if raw == &expected)
        || result.next().is_some()
    {
        return Err(Error::ReplayMismatch);
    }
    Ok(())
}
