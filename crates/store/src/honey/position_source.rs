//! Read one authorized R04 position from a freshly pinned archive. A search
//! hit or a positive relation alone does not grant access to source bytes.
use super::call_source::{Error, Excerpt};
use crate::catalog::snapshot::Snapshot;
use triai_core::{
    honey::{self, Honey, Projection, source::{Location, locate}},
    package::{Nat, ObjectId, Package},
    session::Grant,
};

const LIMIT: usize = 64 * 1024;

/// The caller authorizes the exact [file, position] pair and acquires a new
/// snapshot for each request. No caller-provided byte range or object key.
pub fn read(
    snapshot: &Snapshot,
    grant: &Grant,
    args: &[Nat; 2],
    budget: usize,
) -> Result<Excerpt, Error> {
    let revision = snapshot.lease().revision(grant)?;
    let package = snapshot.package(grant)?;
    if package.release != revision.id || package.schema != "triai/1" {
        return Err(Error::Mismatch);
    }
    let proof = honey::explain(package, "R04", args, budget)?;
    let projection = proof.projection();
    if !projection.member
        || (revision.rules != "triai/1" && revision.rules != projection.rules_sha256)
    {
        return Err(Error::Mismatch);
    }
    snapshot.lease().revision(grant)?;
    {
        let decoded = Honey::decode(&proof.encode()?)?;
        if decoded.projection() != projection || !decoded.replay(budget)? {
            return Err(Error::Mismatch);
        }
    }
    snapshot.lease().revision(grant)?;
    let location = position(package, projection, args)?;
    let source = location.source;
    let index = snapshot.sources(grant)?;
    let origin = only(index.origins(&source.0))?;
    if origin.object != source.1 || origin.lo != source.2 || origin.hi != source.3
        || origin.producer != source.4
    {
        return Err(Error::BadSource);
    }
    let stored = snapshot.objects(grant)?.get(&source.1).ok_or(Error::BadSource)?;
    if stored.size != location.original.len() as u64 {
        return Err(Error::BadSource);
    }
    let result = bounded(location.original, location.range)?;
    snapshot.lease().revision(grant)?;
    Ok(result)
}

fn only<T>(mut matches: impl Iterator<Item = T>) -> Result<T, Error> {
    let first = matches.next().ok_or(Error::BadSource)?;
    if matches.next().is_some() { return Err(Error::BadSource); }
    Ok(first)
}

fn position<'a>(
    package: &'a Package,
    projection: &Projection,
    [file, pos]: &[Nat; 2],
) -> Result<Location<'a>, Error> {
    // R04 is existential. Its proof contains the complete input tables, so
    // reject competing owners, offsets or file bindings before disclosure.
    let fact = only(projection.rows.iter().filter(|(name, fields)|
        name == "rangeAt" && fields.first() == Some(pos)))?;
    let [_, owner, lo, hi] = fact.1.as_slice() else { return Err(Error::BadSource) };
    if owner != file { return Err(Error::Mismatch); }
    let binding = only(projection.rows.iter().filter(|(name, fields)|
        name == "fileIn" && fields.get(1) == Some(file)))?;
    let [_, _, _, blob] = binding.1.as_slice() else { return Err(Error::BadSource) };
    let size = only(projection.rows.iter().filter(|(name, fields)|
        name == "byteSize" && fields.first() == Some(blob)))?;
    let [_, length] = size.1.as_slice() else { return Err(Error::BadSource) };
    let location = only(locate(package, &projection.release, fact)?.into_iter())?;
    let source = location.source;
    if !matches!(&source.1, ObjectId::Number(id) if id == blob)
        || &source.2 != lo || &source.3 != hi
        || length.0 != location.original.len().into()
        || projection.sources.binary_search(source).is_err()
    {
        return Err(Error::BadSource);
    }
    Ok(location)
}

fn bounded(original: &[u8], range: std::ops::Range<usize>) -> Result<Excerpt, Error> {
    let bytes = original.get(range.clone()).ok_or(Error::BadSource)?;
    if bytes.is_empty() || bytes.len() > LIMIT || std::str::from_utf8(bytes).is_err() {
        return Err(Error::BadSource);
    }
    Ok(Excerpt { start: range.start, end: range.end, bytes: bytes.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::package::Row;

    fn fact(name: &str, fields: &[u64]) -> Row {
        (name.into(), fields.iter().copied().map(Nat::from).collect())
    }

    fn sample(extra: Option<Row>) -> Package {
        let mut rows = vec![
            fact("byteSize", &[260, 4]),
            fact("fileIn", &[256, 257, 258, 260]),
            fact("rangeAt", &[259, 257, 1, 4]),
        ];
        rows.extend(extra);
        rows.sort();
        let blob = ObjectId::Number(260.into());
        let sources = rows.iter().map(|row| (
            row.clone(), blob.clone(), 1.into(), 4.into(), "parser".into()
        )).collect();
        Package {
            schema: "triai/1".into(), release: "a".into(), parent: None,
            ids: (0..=4).chain(256..=261).map(Nat::from).collect(),
            rows, sources, dictionary: vec![], approvals: vec![],
            objects: vec![(blob, "!蜜".as_bytes().to_vec())],
        }
    }

    // Each negative fixture still satisfies and replays the R04 proposition.
    fn extract(package: &Package) -> Result<Excerpt, Error> {
        let args = [257, 259].map(Nat::from);
        let proof = honey::explain(package, "R04", &args, 2_000_000).unwrap();
        assert!(proof.replay(2_000_000).unwrap());
        let location = position(package, proof.projection(), &args)?;
        bounded(location.original, location.range)
    }

    #[test]
    fn positive_membership_does_not_resolve_competing_positions_or_files() {
        assert_eq!(extract(&sample(None)).unwrap(),
            Excerpt { start: 1, end: 4, bytes: "蜜".as_bytes().to_vec() });
        for extra in [
            fact("rangeAt", &[259, 257, 0, 4]),
            fact("rangeAt", &[259, 261, 1, 4]),
            fact("fileIn", &[256, 257, 261, 260]),
        ] {
            assert_eq!(extract(&sample(Some(extra))), Err(Error::BadSource));
        }
    }

    #[test]
    fn source_must_be_unique_and_match_both_blob_and_offsets() {
        let mut competing = sample(None);
        let mut alternate = competing.sources.last().unwrap().clone();
        alternate.4 = "other".into();
        competing.sources.push(alternate);
        assert_eq!(extract(&competing), Err(Error::BadSource));

        let mut swapped = sample(None);
        let other = ObjectId::Number(261.into());
        swapped.objects.push((other.clone(), b"fake".to_vec()));
        swapped.sources.last_mut().unwrap().1 = other;
        assert_eq!(extract(&swapped), Err(Error::BadSource));

        let mut wider = sample(None);
        wider.sources.last_mut().unwrap().2 = 0.into();
        assert_eq!(extract(&wider), Err(Error::BadSource));
    }

    #[test]
    fn preserve_utf8_bytes_and_never_truncate() {
        let bytes = vec![b'x'; LIMIT + 1];
        assert_eq!(bounded(&bytes, 1..LIMIT + 1).unwrap().bytes.len(), LIMIT);
        assert_eq!(bounded(&bytes, 0..LIMIT + 1), Err(Error::BadSource));
        for range in [0..0, 1..3, 0..2, 0..usize::MAX] {
            assert_eq!(bounded("蜜".as_bytes(), range), Err(Error::BadSource));
        }
    }
}
