//! Workspace-local task control. Events are snapshots of state after each
//! transition, not instructions to replay work. Serialize transitions under
//! the coordinator lock and recheck authorization at each subscription poll.
use crate::protocol::{
    Error, Permission, Scope,
    local::{LocalInput, LocalOutput},
};
use crate::repository_sync::Failure;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Queued,
    Capturing,
    Analyzing,
    Merging,
    Committing,
    Indexing,
    Completed,
    Failed,
    Cancelled,
}

impl Phase {
    fn next(self) -> Option<Self> {
        match self {
            Self::Queued => Some(Self::Capturing),
            Self::Capturing => Some(Self::Analyzing),
            Self::Analyzing => Some(Self::Merging),
            Self::Merging => Some(Self::Committing),
            Self::Committing => Some(Self::Indexing),
            Self::Indexing => Some(Self::Completed),
            _ => None,
        }
    }
}

/// Only a managed terminal can request this bounded summary. No branch
/// names, paths or compiler diagnostics are copied into the event journal.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub failures: Vec<Failure>,
    pub release_count: u64,
    #[serde(deserialize_with = "required_release")]
    pub release: Option<String>,
    /// Unix seconds when this sync durably confirmed its published pins.
    /// Older events, no-op scans and index-only work have no such timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "confirmed_time")]
    pub publication_confirmed_at: Option<u64>,
}

fn confirmed_time<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    u64::deserialize(d).map(Some)
}

// A hidden or ambiguous identifier is an explicit null, never a missing field.
fn required_release<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)
}

impl Outcome {
    // Last second of year 9999 UTC. The driver uses zero for clock failure.
    const TIME_RANGE: std::ops::RangeInclusive<u64> = 1..=253_402_300_799;

    fn displayable(id: &str) -> bool {
        (1..=128).contains(&id.len()) && id.bytes().all(|c|
            c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    }

    pub fn valid(&self, phase: &str) -> bool {
        matches!((phase, self.failures.is_empty()), ("completed", true) | ("failed", false))
            && self.failures.len() <= 6
            && self.failures.iter().enumerate().all(|(i, e)| !self.failures[..i].contains(e))
            && self.release_count < (1u64 << 53)
            && self.publication_confirmed_at.is_none_or(|time|
                self.release_count > 0 && Self::TIME_RANGE.contains(&time))
            && self.release.as_deref().is_none_or(|id| self.release_count == 1 && Self::displayable(id))
    }

    #[cfg(feature="repository-sync")]
    pub(crate) fn published(ids: std::collections::BTreeSet<String>, now: u64) -> Self {
        let release_count = ids.len() as u64;
        let release = if release_count == 1 {
            ids.into_iter().next().filter(|id| Self::displayable(id))
        } else {
            None
        };
        let publication_confirmed_at = (release_count > 0 && Self::TIME_RANGE.contains(&now)).then_some(now);
        Self { release_count, release, publication_confirmed_at, failures: Vec::new() }
    }

    #[cfg(feature="repository-sync")]
    pub(crate) fn fail(&mut self, failure: Failure) {
        if !self.failures.contains(&failure) {
            self.failures.push(failure);
        }
    }
}

struct Job {
    revision: String,
    phase: Phase,
    sequence: u64,
    recent: VecDeque<(u64, Phase)>,
    outcome: Option<Outcome>,
}

impl Job {
    fn advance(&mut self, phase: Phase, capacity: usize) -> Result<(), Error> {
        if self.phase == Phase::Cancelled {
            return Err(Error::Cancelled);
        }
        if self.phase.next().is_none()
            || !(self.phase.next() == Some(phase)
                || matches!(phase, Phase::Failed | Phase::Cancelled))
        {
            return Err(Error::BadQuery);
        }
        self.record(phase,capacity)
    }

    fn record(&mut self,phase:Phase,capacity:usize)->Result<(),Error>{
        self.sequence = self.sequence.checked_add(1).ok_or(Error::Internal)?;
        self.phase = phase;
        if self.recent.len() == capacity {
            self.recent.pop_front();
        }
        self.recent.push_back((self.sequence, phase));
        Ok(())
    }

