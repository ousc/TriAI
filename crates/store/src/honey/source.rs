//! Version-bound original evidence. The service checks authorization and
//! pins the package, contributions and manifest for the duration of the read.
use crate::{
    archive::{Archive, ArchiveError, ObjectRef},
    catalog::sources::Sources,
};
use bytes::Bytes;
use std::collections::BTreeMap;
use triai_core::{
    honey::{self, source::locate},
    package::{ObjectId, Package, Row, Source},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("release or source projection does not match the pinned package")]
    Mismatch,
    #[error("missing or invalid original source")]
    BadSource,
    #[error("unable to verify archived source")]
    Archive(#[from] ArchiveError),
}

#[derive(Debug)]
pub struct Excerpt {
    pub release: String,
    pub source: Source,
    pub bytes: Bytes,
}

/// A manifest belongs to a single published package. The service constructs
/// this view from catalogue records, never from client-supplied object paths.
pub struct SourceView<'a> {
    package: &'a Package,
    objects: &'a BTreeMap<ObjectId, ObjectRef>,
}

impl<'a> SourceView<'a> {
    pub fn new(
        release: &str,
        package: &'a Package,
        sources: &Sources,
        objects: &'a BTreeMap<ObjectId, ObjectRef>,
    ) -> Result<Self, Error> {
        if release.is_empty() || package.release != release {
            return Err(Error::Mismatch);
        }
        let expected =
            Sources::checked(&package.rows, &package.sources).map_err(|_| Error::BadSource)?;
        if &expected != sources {
            return Err(Error::Mismatch);
        }
        Ok(Self { package, objects })
    }

    /// Check the exact bytes used for slicing. A second open after verifying
    /// would allow a replacement between the comparison and the read.
    pub async fn read(&self, archive: &Archive, fact: &Row) -> Result<Vec<Excerpt>, Error> {
        let release = &self.package.release;
        let locations = locate(self.package, release, fact).map_err(|e| match e {
            honey::Error::ReplayMismatch => Error::Mismatch,
            _ => Error::BadSource,
        })?;
        let mut verified: BTreeMap<&ObjectId, Bytes> = BTreeMap::new();
        let mut out = Vec::with_capacity(locations.len());
        for location in locations {
            let id = &location.source.1;
            let bytes = match verified.entry(id) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let object = self.objects.get(id).ok_or(Error::BadSource)?;
                    let bytes = archive.read(object).await?;
                    if bytes.as_ref() != location.original {
                        return Err(Error::Mismatch);
                    }
                    entry.insert(bytes)
                }
            };
            out.push(Excerpt {
                release: release.clone(),
                source: location.source.clone(),
                bytes: bytes.slice(location.range),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::package::Nat;

    fn sample(rev: &str, data: &[u8]) -> Package {
        let fact = ("typeDecl".to_string(), vec![Nat::from(256)]);
        let id = ObjectId::Name("same-name".into());
        let source = |lo, hi| {
            (
                fact.clone(),
                id.clone(),
                Nat::from(lo),
                Nat::from(hi),
                "parser/1".to_string(),
            )
        };
        Package {
            schema: "triai/1".into(),
            release: rev.into(),
            parent: None,
            ids: (0..=4).chain([256]).map(Nat::from).collect(),
            dictionary: vec![(Nat::from(256), "type".into(), r#"["T"]"#.into())],
            rows: vec![fact.clone()],
            sources: vec![source(0, 1), source(2, 4), source(4, 4)],
            objects: vec![(id, data.to_vec())],
            approvals: vec![],
        }
    }

    #[tokio::test]
    async fn pinned_bytes_and_origins() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let a = sample("a", b"\xff\xe8\x9c\x9c");
        let b = sample("b", b"abcd");
        let index = Sources::checked(&a.rows, &a.sources).unwrap();
        let fact = &a.rows[0];
        let id = a.objects[0].0.clone();
        let old = archive.put(&a.objects[0].1).await.unwrap();
        let new = archive.put(&b.objects[0].1).await.unwrap();
        let first = BTreeMap::from([(id.clone(), old.clone())]);
        let second = BTreeMap::from([(id, new)]);
        assert!(SourceView::new("a", &b, &index, &first).is_err());
        let stale = SourceView::new("b", &b, &index, &first).unwrap();
        assert!(matches!(
            stale.read(&archive, fact).await,
            Err(Error::Mismatch)
        ));
        let current = SourceView::new("b", &b, &index, &second).unwrap();
        assert_eq!(
            current.read(&archive, fact).await.unwrap()[1]
                .bytes
                .as_ref(),
            b"cd"
        );
        let pinned = SourceView::new("a", &a, &index, &first).unwrap();
        let parts = pinned.read(&archive, fact).await.unwrap();
        assert_eq!(parts.len(), 3);
        for (part, source) in parts.iter().zip(&a.sources) {
            assert_eq!(&part.source, source);
            assert_eq!(part.release, "a");
        }
        assert_eq!(parts[0].bytes.as_ref(), b"\xff");
        assert_eq!(parts[1].bytes.as_ref(), b"\x9c\x9c");
        assert!(parts[2].bytes.is_empty());
        // Even corruption outside all returned ranges invalidates this object.
        std::fs::write(dir.path().join(old.key.as_str()), b"\xff!\x9c\x9c").unwrap();
        assert!(matches!(
            pinned.read(&archive, fact).await,
            Err(Error::Archive(ArchiveError::Integrity))
        ));
    }

    #[tokio::test]
    async fn reject_missing_and_invalid_locations() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let mut a = sample("a", b"abcd");
        let index = Sources::checked(&a.rows, &a.sources).unwrap();
        let missing = BTreeMap::new();
        let view = SourceView::new("a", &a, &index, &missing).unwrap();
        assert!(matches!(
            view.read(&archive, &a.rows[0]).await,
            Err(Error::BadSource)
        ));
        a.sources[0].3 = Nat::from(5);
        assert!(SourceView::new("a", &a, &index, &missing).is_err());
        assert!(locate(&a, "a", &a.rows[0]).is_err());
        a.sources[0].3 = Nat::from(u64::MAX);
        a.sources[0].3.0 += 1u32;
        assert!(locate(&a, "a", &a.rows[0]).is_err());
        a.sources.clear();
        assert!(locate(&a, "a", &a.rows[0]).is_err());
    }
}
