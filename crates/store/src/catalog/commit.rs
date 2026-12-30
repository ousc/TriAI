//! Single writer per workspace database. ReleaseRecord and CatalogHead are
//! authoritative; the in-process lease registry is rebuilt on every reopen.
pub mod query;
mod recovery;
use super::{
    Candidate, Catalog, Error, ReadLease, Result,
    collect::{Collector, Owner, Pin},
    export, identity, schema, sources,
    staging::{self, Base, Staged},
};
use crate::archive::{Archive, ObjectRef};
use crate::restore::promote;
use lbug::{Connection, Database, Value};
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
    time::Instant,
};
use tokio::runtime::{Builder, Runtime};
use triai_core::{
    incremental::Patch,
    package::{self, EvidenceVerifier, History, Package},
    session::{Binding, Grant, Revision, Sessions, Target},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    parent: Option<String>,
    target: Target,
    rules: String,
    manifest: ObjectRef,
}

impl Entry {
    fn revision(&self) -> Revision {
        Revision {
            id: self.id.clone(),
            target: self.target.clone(),
            rules: self.rules.clone(),
        }
    }
}

#[derive(Default)]
struct State {
    sessions: Sessions,
    desired: Option<Target>,
    committed: Vec<(Entry, Pin)>,
}

impl State {
    fn check(&self, grant: &Grant, parent: Option<&str>, id: &str, target: &Target) -> Result<()> {
        self.sessions.authorize(grant)?;
        if self.committed.last().map(|(e, _)| e.id.as_str()) != parent {
            return Err(package::Error::StaleParent.into());
        }
        if self.committed.iter().any(|(e, _)| e.id == id) {
            return Err(package::Error::DuplicateRelease.into());
        }
        if self.desired.as_ref() != Some(target) {
            return Err(Error::StaleTarget);
        }
        Ok(())
    }

    fn record(&mut self, entry: Entry, pin: Pin) -> Result<()> {
        self.sessions
            .publish(entry.parent.as_deref(), entry.revision())?;
        self.committed.push((entry, pin));
        Ok(())
    }
}

pub struct Prepared {
    data: Staged,
    target: Target,
    binding: Binding,
    _pin: Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Partition,
    Release,
    Head,
    Durable,
}

pub struct Native<V> {
    db: Database,
    archive: Archive,
    gc: Collector,
    // Retain the collector's all-objects barrier for the entire lifetime of
    // a read-only handle, including unreferenced objects in the shared archive.
    read_only_guard: Option<Pin>,
    verifier: V,
    state: Mutex<State>,
}

fn head(c: &Connection<'_>) -> Result<Option<String>> {
    let mut rows = c.query("MATCH (h:CatalogHead) RETURN h.slot, h.rev")?;
    let Some(one) = rows.next() else {
        return Ok(None);
    };
    let one = one.map_err(lbug::Error::from)?;
    match one.as_slice() {
        [Value::String(slot), Value::String(id)] if slot == "main" && rows.next().is_none() => {
            Ok(Some(id.clone()))
        }
        _ => Err(Error::ReplayMismatch),
    }
}

fn ledger(c: &Connection<'_>) -> Result<Vec<Entry>> {
    let mut next = head(c)?;
    let mut entries = BTreeMap::new();
    for result in c.query("MATCH (r:ReleaseRecord) RETURN r.rev, r.payload")? {
        let row = result.map_err(lbug::Error::from)?;
        let [Value::String(id), Value::String(raw)] = row.as_slice() else {
            return Err(Error::ReplayMismatch);
        };
        let (parent, generation, fingerprint, rules, key, size): (
            Option<String>,
            u64,
            String,
            String,
            String,
            u64,
        ) = serde_json::from_str(raw).map_err(|_| Error::ReplayMismatch)?;
        let item = Entry {
            id: id.clone(),
            parent,
            target: Target {
                generation,
                fingerprint,
            },
            rules,
            manifest: ObjectRef {
                key: key.parse()?,
                size,
            },
        };
        if entries.insert(id.clone(), item).is_some() {
            return Err(Error::ReplayMismatch);
        }
    }
    let mut ordered = Vec::new();
    while let Some(id) = next {
        let item = entries.remove(&id).ok_or(Error::ReplayMismatch)?;
        next = item.parent.clone();
        ordered.push(item);
    }
    if !entries.is_empty() {
        return Err(Error::ReplayMismatch);
    }
    ordered.reverse();
    Ok(ordered)
}