    fn events(&self, after: &str, terminal: bool) -> Result<LocalOutput, Error> {
        let n = after.parse::<u64>().map_err(|_| Error::BadCursor)?;
        if n.to_string() != after || n > self.sequence {
            return Err(Error::BadCursor);
        }
        let gap = self
            .recent
            .front()
            .is_some_and(|(first, _)| n < first.saturating_sub(1));
        let encode = |seq: u64, phase: Phase, reset: bool| {
            let mut event = serde_json::json!({"sequence":seq.to_string(),"phase":phase,"reset":reset,"revision":self.revision});
            if terminal && seq == self.sequence && let Some(outcome) = &self.outcome {
                event["outcome"] = serde_json::json!(outcome);
            }
            event.to_string()
        };
        let events = if gap {
            vec![encode(self.sequence, self.phase, true)]
        } else {
            self.recent
                .iter()
                .filter(|(seq, _)| *seq > n)
                .map(|(seq, phase)| encode(*seq, *phase, false))
                .collect()
        };
        Ok(LocalOutput::JobEvents {
            sequence: self.sequence.to_string(),
            events,
            gap,
        })
    }
}

pub struct Jobs {
    workspace: String,
    namespace: String,
    epoch: u64,
    next: u64,
    capacity: usize,
    records: BTreeMap<String, Job>,
}

impl Jobs {
    /// Use a fresh server epoch on every restart so old handles cannot cancel
    /// work created after reconnecting.
    pub fn new(workspace: String, epoch: u64, capacity: usize) -> Result<Self, Error> {
        if workspace.trim().is_empty() || !(1..=1024).contains(&capacity) {
            return Err(Error::BadQuery);
        }
        Ok(Self {
            namespace:workspace.clone(),
            workspace,
            epoch,
            next: 0,
            capacity,
            records: BTreeMap::new(),
        })
    }

    #[cfg(feature="repository-sync")]
    pub(crate) fn repository(workspace:String,repository:&str,epoch:u64)->Result<Self,Error>{
        use std::hash::{BuildHasher,RandomState};
        // A crash can leave a pending revision unchanged. Never recycle the
        // previous driver's task handles when reopening that revision.
        let mut jobs=Self::new(workspace,RandomState::new().hash_one(epoch),16)?;
        jobs.namespace=format!("{}\0{repository}",jobs.workspace);
        Ok(jobs)
    }

