//! Source-preserving document import. Coverage is a range of bytes, never a
//! certificate of complete candidate extraction or human review.
pub mod applicability;
pub mod approvals;
pub mod candidates;
pub mod claims;
pub mod contracts;
pub mod decisions;
pub mod markdown;
pub mod migration;
pub mod proposals;
pub mod recheck;
pub mod references;
pub mod verifier;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use triai_core::package::{Approval, Error, History, Nat, ObjectId, Package, identity_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Heading,
    Paragraph,
    Code,
    Quote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub kind: Kind,
    pub bytes: Range<usize>,
    pub anchor: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Revision<'a> {
    /// Stable document identity, e.g. a repository-relative document key.
    pub document: &'a str,
    pub revision: &'a str,
    pub producer: &'a str,
    pub original: &'a [u8],
}

/// Bind human input to one proposal. Authorization and interpretation of
/// decision bytes are the responsibility of the application's EvidenceVerifier.
#[derive(Debug, Clone)]
pub struct ReviewInput {
    pub snapshot: Nat,
    pub fragment: Nat,
    pub claim: Nat,
    pub item: Nat,
    pub approval: Approval,
}

impl ReviewInput {
    pub fn validate(&self, p: &Package) -> Result<(), Error> {
        let (task, input, response, decision) = &self.approval;
        for (name, args) in [
            ("taskInput", vec![task, &self.fragment]),
            ("candidateItem", vec![task, &self.item, &self.claim]),
            (
                "candidateAt",
                vec![&self.snapshot, &self.fragment, &self.claim, &self.item],
            ),
        ] {
            if p.rows
                .binary_search(&(name.into(), args.into_iter().cloned().collect()))
                .is_err()
            {
                return Err(Error::BadPackage);
            }
        }
        if !p.approvals.contains(&self.approval)
            || decision == response
            || decision == input
            || [input, response, decision].iter().any(|key| {
                !p.objects
                    .iter()
                    .any(|(id, bytes)| id == *key && !bytes.is_empty())
            })
        {
            return Err(Error::BadSource);
        }
        Ok(())
    }
}

impl Revision<'_> {
    /// Prepare a standalone document package for the supplied parent. The
    /// caller must combine facts for a multi-document release before publishing.
    pub fn project(
        &self,
        history: &History,
        release: &str,
        fragments: &[Fragment],
    ) -> Result<Package, Error> {
        if [self.document, self.revision, self.producer, release]
            .iter()
            .any(|v| v.trim().is_empty())
        {
            return Err(Error::BadPackage);
        }
        let text = std::str::from_utf8(self.original).map_err(|_| Error::BadSource)?;
        let digest = format!("{:x}", Sha256::digest(self.original));
        let object = ObjectId::Name(digest.clone());
        let doc = (
            "document".to_owned(),
            identity_key(&[self.document, self.revision, &digest]),
        );
        let mut keys = BTreeSet::from([doc.clone()]);
        let mut links = Vec::new();
        for f in fragments {
            let span = &f.bytes;
            if text.get(span.clone()).is_none_or(str::is_empty)
                || f.anchor.as_deref().is_some_and(|a| a.trim().is_empty())
                || (f.anchor.is_some() && f.kind != Kind::Heading)
            {
                return Err(Error::BadSource);
            }
            let anchor = f.anchor.as_deref().unwrap_or("");
            let frag = (
                "fragment".to_owned(),
                identity_key(&[
                    doc.1.as_str(),
                    anchor,
                    &span.start.to_string(),
                    &span.end.to_string(),
                ]),
            );
            let token = f
                .anchor
                .as_ref()
                .map(|s| ("anchor".to_owned(), identity_key(&[s])));
            keys.insert(frag.clone());
            keys.extend(token.iter().cloned());
            links.push((frag, token, span));
        }
        let dictionary = history.allocate(keys)?;
        let map: BTreeMap<_, _> = dictionary
            .iter()
            .map(|(id, kind, key)| ((kind.clone(), key.clone()), id.clone()))
            .collect();
        let mut sources = BTreeSet::new();
        for (frag, token, span) in links {
            let mut emit = |name: &str, args: Vec<Nat>| {
                sources.insert((
                    (name.to_owned(), args),
                    object.clone(),
                    Nat::from(span.start as u64),
                    Nat::from(span.end as u64),
                    self.producer.to_owned(),
                ));
            };
            emit("rangeAtDoc", vec![map[&frag].clone(), map[&doc].clone()]);
            if let Some(anchor) = token {
                emit(
                    "sectionAnchor",
                    vec![map[&doc].clone(), map[&anchor].clone(), map[&frag].clone()],
                );
            }
        }
        let ids = (0..=4)
            .map(Nat::from)
            .chain(map.into_values())
            .collect::<BTreeSet<_>>();
        Ok(Package {
            schema: "triai/1".into(),
            release: release.into(),
            parent: history.head().map(str::to_owned),
            ids: ids.into_iter().collect(),
            rows: sources
                .iter()
                .map(|s| s.0.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            dictionary,
            objects: vec![(object, self.original.to_vec())],
            sources: sources.into_iter().collect(),
            approvals: vec![],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_paragraph_separate_revisions() {
        let mut h = History::default();
        let original = "中文\r\n".as_bytes();
        let mut ids = BTreeSet::new();
        for revision in ["a", "b"] {
            let source = Revision {
                document: "api.md",
                revision,
                producer: "doc/1",
                original,
            };
            let fragment = Fragment {
                kind: Kind::Paragraph,
                bytes: 0..6,
                anchor: None,
            };
            let p = source.project(&h, revision, &[fragment]).unwrap();
            let accepted = h.accept(&serde_json::to_vec(&p).unwrap()).unwrap();
            assert_eq!(accepted, p);
            assert!(ids.insert(p.rows[0].1[0].clone()));
            assert_eq!(&p.objects[0].1[..6], "中文".as_bytes());
            assert_eq!(
                (&p.sources[0].2, &p.sources[0].3),
                (&Nat::from(0), &Nat::from(6))
            );
            assert_eq!(p.sources[0].1, p.objects[0].0);
        }
    }

    #[test]
    fn review_requires_same_task_and_archived_decision() {
        let mut p = Revision {
            document: "a",
            revision: "v",
            producer: "p",
            original: b"text",
        }
        .project(&History::default(), "r", &[])
        .unwrap();
        let object = |s: &str| ObjectId::Name(s.into());
        let review = ReviewInput {
            snapshot: 1.into(),
            fragment: 2.into(),
            claim: 3.into(),
            item: 4.into(),
            approval: (
                5.into(),
                object("input"),
                object("response"),
                object("decision"),
            ),
        };
        p.rows = vec![
            (
                "candidateAt".into(),
                vec![1.into(), 2.into(), 3.into(), 4.into()],
            ),
            ("candidateItem".into(), vec![5.into(), 4.into(), 3.into()]),
            ("taskInput".into(), vec![5.into(), 2.into()]),
        ];
        p.approvals.push(review.approval.clone());
        for name in ["input", "response", "decision"] {
            p.objects.push((object(name), name.as_bytes().to_vec()));
        }
        assert_eq!(review.validate(&p), Ok(()));
        p.rows[2].1[0] = 6.into();
        assert_eq!(review.validate(&p), Err(Error::BadPackage));
        p.rows[2].1[0] = 5.into();
        p.objects.pop();
        assert_eq!(review.validate(&p), Err(Error::BadSource));
    }
}
pub mod ledger;