// Synchronous Catalog callers may already be running in a Tokio worker.
// Never nest block_on or hold the publication mutex across object I/O.
fn worker<T: Send>(f: impl FnOnce(&Runtime) -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let rt = Builder::new_current_thread()
                    .build()
                    .map_err(|e| Error::Storage(Box::new(e)))?;
                f(&rt)
            })
            .join()
            .map_err(|_| Error::ReplayMismatch)?
    })
}

impl<V: EvidenceVerifier + Send + Sync> Native<V> {
    pub fn open(db: Database, archive: Archive, verifier: V) -> Result<Self> {
        Self::open_with_head(db, archive, verifier).map(|(store, _)| store)
    }

    /// The host opening the database can consume the head already verified
    /// by full ledger replay. Never reuse this image for subsequent reads.
    pub fn open_with_head(db: Database, archive: Archive, verifier: V) -> Result<(Self, Option<Package>)> {
        let order = {
            let c = Connection::new(&db)?;
            schema::native::install(&c)?;
            identity::native::install(&c)?;
            sources::native::install(&c)?;
            c.query("CREATE NODE TABLE IF NOT EXISTS ReleaseRecord(rev STRING, payload STRING, PRIMARY KEY(rev))")?;
            c.query("CREATE NODE TABLE IF NOT EXISTS CatalogHead(slot STRING, rev STRING, PRIMARY KEY(slot))")?;
            ledger(&c)?
        };
        Self::from_ledger(db, archive, verifier, order, false)
    }

    /// Open an already published catalogue without installing a schema or
    /// seeding a release. The caller must open the database with
    /// SystemConfig::read_only(true) before handing it to this method.
    pub fn open_existing(db: Database, archive: Archive, verifier: V) -> Result<Self> {
        Self::open_existing_with_head(db, archive, verifier).map(|(store, _)| store)
    }

    /// Read-only bootstrap, including the final ledger stability check.
    pub fn open_existing_with_head(db: Database, archive: Archive, verifier: V) -> Result<(Self, Option<Package>)> {
        let order = ledger(&Connection::new(&db)?)?;
        if order.is_empty() {
            return Err(Error::NoRelease);
        }
        Self::from_ledger(db, archive, verifier, order, true)
    }

    fn from_ledger(
        db: Database,
        archive: Archive,
        verifier: V,
        order: Vec<Entry>,
        read_only: bool,
    ) -> Result<(Self, Option<Package>)> {
        let gc = Collector::new(archive.clone());
        let read_only_guard = if read_only { Some(gc.building()?) } else { None };
        let mut store = Self {
            db,
            gc,
            read_only_guard,
            archive,
            verifier,
            state: Mutex::default(),
        };
        let mut state = State::default();
        let head = worker(|rt| {
            let (_, head) = store.replay(rt, &order, |entry, data| {
                state.sessions.observe(entry.target.clone())?;
                state.desired = Some(entry.target.clone());
                state.record(
                    entry.clone(),
                    store.gc.pin(Owner::Release, data.references())?,
                )
            })?;
            Ok(head)
        })?;
        if read_only && ledger(&Connection::new(&store.db)?)? != order {
            return Err(Error::ReplayMismatch);
        }
        store.state = Mutex::new(state);
        Ok((store, head))
    }

    fn require_writer(&self) -> Result<()> {
        if self.read_only_guard.is_some() {
            return Err(Error::Denied);
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| Error::ReplayMismatch)
    }

    pub fn collector(&self) -> &Collector {
        &self.gc
    }

    /// Full archive roots in committed parent order. Snapshot::objects()
    /// covers only the source objects; recovery additionally needs each
    /// manifest, raw package, patch, identity frame and approval record.
    /// This is an observation for retention, never an unlink authorization.
    pub fn retention_inventory(&self, grant: &Grant) -> Result<Vec<(String, Vec<ObjectRef>)>> {
        let order = {
            let state = self.lock()?;
            state.sessions.authorize(grant)?;
            state.committed.iter().map(|(entry, _)| entry.clone()).collect::<Vec<_>>()
        };
        // Neither archive I/O nor a second scan of the durable ledger holds
        // the publication lock. Reject a racing append instead of returning a
        // partial picture. Immutable partitions cannot be replaced in place.
        let inventory = worker(|rt| {
            let mut roots = Vec::with_capacity(order.len());
            self.replay(rt, &order, |entry, data| {
                roots.push((entry.id.clone(), data.references().cloned().collect()));
                Ok(())
            })?;
            Ok(roots)
        })?;
        let persisted = ledger(&Connection::new(&self.db)?)?;
        let state = self.lock()?;
        state.sessions.authorize(grant)?;
        if !state.committed.iter().map(|(entry, _)| entry).eq(order.iter()) {
            return Err(Error::StaleTarget);
        }
        if persisted != order {
            return Err(Error::ReplayMismatch);
        }
        Ok(inventory)
    }

