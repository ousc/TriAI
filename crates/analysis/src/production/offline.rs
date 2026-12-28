//! Content-addressed task and response history. Pin the returned version in
//! the publication and persist its objects together. Replay takes only those
//! objects, never a model client, verifier, live repository or mutable queue.
//! Archived feedback describes a past check. It cannot confer authority.

use super::{
    observation::Id,
    proposal::{self, Proposal, Slice},
    queue::TaskKey,
    recheck::{Feedback, Outcome},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const FORMAT: &str = "triai-offline/1";
pub type Objects = BTreeMap<Id, Vec<u8>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidTask,
    InvalidRequest,
    InvalidSlice,
    InvalidAttempt,
    MissingObject(Id),
    CorruptObject(Id),
    InvalidManifest,
}

fn hash(bytes: &[u8]) -> Id {
    Sha256::digest(bytes).into()
}

/// Exact frozen bytes. Model configuration must exclude credentials.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub input: &'a [u8],
    pub template: &'a [u8],
    pub model: &'a [u8],
}

impl Request<'_> {
    /// Set TaskKey.input before scheduling. Fixed-width hashes avoid ambiguous
    /// field boundaries and keep response changes out of the deduplication key.
    pub fn digest(self) -> Id {
        Sha256::new()
            .chain_update(b"triai-offline-request/1")
            .chain_update(hash(self.input))
            .chain_update(hash(self.template))
            .chain_update(hash(self.model))
            .finalize()
            .into()
    }

    fn check(self, task: &TaskKey) -> Result<(), Error> {
        task.validate().map_err(|_| Error::InvalidTask)?;
        if self.input.is_empty() || self.template.is_empty() || self.model.is_empty()
            || self.digest() != task.input
        {
            return Err(Error::InvalidRequest);
        }
        Ok(())
    }
}

/// One entry per actual response, in recorded order, including repeats.
/// None explicitly records a lost response or a failed transport.
pub struct Attempt<'a> {
    pub response: Option<&'a [u8]>,
    pub outcomes: &'a [Outcome],
}

pub struct Frozen {
    pub version: Id,
    pub objects: Objects,
}

impl std::fmt::Debug for Frozen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frozen")
            .field("version", &self.version)
            .field("objects", &self.objects.len())
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    task: TaskKey,
    input: Id,
    template: Id,
    model: Id,
    attempts: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    response: Option<Id>,
    parsed: bool,
    feedback: Vec<Feedback>,
}

fn store(objects: &mut Objects, bytes: &[u8]) -> Id {
    let id = hash(bytes);
    objects.entry(id).or_insert_with(|| bytes.to_vec());
    id
}

