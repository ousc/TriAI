//! Issue only after the archived inventory, parser anchors and import
//! semantics have been replayed independently of the candidate package.
//! No row in the package itself can attest to lookup completeness.
use super::{Anchors, CERT, Capture, Fact, Key, Nat, Package, Pair, SEM, VERSION, Value, identity_key};
use crate::coverage::{Certificates, Evidence, Layer, Lookup};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{ObjectId, Source};

const SYNTAX: &str = "triai-syntax";
const INVENTORY: &str = "inventory";

// Check the closed subset's report shape even when a missing observation
// was removed from both the prepared package and an expected capture.
fn shape(c: &Capture, pair: &Pair<'_>) -> Option<Layer> {
    let app = c.object == pair.app.object;
    let lib = c.object == pair.lib.object;
    let (layer, tables): (Layer, &[&str]) = match (c.producer.as_str(), app, lib) {
        (SYNTAX, true, false) if c.version == pair.app.version =>
            (Layer::Syntax, &["calleeName", "rangeAt", "rangeAt", "rangeAt", "tokenRole"]),
        (SYNTAX, false, true) if c.version == pair.app.version =>
            (Layer::Syntax, &["rangeAt"]),
        (SEM, true, false) if c.version == VERSION =>
            (Layer::Semantics, &["enclosing", "lexical", "scopeFile", "scopeLink", "spelling"]),
        (SEM, false, true) if c.version == VERSION =>
            (Layer::Semantics, &["exported", "lexical", "scopeFile", "spelling", "staticMethod"]),
        (INVENTORY, true, false) | (INVENTORY, false, true) if c.version == "1" =>
            (Layer::Dependencies, &["byteSize"]),
        (INVENTORY, false, false) if c.version == "1" && c.object.0 == "manifest" =>
            (Layer::Dependencies, &["buildPath", "buildPath", "fileIn", "fileIn",
                "memberOf", "memberOf", "targetUnit", "targetUnit", "validTarget"]),
        _ => return None,
    };
    let mut names: Vec<_> = c.facts.iter().map(|fact| fact.name.as_str()).collect();
    names.sort_unstable();
    (names.as_slice() == tables).then_some(layer)
}

fn observation(
    fact: &Fact, object: &Nat, producer: &str, ids: &BTreeMap<Key, Nat>,
) -> Option<Source> {
    let mut args = Vec::new();
    for (index, value) in fact.values.iter().enumerate() {
        let scalar = match fact.name.as_str() {
            "rangeAt" => index >= 2,
            "lexical" => index == 2,
            "scopeLink" | "tokenRole" | "byteSize" => index == 1,
            _ => false,
        };
        args.push(match (value, scalar) {
            (Value::Id(key), false) => ids.get(key)?.clone(),
            (Value::Scalar(n), true) => n.clone(),
            _ => return None,
        });
    }
    Some(((fact.name.clone(), args), ObjectId::Number(object.clone()),
        Nat::from(fact.span.start as u64), Nat::from(fact.span.end as u64), producer.to_owned()))
}

