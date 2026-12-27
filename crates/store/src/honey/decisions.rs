//! Offline decision history, constructed only from an authorized, pinned
//! publication. R62 alone does not read taskInput or approvals, so preserve
//! the corresponding review records separately from the logical projection.
use super::source::{self, SourceView};
use crate::{
    archive::{Archive, ArchiveError, ObjectRef},
    catalog::sources::Sources,
};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    honey::{self, Honey},
    package::{Approval, Nat, ObjectId, Package, Source},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Source(#[from] source::Error),
    #[error(transparent)]
    Archive(#[from] ArchiveError),
    #[error("invalid evidence projection: {0:?}")]
    Projection(honey::Error),
    #[error("missing or unrelated original")]
    Missing,
}

pub struct DecisionArchive {
    pub release: String,
    pub reason: ObjectRef,
    pub conflict: ObjectRef,
    pub quotes: Vec<(Nat, Source)>,
    pub reviews: Vec<Approval>,
    pub refusals: Vec<Source>,
    pub originals: BTreeMap<ObjectId, ObjectRef>,
}

impl DecisionArchive {
    /// `args` has R62 order: snapshot, object, decision, choice, reason, fragment.
    pub async fn capture(
        archive: &Archive,
        release: &str,
        p: &Package,
        args: &[Nat],
        budget: usize,
    ) -> Result<Self, Error> {
        let [snap, _, decision, choice, reason, fragment] = args else {
            return Err(Error::Missing);
        };
        if p.release != release {
            return Err(Error::Missing);
        }
        let projection = honey::explain(p, "R62", args, budget).map_err(Error::Projection)?;
        let conflict = honey::explain(
            p,
            "R79",
            &[
                snap.clone(),
                decision.clone(),
                choice.clone(),
                reason.clone(),
                3.into(),
            ],
            budget,
        )
        .map_err(Error::Projection)?;
        let tasks: BTreeSet<_> = p
            .rows
            .iter()
            .filter_map(|(name, a)| match a.as_slice() {
                [task, f] if name == "taskInput" && f == fragment => Some(task),
                _ => None,
            })
            .collect();
        let items: BTreeSet<_> = p
            .rows
            .iter()
            .filter_map(|(name, a)| match a.as_slice() {
                [task, item, _] if name == "candidateItem" && tasks.contains(task) => Some(item),
                _ => None,
            })
            .collect();
        let reviews: Vec<_> = p
            .approvals
            .iter()
            .filter(|a| tasks.contains(&a.0))
            .cloned()
            .collect();
        let refusals: Vec<_> = p
            .sources
            .iter()
            .filter(|s| {
                matches!(s.0.1.as_slice(),
            [snp,item] if s.0.0=="rejected" && snp==snap && items.contains(item))
            })
            .cloned()
            .collect();
        let mut needed = BTreeSet::new();
        for (_, input, response, review) in &reviews {
            needed.extend([input.clone(), response.clone(), review.clone()]);
        }
        needed.extend(refusals.iter().map(|s| s.1.clone()));
        for export in [&projection, &conflict] {
            needed.extend(export.projection().sources.iter().map(|s| s.1.clone()));
        }
        let mut originals = BTreeMap::new();
        for (id, raw) in &p.objects {
            if needed.remove(id) {
                originals.insert(id.clone(), archive.put(raw).await?);
            }
        }
        if !needed.is_empty() {
            return Err(Error::Missing);
        }
        let index = Sources::checked(&p.rows, &p.sources).map_err(|_| Error::Missing)?;
        let pinned = SourceView::new(release, p, &index, &originals)?;
        let mut quotes = Vec::new();
        // R62's quotes are exactly those R80 witnesses with the same six inputs.
        for ev in &projection.projection().quotes {
            let row = ("quotedAt".to_owned(), vec![ev.clone(), fragment.clone()]);
            let direct = (
                "directQuote".to_owned(),
                vec![fragment.clone(), reason.clone()],
            );
            let statement = (
                "reasonStatement".to_owned(),
                vec![
                    ev.clone(),
                    decision.clone(),
                    choice.clone(),
                    reason.clone(),
                    1.into(),
                ],
            );
            let mut found = false;
            for part in pinned.read(archive, &row).await? {
                let s = &part.source;
                let shared = |fact: &triai_core::package::Row| {
                    p.sources
                        .iter()
                        .any(|t| &t.0 == fact && t.1 == s.1 && t.2 == s.2 && t.3 == s.3)
                };
                let in_fragment = p.sources.iter().any(|t| {
                    t.0.0 == "rangeAtDoc"
                        && t.0.1.first() == Some(fragment)
                        && t.1 == s.1
                        && t.2 <= s.2
                        && s.3 <= t.3
                });
                if !part.bytes.is_empty() && shared(&direct) && shared(&statement) && in_fragment {
                    found = true;
                    quotes.push((ev.clone(), part.source));
                }
            }
            if !found {
                return Err(Error::Missing);
            }
        }
        let reason = archive
            .put(&projection.encode().map_err(Error::Projection)?)
            .await?;
        let conflict = archive
            .put(&conflict.encode().map_err(Error::Projection)?)
            .await?;
        Ok(Self {
            release: release.to_owned(),
            reason,
            conflict,
            quotes,
            reviews,
            refusals,
            originals,
        })
    }

    /// The catalogue pins the returned manifest reference alongside the
    /// release. No live task list or model state is needed to open it again.
    pub async fn persist(&self, archive: &Archive) -> Result<ObjectRef, Error> {
        fn pair(reference: &ObjectRef) -> (&str, u64) {
            (reference.key.as_str(), reference.size)
        }
        let objects: Vec<_> = self.originals.iter().map(|(id, r)| (id, pair(r))).collect();
        let manifest = serde_json::to_vec(&(
            "decisions/1",
            &self.release,
            pair(&self.reason),
            pair(&self.conflict),
            &self.quotes,
            &self.reviews,
            &self.refusals,
            objects,
        ))
        .map_err(|_| Error::Missing)?;
        Ok(archive.put(&manifest).await?)
    }

    pub async fn open(
        archive: &Archive,
        release: &str,
        manifest: &ObjectRef,
    ) -> Result<Self, Error> {
        type Pair = (String, u64);
        type Record = (
            String,
            String,
            Pair,
            Pair,
            Vec<(Nat, Source)>,
            Vec<Approval>,
            Vec<Source>,
            Vec<(ObjectId, Pair)>,
        );
        fn reference((key, size): Pair) -> Result<ObjectRef, Error> {
            Ok(ObjectRef {
                key: key.parse()?,
                size,
            })
        }
        let (version, bound, reason, conflict, quotes, reviews, refusals, objects): Record =
            serde_json::from_slice(&archive.read(manifest).await?).map_err(|_| Error::Missing)?;
        if version != "decisions/1" || bound != release || bound.is_empty() {
            return Err(Error::Missing);
        }
        let mut originals = BTreeMap::new();
        for (id, pair) in objects {
            if originals.insert(id, reference(pair)?).is_some() {
                return Err(Error::Missing);
            }
        }
        if reviews
            .iter()
            .any(|(_, i, r, d)| [i, r, d].iter().any(|id| !originals.contains_key(*id)))
            || refusals
                .iter()
                .chain(quotes.iter().map(|q| &q.1))
                .any(|s| !originals.contains_key(&s.1))
        {
            return Err(Error::Missing);
        }
        Ok(Self {
            release: bound,
            reason: reference(reason)?,
            conflict: reference(conflict)?,
            quotes,
            reviews,
            refusals,
            originals,
        })
    }

    pub async fn replay(&self, archive: &Archive, budget: usize) -> Result<(bool, bool), Error> {
        for reference in self.originals.values() {
            archive.read(reference).await?;
        }
        let mut values = [false; 2];
        for (index, (id, name)) in [(&self.reason, "R62"), (&self.conflict, "R79")]
            .into_iter()
            .enumerate()
        {
            let export = Honey::decode(&archive.read(id).await?).map_err(Error::Projection)?;
            if export.projection().release != self.release || export.projection().rule != name {
                return Err(Error::Missing);
            }
            values[index] = export.replay(budget).map_err(Error::Projection)?;
        }
        Ok((values[0], values[1]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(args: &[u64]) -> Vec<Nat> {
        args.iter().copied().map(Nat::from).collect()
    }
    fn key(name: &str) -> ObjectId {
        ObjectId::Name(name.into())
    }
    fn package(negative: bool) -> Package {
        let mut p=Package::parse(br#"{"schema":"triai/1","release":"v1","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        if negative {
            p.release = "v2".into();
        }
        p.objects = vec![
            (key("doc"), b"# why".to_vec()),
            (key("input"), b"p".to_vec()),
            (key("response"), b"old".to_vec()),
            (key("decision"), b"refuse".to_vec()),
        ];
        p.approvals
            .push((1.into(), key("input"), key("response"), key("decision")));
        let mut add = |name: &str, args: &[u64]| {
            let row = (name.to_owned(), n(args));
            let (id, lo, hi) = match name {
                "directQuote" | "reasonStatement" | "quotedAt" => ("doc", 2, 5),
                "rejected" => ("decision", 0, 6),
                "taskInput" => ("input", 0, 1),
                "candidateItem" => ("response", 0, 3),
                _ => ("doc", 0, 5),
            };
            p.sources.push((
                row.clone(),
                key(id),
                Nat::from(lo),
                Nat::from(hi),
                "author/1".into(),
            ));
            p.rows.push(row);
        };
        add("asOf", &[0, 1, 1]);
        add("releaseNo", &[0, 1]);
        add("docRange", &[2, 0, 3]);
        add("rangeAtDoc", &[1, 2]);
        add("decisionObject", &[1, 3]);
        add("adopted", &[1, 2]);
        add("statement", &[0, 1, 1]);
        add("envelope", &[0, 0, 3, 0, 3]);
        add("scopeOf", &[0, 2]);
        add("enabledIn", &[0, 2]);
        add("directQuote", &[1, 0]);
        add("quotedAt", &[0, 1]);
        add("reasonStatement", &[0, 1, 2, 0, 1]);
        add("taskInput", &[1, 1]);
        add("candidateItem", &[1, 3, 2]);
        add("rejected", &[0, 3]);
        if negative {
            add("reasonStatement", &[1, 1, 2, 0, 0]);
            add("scopeOf", &[1, 2]);
            add("envelope", &[1, 0, 3, 0, 3]);
        }
        p.rows.sort();
        p
    }
    #[tokio::test]
    async fn reopens_originals_without_model_or_live_repository() {
        let dir = tempfile::tempdir().unwrap();
        let store = Archive::open(dir.path()).unwrap();
        let args = n(&[0, 3, 1, 2, 0, 1]);
        let old = DecisionArchive::capture(&store, "v1", &package(false), &args, 5_000_000)
            .await
            .unwrap();
        let new = DecisionArchive::capture(&store, "v2", &package(true), &args, 5_000_000)
            .await
            .unwrap();
        let old_id = old.persist(&store).await.unwrap();
        let new_id = new.persist(&store).await.unwrap();
        drop((old, new, store));
        let store = Archive::open(dir.path()).unwrap();
        assert!(DecisionArchive::open(&store, "v2", &old_id).await.is_err());
        let old = DecisionArchive::open(&store, "v1", &old_id).await.unwrap();
        let new = DecisionArchive::open(&store, "v2", &new_id).await.unwrap();
        assert_eq!(old.replay(&store, 5_000_000).await.unwrap(), (true, false));
        assert_eq!(new.replay(&store, 5_000_000).await.unwrap(), (false, true));
        assert_eq!(old.quotes.len(), 1);
        assert!(new.quotes.is_empty());
        let (_, s) = &old.quotes[0];
        assert_eq!(
            store
                .read_range(&old.originals[&s.1], 2..5)
                .await
                .unwrap()
                .as_ref(),
            b"why"
        );
        assert_eq!(old.reviews.len(), 1);
        assert_eq!(old.refusals.len(), 1);
        assert_eq!(
            store
                .read(&old.originals[&key("response")])
                .await
                .unwrap()
                .as_ref(),
            b"old"
        );
        let mut bad = package(false);
        bad.sources
            .iter_mut()
            .find(|s| s.0.0 == "quotedAt")
            .unwrap()
            .2 = 3.into();
        assert!(
            DecisionArchive::capture(&store, "v1", &bad, &args, 5_000_000)
                .await
                .is_err()
        );
    }
}