    pub fn connect(&self, scope: String) -> Result<Grant> {
        Ok(self.lock()?.sessions.connect(scope))
    }

    pub fn revoke(&self, grant: &Grant) -> Result<()> {
        self.lock()?.sessions.revoke(grant);
        Ok(())
    }

    pub fn pin(&self, grant: &Grant, id: &str, rules: &str, expires: Instant) -> Result<ReadLease> {
        ReadLease::pin(&self.lock()?.sessions, grant, id, rules, expires)
    }

    /// Resolve a published manifest once, then verify the corresponding physical
    /// partition before handing the immutable snapshot to evidence consumers.
    pub fn snapshot(
        &self,
        grant: &Grant,
        id: &str,
        rules: &str,
        expires: Instant,
    ) -> Result<super::snapshot::Snapshot> {
        let (pin, prefix) = {
            let state = self.lock()?;
            state.sessions.authorize(grant)?;
            let i = state
                .committed
                .iter()
                .position(|(e, _)| e.id == id)
                .ok_or(Error::NoRelease)?;
            let pin =
                super::snapshot::Pin::acquire(&state.sessions, grant, id, rules, expires, |_| {
                    Ok(std::sync::Arc::new(state.committed[i].0.manifest.clone()))
                })?;
            let prefix = state.committed[..i]
                .iter()
                .map(|(e, _)| e.clone())
                .collect::<Vec<_>>();
            (pin, prefix)
        };
        worker(|rt| {
            let (mut history, parent) = self.replay(rt, &prefix, |_, _| Ok(()))?;
            let base = Base {
                history: &history,
                parent: parent.as_ref(),
                rules,
                verifier: &self.verifier,
            };
            let snapshot = rt.block_on(pin.load(grant, &self.archive, base))?;
            let c = Connection::new(&self.db)?;
            export::checked(&c, snapshot.staged(), &mut history)?;
            snapshot.lease().revision(grant)?;
            Ok(snapshot)
        })
    }

    pub fn observe(&self, target: Target) -> Result<()> {
        self.require_writer()?;
        let mut state = self.lock()?;
        state.sessions.observe(target.clone())?;
        state.desired = Some(target);
        Ok(())
    }

    /// The standalone writer serializes input. Allocate its generation here,
    /// including attempts that staged but did not commit before a retry.
    pub fn observe_child(&self, grant: &Grant, parent: &str, fingerprint: String) -> Result<Target> {
        self.require_writer()?;
        let mut state = self.lock()?;
        state.sessions.authorize(grant)?;
        if state.committed.last().map(|(e, _)| e.id.as_str()) != Some(parent) {
            return Err(Error::StaleTarget);
        }
        let generation = state.desired.as_ref().ok_or(Error::NoRelease)?
            .generation.checked_add(1).ok_or(Error::StaleTarget)?;
        let target = Target { generation, fingerprint };
        state.sessions.observe(target.clone())?;
        state.desired = Some(target.clone());
        Ok(target)
    }

    pub fn current(&self, grant: &Grant) -> Result<Option<String>> {
        let state = self.lock()?;
        state.sessions.authorize(grant)?;
        Ok(state.committed.last().map(|(e, _)| e.id.clone()))
    }

    /// Aggregate host diagnostics only. No release identifiers leave the store.
    pub fn live_pins(&self) -> Result<usize> {
        Ok(self.lock()?.sessions.live_pins())
    }

    fn replay(
        &self,
        rt: &Runtime,
        entries: &[Entry],
        visit: impl FnMut(&Entry, &Staged) -> Result<()>,
    ) -> Result<(History, Option<Package>)> {
        self.replay_tracked(rt, entries, visit, &mut None)
    }

    fn replay_tracked(
        &self,
        rt: &Runtime,
        entries: &[Entry],
        mut visit: impl FnMut(&Entry, &Staged) -> Result<()>,
        position: &mut Option<usize>,
    ) -> Result<(History, Option<Package>)> {
        let c = Connection::new(&self.db)?;
        let mut history = History::default();
        let mut parent = None;
        for (index, e) in entries.iter().enumerate() {
            *position = Some(index);
            let base = Base {
                history: &history,
                parent: parent.as_ref(),
                rules: &e.rules,
                verifier: &self.verifier,
            };
            let data = rt.block_on(staging::restore(&self.archive, base, &e.manifest))?;
            if data.package.release != e.id || data.package.parent != e.parent {
                return Err(Error::ReplayMismatch);
            }
            visit(e, &data)?;
            parent = Some(export::checked(&c, &data, &mut history)?);
            *position = None;
        }
        Ok((history, parent))
    }