pub(super) fn issue(
    p: &Package, expected: &[Capture], pair: &Pair<'_>, a: &Anchors,
) -> Option<Capture> {
    if expected.len() != 7 || p.objects.len() != 3 || !p.approvals.is_empty()
        || pair.app.producer != SYNTAX || pair.lib.producer != SYNTAX
        || pair.app.version.trim().is_empty() || pair.app.version != pair.lib.version
    { return None; }
    let encoded = serde_json::to_vec(p).ok()?;
    if Package::parse(&encoded).ok()? != *p { return None; }
    let ids: BTreeMap<_, _> = p.dictionary.iter().map(|(n, kind, key)|
        ((kind.clone(), key.clone()), n.clone())).collect();
    let lookup = Lookup { target: ids.get(&pair.target)?.clone(), reference: ids.get(&a.reference)?.clone() };
    let mut seen = BTreeSet::new();
    let mut keys = BTreeSet::new();
    let mut rows = BTreeSet::new();
    let mut reports: BTreeMap<Layer, BTreeSet<Source>> = BTreeMap::new();
    for capture in expected {
        let layer = shape(capture, pair)?;
        if !seen.insert((layer, &capture.object)) { return None; }
        if capture.object == pair.app.object && capture.bytes != pair.app.bytes
            || capture.object == pair.lib.object && capture.bytes != pair.lib.bytes
        { return None; }
        if capture.object.0 == "manifest" {
            let manifest: serde_json::Value = serde_json::from_slice(&capture.bytes).ok()?;
            if manifest["publication"]["release"].as_str()? != p.release { return None; }
        }
        keys.insert(&capture.object);
        let object = ids.get(&capture.object)?;
        let (_, bytes) = p.objects.iter().find(|(id, _)| *id == ObjectId::Number(object.clone()))?;
        if bytes != &capture.bytes { return None; }
        let producer = identity_key(&[&capture.producer, &capture.version]);
        let report = reports.entry(layer).or_default();
        for fact in &capture.facts {
            for argument in &fact.values {
                if let Value::Id(key) = argument { keys.insert(key); }
            }
            let source = observation(fact, object, &producer, &ids)?;
            if fact.name == "validTarget" && source.0.1 != [lookup.target.clone()] { return None; }
            if fact.name == "calleeName" && (source.0.1 != [ids.get(&a.site)?.clone(), lookup.reference.clone()]
                || fact.span != pair.spans.reference) { return None; }
            if !rows.insert(source.0.clone()) || !report.insert(source) { return None; }
        }
    }
    if !keys.into_iter().eq(ids.keys()) || !rows.iter().eq(p.rows.iter()) || p.sources.len() != rows.len() {
        return None;
    }
    let domain: BTreeSet<Nat> = (0..=4).map(Nat::from).chain(ids.values().cloned())
        .chain(rows.iter().flat_map(|(_, args)| args.iter().cloned())).collect();
    if !domain.iter().eq(p.ids.iter()) { return None; }

    // The scope is exactly the two enumerated units. Hash the pre-certificate
    // package so an issued row cannot enter its own evidence fingerprint.
    let input: [u8; 32] = Sha256::digest(&encoded).into();
    let mut certs = Certificates::default();
    certs.select(lookup.clone(), input);
    for (layer, name, version) in [
        (Layer::Syntax, SYNTAX, pair.app.version.as_str()),
        (Layer::Semantics, SEM, VERSION),
        (Layer::Dependencies, INVENTORY, "1"),
    ] {
        let producer_version = identity_key(&[name, version]);
        let report = reports.get(&layer)?;
        let actual = p.sources.iter().filter(|s| s.4 == producer_version);
        let complete = !report.is_empty() && actual.eq(report.iter());
        let bytes = serde_json::to_vec(&(input, report)).ok()?;
        if !certs.observe(Evidence {
            lookup: lookup.clone(), layer, input, producer_version,
            report_key: format!("{:x}", Sha256::digest(bytes)), complete,
        }) { return None; }
    }
    let ((name, args), _) = certs.certificate(&lookup)?;
    if name != "completeScope" || args != [lookup.target, lookup.reference] { return None; }
    Some(Capture {
        object: pair.app.object.clone(), bytes: pair.app.bytes.clone(),
        producer: CERT.into(), version: VERSION.into(),
        facts: vec![Fact {
            name, values: vec![Value::Id(pair.target.clone()), Value::Id(a.reference.clone())],
            span: pair.spans.reference.clone(),
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_equal_to_a_dictionary_id_cannot_substitute_for_identity() {
        let pos = ("occurrence".into(), identity_key(&["position"]));
        let file = ("file".into(), identity_key(&["file"]));
        let ids: BTreeMap<Key, Nat> = [(pos.clone(), 256.into()), (file.clone(), 257.into())].into();
        let mut fact = Fact {
            name: "rangeAt".into(),
            values: vec![Value::Id(pos.clone()), Value::Id(file),
                Value::Scalar(256.into()), Value::Scalar(259.into())],
            span: 256..259,
        };
        let producer = identity_key(&[SYNTAX, "version"]);
        let row = observation(&fact, &258.into(), &producer, &ids).unwrap();
        assert_eq!(row.0.1, [256, 257, 256, 259].map(Nat::from));
        fact.values[2] = Value::Id(pos);
        assert!(observation(&fact, &258.into(), &producer, &ids).is_none());
        fact.values[2] = Value::Scalar(256.into());
        fact.values[0] = Value::Scalar(256.into());
        assert!(observation(&fact, &258.into(), &producer, &ids).is_none());
    }
}
