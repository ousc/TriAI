//! A report identifies one exact excerpt of an archived, unmodified object.
//! Identity allocation and producer authorization belong to the importer.
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::BTreeMap, sync::Arc};
use triai_core::package::{Nat, ObjectId, Row, Source};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventKey {
    pub run: Nat,
    pub instance: Nat,
    pub attempt: Nat,
    pub sequence: Nat,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Declaration,
    Event(EventKey),
    Coverage,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub producer: String,
    pub version: String,
    pub build: Nat,
    pub deployment: Nat,
    pub kind: Kind,
    pub lo: usize,
    pub hi: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Decode(String),
    MissingProducer,
    BadRange,
    WrongKind,
    ConflictingEvent(EventKey),
    Invalid(&'static str),
}

#[derive(Debug, Clone)]
pub struct Report {
    header: Header,
    raw: Arc<[u8]>,
}

impl Report {
    pub fn decode(header: &[u8], raw: Arc<[u8]>) -> Result<Self, Error> {
        let header: Header =
            serde_json::from_slice(header).map_err(|e| Error::Decode(e.to_string()))?;
        if header.producer.trim().is_empty() || header.version.trim().is_empty() {
            return Err(Error::MissingProducer);
        }
        if header.lo >= header.hi || header.hi > raw.len() {
            return Err(Error::BadRange);
        }
        Ok(Self { header, raw })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }
    pub fn excerpt(&self) -> &[u8] {
        &self.raw[self.header.lo..self.header.hi]
    }

    pub fn source(&self, row: Row, object: ObjectId) -> Source {
        let h = &self.header;
        (
            row,
            object,
            Nat::from(h.lo as u64),
            Nat::from(h.hi as u64),
            triai_core::package::identity_key(&[&h.producer, &h.version]),
        )
    }

    pub fn declaration<T: DeserializeOwned>(&self) -> Result<T, Error> {
        if self.header.kind != Kind::Declaration {
            return Err(Error::WrongKind);
        }
        serde_json::from_slice(self.excerpt()).map_err(|e| Error::Decode(e.to_string()))
    }
}

/// Deduplicate identities within an import without dropping distinct sources.
#[derive(Default)]
pub struct EventIndex(BTreeMap<EventKey, Vec<Report>>);

impl EventIndex {
    /// Returns true only for the first occurrence of an event identity.
    pub fn insert(&mut self, report: Report) -> Result<bool, Error> {
        let Kind::Event(key) = &report.header.kind else {
            return Err(Error::WrongKind);
        };
        let entries = self.0.entry(key.clone()).or_default();
        if let Some(first) = entries.first() {
            if first.header.build != report.header.build
                || first.header.deployment != report.header.deployment
                || first.excerpt() != report.excerpt()
            {
                return Err(Error::ConflictingEvent(key.clone()));
            }
            if !entries
                .iter()
                .any(|e| e.header == report.header && e.raw == report.raw)
            {
                entries.push(report);
            }
            return Ok(false);
        }
        entries.push(report);
        Ok(true)
    }

    pub fn sources(&self, key: &EventKey) -> &[Report] {
        self.0.get(key).map(Vec::as_slice).unwrap_or_default()
    }
}

pub mod abi;
pub mod causality;
pub mod coverage;
pub mod events;
pub mod fields;
pub mod ipc;
pub mod regions;
pub mod release;
pub mod routes;
pub mod rpc;

/// The host authenticates the archived bytes and the issuer's authority
/// for this certificate type. Header names alone do not confer authority.
fn certificate<T: DeserializeOwned>(
    source: &Report,
    proof: &Report,
    authorize: impl FnOnce(&Report) -> bool,
) -> Result<T, Error> {
    if proof.header.kind != Kind::Coverage {
        return Err(Error::WrongKind);
    }
    if source.header.build != proof.header.build
        || source.header.deployment != proof.header.deployment
        || source.header.producer == proof.header.producer
        || !authorize(proof)
    {
        return Err(Error::Invalid("invalid coverage issuer or report context"));
    }
    serde_json::from_slice(proof.excerpt()).map_err(|e| Error::Decode(e.to_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Send,
    Receive,
}

/// One versioned operation and one endpoint. The language adapter owns the
/// annotation row. Keep it separate from protocol rows for provenance checks.
#[derive(Debug)]
pub struct Binding {
    pub annotation: Row,
    pub protocol: Vec<Row>,
    pub instance: Nat,
    pub deployment: Nat,
    pub build: Nat,
}

impl Binding {
    /// Require a matching language-produced annotation from the selected build.
    /// Only the protocol rows should be attributed to this runtime report.
    pub fn for_language<'a>(
        &'a self,
        build: &Nat,
        language: &crate::contract::Checked,
    ) -> Result<&'a [Row], Error> {
        if &self.build != build
            || !language
                .report()
                .facts
                .iter()
                .any(|(row, _)| row == &self.annotation)
        {
            return Err(Error::Invalid("missing endpoint annotation for build"));
        }
        Ok(&self.protocol)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    instance: Nat,
    endpoint: Nat,
    attribute: Nat,
    operation: Nat,
    direction: Direction,
}

impl Endpoint {
    fn bind(self, report: &Report, declared: [Nat; 4], actual: [Nat; 4]) -> Binding {
        let id = self.endpoint;
        let attribute = self.attribute;
        let op = self.operation;
        let role = Nat::from(u64::from(self.direction == Direction::Receive));
        let row = |name: &str, id: Nat, fields: [Nat; 4]| {
            (name.to_owned(), std::iter::once(id).chain(fields).collect())
        };
        Binding {
            annotation: ("annotation".into(), vec![id.clone(), attribute.clone()]),
            protocol: vec![
                ("protocolTag".into(), vec![attribute, op.clone(), role]),
                row("descriptor", op, declared),
                row("endpointSpec", id, actual),
            ],
            instance: self.instance,
            deployment: report.header.deployment.clone(),
            build: report.header.build.clone(),
        }
    }
}

#[cfg(test)]
mod fixture {
    use super::*;
    use std::sync::LazyLock;
    use triai_core::{interpreter::Evaluator, plan::Plan};

    pub fn check_owners(binding: &Binding) {
        use crate::contract::{Owner, owner};
        assert_eq!(owner(&binding.annotation.0), Some(Owner::Language));
        assert!(
            binding
                .protocol
                .iter()
                .all(|(name, _)| owner(name) == Some(Owner::Runtime))
        );
    }

    pub fn declaration(body: serde_json::Value) -> Report {
        report("fixture", serde_json::json!("declaration"), body)
    }
    pub fn report(producer: &str, kind: serde_json::Value, body: serde_json::Value) -> Report {
        let bytes = body.to_string().into_bytes();
        let header = serde_json::json!({"producer":producer,"version":"1","build":1,"deployment":1,"kind":kind,"lo":0,"hi":bytes.len()});
        Report::decode(header.to_string().as_bytes(), bytes.into()).unwrap()
    }
    pub fn check(rows: &[Row], name: &str, args: &[u64], expected: bool) {
        check_domain(rows, name, args, expected, 2);
    }
    pub fn check_domain(rows: &[Row], name: &str, args: &[u64], expected: bool, max: u64) {
        static PLAN: LazyLock<Plan> = LazyLock::new(|| Plan::embedded().unwrap());
        let ids: Vec<_> = (0..=max).map(Nat::from).collect();
        let ev = Evaluator::new(&PLAN, &ids, rows, 5_000_000).unwrap();
        let args: Vec<_> = args.iter().copied().map(Nat::from).collect();
        assert_eq!(ev.member(name, &args), Ok(expected), "{name} {args:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(run: u64, attempt: u64, producer: &str, raw: &[u8]) -> Result<Report, Error> {
        let header = json!({"producer":producer,"version":"1","build":1,"deployment":2,
            "kind":{"event":{"run":run,"instance":3,"attempt":attempt,"sequence":4}},"lo":1,"hi":3});
        Report::decode(header.to_string().as_bytes(), raw.into())
    }

    #[test]
    fn event_identity_and_conflicting_replays() {
        let mut index = EventIndex::default();
        let a = event(1, 0, "trace", b"!ok!").unwrap();
        let Kind::Event(key) = a.header().kind.clone() else {
            unreachable!()
        };
        assert_eq!(index.insert(a.clone()), Ok(true));
        assert_eq!(index.insert(a), Ok(false));
        assert_eq!(index.sources(&key).len(), 1);
        assert_eq!(
            index.insert(event(1, 0, "mirror", b"#ok").unwrap()),
            Ok(false)
        );
        assert_eq!(index.sources(&key).len(), 2);
        for (run, attempt) in [(1, 1), (2, 0)] {
            assert_eq!(
                index.insert(event(run, attempt, "trace", b"!ok").unwrap()),
                Ok(true)
            );
        }
        assert_eq!(
            index.insert(event(1, 0, "trace", b"!no").unwrap()),
            Err(Error::ConflictingEvent(key.clone()))
        );
        assert_eq!(index.sources(&key)[0].excerpt(), b"ok");
    }

    #[test]
    fn strict_origin_and_kind() {
        assert_eq!(
            event(1, 0, " ", b"!ok").unwrap_err(),
            Error::MissingProducer
        );
        assert_eq!(event(1, 0, "trace", b"!").unwrap_err(), Error::BadRange);
        let e = event(1, 0, "trace", b"!ok").unwrap();
        assert_eq!(e.declaration::<String>(), Err(Error::WrongKind));
        let src = e.source(
            ("eventKey".into(), vec![1.into(), 2.into()]),
            ObjectId::Name("object".into()),
        );
        assert_eq!((src.2, src.3), (1.into(), 3.into()));
        let header=br#"{"producer":"trace","version":"1","build":1,"deployment":2,"kind":"coverage","lo":0,"hi":2}"#;
        let cert = Report::decode(header, Arc::from(&b"{}"[..])).unwrap();
        assert_eq!(EventIndex::default().insert(cert), Err(Error::WrongKind));
        assert!(Report::decode(b"{}", b"".as_slice().into()).is_err());
    }
}
