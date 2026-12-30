//! Host-recorded Agent inputs, never observations or proof of a claim.
//! Pin the digest in the task input. Before reuse the host must independently
//! repeat every read against the requested target, including negative lookups.
//! A revoked trace invalidates this support only. Other supports are independent.

use super::observation::{Id, Read};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const FORMAT: &str = "triai-agent-read-trace/1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// Tool implementation, rules and configuration fingerprint.
    pub tool: Id,
    /// Canonical, credential-free arguments, including ordered search roots.
    pub arguments: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    /// Stable result identity including repository, path and span, not a name.
    pub key: Id,
    pub digest: Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Empty,
    Unique,
    /// Intentional collection, not competing resolutions of one identity.
    Collection,
    Ambiguous,
    /// Includes truncation, failed reads and exhausted search budgets.
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRead {
    pub query: Query,
    /// Host fingerprint of the versioned search domain, including repository
    /// pins, policy and index coverage. Required even if no member was found.
    pub domain: Id,
    pub read: Read,
    /// Object and content fingerprints of all other consulted inputs.
    pub dependencies: Vec<Member>,
    pub outcome: Outcome,
    /// The whole result in tool order, not only the Agent's chosen subset.
    pub members: Vec<Member>,
    /// Digest of the exact response bytes retained by the host.
    pub response: Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidTrace,
    CorruptArchive,
    Incomplete(usize),
    Missing(usize),
    Changed(usize),
}

fn unique(items: &[Member]) -> bool {
    let mut keys = BTreeSet::new();
    items.iter().all(|item| keys.insert(item.key))
}

