//! Join an authenticated review/1 object to a durable queue vote. A queue
//! receipt by itself supplies neither the proposer nor the snapshot.
use super::{Error, Scope, Session, digest};
use serde::Deserialize;
use triai_analysis::documents::{ReviewInput, approvals::{self, Authority}};
use triai_core::package::{Nat, ObjectId, Package};

// Only the fields needed to join the queue. The production projector
// independently decodes the full, closed decision schema from the same bytes.
#[derive(Deserialize)]
struct Binding {
    reviewer: String,
    snapshot: Nat,
    task: Nat,
    fragment: Nat,
    claim: Nat,
    item: Nat,
    action: String,
}

impl Session<'_> {
    /// Prepare one unpublished child package and its ledger entry. The host
    /// supplies the exact decision bytes and independent, workspace-scoped
    /// grants. It must still replay the ledger and authorize publication.
    /// This consumes only a staging buffer, never a published package or job.
    pub fn project_rebuild(
        &self,
        scope: &Scope<'_>,
        mut staged: Package,
        job_id: &str,
        decision: &[u8],
        authority: &dyn Authority,
        authorize: &dyn Fn() -> Result<(), Error>,
    ) -> Result<(Package, ReviewInput), Error> {
        let reviewer = self.reviewer(scope)?;
        authorize()?;
        if staged.schema != "triai/1" || decision.is_empty() {
            return Err(Error::BadSource);
        }
        if staged.parent.as_ref() != Some(&self.release)
            || staged.release == self.release || staged.release.trim().is_empty()
        {
            return Err(Error::StaleParent);
        }
        let head = self.storage.current()?;
        let mut jobs = self.rebuilds(scope)?.into_iter().filter(|(_, job)| job.job_id == job_id);
        let (submission, job) = jobs.next().ok_or(Error::BadSource)?;
        if jobs.next().is_some() {
            return Err(Error::ReplayMismatch);
        }
        let vote = job.decision;
        if vote.reviewer != reviewer {
            return Err(Error::Forbidden);
        }
        // The editor may stage the full original. The native window instead
        // archives an exact, scoped ticket. Never reinterpret an opaque vote.
        let ticket = self.ticket(reviewer, &vote.proposal, vote.accept)?;
        if job.original != ticket && job.original.as_slice() != decision {
            return Err(Error::ReplayMismatch);
        }
        let binding: Binding = serde_json::from_slice(decision).map_err(|_| Error::BadSource)?;
        let p = submission.proposal;
        let action = if vote.accept { "publish" } else { "reject" };
        if binding.reviewer != reviewer
            || binding.action != action
            || binding.task.to_string() != p.task
            || binding.fragment.to_string() != p.fragment
            || binding.claim.to_string() != p.claim
            || binding.item.to_string() != p.item
        {
            return Err(Error::ReplayMismatch);
        }
        let input = ObjectId::Name(p.input_object);
        let response = ObjectId::Name(p.response_object);
        let object = ObjectId::Name(digest(decision));
        // The outbox checked both content digests. Require the staged bytes
        // themselves to match, and never replace an existing decision.
        for (id, expected) in [(&input, &submission.input), (&response, &submission.response)] {
            if !staged.objects.iter().any(|(key, bytes)| key == id && bytes == expected) {
                return Err(Error::BadSource);
            }
        }
        if staged.objects.iter().any(|(key, _)| *key == object)
            || staged.approvals.iter().any(|a| a.3 == object)
        {
            return Err(Error::ReplayMismatch);
        }
        let review = ReviewInput {
            snapshot: binding.snapshot,
            fragment: binding.fragment,
            item: binding.item,
            claim: binding.claim,
            approval: (binding.task, input, response, object.clone()),
        };
        staged.objects.push((object, decision.to_vec()));
        staged.objects.sort();
        staged.approvals.push(review.approval.clone());
        staged.approvals.sort();
        let sources = approvals::project(&staged, None, std::slice::from_ref(&review), authority)
            .map_err(|_| Error::BadSource)?;
        for source in sources {
            staged.rows.push(source.0.clone());
            staged.sources.push(source);
        }
        staged.rows.sort();
        staged.sources.sort();
        authorize()?;
        if self.storage.current()? != head {
            return Err(Error::StaleParent);
        }
        Ok((staged, review))
    }
}
