//! Recheck the detached result while its caller still holds the live Registry.
//! No branch, checkout or persisted launcher settings are consulted here.
use super::{COVERAGE, Initial, PRODUCER};
use crate::{publish::Policy, runtime::release::{self, Batch, Grant, Verified}};
use crate::{
    grammar::Tool,
    workspace::{sync::Failure, sync_language::{EmptyFiles, Symbol, SyntaxVerifier}},
};
use std::{
    collections::BTreeSet,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use triai_core::{
    package::{History, ObjectId, identity_key},
    workspace::{Selection, Snapshot},
};

impl Initial {
    /// Recheck an archived Agent build under a host-supplied provider pin.
    /// No model invocation, mutable checkout or network access during replay.
    pub fn verify_clause_agent(
        &self, tool: Arc<Tool>, model: [u8;32], cancelled: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        check(self, tool, super::Profile::Clauses(model), cancelled)
    }

    /// Host-selected structural input policy. None keeps Markdown disabled.
    pub fn verify_structure(
        &self, tool: Arc<Tool>, model: Option<[u8;32]>, cancelled: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        check(self, tool, super::Profile::Structure(model), cancelled)
    }

    /// Keep the signed candidate archive separate from the original capture.
    /// The latter remains the reference for the syntax and Markdown grants.
    pub fn with_reviews<V: triai_core::package::EvidenceVerifier>(
        &self, tool: Arc<Tool>, documents: &[super::File], pin: &str,
        staged: triai_core::package::Package,
        ledger: &crate::documents::verifier::Ledger,
        sources: V, authority: &dyn crate::documents::approvals::Authority,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(Self, crate::documents::verifier::Reviewed<V>), Failure> {
        super::check(cancelled)?;
        if staged.parent.is_some() || staged.release != self.package.release {
            return Err(Failure::Invalid);
        }
        let mut syntax = Self {
            package: self.package.clone(), publication: self.publication.clone(),
            files: self.files.clone(),
        };
        syntax.package.objects.retain(|(id, _)| matches!(id, ObjectId::Number(_)));
        check(&syntax, tool, super::Profile::Syntax, cancelled)?;
        let (package, publication, verified) = ledger.prepare(staged, &[], sources, authority)
            .map_err(|_| Failure::Build)?;
        if ledger.bind_publication(&package, &self.publication).map_err(|_| Failure::Build)?
            != publication
        { return Err(Failure::Invalid); }
        verified.restore_documents(&package, ledger, &self.package, pin, documents, cancelled)
            .map_err(|_| Failure::Build)?;
        super::check(cancelled)?;
        Ok((Self { package, publication, files: self.files.clone() }, verified))
    }

    /// Runtime attachments are opt-in and consume an already selected syntax
    /// release. The normal initial verifier still requires an empty run list.
    pub fn with_runtime(&self, tool: Arc<Tool>, policy: &Policy, batch: &Batch,
        cancelled: &dyn Fn()->bool) -> Result<Self, Failure> {
        check(self, tool, super::Profile::Syntax, cancelled)?;
        let package = batch.attach(&History::default(), policy, &self.package)
            .map_err(|_| Failure::Build)?;
        super::check(cancelled)?;
        let mut publication = self.publication.clone();
        publication.runs = batch.runs().clone();
        Ok(Self { package, publication, files: self.files.clone() })
    }

    /// Offline replay restores the original syntax-only inventory before
    /// invoking the strict file allowlist and pinned grammar verifier.
    pub fn verify_runtime(&self, tool: Arc<Tool>, policy: &Policy, grant: &Grant,
        cancelled: &dyn Fn()->bool) -> Result<Verified, Failure> {
        super::check(cancelled)?;
        let mut failure = Failure::Build;
        let result = release::replay_with(&History::default(), policy, grant, &self.package,
            |package,runs| {
                if runs != self.publication.runs { return Err(triai_core::package::Error::BadSource); }
                let mut publication = self.publication.clone();
                publication.runs.clear();
                let base = Self { package, publication, files: self.files.clone() };
                check(&base, tool, super::Profile::Syntax, cancelled).map_err(|why| {
                    failure = why;
                    triai_core::package::Error::BadSource
                })
            });
        super::check(cancelled)?;
        result.map_err(|_| failure)
    }
}

fn bound(initial: &Initial, tool: &Tool, profile: super::Profile) -> Option<()> {
    let p = &initial.package;
    let publication = &initial.publication;
    if p.schema != "triai/1" || p.parent.is_some() || !p.approvals.is_empty()
        || p.release != publication.release || publication.target.generation != 1
        || !publication.runs.is_empty() || publication.review_manifest != "empty/1"
        || initial.files.is_empty()
    {
        return None;
    }
    let mut anchors = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let (_, manifest, _, _, producer) = anchors.next()?;
    if anchors.next().is_some() || *producer != identity_key(&["inventory", "1"]) {
        return None;
    }
    let raw = &p.objects.iter().find(|(id, _)| id == manifest)?.1;
    let snapshot = Snapshot::restore(raw, publication).ok()?;
    let inputs = snapshot.inputs();
    let mut repositories = BTreeSet::from([&inputs.root.repository]);
    use super::Profile;
    let structural=matches!(profile,Profile::Structure(_));
    if structural {
        if inputs.coverage != super::capture::structural_coverage(&initial.files) {return None}
    } else if inputs.coverage != COVERAGE || initial.files.iter().any(|f|super::capture::structural_path(&f.path)){
        return None;
    }
    if !matches!(profile,Profile::Clauses(_)|Profile::Structure(Some(_)))
        && initial.files.iter().any(|f|f.path.ends_with(b".md")) {return None}
    if inputs.configuration != profile.configuration(tool)
        || inputs.producer != PRODUCER || !matches!(&inputs.root.selection, Selection::Commit(_))
        || (profile == super::Profile::ApiSlot && inputs.dependencies.len() != 1)
        || (0..inputs.dependencies.len()).any(|i| !inputs.dependencies.contains_key(&super::slot(i)))
        || inputs.dependencies.values().any(|mount| {
            !repositories.insert(&mount.repository)
                || !matches!(&mount.selection, Selection::Commit(_))
        })
    {
        return None;
    }

    // The syntax verifier accepts a subset of an allowlist. A first build
    // must account for every selected file, even files with no occurrences.
    let files: BTreeSet<_> = initial.files.iter().collect();
    let mut paths = BTreeSet::new();
    let mut expected = BTreeSet::from([manifest.clone()]);
    for (_, args) in p.rows.iter().filter(|r| r.0 == "fileIn") {
        let [_, _, path, blob] = args.as_slice() else { return None };
        if !paths.insert(path) {
            return None;
        }
        expected.insert(ObjectId::Number(blob.clone()));
    }
    if matches!(profile,Profile::Clauses(_)|Profile::Structure(_))
        || p.objects.iter().any(|(id,_)|crate::production::source_inventory::indexed(id)) {
        use crate::production::source_inventory::clauses::{Agent,Local};
        let model=match profile{
            Profile::Clauses(id)|Profile::Structure(Some(id))=>id,
            _=>Local.identity(),
        };
        use crate::production::source_inventory;
        // Recompute the complete index from the same immutable blobs, then
        // verify the provider pin for every frozen decision, even abstentions.
        source_inventory::read(p).ok()?;
        for (id, bytes) in p.objects.iter().filter(|(id,_)|source_inventory::indexed(id)) {
            let (receipts,joint)=source_inventory::joint::receipts(id,bytes).ok()?;
            if receipts.iter().chain(&joint).any(|receipt|receipt.model!=model) { return None; }
            expected.insert(id.clone());
        }
    }
    if files.len() != initial.files.len() || paths.len() != files.len()
        || expected.len() != p.objects.len()
        || p.objects.iter().any(|(id, _)| !expected.remove(id))
    {
        return None;
    }
    Some(())
}

pub(super) fn check(
    initial: &Initial,
    tool: Arc<Tool>,
    profile: super::Profile,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Failure> {
    first(initial, tool, profile, cancelled, None).map(drop)
}

pub(super) fn first(
    initial: &Initial,
    tool: Arc<Tool>,
    profile: super::Profile,
    cancelled: &dyn Fn() -> bool,
    empty: Option<&EmptyFiles>,
) -> Result<Vec<Symbol>, Failure> {
    if cancelled() {
        return Err(Failure::Cancelled);
    }
    bound(initial, &tool, profile).ok_or(Failure::Build)?;
    if cancelled() {
        return Err(Failure::Cancelled);
    }
    // The borrowed cancellation callback stays on the caller's thread.
    // Dropping its sole strong token also stops the parser during replay.
    let permit = Arc::new(());
    let live = Arc::downgrade(&permit);
    let verifier = SyntaxVerifier::new(tool, initial.files.clone(), move || live.upgrade().is_some());
    thread::scope(|scope| {
        let (done, result) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("triai-initial-replay".into())
            .spawn_scoped(scope, move || {
                let checked = match empty {
                    Some(files) => verifier.indexed(&initial.package, Some(files)),
                    None => initial.package.verify_evidence(&verifier)
                        .map(|()| Vec::new()).map_err(|_| Failure::Build),
                };
                let _ = done.send(checked);
            })
            .map_err(|_| Failure::Build)?;
        let outcome = loop {
            if cancelled() {
                break Err(Failure::Cancelled);
            }
            match result.recv_timeout(Duration::from_millis(10)) {
                Ok(checked) => break checked,
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err(Failure::Build),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        drop(permit);
        worker.join().map_err(|_| Failure::Build)?;
        if cancelled() { Err(Failure::Cancelled) } else { outcome }
    })
}
