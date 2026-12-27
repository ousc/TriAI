//! Identity state for one release. Keep the active domain separate from the
//! dictionary and the allocation delta separate from both. A deleted dictionary
//! entry still reserves its number in History.
use std::collections::BTreeMap;

use super::{Error, Result};
use triai_core::package::{self, History, Identity, Nat, Package};

#[derive(Debug, PartialEq, Eq)]
pub struct IdentityFrame {
    release: String,
    parent: Option<String>,
    ids: Vec<Nat>,
    dictionary: Vec<Identity>,
    added: Vec<Identity>,
    by_number: BTreeMap<Nat, usize>,
    by_name: BTreeMap<(String, String), Nat>,
}

impl IdentityFrame {
    /// Capture only committed assignments. Planning a new allocation would
    /// accept a forged dictionary entry with the next unused number.
    pub fn capture(package: &Package, history: &History) -> Result<Self> {
        let allocation = history
            .allocations()
            .last()
            .ok_or(package::Error::BadPackage)?;
        if allocation.release != package.release
            || history
                .allocations()
                .iter()
                .rev()
                .nth(1)
                .map(|a| &a.release)
                != package.parent.as_ref()
        {
            return Err(package::Error::StaleParent.into());
        }
        Self::build(package, history, &allocation.added)
    }

    /// Only for the output of History::preview on this same prefix. Allocation
    /// starts strictly above the last number, even after an empty release.
    pub(super) fn candidate(package: &Package, history: &History) -> Result<Self> {
        let previous = history
            .allocations()
            .iter()
            .rev()
            .find_map(|a| a.added.last())
            .map(|entry| &entry.0);
        let mut added: Vec<_> = package
            .dictionary
            .iter()
            .filter(|item| previous.is_none_or(|last| &item.0 > last))
            .cloned()
            .collect();
        added.sort_unstable();
        Self::build(package, history, &added)
    }

    fn build(package: &Package, history: &History, added: &[Identity]) -> Result<Self> {
        let mut by_number = BTreeMap::new();
        let mut by_name = BTreeMap::new();
        let assigned: BTreeMap<_, _> = history
            .allocations()
            .iter()
            .flat_map(|a| &a.added)
            .chain(added.iter())
            .map(|(id, kind, name)| ((kind, name), id))
            .collect();
        if !package.ids.windows(2).all(|w| w[0] < w[1])
            || (0..=4).any(|n| package.ids.binary_search(&Nat::from(n)).is_err())
        {
            return Err(package::Error::BadPackage.into());
        }
        for (offset, (id, category, name)) in package.dictionary.iter().enumerate() {
            if assigned.get(&(category, name)).copied() != Some(id)
                || package.ids.binary_search(id).is_err()
                || by_number.insert(id.clone(), offset).is_some()
                || by_name
                    .insert((category.clone(), name.clone()), id.clone())
                    .is_some()
            {
                return Err(package::Error::BadPackage.into());
            }
        }
        if added
            .iter()
            .any(|(id, category, name)| by_name.get(&(category.clone(), name.clone())) != Some(id))
        {
            return Err(package::Error::BadPackage.into());
        }
        Ok(Self {
            release: package.release.clone(),
            parent: package.parent.clone(),
            ids: package.ids.clone(),
            dictionary: package.dictionary.clone(),
            added: added.to_vec(),
            by_number,
            by_name,
        })
    }

    pub fn number(&self, category: &str, key: &str) -> Option<&Nat> {
        self.by_name.get(&(category.into(), key.into()))
    }

    pub fn identity(&self, id: &Nat) -> Option<&Identity> {
        self.by_number.get(id).map(|i| &self.dictionary[*i])
    }

    pub fn ids(&self) -> &[Nat] {
        &self.ids
    }

    pub fn dictionary(&self) -> &[Identity] {
        &self.dictionary
    }

    pub fn allocated(&self) -> &[Identity] {
        &self.added
    }

    /// Lossless representation for a single immutable catalogue row. The
    /// primary key is the release within the workspace's database.
    pub fn encode(&self) -> Result<String> {
        serde_json::to_string(&(&self.parent, &self.ids, &self.dictionary, &self.added))
            .map_err(|e| Error::Storage(Box::new(e)))
    }

    /// Check persisted data against replay of trusted packages. In particular,
    /// dictionary order need not equal allocation order.
    pub fn restore(raw: &str, package: &Package, history: &History) -> Result<Self> {
        let expected = Self::capture(package, history)?;
        if expected.encode()? != raw {
            return Err(Error::ReplayMismatch);
        }
        Ok(expected)
    }
}

#[cfg(feature = "native")]
pub mod native {
    use super::*;
    use lbug::{Connection, Value};