fn check_slices(task: &TaskKey, visible: &[Slice<'_>]) -> Result<(), Error> {
    if visible.is_empty() || task.slices.len() != visible.len() {
        return Err(Error::InvalidSlice);
    }
    for (key, slice) in task.slices.iter().zip(visible) {
        let len = u64::try_from(slice.bytes.len()).map_err(|_| Error::InvalidSlice)?;
        if key.start != slice.start || key.start.checked_add(len) != Some(key.end)
            || len == 0 || hash(slice.bytes) != key.digest
        {
            return Err(Error::InvalidSlice);
        }
    }
    Ok(())
}

/// Archive only authorized slices, not their unrequested parent objects.
/// Malformed replies are preserved for audit but cannot carry a verification.
pub fn freeze(
    task: &TaskKey,
    request: Request<'_>,
    visible: &[Slice<'_>],
    attempts: &[Attempt<'_>],
) -> Result<Frozen, Error> {
    freeze_with_reports(task, request, visible, attempts, &Objects::new())
}

/// Include only reports actually referenced by an outcome, never the host's
/// entire material store. A report identifier alone cannot replay a failure.
pub fn freeze_with_reports(
    task: &TaskKey,
    request: Request<'_>,
    visible: &[Slice<'_>],
    attempts: &[Attempt<'_>],
    reports: &Objects,
) -> Result<Frozen, Error> {
    request.check(task)?;
    check_slices(task, visible)?;
    if attempts.is_empty() {
        return Err(Error::InvalidAttempt);
    }
    let mut objects = Objects::new();
    for slice in visible {
        store(&mut objects, slice.bytes);
    }
    let mut manifest = Manifest {
        format: FORMAT.into(),
        task: task.clone(),
        input: store(&mut objects, request.input),
        template: store(&mut objects, request.template),
        model: store(&mut objects, request.model),
        attempts: Vec::with_capacity(attempts.len()),
    };
    for attempt in attempts {
        let parsed = attempt.response.is_some_and(|bytes| {
            proposal::parse(task.plugin.scene.as_str(), visible, bytes).is_ok()
        });
        if !parsed && !attempt.outcomes.is_empty() {
            return Err(Error::InvalidAttempt);
        }
        let feedback: Vec<_> = attempt.outcomes.iter().map(Outcome::feedback).collect();
        for id in feedback.iter().filter_map(|item| item.report) {
            store(&mut objects, read(reports, id)?);
        }
        manifest.attempts.push(Record {
            response: attempt.response.map(|bytes| store(&mut objects, bytes)),
            parsed,
            feedback,
        });
    }
    let bytes = serde_json::to_vec(&manifest).map_err(|_| Error::InvalidManifest)?;
    let version = store(&mut objects, &bytes);
    Ok(Frozen { version, objects })
}

#[derive(Debug)]
pub enum Response<'a> {
    /// Some(id) is a referenced but absent object. None was absent at capture.
    Gap(Option<Id>),
    Malformed(&'a [u8]),
    Parsed(&'a [u8]),
}

pub struct History<'a> {
    pub response: Response<'a>,
    pub feedback: Vec<Feedback>,
}

pub struct Replay<'a> {
    task: TaskKey,
    request: Request<'a>,
    visible: Vec<Slice<'a>>,
    attempts: Vec<History<'a>>,
    reports: BTreeMap<Id, &'a [u8]>,
}

impl std::fmt::Debug for Replay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replay")
            .field("attempts", &self.attempts.len())
            .field("reports", &self.reports.len())
            .finish_non_exhaustive()
    }
}

impl<'a> Replay<'a> {
    pub fn task(&self) -> &TaskKey {
        &self.task
    }

    pub fn request(&self) -> Request<'a> {
        self.request
    }

    pub fn attempts(&self) -> &[History<'a>] {
        &self.attempts
    }

    pub fn report(&self, id: Id) -> Option<&'a [u8]> {
        self.reports.get(&id).copied()
    }

    /// Parsed proposals always borrow this archive's original slice table.
    /// Neither a gap nor a previously malformed reply can become a proposal.
    pub fn proposal(&self, index: usize) -> Result<Option<Proposal<'_>>, Error> {
        let item = self.attempts.get(index).ok_or(Error::InvalidAttempt)?;
        let Response::Parsed(bytes) = &item.response else {
            return Ok(None);
        };
        proposal::parse(self.task.plugin.scene.as_str(), &self.visible, bytes)
            .map(Some)
            .map_err(|_| Error::InvalidManifest)
    }
}

fn read(objects: &Objects, id: Id) -> Result<&[u8], Error> {
    let bytes = objects.get(&id).ok_or(Error::MissingObject(id))?;
    if hash(bytes) != id {
        return Err(Error::CorruptObject(id));
    }
    Ok(bytes)
}

/// The caller supplies a trusted version from the publication. A missing
/// response preserves its position and historical feedback, never a substitute.
pub fn replay(version: Id, objects: &Objects) -> Result<Replay<'_>, Error> {
    let manifest: Manifest = serde_json::from_slice(read(objects, version)?)
        .map_err(|_| Error::InvalidManifest)?;
    if manifest.format != FORMAT || manifest.attempts.is_empty() {
        return Err(Error::InvalidManifest);
    }
    let request = Request {
        input: read(objects, manifest.input)?,
        template: read(objects, manifest.template)?,
        model: read(objects, manifest.model)?,
    };
    let task = manifest.task;
    request.check(&task)?;
    let mut visible = Vec::with_capacity(task.slices.len());
    for key in &task.slices {
        visible.push(Slice { start: key.start, bytes: read(objects, key.digest)? });
    }
    check_slices(&task, &visible)?;
    let mut attempts = Vec::with_capacity(manifest.attempts.len());
    let mut reports = BTreeMap::new();
    for record in manifest.attempts {
        if (!record.parsed && !record.feedback.is_empty())
            || (record.response.is_none() && record.parsed)
        {
            return Err(Error::InvalidManifest);
        }
        let response = match record.response {
            None => Response::Gap(None),
            Some(id) => match read(objects, id) {
                Err(Error::MissingObject(_)) => Response::Gap(Some(id)),
                Err(error) => return Err(error),
                Ok(bytes) if record.parsed => {
                    proposal::parse(task.plugin.scene.as_str(), &visible, bytes)
                        .map_err(|_| Error::InvalidManifest)?;
                    Response::Parsed(bytes)
                }
                Ok(bytes) => Response::Malformed(bytes),
            },
        };
        for id in record.feedback.iter().filter_map(|item| item.report) {
            reports.insert(id, read(objects, id)?);
        }
        attempts.push(History { response, feedback: record.feedback });
    }
    Ok(Replay { task, request, visible, attempts, reports })
}