fn valid(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

impl ToolRead {
    fn normalize(&mut self, index: usize) -> Result<(), Error> {
        let count = self.members.len();
        let consistent = match self.outcome {
            Outcome::Empty => count == 0,
            Outcome::Unique => count == 1,
            Outcome::Collection => count > 0,
            Outcome::Ambiguous => count > 1,
            Outcome::Incomplete => return Err(Error::Incomplete(index)),
        };
        if !consistent
            || self.query.arguments.is_empty()
            || !unique(&self.members)
            || !unique(&self.dependencies)
        {
            return Err(Error::InvalidTrace);
        }
        self.dependencies.sort_unstable_by_key(|item| item.key);
        match &mut self.read {
            Read::Point { object } => {
                if self.outcome != Outcome::Unique || self.members[0].key != *object {
                    return Err(Error::InvalidTrace);
                }
            }
            Read::Range {
                namespace,
                receiver,
                pattern,
                search,
                conditions,
                hits,
            } => {
                conditions.sort_unstable();
                if !valid(namespace)
                    || !valid(receiver)
                    || !valid(pattern)
                    || search.iter().any(|s| !valid(s))
                    || conditions
                        .iter()
                        .any(|c| !valid(&c.key) || !valid(&c.value))
                    || conditions.windows(2).any(|w| w[0].key == w[1].key)
                    || usize::try_from(*hits) != Ok(count)
                {
                    return Err(Error::InvalidTrace);
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenTrace {
    reads: Vec<ToolRead>,
    digest: Id,
}

impl FrozenTrace {
    /// Preserve call order and repeated calls. Only unordered input sets
    /// are canonicalized. Supply host observations, never model output.
    pub fn freeze(mut reads: Vec<ToolRead>) -> Result<Self, Error> {
        if reads.is_empty() {
            return Err(Error::InvalidTrace);
        }
        for (index, read) in reads.iter_mut().enumerate() {
            read.normalize(index)?;
        }
        let bytes = serde_json::to_vec(&(FORMAT, &reads)).map_err(|_| Error::InvalidTrace)?;
        Ok(Self {
            digest: Sha256::digest(bytes).into(),
            reads,
        })
    }

    pub fn digest(&self) -> Id {
        self.digest
    }

    pub fn reads(&self) -> &[ToolRead] {
        &self.reads
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        serde_json::to_vec(&(FORMAT, &self.reads)).map_err(|_| Error::InvalidTrace)
    }

    /// Integrity only. The expected digest comes from a trusted task pin.
    pub fn restore(expected: Id, bytes: &[u8]) -> Result<Self, Error> {
        if Id::from(Sha256::digest(bytes)) != expected {
            return Err(Error::CorruptArchive);
        }
        let (version, reads): (String, Vec<ToolRead>) =
            serde_json::from_slice(bytes).map_err(|_| Error::CorruptArchive)?;
        if version != FORMAT {
            return Err(Error::CorruptArchive);
        }
        let trace = Self::freeze(reads)?;
        if trace.digest != expected {
            return Err(Error::CorruptArchive);
        }
        Ok(trace)
    }

    /// Any error revokes reuse, including an unavailable dependency. The
    /// resolver must supply CURRENT tool and domain pins independently.
    /// Success permits proposal reuse only, never bypassing recheck.
    pub fn revalidate(
        &self,
        mut current: impl FnMut(&Query) -> Option<ToolRead>,
    ) -> Result<(), Error> {
        for (index, old) in self.reads.iter().enumerate() {
            let mut new = current(&old.query).ok_or(Error::Missing(index))?;
            new.normalize(index)?;
            if &new != old {
                return Err(Error::Changed(index));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(n: u8) -> Member {
        Member {
            key: [n; 32],
            digest: [n; 32],
        }
    }

    fn lookup(outcome: Outcome, keys: &[u8]) -> ToolRead {
        ToolRead {
            query: Query {
                tool: [1; 32],
                arguments: b"add".to_vec(),
            },
            domain: [2; 32],
            read: Read::Range {
                namespace: "api".into(),
                receiver: "queue".into(),
                pattern: "add".into(),
                search: vec!["runtime".into(), "compiler".into()],
                conditions: vec![],
                hits: keys.len() as u64,
            },
            dependencies: vec![member(3), member(4)],
            outcome,
            members: keys.iter().copied().map(member).collect(),
            response: [5; 32],
        }
    }

    #[test]
    fn empty_requires_complete_search_and_is_invalidated_by_first_hit() {
        let empty = lookup(Outcome::Empty, &[]);
        let trace = FrozenTrace::freeze(vec![empty.clone()]).unwrap();
        assert_eq!(trace.revalidate(|_| Some(empty.clone())), Ok(()));
        assert_eq!(trace.revalidate(|_| None), Err(Error::Missing(0)));
        assert_eq!(
            trace.revalidate(|_| Some(lookup(Outcome::Incomplete, &[]))),
            Err(Error::Incomplete(0))
        );
        assert_eq!(
            trace.revalidate(|_| Some(lookup(Outcome::Unique, &[6]))),
            Err(Error::Changed(0))
        );
        assert_eq!(
            FrozenTrace::freeze(vec![lookup(Outcome::Empty, &[6])]),
            Err(Error::InvalidTrace)
        );
    }

    #[test]
    fn all_candidates_and_resolution_status_matter() {
        let old = lookup(Outcome::Ambiguous, &[6, 7]);
        let trace = FrozenTrace::freeze(vec![old.clone()]).unwrap();
        for next in [
            lookup(Outcome::Collection, &[6, 7]),
            lookup(Outcome::Unique, &[6]),
            lookup(Outcome::Ambiguous, &[6, 8]),
            lookup(Outcome::Ambiguous, &[7, 6]),
        ] {
            assert_eq!(
                trace.revalidate(|_| Some(next.clone())),
                Err(Error::Changed(0))
            );
        }
        assert_eq!(
            FrozenTrace::freeze(vec![lookup(Outcome::Ambiguous, &[6, 6])]),
            Err(Error::InvalidTrace)
        );
    }

    #[test]
    fn indirect_changes_revoke_even_if_response_is_identical() {
        let mut read = lookup(Outcome::Collection, &[6, 7]);
        let trace = FrozenTrace::freeze(vec![read.clone()]).unwrap();
        read.dependencies.reverse();
        assert_eq!(trace.revalidate(|_| Some(read.clone())), Ok(()));
        let mut changed = read.clone();
        changed.dependencies[0].digest = [8; 32];
        let mut missing = read.clone();
        missing.dependencies.pop();
        let mut upgraded = read.clone();
        upgraded.query.tool = [9; 32];
        read.domain = [10; 32];
        for next in [changed, missing, upgraded, read] {
            assert_eq!(
                trace.revalidate(|_| Some(next.clone())),
                Err(Error::Changed(0))
            );
        }
    }

    #[test]
    fn pinned_archive_preserves_repeated_reads() {
        let read = lookup(Outcome::Empty, &[]);
        let trace = FrozenTrace::freeze(vec![read.clone(), read.clone()]).unwrap();
        let mut bytes = trace.encode().unwrap();
        assert_eq!(
            FrozenTrace::restore(trace.digest(), &bytes),
            Ok(trace.clone())
        );
        let mut replies = [read].into_iter();
        assert_eq!(trace.revalidate(|_| replies.next()), Err(Error::Missing(1)));
        bytes.push(b' ');
        assert_eq!(
            FrozenTrace::restore(trace.digest(), &bytes),
            Err(Error::CorruptArchive)
        );
    }
}