    pub fn install(c: &Connection<'_>) -> Result<()> {
        c.query("CREATE NODE TABLE IF NOT EXISTS IdentityFrame(rev STRING, payload STRING, PRIMARY KEY(rev))")?;
        Ok(())
    }

    /// Participate in the caller's transaction. A duplicate revision is an error.
    pub fn append(c: &Connection<'_>, frame: &IdentityFrame) -> Result<()> {
        let mut stmt = c.prepare("CREATE (:IdentityFrame {rev:$rev, payload:$payload})")?;
        c.execute(
            &mut stmt,
            vec![
                ("rev", Value::String(frame.release.clone())),
                ("payload", Value::String(frame.encode()?)),
            ],
        )?;
        Ok(())
    }

    pub fn read(c: &Connection<'_>, package: &Package, history: &History) -> Result<IdentityFrame> {
        let mut stmt = c.prepare("MATCH (i:IdentityFrame) WHERE i.rev=$rev RETURN i.payload")?;
        let mut rows = c.execute(
            &mut stmt,
            vec![("rev", Value::String(package.release.clone()))],
        )?;
        let row = rows
            .next()
            .ok_or(Error::NoRelease)?
            .map_err(lbug::Error::from)?;
        let [Value::String(raw)] = row.as_slice() else {
            return Err(Error::ReplayMismatch);
        };
        IdentityFrame::restore(raw, package, history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(release: &str, parent: Option<&str>, dictionary: &[Identity]) -> Vec<u8> {
        let mut ids = (0..=4).map(Nat::from).collect::<Vec<_>>();
        ids.extend(dictionary.iter().map(|e| e.0.clone()));
        ids.push(Nat::from(u64::MAX));
        ids.sort();
        serde_json::to_vec(&Package {
            schema: "triai/1".into(),
            release: release.into(),
            parent: parent.map(String::from),
            ids,
            dictionary: dictionary.to_vec(),
            rows: vec![],
            sources: vec![],
            objects: vec![],
            approvals: vec![],
        })
        .unwrap()
    }

    fn identities() -> Vec<Identity> {
        vec![
            (Nat::from(257), "type".into(), r#"["x"]"#.into()),
            (Nat::from(256), "doc".into(), r#"["x"]"#.into()),
        ]
    }

    #[test]
    fn retain_unreferenced_ids_and_deleted_assignments() {
        let dict = identities();
        let mut h = History::default();
        let a = h.accept(&input("a", None, &dict)).unwrap();
        let mut frame = IdentityFrame::capture(&a, &h).unwrap();
        assert_eq!(frame.ids().last(), Some(&Nat::from(u64::MAX)));
        assert_eq!(frame.number("type", r#"["x"]"#), Some(&Nat::from(257)));
        assert_eq!(frame.identity(&Nat::from(256)), Some(&dict[1]));
        assert_eq!(frame.allocated(), h.allocations()[0].added);
        frame.added.reverse();
        assert!(matches!(
            IdentityFrame::restore(&frame.encode().unwrap(), &a, &h),
            Err(Error::ReplayMismatch)
        ));
        let mut b = h.accept(&input("b", Some("a"), &[])).unwrap();
        b.ids.insert(5, Nat::from(258));
        b.dictionary
            .push((Nat::from(258), "type".into(), r#"["y"]"#.into()));
        assert!(IdentityFrame::capture(&b, &h).is_err());
        let forged = [(Nat::from(256), "type".into(), r#"["y"]"#.into())];
        assert!(h.accept(&input("c", Some("b"), &forged)).is_err());
        let c = h.accept(&input("c", Some("b"), &dict)).unwrap();
        assert!(
            IdentityFrame::capture(&c, &h)
                .unwrap()
                .allocated()
                .is_empty()
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn persistent_domain_reopens() -> std::result::Result<(), Box<dyn std::error::Error>> {
        use lbug::{Connection, Database, SystemConfig};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("identity.lbug");
        let mut history = History::default();
        let p = history.accept(&input("rev", None, &identities()))?;
        let frame = IdentityFrame::capture(&p, &history)?;
        let open = || {
            Database::new(
                &path,
                SystemConfig::default()
                    .buffer_pool_size(128 << 20)
                    .max_num_threads(2)
                    .max_db_size(1 << 34),
            )
        };
        {
            let db = open()?;
            let c = Connection::new(&db)?;
            native::install(&c)?;
            native::append(&c, &frame)?;
            assert!(native::append(&c, &frame).is_err());
        }
        let db = open()?;
        let c = Connection::new(&db)?;
        assert_eq!(native::read(&c, &p, &history)?, frame);
        Ok(())
    }
}
