//! Server-owned review queue for a single immutable input revision. The
//! application resolves authenticated staged handles and commits the approval
//! archive and rebuild job atomically. No caller-provided reviewer identity.
use crate::protocol::{
    Error, Permission, Scope,
    local::{LocalInput, LocalOutput},
};
use std::collections::BTreeMap;

pub mod persistent;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub revision: String,
    pub task: String,
    pub fragment: String,
    pub claim: String,
    pub item: String,
    pub input_object: String,
    pub response_object: String,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub proposal: String,
    pub reviewer: String,
    pub object: String,
    pub accept: bool,
}

/// Supplied by the authenticated host, never derived from JSON fields.
pub enum Actor<'a> {
    Agent,
    Human(&'a str),
}
pub trait Archive {
    fn proposal(&self, workspace: &str, release: &str, handle: &str) -> Result<Proposal, Error>;
    fn decision(&self, workspace: &str, release: &str, handle: &str) -> Result<Decision, Error>;
    /// Compare the current input revision before persisting. Retries of the
    /// same decision must return the original durable job ID after restart.
    fn commit(
        &mut self,
        workspace: &str,
        release: &str,
        input: &Proposal,
        decision: &Decision,
    ) -> Result<String, Error>;
}
pub struct Queue {
    workspace: String,
    release: String,
    revision: String,
    candidates: BTreeMap<String, Proposal>,
    reviewed: BTreeMap<String, (Decision, String)>,
}

