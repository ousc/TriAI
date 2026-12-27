//! Canonical offline record of a workspace observation. The release manifest
//! authenticates the complete record separately from the build fingerprint.
use super::{Error, Inputs, Mount, Revision, Snapshot, Target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Byte paths and structured mount keys must not become JSON object keys.
pub(super) mod entries {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<K: Serialize, V: Serialize, S: Serializer>(
        fields: &BTreeMap<K, V>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        s.collect_seq(fields.iter())
    }

    pub fn deserialize<
        'de,
        K: Deserialize<'de> + Ord,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    >(
        d: D,
    ) -> Result<BTreeMap<K, V>, D::Error> {
        let items = Vec::<(K, V)>::deserialize(d)?;
        if items.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(serde::de::Error::custom("noncanonical map keys"));
        }
        Ok(items.into_iter().collect())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub release: String,
    pub target: Target,
    pub runs: BTreeSet<String>,
    pub review_manifest: String,
}

#[derive(Serialize)]
struct Record<'a> {
    format: &'static str,
    publication: &'a Publication,
    inputs: &'a Inputs,
    #[serde(with = "entries")]
    revisions: &'a BTreeMap<Mount, Revision>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    format: String,
    publication: Publication,
    inputs: Inputs,
    #[serde(with = "entries")]
    revisions: BTreeMap<Mount, Revision>,
}

const FORMAT: &str = "triai-workspace/1";

impl Snapshot {
    /// Metadata about the publication is deliberately outside the input hash.
    pub fn archive(&self, publication: &Publication) -> Result<Vec<u8>, Error> {
        if publication.release.trim().is_empty()
            || publication.review_manifest.trim().is_empty()
            || publication.runs.iter().any(|v| v.trim().is_empty())
            || publication.target.generation == 0
            || publication.target.fingerprint != self.fingerprint()
        {
            return Err(Error::InvalidManifest);
        }
        serde_json::to_vec(&Record {
            format: FORMAT,
            publication,
            inputs: &self.inputs,
            revisions: &self.revisions,
        })
        .map_err(|_| Error::InvalidManifest)
    }

    /// Replay recorded bindings only. Reject missing, extra or altered entries
    /// without consulting the current branch, working tree or mutable Head.
    pub fn restore(bytes: &[u8], expected: &Publication) -> Result<Self, Error> {
        let mut record: Stored =
            serde_json::from_slice(bytes).map_err(|_| Error::InvalidManifest)?;
        if record.format != FORMAT || record.publication != *expected {
            return Err(Error::InvalidManifest);
        }
        let snapshot = record.inputs.resolve(|m| record.revisions.remove(m))?;
        if !record.revisions.is_empty() || snapshot.archive(expected)? != bytes {
            return Err(Error::InvalidManifest);
        }
        Ok(snapshot)
    }
}
