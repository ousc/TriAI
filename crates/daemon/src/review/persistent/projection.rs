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
    previous: Option<Nat>,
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
        let review = self.stage_vote(&mut staged, submission, vote, &job.original, decision, None)?;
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

    fn stage_vote(&self, staged: &mut Package, submission: super::Submission,
        vote: super::Decision, original: &[u8], decision: &[u8],
        mapped: Option<ReviewInput>) -> Result<ReviewInput, Error> {
        let reviewer = vote.reviewer.as_str();
        // The editor may stage the full original. The native window instead
        // archives an exact, scoped ticket. Never reinterpret an opaque vote.
        let ticket = self.ticket(reviewer, &vote.proposal, vote.accept)?;
        if original != ticket.as_slice() && original != decision {
            return Err(Error::ReplayMismatch);
        }
        let binding: Binding = serde_json::from_slice(decision).map_err(|_| Error::BadSource)?;
        let p = submission.proposal;
        let action = if vote.accept { "publish" } else { "reject" };
        if binding.reviewer != reviewer || binding.action != action {
            return Err(Error::ReplayMismatch);
        }
        if let Some(expected) = mapped {
            if binding.snapshot != expected.snapshot || binding.fragment != expected.fragment
                || binding.claim != expected.claim || binding.item != expected.item
                || binding.task != expected.approval.0
                || expected.approval.1 != ObjectId::Name(p.input_object.clone())
                || expected.approval.2 != ObjectId::Name(p.response_object.clone())
                || expected.approval.3 != ObjectId::Name(digest(decision))
            { return Err(Error::ReplayMismatch); }
        } else if binding.task.to_string() != p.task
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
        Ok(review)
    }

    /// Seal all votes for the parent in one unpublished child. Existing
    /// decisions and withdrawals come from the independent host archive.
    /// The publisher must compare the returned queue head under its lock.
    pub fn prepare_sync<V: triai_core::package::EvidenceVerifier>(
        &self, scope: &Scope<'_>, mut staged: Package,
        mut ledger: triai_analysis::documents::verifier::Ledger,
        ancestry: &[(&[u8], &triai_analysis::documents::verifier::Ledger)],
        mut decisions: std::collections::BTreeMap<String, (Vec<u8>,
            triai_analysis::documents::ledger::Binding)>,
        sources: V, authority: &dyn Authority,
        authorize: &dyn Fn() -> Result<(), Error>,
    ) -> Result<(String, Package, triai_core::workspace::snapshot::Publication,
        triai_analysis::documents::verifier::Ledger,
        triai_analysis::documents::verifier::Reviewed<V>), Error> {
        self.reviewer(scope)?;
        authorize()?;
        if staged.parent.as_ref() != Some(&self.release) || staged.release == self.release {
            return Err(Error::StaleParent);
        }
        let head = self.storage.current()?;
        let dictionary = triai_analysis::documents::ledger::Dictionary::new(&staged)
            .map_err(|_| Error::BadSource)?;
        for (submission, job) in self.rebuilds(scope)? {
            let (raw, keys) = decisions.remove(&job.job_id).ok_or(Error::BadSource)?;
            let p = &submission.proposal;
            let mapped = dictionary.bind(&keys).map_err(|_| Error::BadSource)?;
            let matches = |s:&String, key:&String, id:&Nat|
                if s.bytes().all(|b| b.is_ascii_digit()) { *s==id.to_string() } else { s==key };
            if !matches(&p.task,&keys.task.1,&mapped.approval.0)
                || !matches(&p.fragment,&keys.fragment.1,&mapped.fragment)
                || !matches(&p.claim,&keys.claim.1,&mapped.claim)
                || !matches(&p.item,&keys.item.1,&mapped.item)
            { return Err(Error::ReplayMismatch); }
            ledger.reviews.push(self.stage_vote(&mut staged, submission, job.decision,
                &job.original, &raw, Some(mapped))?);
        }
        let image=self.read()?;
        image.restore()?;
        for (id,withdrawal) in &image.withdrawals {
            let (raw,keys)=decisions.remove(&withdrawal.job_id).ok_or(Error::BadSource)?;
            let binding:Binding=serde_json::from_slice(&raw).map_err(|_|Error::BadSource)?;
            let submission=image.proposals.get(id).ok_or(Error::BadSource)?;
            let p=&submission.proposal;
            let mapped=dictionary.bind(&keys).map_err(|_|Error::BadSource)?;
            let object=ObjectId::Name(digest(&raw));
            if binding.action!="withdraw" || binding.reviewer!=withdrawal.reviewer
                || binding.previous.as_ref().map(ToString::to_string).as_ref()!=Some(&withdrawal.previous)
                || binding.snapshot!=mapped.snapshot || mapped.item.to_string()!=p.item
                || mapped.fragment.to_string()!=p.fragment || mapped.claim.to_string()!=p.claim
                || mapped.approval.0.to_string()!=p.task || mapped.approval.3!=object
                || mapped.approval.1!=ObjectId::Name(p.input_object.clone())
                || mapped.approval.2!=ObjectId::Name(p.response_object.clone())
                || staged.objects.iter().any(|(k,_)|*k==object)
            {return Err(Error::ReplayMismatch)}
            staged.objects.push((object,raw));
            ledger.reviews.push(mapped);
        }
        staged.objects.sort();
        if !decisions.is_empty() { return Err(Error::ReplayMismatch); }
        let (package, publication, verified) = ledger.prepare(staged, ancestry, sources, authority)
            .map_err(|_| Error::BadSource)?;
        authorize()?;
        if self.storage.current()? != head {
            return Err(Error::StaleParent);
        }
        Ok((head, package, publication, ledger, verified))
    }
}