impl Queue {
    pub fn new(workspace: String, release: String, revision: String) -> Self {
        Self {
            workspace,
            release,
            revision,
            candidates: BTreeMap::new(),
            reviewed: BTreeMap::new(),
        }
    }
    fn check(
        &self,
        scope: &Scope<'_>,
        workspace: &str,
        release: &str,
        permission: Permission,
    ) -> Result<(), Error> {
        if scope.workspace != self.workspace
            || workspace != self.workspace
            || !scope.permissions.contains(&permission)
        {
            return Err(Error::Forbidden);
        }
        if release != self.release {
            return Err(Error::NoRelease);
        }
        Ok(())
    }
    pub fn handle(
        &mut self,
        scope: &Scope<'_>,
        actor: Actor<'_>,
        request: LocalInput,
        archive: &mut impl Archive,
    ) -> Result<LocalOutput, Error> {
        match request {
            LocalInput::Propose {
                workspace,
                release,
                proposal,
            } => {
                self.check(scope, &workspace, &release, Permission::Propose)?;
                let item = archive.proposal(&workspace, &release, &proposal)?;
                if item.revision != self.revision {
                    return Err(Error::StaleParent);
                }
                if [
                    &item.task,
                    &item.fragment,
                    &item.claim,
                    &item.item,
                    &item.input_object,
                    &item.response_object,
                ]
                .iter()
                .any(|v| v.trim().is_empty())
                    || self.candidates.iter().any(|(handle, prior)| {
                        if *handle == proposal {
                            prior != &item
                        } else {
                            prior.item == item.item
                        }
                    })
                {
                    return Err(Error::BadSource);
                }
                self.candidates.insert(proposal.clone(), item);
                Ok(LocalOutput::Propose {
                    proposal_id: proposal,
                })
            }
            LocalInput::ReviewQueue {
                workspace,
                release,
                cursor,
            } => {
                self.check(scope, &workspace, &release, Permission::Manage)?;
                if !matches!(actor, Actor::Human(name) if !name.trim().is_empty()) {
                    return Err(Error::Forbidden);
                }
                if cursor
                    .as_ref()
                    .is_some_and(|k| !self.candidates.contains_key(k))
                {
                    return Err(Error::BadCursor);
                }
                let mut candidates: Vec<_> = self
                    .candidates
                    .keys()
                    .filter(|k| {
                        cursor.as_ref().is_none_or(|after| *k > after)
                            && !self.reviewed.contains_key(*k)
                    })
                    .take(101)
                    .cloned()
                    .collect();
                let next_cursor = if candidates.len() > 100 {
                    candidates.pop();
                    candidates.last().cloned()
                } else {
                    None
                };
                Ok(LocalOutput::ReviewQueue {
                    release,
                    candidates,
                    next_cursor,
                })
            }
            LocalInput::ReviewDecide {
                workspace,
                release,
                revision,
                decision,
            } => {
                self.check(scope, &workspace, &release, Permission::Manage)?;
                let Actor::Human(reviewer) = actor else {
                    return Err(Error::Forbidden);
                };
                if revision != self.revision {
                    return Err(Error::StaleParent);
                }
                let record = archive.decision(&workspace, &release, &decision)?;
                if reviewer.trim().is_empty() || record.reviewer != reviewer {
                    return Err(Error::Forbidden);
                }
                let input = self
                    .candidates
                    .get(&record.proposal)
                    .ok_or(Error::BadSource)?;
                if record.object.trim().is_empty()
                    || record.object == input.response_object
                    || record.object == input.input_object
                {
                    return Err(Error::BadSource);
                }
                if let Some((previous, job)) = self.reviewed.get(&record.proposal) {
                    if previous != &record {
                        return Err(Error::StaleParent);
                    }
                    return Ok(LocalOutput::ReviewDecide {
                        job_id: job.clone(),
                    });
                }
                let job_id = archive.commit(&workspace, &release, input, &record)?;
                self.reviewed
                    .insert(record.proposal.clone(), (record, job_id.clone()));
                Ok(LocalOutput::ReviewDecide { job_id })
            }
            _ => Err(Error::BadQuery),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[derive(Default)]
    struct Store(Vec<(Proposal, Decision)>);
    impl Archive for Store {
        fn proposal(&self, _: &str, _: &str, _: &str) -> Result<Proposal, Error> {
            Ok(Proposal {
                revision: "v1".into(),
                task: "t".into(),
                fragment: "frag".into(),
                claim: "claim".into(),
                item: "candidate".into(),
                input_object: "input".into(),
                response_object: "response".into(),
            })
        }
        fn decision(&self, _: &str, _: &str, handle: &str) -> Result<Decision, Error> {
            Ok(Decision {
                proposal: "p".into(),
                reviewer: "human".into(),
                object: handle.into(),
                accept: false,
            })
        }
        fn commit(
            &mut self,
            _: &str,
            _: &str,
            p: &Proposal,
            d: &Decision,
        ) -> Result<String, Error> {
            self.0.push((p.clone(), d.clone()));
            Ok("job-1".into())
        }
    }
    #[test]
    fn stale_or_self_approved_decisions_never_reach_the_writer() {
        let permissions = BTreeSet::from([Permission::Manage, Permission::Propose]);
        let scope = Scope {
            workspace: "w",
            permissions: &permissions,
        };
        let mut q = Queue::new("w".into(), "r".into(), "v1".into());
        let mut archive = Store::default();
        q.handle(
            &scope,
            Actor::Agent,
            LocalInput::Propose {
                workspace: "w".into(),
                release: "r".into(),
                proposal: "p".into(),
            },
            &mut archive,
        )
        .unwrap();
        let request = |revision: &str, decision: &str| LocalInput::ReviewDecide {
            workspace: "w".into(),
            release: "r".into(),
            revision: revision.into(),
            decision: decision.into(),
        };
        let human = || Actor::Human("human");
        assert!(matches!(
            q.handle(&scope, Actor::Agent, request("v1", "deny"), &mut archive),
            Err(Error::Forbidden)
        ));
        assert!(matches!(
            q.handle(&scope, human(), request("old", "deny"), &mut archive),
            Err(Error::StaleParent)
        ));
        assert!(matches!(
            q.handle(&scope, human(), request("v1", "response"), &mut archive),
            Err(Error::BadSource)
        ));
        assert!(archive.0.is_empty());
        for _ in 0..2 {
            assert!(
                matches!(q.handle(&scope,human(),request("v1","deny"),&mut archive),
                Ok(LocalOutput::ReviewDecide{job_id}) if job_id=="job-1")
            );
        }
        assert_eq!(archive.0.len(), 1);
        let (input, decision) = &archive.0[0];
        assert_eq!(
            (
                input.fragment.as_str(),
                decision.object.as_str(),
                decision.accept
            ),
            ("frag", "deny", false)
        );
        let queue = LocalInput::ReviewQueue {
            workspace: "w".into(),
            release: "r".into(),
            cursor: None,
        };
        assert!(
            matches!(q.handle(&scope,human(),queue,&mut archive),Ok(LocalOutput::ReviewQueue{candidates,..}) if candidates.is_empty())
        );
    }
}
