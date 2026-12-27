//! Strict triai/1 wire types. JSON numbers never pass through a machine integer.
use base64::{Engine, engine::general_purpose::STANDARD};
use num_bigint::BigUint;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::SerializeSeq};
use serde_json::value::RawValue;
use std::fmt;

use super::Error;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Default)]
pub struct Nat(pub BigUint);

impl From<u64> for Nat {
    fn from(value: u64) -> Self {
        Self(value.into())
    }
}

impl fmt::Display for Nat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<'de> Deserialize<'de> for Nat {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(de)?.get();
        if !raw.bytes().all(|c| c.is_ascii_digit()) {
            return Err(D::Error::custom("expected an unsigned decimal literal"));
        }
        raw.parse().map(Self).map_err(D::Error::custom)
    }
}

impl Serialize for Nat {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawValue::from_string(self.to_string())
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, Debug, Serialize)]
#[serde(untagged)]
pub enum ObjectId {
    Name(String),
    Number(Nat),
}

impl<'de> Deserialize<'de> for ObjectId {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(de)?.get();
        if raw.starts_with('"') {
            let name: String = serde_json::from_str(raw).map_err(D::Error::custom)?;
            if name.is_empty() {
                return Err(D::Error::custom("empty identifier"));
            }
            Ok(Self::Name(name))
        } else {
            serde_json::from_str(raw)
                .map(Self::Number)
                .map_err(D::Error::custom)
        }
    }
}

pub type Row = (String, Vec<Nat>);
pub type Identity = (Nat, String, String);
pub type Source = (Row, ObjectId, Nat, Nat, String);
pub type Approval = (Nat, ObjectId, ObjectId, ObjectId);

/// Validated structure. Raw objects and their producers still need independent
/// authentication before any claim of human review (see Package::verify_evidence).
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Package {
    pub schema: String,
    pub release: String,
    pub parent: Option<String>,
    pub ids: Vec<Nat>,
    pub rows: Vec<Row>,
    pub dictionary: Vec<Identity>,
    #[serde(serialize_with = "encode_objects")]
    pub objects: Vec<(ObjectId, Vec<u8>)>,
    pub sources: Vec<Source>,
    pub approvals: Vec<Approval>,
}

fn encode_objects<S: Serializer>(
    objects: &[(ObjectId, Vec<u8>)],
    ser: S,
) -> Result<S::Ok, S::Error> {
    let mut arr = ser.serialize_seq(Some(objects.len()))?;
    for (key, bytes) in objects {
        arr.serialize_element(&(key, STANDARD.encode(bytes)))?;
    }
    arr.end()
}

// A nullable field must still be present.
fn required_parent<'de, D: Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(de)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    schema: String,
    release: String,
    #[serde(deserialize_with = "required_parent")]
    parent: Option<String>,
    ids: Vec<Nat>,
    rows: Vec<Row>,
    dictionary: Vec<Identity>,
    objects: Vec<(ObjectId, String)>,
    sources: Vec<Source>,
    approvals: Vec<Approval>,
}

pub(super) fn decode(input: &[u8]) -> Result<Package, Error> {
    // Serde structs can otherwise also be decoded from positional arrays.
    if input.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(Error::BadPackage);
    }
    let wire: Wire = serde_json::from_slice(input).map_err(|_| Error::BadPackage)?;
    if wire.schema != "triai/1" || wire.release.is_empty() || wire.parent.as_deref() == Some("") {
        return Err(Error::BadPackage);
    }
    let objects = wire
        .objects
        .into_iter()
        .map(|(id, encoded)| {
            STANDARD
                .decode(encoded)
                .map(|bytes| (id, bytes))
                .map_err(|_| Error::BadPackage)
        })
        .collect::<Result<_, _>>()?;
    Ok(Package {
        schema: wire.schema,
        release: wire.release,
        parent: wire.parent,
        ids: wire.ids,
        rows: wire.rows,
        dictionary: wire.dictionary,
        objects,
        sources: wire.sources,
        approvals: wire.approvals,
    })
}
