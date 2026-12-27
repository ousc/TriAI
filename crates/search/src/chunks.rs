//! Split only host-authorized excerpts of a pinned release. Original byte
//! offsets, including CRLF, remain authoritative for highlighting and replay.
use crate::{digest, scope_id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{Nat, ObjectId, Package},
    search::Scope,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Symbol,
    Qualified,
    Comment,
    Document,
    Quote,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub entity: Nat,
    pub kind: Kind,
    pub object: ObjectId,
    pub lo: usize,
    pub hi: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chunk {
    pub id: String,
    pub span: Span,
    pub content: String,
    pub ordinal: usize,
    pub lo: usize,
    pub hi: usize,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Corpus {
    scope: Scope,
    chunker: String,
    chunks: Vec<Chunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    WrongRelease,
    InvalidConfig,
    UnknownEntity,
    MissingObject,
    ConflictingObject,
    InvalidSpan,
}

impl Corpus {
    /// The language/document adapter supplies role-aware spans. Require explicit
    /// selection rather than indexing every source object in the workspace.
    pub fn build(
        scope: &Scope,
        p: &Package,
        version: &str,
        max_bytes: usize,
        spans: impl IntoIterator<Item = Span>,
    ) -> Result<Self, Error> {
        if p.release != scope.release {
            return Err(Error::WrongRelease);
        }
        if version.trim().is_empty() || max_bytes < 4 {
            return Err(Error::InvalidConfig);
        }
        let mut objects = BTreeMap::new();
        for (id, bytes) in &p.objects {
            if objects
                .insert(id, bytes)
                .is_some_and(|prior| prior != bytes)
            {
                return Err(Error::ConflictingObject);
            }
        }
        let mut keys = BTreeMap::new();
        let chunker = format!("{version}/utf8/{max_bytes}");
        let scope_key = scope_id(scope);
        let mut chunks = Vec::new();
        for span in spans.into_iter().collect::<BTreeSet<_>>() {
            if p.ids.binary_search(&span.entity).is_err() {
                return Err(Error::UnknownEntity);
            }
            let raw = objects.get(&span.object).ok_or(Error::MissingObject)?;
            let bytes = raw
                .get(span.lo..span.hi)
                .filter(|v| !v.is_empty())
                .ok_or(Error::InvalidSpan)?;
            let text = std::str::from_utf8(bytes).map_err(|_| Error::InvalidSpan)?;
            let content = keys
                .entry(span.object.clone())
                .or_insert_with(|| digest(raw));
            let mut start = 0;
            let mut ordinal = 0;
            while start < text.len() {
                let mut end = start.saturating_add(max_bytes).min(text.len());
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if text[..end].ends_with('\r') && text[end..].starts_with('\n') {
                    end -= 1;
                }
                let lo = span.lo + start;
                let hi = span.lo + end;
                let id = digest(
                    &serde_json::to_vec(&(&scope_key, &chunker, &span, &*content, ordinal, lo, hi))
                        .unwrap(),
                );
                chunks.push(Chunk {
                    id,
                    span: span.clone(),
                    content: content.clone(),
                    ordinal,
                    lo,
                    hi,
                    text: text[start..end].into(),
                });
                start = end;
                ordinal += 1;
            }
        }
        Ok(Self {
            scope: scope.clone(),
            chunker,
            chunks,
        })
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn chunker(&self) -> &str {
        &self.chunker
    }
    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }
}

#[cfg(test)]
pub(crate) fn fixture(release: &str, raw: &str, limit: usize) -> Corpus {
    let mut p=Package::parse(br#"{"schema":"triai/1","release":"a","parent":null,"ids":[0,1,2,3,4,10],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
    p.release = release.into();
    let object = ObjectId::Name("input".into());
    p.objects.push((object.clone(), raw.as_bytes().to_vec()));
    let mut start = 0;
    let spans = raw.split('|').enumerate().map(|(i, s)| {
        let span = Span {
            entity: Nat::from(if i == 0 { 10 } else { 2 }),
            kind: Kind::Document,
            object: object.clone(),
            lo: start,
            hi: start + s.len(),
        };
        start += s.len() + 1;
        span
    });
    Corpus::build(
        &Scope {
            workspace: "w".into(),
            release: release.into(),
            rules: "r".into(),
            build: "b".into(),
            manifest: digest(raw.as_bytes()),
        },
        &p,
        "v1",
        limit,
        spans,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_roles_offsets_and_rule_versions_are_independent() {
        let mut package = Package::parse(br#"{"schema":"triai/1","release":"a","parent":null,"ids":[0,1,2,3,4,10],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        let object = ObjectId::Name("source".into());
        let raw = "前言|请求\r\n发送🙂|附录";
        let lo = raw.find("请求").unwrap();
        let hi = raw.rfind('|').unwrap();
        package.objects.push((object.clone(), raw.as_bytes().to_vec()));
        let scope = fixture("a", raw, 5).scope().clone();
        let spans = [Kind::Qualified, Kind::Document, Kind::Symbol, Kind::Quote, Kind::Comment]
            .map(|kind| Span { kind, entity: Nat::from(10), object: object.clone(), lo, hi });
        let first = Corpus::build(&scope, &package, "rule-a", 5, spans.clone()).unwrap();
        let repeated = Corpus::build(&scope, &package, "rule-a", 5,
            spans.iter().rev().chain(spans.iter()).cloned()).unwrap();
        assert_eq!(first.chunks(), repeated.chunks());
        let changed = Corpus::build(&scope, &package, "rule-b", 5, spans.clone()).unwrap();
        let ids: BTreeSet<_> = first.chunks().iter().map(|chunk| &chunk.id).collect();
        assert_eq!(ids.len(), first.chunks().len());
        assert!(changed.chunks().iter().all(|chunk| !ids.contains(&chunk.id)));
        for span in spans {
            let mut at = lo;
            for chunk in first.chunks().iter().filter(|chunk| chunk.span == span) {
                assert_eq!(chunk.lo, at);
                assert_eq!(chunk.text, raw[at..chunk.hi]);
                assert_eq!(chunk.content, digest(raw.as_bytes()));
                at = chunk.hi;
            }
            assert_eq!(at, hi);
        }
    }
    #[test]
    fn byte_exact_order_survives_unicode_crlf_and_rebuild() {
        let text = "甲\r\n乙🙂\n注释";
        let a = fixture("a", text, 4);
        assert_eq!(a.chunks(), fixture("a", text, 4).chunks());
        let mut joined = String::new();
        for (i, c) in a.chunks().iter().enumerate() {
            assert_eq!(c.ordinal, i);
            assert_eq!(c.lo, joined.len());
            assert_eq!(c.text, text[c.lo..c.hi]);
            assert!(!c.text.ends_with('\r'));
            assert_eq!(c.content, digest(text.as_bytes()));
            joined.push_str(&c.text);
        }
        assert_eq!(joined, text);
        for changed in [
            fixture("a", text, 5),
            fixture("b", text, 4),
            fixture("a", "甲\r\n丙", 4),
        ] {
            assert_ne!(a.chunks()[0].id, changed.chunks()[0].id);
        }
    }
}
