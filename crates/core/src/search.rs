//! Version pinning and rank fusion only. The caller authenticates manifests,
//! resolves entity labels in the pinned release, and supplies ranked batches.
//! No model, index, file system or network access occurs in this module.

use crate::package::Nat;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub workspace: String,
    pub release: String,
    pub rules: String,
    pub build: String,
    /// Digest of the complete input and partition manifest.
    pub manifest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextConfig {
    pub tokenizer: String,
    pub chunker: String,
    pub generation: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VectorConfig {
    /// Immutable model revision, including the verified weight digest.
    pub model: String,
    pub tokenizer: String,
    pub chunker: String,
    pub dimensions: usize,
    pub distance: String,
    pub generation: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Index<T> {
    Missing,
    Building,
    /// Only after the adapter has verified every partition and local asset.
    Ready(Scope, T),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Exact,
    Text,
    Vector,
    Hybrid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidRequest,
    IndexNotReady,
    WrongBatch,
    InvalidHit,
}

impl Error {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "BAD_QUERY",
            Self::IndexNotReady => "INDEX_NOT_READY",
            // Provider faults are internal to the local protocol.
            Self::WrongBatch | Self::InvalidHit => "INTERNAL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Exact lookup against the pinned facts or archived bytes.
    Exact,
    Text(TextConfig),
    Vector(VectorConfig),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub scope: Scope,
    /// Server-side fingerprint of the request, authorization and search window.
    pub request: String,
    pub source: Source,
}

#[derive(Debug)]
pub struct Plan {
    jobs: Vec<Job>,
    unavailable: Vec<Mode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    Complete,
    Partial,
    Unknown,
}

#[derive(Debug)]
pub struct Batch {
    /// Echo the actual pinned descriptor. Never relabel stale hits.
    pub job: Job,
    pub coverage: Coverage,
    /// One entry per entity, in provider rank order. A distance may be
    /// lower-is-better. Preserve it without comparing it to a text score.
    pub ranked: Vec<(Nat, f64)>,
}

#[derive(Debug, PartialEq)]
pub struct Contribution {
    pub source: Mode,
    pub rank: usize,
    pub raw_score: f64,
}

#[derive(Debug, PartialEq)]
pub struct Candidate {
    pub entity: Nat,
    pub score: f64,
    pub contributions: Vec<Contribution>,
}

#[derive(Debug, PartialEq)]
pub struct ResultSet {
    /// Keep full model/index provenance even when a channel returns no hits.
    pub jobs: Vec<Job>,
    pub unavailable: Vec<Mode>,
    pub coverage: Coverage,
    pub candidates: Vec<Candidate>,
}

fn present(fields: &[&str]) -> bool {
    fields.iter().all(|s| !s.trim().is_empty())
}

impl Plan {
    /// Availability is checked independently. A dedicated channel request
    /// fails if unavailable. Hybrid continues with exact and eligible channels.
    pub fn pin(
        scope: &Scope,
        request: &str,
        mode: Mode,
        text: (&TextConfig, &Index<TextConfig>),
        vector: (&VectorConfig, &Index<VectorConfig>),
    ) -> Result<Self, Error> {
        if !present(&[
            &scope.workspace,
            &scope.release,
            &scope.rules,
            &scope.build,
            &scope.manifest,
            request,
        ]) {
            return Err(Error::InvalidRequest);
        }
        let mut jobs = Vec::new();
        let mut unavailable = Vec::new();
        let mut add = |source| {
            jobs.push(Job {
                scope: scope.clone(),
                request: request.to_owned(),
                source,
            })
        };
        if matches!(mode, Mode::Exact | Mode::Hybrid) {
            add(Source::Exact);
        }
        if matches!(mode, Mode::Text | Mode::Hybrid) {
            let (want, actual) = text;
            if present(&[&want.tokenizer, &want.chunker, &want.generation])
                && matches!(actual, Index::Ready(s, cfg) if s == scope && cfg == want)
            {
                add(Source::Text(want.clone()));
            } else {
                unavailable.push(Mode::Text);
            }
        }
        if matches!(mode, Mode::Vector | Mode::Hybrid) {
            let (want, actual) = vector;
            if want.dimensions > 0
                && present(&[
                    &want.model,
                    &want.tokenizer,
                    &want.chunker,
                    &want.distance,
                    &want.generation,
                ])
                && matches!(actual, Index::Ready(s, cfg) if s == scope && cfg == want)
            {
                add(Source::Vector(want.clone()));
            } else {
                unavailable.push(Mode::Vector);
            }
        }
        if jobs.is_empty() {
            return Err(Error::IndexNotReady);
        }
        Ok(Self { jobs, unavailable })
    }

    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    /// Fuse a single complete result window in fixed channel order. A missing
    /// worker reply is not an empty batch. Do not independently fuse pages.
    pub fn merge(self, mut batches: Vec<Batch>) -> Result<ResultSet, Error> {
        if batches.len() != self.jobs.len() {
            return Err(Error::WrongBatch);
        }
        let mut coverage = if self.unavailable.is_empty() {
            Coverage::Complete
        } else {
            Coverage::Partial
        };
        let mut merged = BTreeMap::new();
        for job in &self.jobs {
            let pos = batches
                .iter()
                .position(|b| b.job == *job)
                .ok_or(Error::WrongBatch)?;
            let batch = batches.swap_remove(pos);
            coverage = match (coverage, batch.coverage) {
                (Coverage::Unknown, _) | (_, Coverage::Unknown) => Coverage::Unknown,
                (Coverage::Partial, _) | (_, Coverage::Partial) => Coverage::Partial,
                _ => Coverage::Complete,
            };
            let source = match job.source {
                Source::Exact => Mode::Exact,
                Source::Text(_) => Mode::Text,
                Source::Vector(_) => Mode::Vector,
            };
            let mut seen = BTreeSet::new();
            for (offset, (entity, raw_score)) in batch.ranked.into_iter().enumerate() {
                if !raw_score.is_finite() || !seen.insert(entity.clone()) {
                    return Err(Error::InvalidHit);
                }
                let candidate = merged.entry(entity.clone()).or_insert_with(|| Candidate {
                    entity,
                    score: 0.0,
                    contributions: Vec::new(),
                });
                let rank = offset + 1;
                // Reciprocal rank fusion, k=60. The score is local to this request.
                candidate.score += 1.0 / (60.0 + rank as f64);
                candidate.contributions.push(Contribution {
                    source,
                    rank,
                    raw_score,
                });
            }
        }
        let mut candidates: Vec<_> = merged.into_values().collect();
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.entity.cmp(&b.entity)));
        Ok(ResultSet {
            jobs: self.jobs,
            unavailable: self.unavailable,
            coverage,
            candidates,
        })
    }
}