    fn preflight(
        &self,
        grant: &Grant,
        parent: Option<&str>,
        id: &str,
        target: &Target,
    ) -> Result<Vec<Entry>> {
        // Common gate before staging, publication and suffix recovery can
        // write archive objects or enter a database transaction.
        self.require_writer()?;
        let state = self.lock()?;
        state.check(grant, parent, id, target)?;
        Ok(state.committed.iter().map(|(e, _)| e.clone()).collect())
    }

    pub fn publish(&self, grant: &Grant, candidate: Candidate<Prepared>) -> Result<String> {
        self.publish_observed(grant, candidate, |_| {})
    }

    /// Restore the authenticated allocation and object history through one
    /// exact pinned release. No uncommitted staging data participates.
    pub fn history(&self, grant: &Grant, lease: &ReadLease) -> Result<History> {
        Ok(self.read_prefix(grant,lease)?.0)
    }

    fn read_prefix(&self,grant:&Grant,lease:&ReadLease)->Result<(History,Package)> {
        let revision = lease.revision(grant)?;
        let order = {
            let state = self.lock()?;
            state.sessions.authorize(grant)?;
            let index = state.committed.iter().position(|(e, _)| e.id == revision.id)
                .ok_or(Error::NoRelease)?;
            state.committed[..=index].iter().map(|(e, _)|e.clone()).collect::<Vec<_>>()
        };
        let (history, package) = worker(|rt|self.replay(rt,&order,|_,_|Ok(())))?;
        lease.revision(grant)?;
        Ok((history,package.ok_or(Error::NoRelease)?))
    }