    pub(crate) fn authorize(
        &self,
        scope: &Scope<'_>,
        workspace: &str,
        permission: Permission,
    ) -> Result<(), Error> {
        if workspace != self.workspace
            || scope.workspace != self.workspace
            || !scope.permissions.contains(&permission)
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    pub fn create(&mut self, revision: String) -> Result<String, Error> {
        if revision.trim().is_empty() {
            return Err(Error::BadQuery);
        }
        self.next = self.next.checked_add(1).ok_or(Error::Busy)?;
        let id = format!(
            "j{:x}-{}-{}",
            Sha256::digest(self.namespace.as_bytes()),
            self.epoch,
            self.next
        );
        self.records.insert(
            id.clone(),
            Job {
                revision,
                phase: Phase::Queued,
                sequence: 1,
                recent: VecDeque::from([(1, Phase::Queued)]),
                outcome: None,
            },
        );
        Ok(id)
    }

    pub fn advance(&mut self, id: &str, phase: Phase) -> Result<(), Error> {
        self.records
            .get_mut(id)
            .ok_or(Error::BadQuery)?
            .advance(phase, self.capacity)
    }

    /// A no-op scan, index-only repair or host without a secondary index
    /// must not manufacture stages that never ran.
    #[cfg(feature="repository-sync")]
    pub(crate) fn checkpoint(&mut self,id:&str,next:Phase)->Result<(),Error>{
        let job=self.records.get_mut(id).ok_or(Error::BadQuery)?;
        match (job.phase,next){
            (Phase::Capturing,Phase::Completed|Phase::Indexing)|
            (Phase::Queued,Phase::Indexing)|
            (Phase::Committing,Phase::Completed)=>job.record(next,self.capacity),
            _=>job.advance(next,self.capacity)
        }
    }

    #[cfg(feature="repository-sync")]
    pub(crate) fn finish(&mut self,id:&str,outcome:Outcome)->Result<Phase,Error>{
        let phase=if outcome.failures.is_empty(){Phase::Completed}else{Phase::Failed};
        self.checkpoint(id,phase)?;
        self.records.get_mut(id).ok_or(Error::Internal)?.outcome=Some(outcome);
        Ok(phase)
    }

    #[cfg(all(feature="repository-sync",feature="native",target_os="linux",target_arch="x86_64"))]
    pub(crate) fn terminal_events(&self,scope:&Scope<'_>,workspace:&str,id:&str,after:&str)->Result<LocalOutput,Error>{
        self.authorize(scope,workspace,Permission::Read)?;
        self.authorize(scope,workspace,Permission::Manage)?;
        self.records.get(id).ok_or(Error::BadQuery)?.events(after,true)
    }

    #[cfg(feature="repository-sync")]
    pub(crate) fn discard_terminal(&mut self,id:&str){
        if self.records.get(id).is_some_and(|job|job.phase.next().is_none()){
            self.records.remove(id);
        }
    }

    pub fn state(&self, id: &str) -> Result<(&str, Phase), Error> {
        let job = self.records.get(id).ok_or(Error::BadQuery)?;
        Ok((&job.revision, job.phase))
    }

    pub fn handle(&mut self, scope: &Scope<'_>, input: LocalInput) -> Result<LocalOutput, Error> {
        match input {
            LocalInput::Jobs { workspace } => {
                self.authorize(scope, &workspace, Permission::Read)?;
                Ok(LocalOutput::Jobs {
                    job_ids: self.records.keys().cloned().collect(),
                })
            }
            LocalInput::JobEvents {
                workspace,
                job_id,
                after,
            } => {
                self.authorize(scope, &workspace, Permission::Read)?;
                self.records
                    .get(&job_id)
                    .ok_or(Error::BadQuery)?
                    .events(&after,false)
            }
            LocalInput::JobCancel { workspace, job_id } => {
                self.authorize(scope, &workspace, Permission::Manage)?;
                let (_, phase) = self.state(&job_id)?;
                // The commit boundary is irreversible. Never report a
                // successful cancellation for a release already switching.
                let cancelled = matches!(
                    phase,
                    Phase::Queued | Phase::Capturing | Phase::Analyzing | Phase::Merging
                );
                if cancelled {
                    self.advance(&job_id, Phase::Cancelled)?
                }
                Ok(LocalOutput::JobCancel { cancelled })
            }
            LocalInput::JobRetry { workspace, job_id } => {
                self.authorize(scope, &workspace, Permission::Manage)?;
                let (revision, phase) = self.state(&job_id)?;
                if !matches!(phase, Phase::Failed | Phase::Cancelled) {
                    return Err(Error::BadQuery);
                }
                let revision = revision.to_owned();
                Ok(LocalOutput::JobRetry {
                    job_id: self.create(revision)?,
                })
            }
            _ => Err(Error::BadQuery),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[test]
    fn resume_with_gap_cancel_and_retry() {
        let mut jobs = Jobs::new("ws".into(), 7, 2).unwrap();
        let scope = Scope {
            workspace: "ws",
            permissions: &BTreeSet::from([Permission::Read, Permission::Manage]),
        };
        let id = jobs.create("revision".into()).unwrap();
        let events = |n: &str| LocalInput::JobEvents {
            workspace: "ws".into(),
            job_id: id.clone(),
            after: n.into(),
        };
        jobs.advance(&id, Phase::Capturing).unwrap();
        jobs.advance(&id, Phase::Analyzing).unwrap();
        assert!(jobs.advance(&id, Phase::Analyzing).is_err());
        let LocalOutput::JobEvents {
            sequence,
            events: items,
            gap,
        } = jobs.handle(&scope, events("0")).unwrap()
        else {
            panic!()
        };
        assert!(gap && items.len() == 1);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&items[0]).unwrap(),
            serde_json::json!({"sequence":"3","phase":"analyzing","reset":true,"revision":"revision"}));
        assert_eq!(sequence, "3");
        let LocalOutput::JobEvents {
            events: items, gap, ..
        } = jobs.handle(&scope, events(&sequence)).unwrap()
        else {
            panic!()
        };
        assert!(!gap && items.is_empty());
        let cancel = || LocalInput::JobCancel {
            workspace: "ws".into(),
            job_id: id.clone(),
        };
        let foreign = Scope {
            workspace: "elsewhere",
            permissions: scope.permissions,
        };
        assert!(matches!(
            jobs.handle(&foreign, cancel()),
            Err(Error::Forbidden)
        ));
        assert!(matches!(
            jobs.handle(&scope, cancel()),
            Ok(LocalOutput::JobCancel { cancelled: true })
        ));
        assert_eq!(jobs.advance(&id, Phase::Merging), Err(Error::Cancelled));
        let LocalOutput::JobEvents{events:resumed,sequence,gap}=jobs.handle(&scope,events(&sequence)).unwrap() else{panic!()};
        assert!(!gap && resumed.len()==1 && sequence=="4");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&resumed[0]).unwrap(),
            serde_json::json!({"sequence":"4","phase":"cancelled","reset":false,"revision":"revision"}));
        let LocalOutput::JobRetry { job_id } = jobs
            .handle(
                &scope,
                LocalInput::JobRetry {
                    workspace: "ws".into(),
                    job_id: id.clone(),
                },
            )
            .unwrap()
        else {
            panic!()
        };
        assert_ne!(id, job_id);
        assert_eq!(jobs.state(&job_id), Ok(("revision", Phase::Queued)));
        let LocalOutput::JobEvents {
            events: items, gap, ..
        } = jobs.handle(&scope, events("3")).unwrap()
        else {
            panic!()
        };
        assert!(!gap && items.len() == 1 && items[0].contains("cancelled"));
    }
}
