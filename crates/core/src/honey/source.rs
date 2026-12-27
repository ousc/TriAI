//! Original coordinates in a trusted, pinned release. No text decoding or I/O.
use crate::package::{ObjectId, Package, Row, Source};
use std::{collections::BTreeMap, ops::Range};

use super::Error;

#[derive(Debug)]
pub struct Location<'a> {
    pub source: &'a Source,
    pub range: Range<usize>,
    pub original: &'a [u8],
}

/// Keep distinct producer records in package order, including empty spans.
/// The caller authenticates the package independently of the archive.
pub fn locate<'a>(
    package: &'a Package,
    release: &str,
    fact: &Row,
) -> Result<Vec<Location<'a>>, Error> {
    if release.is_empty() || package.release != release {
        return Err(Error::ReplayMismatch);
    }
    if package.rows.binary_search(fact).is_err() {
        return Err(Error::BadSource);
    }
    let mut objects: BTreeMap<&ObjectId, &[u8]> = BTreeMap::new();
    for (id, bytes) in &package.objects {
        if objects
            .insert(id, bytes)
            .is_some_and(|prior| prior != bytes.as_slice())
        {
            return Err(Error::BadSource);
        }
    }
    let mut locations = Vec::new();
    for source @ (_, object, lo, hi, producer) in package.sources.iter().filter(|s| &s.0 == fact) {
        let original = *objects.get(object).ok_or(Error::BadSource)?;
        let start = usize::try_from(&lo.0).map_err(|_| Error::BadSource)?;
        let end = usize::try_from(&hi.0).map_err(|_| Error::BadSource)?;
        if producer.trim().is_empty() || original.get(start..end).is_none() {
            return Err(Error::BadSource);
        }
        locations.push(Location {
            source,
            range: start..end,
            original,
        });
    }
    if locations.is_empty() {
        return Err(Error::BadSource);
    }
    Ok(locations)
}
