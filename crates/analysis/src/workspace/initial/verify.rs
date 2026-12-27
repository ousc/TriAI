//! Recheck the detached result while its caller still holds the live Registry.
//! No branch, checkout or persisted launcher settings are consulted here.
use super::{COVERAGE, Initial, PRODUCER};
use crate::{
    grammar::Tool,
    workspace::{sync::Failure, sync_language::SyntaxVerifier},
};
use std::{
    collections::BTreeSet,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use triai_core::{
    package::{ObjectId, identity_key},
    workspace::{Selection, Snapshot},
};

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
    if inputs.configuration != profile.configuration(tool) || inputs.coverage != COVERAGE
        || inputs.producer != PRODUCER || !matches!(&inputs.root.selection, Selection::Commit(_))
        || inputs.dependencies.iter().any(|(slot, mount)| {
            slot != "api" || mount.repository == inputs.root.repository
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
                let checked = initial.package.verify_evidence(&verifier);
                let _ = done.send(checked.is_ok());
            })
            .map_err(|_| Failure::Build)?;
        let outcome = loop {
            if cancelled() {
                break Err(Failure::Cancelled);
            }
            match result.recv_timeout(Duration::from_millis(10)) {
                Ok(true) => break Ok(()),
                Ok(false) | Err(mpsc::RecvTimeoutError::Disconnected) => break Err(Failure::Build),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        drop(permit);
        worker.join().map_err(|_| Failure::Build)?;
        if cancelled() { Err(Failure::Cancelled) } else { outcome }
    })
}