    /// Final host authorization runs after the transaction has written and
    /// verified Head, before COMMIT. It must not re-enter this store.
    pub fn publish_checked(
        &self,
        grant: &Grant,
        candidate: Candidate<Prepared>,
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<String> {
        self.publish_with(grant, candidate, |_| {}, authorize)
    }

    /// A synchronous observation point for process-level crash tests. Callbacks
    /// must not re-enter this writer or manipulate the database connection.
    #[doc(hidden)]
    pub fn publish_observed(
        &self,
        grant: &Grant,
        candidate: Candidate<Prepared>,
        observe: impl FnMut(Boundary),
    ) -> Result<String> {
        self.publish_with(grant, candidate, observe, || Ok(()))
    }

    fn publish_with(
        &self,
        grant: &Grant,
        candidate: Candidate<Prepared>,
        mut observe: impl FnMut(Boundary),
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<String> {
        let Candidate {
            package,
            target,
            rules,
            staged,
        } = candidate;
        staged.binding.check(grant)?;
        if staged.target != target || staged.data.package != package || staged.data.rules != rules {
            return Err(Error::StaleTarget);
        }
        let order = self.preflight(grant, package.parent.as_deref(), &package.release, &target)?;
        let data = worker(|rt| {
            let (history, parent) = self.replay(rt, &order, |_, _| Ok(()))?;
            let base = Base {
                history: &history,
                parent: parent.as_ref(),
                rules: &rules,
                verifier: &self.verifier,
            };
            rt.block_on(staging::restore(
                &self.archive,
                base,
                staged.data.manifest(),
            ))
        })?;
        if data.package != package {
            return Err(Error::ReplayMismatch);
        }
        let id = self.install_batch(grant, target, vec![data], None, |at| {
            observe(at);
            Ok(())
        }, authorize)?;
        observe(Boundary::Durable);
        Ok(id)
    }

    pub(crate) fn recovery_prefix(
        &self, grant: &Grant, target: &Target, first: &Package,
    ) -> std::result::Result<(History, Option<Package>), promote::Error> {
        let order = self.preflight(grant, first.parent.as_deref(), &first.release, target)?;
        let mut position = None;
        worker(|rt| self.replay_tracked(rt, &order, |_, _| Ok(()), &mut position))
            .map_err(|e| promote::Error::prefix(e, position))
    }

    pub(crate) fn restore_suffix(
        &self, grant: &Grant, target: Target, plan: crate::restore::chain::Plan,
        historical: Vec<Target>,
        mut observe: impl FnMut(Boundary) -> Result<()>,
    ) -> std::result::Result<String, promote::Error> {
        let first = plan.entries().first().ok_or(Error::ReplayMismatch)?;
        let (mut history, mut parent) = self.recovery_prefix(grant, &target, &first.package)?;
        let building = self.gc.building()?;
        let writer = self.archive.recovery_writer();
        let mut index = 0;
        let mut readback = false;
        let partitions = worker(|rt| {
            let mut partitions = Vec::new();
            for (position, pinned) in plan.entries().iter().enumerate() {
                index = position;
                readback = false;
                let base = || Base {
                    history: &history,
                    parent: parent.as_ref(),
                    rules: &pinned.record.rules,
                    verifier: &self.verifier,
                };
                let staged = rt.block_on(staging::stage(&writer, base(), &pinned.raw))?;
                readback = true;
                let data = rt.block_on(staging::restore(&self.archive, base(), staged.manifest()))?;
                if data.package != pinned.package { return Err(Error::ReplayMismatch); }
                parent = Some(history.accept(&pinned.raw)?);
                partitions.push(data);
            }
            Ok(partitions)
        }).map_err(|e| promote::Error::staged(e, index, readback));
        let mut commit_attempted = false;
        let mut fault_injected = false;
        let result = partitions.and_then(|data| {
            self.install_batch(grant, target, data, Some(historical), |boundary| {
                let outcome = observe(boundary);
                fault_injected = outcome.is_err();
                outcome
            }, || {
                // The database may make COMMIT durable even when its response
                // is lost. From this point only restart reconciliation is safe.
                commit_attempted = true;
                Ok(())
            }).map_err(promote::Error::from)
        });
        if result.is_err() && !commit_attempted && !fault_injected {
            // Preserve the original error if cleanup is deferred by a race or
            // I/O failure. Never scan unrelated files to compensate.
            let _ = self.gc.discard_recovery(building, writer.into_created());
        }
        result
    }

    // Both regular commits and recovery publish through exactly this path.
    // Intermediate releases have their own immutable partition and release
    // row. Only the last one can become Head, after the entire suffix exists.
    fn install_batch(
        &self, grant: &Grant, target: Target, partitions: Vec<Staged>,
        historical: Option<Vec<Target>>,
        mut observe: impl FnMut(Boundary) -> Result<()>,
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<String> {
        let first = &partitions.first().ok_or(Error::ReplayMismatch)?.package;
        let mut state = self.lock()?;
        state.check(grant, first.parent.as_deref(), &first.release, &target)?;
        if historical.as_ref().is_some_and(|v| v.len() != partitions.len() || v.last() != Some(&target)) {
            return Err(Error::ReplayMismatch);
        }
        let mut entries = Vec::with_capacity(partitions.len());
        let mut parent = first.parent.clone();
        for (index, data) in partitions.iter().enumerate() {
            if data.package.parent != parent { return Err(Error::ReplayMismatch); }
            let entry = Entry {
                id: data.package.release.clone(), parent,
                target: historical.as_ref().map_or(&target, |v| &v[index]).clone(),
                rules: data.rules.clone(), manifest: data.manifest.clone(),
            };
            parent = Some(entry.id.clone());
            entries.push((entry, self.gc.pin(Owner::Release, data.references())?));
        }
        let last = parent.ok_or(Error::ReplayMismatch)?;
        // No historical generation is observable as the live desired target.
        // Validate the whole suffix while rollback is still possible.
        let recovery = if historical.is_some() {
            Some(state.sessions.prepare_recovery(
                grant, first.parent.as_deref(), entries.iter().map(|(e, _)| e.revision()).collect(),
            )?)
        } else {
            None
        };
        let c = Connection::new(&self.db)?;
        c.query("BEGIN TRANSACTION")?;
        let transaction = (|| -> Result<()> {
            if head(&c)? != first.parent { return Err(package::Error::StaleParent.into()); }
            for ((entry, _), data) in entries.iter().zip(&partitions) {
                let package = &data.package;
            schema::native::append(&c, &entry.id, &package.rows)?;
            identity::native::append(&c, &data.identity)?;
            sources::native::append(&c, &entry.id, &package.rows, &package.sources)?;
            if historical.is_some() {
                recovery::verify_partition(&c, data)?;
            }
            observe(Boundary::Partition)?;
            let payload = serde_json::to_string(&(
                &entry.parent,
                entry.target.generation,
                &entry.target.fingerprint,
                &entry.rules,
                entry.manifest.key.as_str(),
                entry.manifest.size,
            ))
            .map_err(|e| Error::Storage(Box::new(e)))?;
            let mut stmt = c.prepare("CREATE (:ReleaseRecord {rev:$rev, payload:$payload})")?;
            c.execute(
                &mut stmt,
                vec![
                    ("rev", Value::String(entry.id.clone())),
                    ("payload", Value::String(payload)),
                ],
            )?;
            observe(Boundary::Release)?;
            }
            let statement = if first.parent.is_none() {
                "CREATE (:CatalogHead {slot:'main', rev:$rev})"
            } else {
                "MATCH (h:CatalogHead) WHERE h.slot='main' SET h.rev=$rev"
            };
            let mut stmt = c.prepare(statement)?;
            c.execute(&mut stmt, vec![("rev", Value::String(last.clone()))])?;
            if head(&c)?.as_ref() != Some(&last) { return Err(Error::ReplayMismatch); }
            observe(Boundary::Head)?;
            authorize()?;
            c.query("COMMIT")?;
            Ok(())
        })();
        if let Err(e) = transaction {
            let _ = c.query("ROLLBACK");
            return Err(e);
        }
        if let Some(prepared) = recovery {
            prepared.install();
            state.committed.extend(entries);
        } else {
            for (entry, pin) in entries {
                state.record(entry, pin)?;
            }
        }
        Ok(last)
    }

    /// An incremental submission is bound to the exact parent and rule set
    /// that the manager pinned. A lost race or expired lease cannot publish.
    pub fn commit_incremental(
        &self,
        grant: &Grant,
        lease: &ReadLease,
        input: &[u8],
        target: Target,
        patch: Patch,
    ) -> Result<String> {
        let revision = lease.revision(grant)?;
        let candidate = self.stage_submission(
            grant, input, target, &revision.rules, Some((&revision.id, patch)),
        )?;
        lease.revision(grant)?;
        self.publish_checked(grant, candidate, || lease.revision(grant).map(|_| ()))
    }

    fn stage_submission(
        &self,
        grant: &Grant,
        input: &[u8],
        target: Target,
        rules: &str,
        submitted: Option<(&str, Patch)>,
    ) -> Result<Candidate<Prepared>> {
        self.lock()?.sessions.authorize(grant)?;
        let fields: BTreeMap<String, &serde_json::value::RawValue> =
            serde_json::from_slice(input).map_err(|_| package::Error::BadPackage)?;
        let field = |name: &str| {
            fields
                .get(name)
                .map(|r| r.get())
                .ok_or(package::Error::BadPackage)
        };
        let parent: Option<String> =
            serde_json::from_str(field("parent")?).map_err(|_| package::Error::BadPackage)?;
        if let Some((expected, _)) = &submitted {
            if parent.as_deref() != Some(*expected) {
                return Err(package::Error::StaleParent.into());
            }
        }
        let id: String =
            serde_json::from_str(field("release")?).map_err(|_| package::Error::BadPackage)?;
        let order = self.preflight(grant, parent.as_deref(), &id, &target)?;
        let _building = self.gc.building()?;
        let data = worker(|rt| {
            let (history, parent) = self.replay(rt, &order, |_, _| Ok(()))?;
            let base = Base {
                history: &history,
                parent: parent.as_ref(),
                rules,
                verifier: &self.verifier,
            };
            rt.block_on(staging::stage_with_patch(
                &self.archive, base, input, submitted.map(|(_, patch)| patch),
            ))
        })?;
        let pin = self.gc.pin(Owner::Staging, data.references())?;
        let package = data.package.clone();
        let staged = Prepared {
            data,
            target: target.clone(),
            binding: grant.binding(),
            _pin: pin,
        };
        Ok(Candidate {
            package,
            target,
            rules: rules.into(),
            staged,
        })
    }

}

impl<V: EvidenceVerifier + Send + Sync> Catalog for Native<V> {
    type Staged = Prepared;

    fn stage(
        &self,
        grant: &Grant,
        input: &[u8],
        target: Target,
        rules: &str,
    ) -> Result<Candidate<Prepared>> {
        self.stage_submission(grant, input, target, rules, None)
    }

    fn commit(&mut self, grant: &Grant, candidate: Candidate<Prepared>) -> Result<String> {
        self.publish(grant, candidate)
    }

    fn read(&self, grant: &Grant, lease: &ReadLease) -> Result<Package> {
        Ok(self.read_prefix(grant,lease)?.1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::staging::tests::{TrustedFixture, fixture};
    use super::*;
    use lbug::SystemConfig;
    use serde_json::json;
    use std::{path::Path, sync::Barrier, time::Duration};

    fn open(path: &Path) -> Result<Native<TrustedFixture>> {
        let db = Database::new(
            path.join("workspace.lbug"),
            SystemConfig::default()
                .max_num_threads(2)
                .buffer_pool_size(128 << 20)
                .max_db_size(1 << 34)
                .throw_on_wal_replay_failure(true),
        )?;
        Native::open(db, Archive::open(path.join("bytes"))?, TrustedFixture)
    }

    fn wire(parent: Option<&str>, child: &str) -> Vec<u8> {
        let mut value = fixture();
        value["release"] = json!(child);
        value["parent"] = json!(parent);
        serde_json::to_vec(&value).unwrap()
    }

    fn target(generation: u64) -> Target {
        Target {
            generation,
            fingerprint: format!("input-{generation}"),
        }
    }

    fn expiry() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn final_authorization_failure_rolls_back_head_and_partition() {
        let dir=tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bytes")).unwrap();
        let input=wire(Some("a"), "b");
        {
            let mut store=open(dir.path()).unwrap();
            let grant=store.connect("publisher".into()).unwrap();
            store.observe(target(1)).unwrap();
            store.init(&grant,&wire(None,"a"),target(1),"v").unwrap();
            let old=store.pin(&grant,"a","v",expiry()).unwrap();
            store.observe(target(2)).unwrap();
            let candidate=store.stage(&grant,&input,target(2),"v").unwrap();
            let mut checked=false;
            let result=store.publish_checked(&grant,candidate,||{
                checked=true;
                Err(Error::Denied)
            });
            assert!(checked && matches!(result,Err(Error::Denied)));
            assert_eq!(store.current(&grant).unwrap().as_deref(),Some("a"));
            assert_eq!(store.history(&grant,&old).unwrap().head(),Some("a"));
            assert!(matches!(store.pin(&grant,"b","v",expiry()),Err(Error::NoRelease)));
            let c=Connection::new(&store.db).unwrap();
            assert_eq!(head(&c).unwrap().as_deref(),Some("a"));
            assert_eq!(ledger(&c).unwrap().len(),1);
        }
        let store=open(dir.path()).unwrap();
        let grant=store.connect("publisher".into()).unwrap();
        assert_eq!(store.current(&grant).unwrap().as_deref(),Some("a"));
        store.observe(target(2)).unwrap();
        let retry=store.stage(&grant,&input,target(2),"v").unwrap();
        assert_eq!(store.publish_checked(&grant,retry,||Ok(())).unwrap(),"b");
        let pin=store.pin(&grant,"b","v",expiry()).unwrap();
        assert_eq!(store.read(&grant,&pin).unwrap().parent.as_deref(),Some("a"));
    }

    #[test]
    fn failed_manifest_barrier_keeps_persisted_head() {
        use crate::archive::SyncFault;
        for fault in [SyncFault::File, SyncFault::Directory] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join("bytes")).unwrap();
            let mut store = open(dir.path()).unwrap();
            let grant = store.connect("writer".into()).unwrap();
            store.observe(target(1)).unwrap();
            store.init(&grant, &wire(None, "a"), target(1), "v").unwrap();
            store.observe(target(2)).unwrap();
            let input = wire(Some("a"), "b");
            let probe = store.stage(&grant, &input, target(2), "v").unwrap();
            let key = probe.staged.data.manifest().key.clone();
            drop(probe);
            let gc = store.collector();
            assert!(gc.sweep(gc.scan().unwrap()).unwrap().contains(&key));
            store.archive.inject_failure(&key, fault);
            assert!(matches!(store.stage(&grant, &input, target(2), "v"), Err(Error::Storage(_))));
            assert_eq!(store.current(&grant).unwrap().as_deref(), Some("a"));
            drop(store);
            let store = open(dir.path()).unwrap();
            let grant = store.connect("writer".into()).unwrap();
            assert_eq!(store.current(&grant).unwrap().as_deref(), Some("a"));
            assert!(matches!(store.pin(&grant, "b", "v", expiry()), Err(Error::NoRelease)));
            store.observe(target(2)).unwrap();
            let retry = store.stage(&grant, &input, target(2), "v").unwrap();
            assert_eq!(retry.staged.data.manifest().key, key);
            store.publish(&grant, retry).unwrap();
            let pin = store.pin(&grant, "b", "v", expiry()).unwrap();
            assert_eq!(store.read(&grant, &pin).unwrap().parent.as_deref(), Some("a"));
        }
    }

    #[test]
    fn same_parent_only_one_commit_and_preserve_old_lease() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bytes")).unwrap();
        let winner = {
            let mut store = open(dir.path()).unwrap();
            let grant = store.connect("writer".into()).unwrap();
            store.observe(target(1)).unwrap();
            assert_eq!(
                store
                    .init(&grant, &wire(None, "a"), target(1), "v")
                    .unwrap(),
                "a"
            );
            let lease = store.pin(&grant, "a", "v", expiry()).unwrap();
            store.observe(target(2)).unwrap();
            let stale = store
                .stage(&grant, &wire(Some("a"), "stale"), target(2), "v")
                .unwrap();
            store.observe(target(3)).unwrap();
            assert!(matches!(
                store.publish(&grant, stale),
                Err(Error::StaleTarget)
            ));
            let unrelated = store.connect("writer".into()).unwrap();
            let other = store
                .stage(&grant, &wire(Some("a"), "other"), target(3), "v")
                .unwrap();
            assert!(matches!(
                store.publish(&unrelated, other),
                Err(Error::Denied)
            ));
            let left = store
                .stage(&grant, &wire(Some("a"), "b"), target(3), "v")
                .unwrap();
            let right = store
                .stage(&grant, &wire(Some("a"), "c"), target(3), "v")
                .unwrap();
            let barrier = Barrier::new(2);
            let run = |item| {
                barrier.wait();
                store.publish(&grant, item)
            };
            let results = std::thread::scope(|s| {
                let first = s.spawn(|| run(left));
                let second = run(right);
                [first.join().unwrap(), second]
            });
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
            assert!(
                results
                    .iter()
                    .any(|r| matches!(r, Err(Error::Package(package::Error::StaleParent))))
            );
            let winner = store.current(&grant).unwrap().unwrap();
            assert!(winner == "b" || winner == "c");
            assert_eq!(store.read(&grant, &lease).unwrap().release, "a");
            let conflict = |parent| {
                store
                    .stage(&grant, &wire(parent, "a"), target(1), "v")
                    .err()
                    .unwrap()
                    .code()
            };
            assert_eq!(conflict(Some("a")), "STALE_PARENT");
            assert_eq!(conflict(Some(&winner)), "DUPLICATE_RELEASE");
            let gc = store.collector();
            gc.sweep(gc.scan().unwrap()).unwrap();
            assert_eq!(store.read(&grant, &lease).unwrap().release, "a");
            winner
        };
        let reopened = open(dir.path()).unwrap();
        let grant = reopened.connect("reader".into()).unwrap();
        assert_eq!(reopened.current(&grant).unwrap(), Some(winner.clone()));
        let lease = reopened.pin(&grant, &winner, "v", expiry()).unwrap();
        let package = reopened.read(&grant, &lease).unwrap();
        let snapshot = reopened.snapshot(&grant, &winner, "v", expiry()).unwrap();
        assert_eq!(snapshot.package(&grant).unwrap(), &package);
        assert_eq!(package.parent.as_deref(), Some("a"));
        assert_eq!(package.release, winner);
        let decision = worker(|rt| Ok(rt.block_on(reopened.archive.put(b"c"))?)).unwrap();
        std::fs::remove_file(dir.path().join("bytes").join(decision.key.as_str())).unwrap();
        assert!(reopened.read(&grant, &lease).is_err());
        drop(reopened);
        assert!(open(dir.path()).is_err());
    }

    #[test]
    fn whole_tuple_order_and_all_source_records_must_match() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bytes")).unwrap();
        let mut store = open(dir.path()).unwrap();
        let grant = store.connect("reader".into()).unwrap();
        store.observe(target(1)).unwrap();
        let mut input = fixture();
        input["rows"] = json!([["accepts", [256, 257]], ["typeDecl", [256]]]);
        input["sources"] = json!([
            [["accepts", [256, 257]], "original", 0, 1, "compiler/1"],
            [["typeDecl", [256]], "original", 0, 1, "compiler/1"],
            [["typeDecl", [256]], "original", 0, 1, "compiler/1"]
        ]);
        let raw = serde_json::to_vec(&input).unwrap();
        store.init(&grant, &raw, target(1), "v").unwrap();
        let lease = store.pin(&grant, "a", "v", expiry()).unwrap();
        let expected = Package::parse(&raw).unwrap();
        let c = Connection::new(&store.db).unwrap();
        c.query("MATCH (f:Fact) DELETE f").unwrap();
        let mut reversed = expected.rows.clone();
        reversed.reverse();
        schema::native::append(&c, "a", &reversed).unwrap();
        assert_eq!(store.read(&grant, &lease).unwrap(), expected);
        c.query("MATCH (f:Fact) DELETE f").unwrap();
        reversed[1].1.swap(0, 1);
        schema::native::append(&c, "a", &reversed).unwrap();
        assert!(store.read(&grant, &lease).is_err());
        c.query("MATCH (f:Fact) DELETE f").unwrap();
        schema::native::append(&c, "a", &expected.rows).unwrap();
        c.query("MATCH (s:Contributions) DELETE s").unwrap();
        sources::native::append(&c, "a", &expected.rows, &expected.sources[..2]).unwrap();
        assert!(matches!(
            store.read(&grant, &lease),
            Err(Error::ReplayMismatch)
        ));
    }
}