/// Server-side request fields. Authorization represents the current principal,
/// grant generation and permitted scope; it must not be provided by the client.
pub struct Request<'a> {
    pub text: &'a str,
    pub mode: Mode,
    pub authorization: &'a str,
    pub window: &'a str,
    pub limit: u8,
}

impl Request<'_> {
    /// Bind even the exact sub-job to the entire request, so a hybrid retry
    /// after an index rollover cannot accept a reply from a different window.
    pub fn plan(
        &self,
        scope: &Scope,
        text: (&TextConfig, &Index<TextConfig>),
        vector: (&VectorConfig, &Index<VectorConfig>),
    ) -> Result<Plan, Error> {
        use sha2::{Digest, Sha256};
        if !(1..=100).contains(&self.limit)
            || !present(&[self.text, self.authorization, self.window])
        {
            return Err(Error::InvalidRequest);
        }
        let mut hash = Sha256::new();
        hash.update(b"triAI/search/1\0");
        let mode = match self.mode {
            Mode::Exact => 0,
            Mode::Text => 1,
            Mode::Vector => 2,
            Mode::Hybrid => 3,
        };
        hash.update([mode, self.limit]);
        for field in [self.text, self.authorization, self.window] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        // Every job also carries the complete immutable scope. Include the
        // requested generations so an unchanged channel cannot cross plans.
        for generation in [
            matches!(self.mode, Mode::Text | Mode::Hybrid).then_some(&text.0.generation),
            matches!(self.mode, Mode::Vector | Mode::Hybrid).then_some(&vector.0.generation),
        ]
        .into_iter()
        .flatten()
        {
            hash.update((generation.len() as u64).to_be_bytes());
            hash.update(generation.as_bytes());
        }
        Plan::pin(
            scope,
            &format!("{:x}", hash.finalize()),
            self.mode,
            text,
            vector,
        )
    }
}
