//! Derived indexes of a single validated release. The catalogue remains authoritative.
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Error, Nat, ObjectId, Row, Source};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Origin {
    pub object: ObjectId,
    pub lo: Nat,
    pub hi: Nat,
    pub producer: String,
}

impl Origin {
    fn from_source((_, object, lo, hi, producer): &Source) -> Self {
        Self {
            object: object.clone(),
            lo: lo.clone(),
            hi: hi.clone(),
            producer: producer.clone(),
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    forward: BTreeMap<Row, BTreeSet<Origin>>,
    reverse: BTreeMap<Origin, BTreeSet<Row>>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct SourceDelta {
    pub removed: BTreeSet<Row>,
    pub inserted: BTreeSet<Row>,
    pub changed_origins: BTreeSet<Row>,
}

impl Sources {
    pub fn checked(facts: &[Row], sources: &[Source]) -> Result<Self, Error> {
        let mut index = Self::default();
        for source in sources {
            index.attach(source);
        }
        if !index.forward.keys().eq(facts.iter()) {
            return Err(Error::BadSource);
        }
        Ok(index)
    }

    pub fn facts(&self) -> impl Iterator<Item = &Row> {
        self.forward.keys()
    }

    pub fn origins(&self, row: &Row) -> impl Iterator<Item = &Origin> {
        self.forward.get(row).into_iter().flatten()
    }

    pub fn contributions(&self, origin: &Origin) -> impl Iterator<Item = &Row> {
        self.reverse.get(origin).into_iter().flatten()
    }

    fn attach(&mut self, source: &Source) {
        let origin = Origin::from_source(source);
        let row = &source.0;
        self.forward
            .entry(row.clone())
            .or_default()
            .insert(origin.clone());
        self.reverse.entry(origin).or_default().insert(row.clone());
    }

    /// Build the next projection without changing the pinned parent.
    pub fn replace(&self, withdrawn: &[Origin], added: &[Source]) -> (Self, SourceDelta) {
        let mut next = self.clone();
        let mut touched = BTreeSet::new();
        for origin in withdrawn {
            for row in next.reverse.remove(origin).into_iter().flatten() {
                let entries = next.forward.get_mut(&row).expect("consistent source index");
                entries.remove(origin);
                if entries.is_empty() {
                    next.forward.remove(&row);
                }
                touched.insert(row);
            }
        }
        for source in added {
            next.attach(source);
            touched.insert(source.0.clone());
        }
        let mut delta = SourceDelta::default();
        for row in touched {
            match (self.forward.get(&row), next.forward.get(&row)) {
                (Some(_), None) => {
                    delta.removed.insert(row);
                }
                (None, Some(_)) => {
                    delta.inserted.insert(row);
                }
                (Some(a), Some(b)) if a != b => {
                    delta.changed_origins.insert(row);
                }
                _ => {}
            }
        }
        (next, delta)
    }
}

#[cfg(feature = "native")]
pub mod native {
    use super::{Row, Source, Sources};
    use crate::catalog::{Error, Result};
    use lbug::{Connection, Value};

    pub fn install(c: &Connection<'_>) -> Result<()> {
        c.query("CREATE NODE TABLE IF NOT EXISTS Contributions(rev STRING, payload STRING, PRIMARY KEY(rev))")?;
        Ok(())
    }

    /// Preserve wire order and repeated entries for export. Only the derived
    /// projection coalesces identical contributions.
    pub fn append(
        c: &Connection<'_>,
        release: &str,
        facts: &[Row],
        entries: &[Source],
    ) -> Result<Sources> {
        let index = Sources::checked(facts, entries)?;
        let payload = serde_json::to_string(entries).map_err(|e| Error::Storage(Box::new(e)))?;
        let mut stmt = c.prepare("CREATE (:Contributions {rev:$rev, payload:$payload})")?;
        c.execute(
            &mut stmt,
            vec![
                ("rev", Value::String(release.into())),
                ("payload", Value::String(payload)),
            ],
        )?;
        Ok(index)
    }

    /// Rebuild both directions against the same revision's fact partition.
    pub fn read(
        c: &Connection<'_>,
        release: &str,
        facts: &[Row],
    ) -> Result<(Vec<Source>, Sources)> {
        let mut stmt = c.prepare("MATCH (s:Contributions) WHERE s.rev=$rev RETURN s.payload")?;
        let mut rows = c.execute(&mut stmt, vec![("rev", Value::String(release.into()))])?;
        let row = rows
            .next()
            .ok_or(Error::NoRelease)?
            .map_err(lbug::Error::from)?;
        let [Value::String(payload)] = row.as_slice() else {
            return Err(Error::ReplayMismatch);
        };
        let entries: Vec<Source> =
            serde_json::from_str(payload).map_err(|_| Error::ReplayMismatch)?;
        let index = Sources::checked(facts, &entries)?;
        Ok((entries, index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn withdraw_contributions_before_adding_replacements() {
        let a = ("typeDecl".to_string(), vec![Nat::from(256)]);
        let b = ("typeDecl".to_string(), vec![Nat::from(257)]);
        let src = |row: &Row, id: &str| {
            (
                row.clone(),
                ObjectId::Name(id.into()),
                Nat::from(0),
                Nat::from(1),
                "compiler".into(),
            )
        };
        let records = [src(&a, "x"), src(&a, "y"), src(&b, "x")];
        assert_eq!(
            Sources::checked(std::slice::from_ref(&a), &records),
            Err(Error::BadSource)
        );
        assert_eq!(
            Sources::checked(&[a.clone(), b.clone()], &records[..2]),
            Err(Error::BadSource)
        );
        let original = Sources::checked(&[a.clone(), b.clone()], &records).unwrap();
        let x = Origin::from_source(&records[0]);
        assert_eq!(original.contributions(&x).count(), 2);
        let (child, delta) = original.replace(&[x], &[]);
        assert_eq!(delta.removed, BTreeSet::from([b]));
        assert_eq!(delta.changed_origins, BTreeSet::from([a.clone()]));
        assert_eq!(original.origins(&a).count(), 2);
        let (newer, delta) = child.replace(&[Origin::from_source(&records[1])], &[src(&a, "z")]);
        assert!(delta.removed.is_empty() && delta.inserted.is_empty());
        assert_eq!(delta.changed_origins, BTreeSet::from([a.clone()]));
        let (empty, delta) = newer.replace(&[Origin::from_source(&src(&a, "z"))], &[]);
        assert_eq!(delta.removed, BTreeSet::from([a]));
        assert_eq!(empty, Sources::default());
    }

    #[cfg(feature = "native")]
    #[test]
    fn contribution_projection_reopens() -> Result<(), Box<dyn std::error::Error>> {
        use lbug::{Connection, Database, SystemConfig};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("origins.lbug");
        let open = || {
            Database::new(
                &path,
                SystemConfig::default()
                    .buffer_pool_size(128 << 20)
                    .max_num_threads(2)
                    .max_db_size(1 << 34),
            )
        };
        let facts = [("typeDecl".to_string(), vec![Nat::from(256)])];
        let src = |object| {
            (
                facts[0].clone(),
                object,
                Nat::from(0),
                Nat::from(1),
                "compiler".to_string(),
            )
        };
        let entries = vec![
            src(ObjectId::Number(Nat::from(1))),
            src(ObjectId::Name("1".into())),
        ];
        let original = {
            let db = open()?;
            let c = Connection::new(&db)?;
            native::install(&c)?;
            let original = native::append(&c, "a", &facts, &entries)?;
            native::append(&c, "b", &facts, &entries[1..])?;
            native::append(&c, "c", &[], &[])?;
            original
        };
        let db = open()?;
        let c = Connection::new(&db)?;
        assert!(native::read(&c, "a", &[]).is_err());
        let (records, index) = native::read(&c, "a", &facts)?;
        assert_eq!(records, entries);
        assert_eq!(index, original);
        assert_eq!(index.origins(&facts[0]).count(), 2);
        let (child, _) = index.replace(&[Origin::from_source(&entries[0])], &[]);
        assert_eq!(native::read(&c, "b", &facts)?.1, child);
        assert_eq!(native::read(&c, "c", &[])?.1, Sources::default());
        Ok(())
    }
}
