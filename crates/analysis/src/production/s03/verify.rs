//! S03 reproducibility gate. The execution host owns all invocations and
//! authorization. This module never launches a generator or loads a plugin
//! named by a report. Compare the original with two distinct replays.
use super::{Collection, Id, collect, digest, rebind};
use crate::{
    compiler::{Expansion, bridge::Accepted},
    nodes::Extraction,
    production::{offline::Objects, s02},
    workspace::capture::File,
};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::{Nat, Row};

/// Declaration key is (action order, start, end) relative to the emitted
/// interval, exactly as in NodeKey. Scope IDs come from a separately pinned
/// compiler contract, not a declaration's spelling or the replay under test.
pub type Scopes = BTreeMap<(u64, usize, usize), Nat>;
pub type Tools = BTreeMap<(String, String), Id>;

pub struct Pins {
    pub invocation: Id,
    pub environment: Id,
    pub tools: Tools,
    pub visible: BTreeMap<String, Id>,
    /// Includes directory enumerations, absences and search order.
    pub search: Id,
    /// The full set of generated actions consumed as language units.
    pub finals: BTreeSet<u64>,
    pub scopes: Scopes,
}

impl Pins {
    pub fn identity(&self) -> Id {
        let tools: Vec<_> = self.tools.iter().collect();
        let scopes: Vec<_> = self.scopes.iter().collect();
        digest(&serde_json::to_vec(&("triai-s03-replay/1", self.invocation, self.environment,
            tools, &self.visible, self.search, &self.finals, scopes))
            .expect("ordered lists and string-keyed maps"))
    }
}

pub struct Run {
    pub execution: Id,
    pub receipt: Vec<u8>,
    pub environment: Id,
    pub search: Id,
    pub tools: Tools,
    pub accepted: Accepted,
    pub source: String,
    pub trace: Vec<u8>,
    /// Content-addressed visible inputs, resources and intermediate outputs.
    pub objects: Objects,
}

pub struct Stage<'a> {
    pub unit: s02::Unit<'a>,
    pub phase: String,
    pub outputs: BTreeMap<File, BTreeSet<u64>>,
    pub grammar: tree_sitter::Language,
}

pub trait Host: rebind::Host {
    /// Produce an independent run of the pinned generator, never a cached
    /// answer. The issuer must bind each receipt to its execution identity.
    fn replay(&self, pins: &Pins, ordinal: usize) -> Option<Run>;
    /// Authorize the input contract (including expected scopes), native
    /// execution, original archive, trace and all intermediate objects.
    fn authentic(&self, pins: &Pins, run: &Run, ordinal: usize) -> bool;
    /// Independent complete observation of filesystem, environment, time,
    /// entropy and other external inputs. An action read list alone cannot
    /// establish that nothing was omitted.
    fn closed(&self, pins: &Pins, run: &Run) -> bool;
    fn stages<'a>(&'a self, run: &'a Run) -> Vec<Stage<'a>>;
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    Blocked, MissingRun, Duplicate, Authority, Inputs, OpenReads, Incomplete,
    OutputDrift, MappingDrift, StructureDrift, Scope,
}

type Result<T> = std::result::Result<T, Error>;

/// Raw artifacts survive a failed comparison. Hashes refer to Ledger::object.
#[derive(Debug)]
pub struct Frozen {
    pub execution: Id,
    pub ordinal: usize,
    pub receipt: Id,
    pub report: Id,
    pub trace: Id,
    pub source: Id,
    pub outputs: BTreeMap<String, Id>,
    pub materials: BTreeSet<Id>,
}

#[derive(Debug)]
pub struct Certificate {
    input: Id,
    executions: [Id; 3],
}

impl Certificate {
    pub fn input(&self) -> Id { self.input }
    pub fn executions(&self) -> &[Id; 3] { &self.executions }
}

#[derive(PartialEq, Eq)]
struct Structure {
    package: Id,
    nodes: Extraction,
    facts: Vec<(Row, Range<usize>)>,
}

#[derive(PartialEq, Eq)]
struct Comparison {
    primary: BTreeMap<String, Id>,
    outputs: BTreeMap<String, Id>,
    mappings: Vec<Expansion>,
    // Canonical action bytes retain parent sites, arguments, reads, ordering,
    // generated intervals and all source-map indices.
    actions: Vec<Vec<u8>>,
    structure: BTreeMap<File, Structure>,
}

impl Comparison {
    fn compare(&self, other: &Self) -> Result<()> {
        if self.outputs != other.outputs || self.primary != other.primary { return Err(Error::OutputDrift); }
        if self.mappings != other.mappings || self.actions != other.actions {
            return Err(Error::MappingDrift);
        }
        if self.structure != other.structure { return Err(Error::StructureDrift); }
        Ok(())
    }
}

/// A host retains one ledger across jobs. On drift, no prior certificate
/// for the same pin set remains obtainable, even if later runs agree.
#[derive(Default)]
pub struct Ledger {
    objects: Objects,
    frozen: BTreeMap<Id, Vec<Frozen>>,
    blocked: BTreeSet<Id>,
    baseline: BTreeMap<Id, Comparison>,
    verified: BTreeMap<Id, Certificate>,
}

impl Ledger {
    /// Rebinding for publication uses a fresh frontend. Bind its result to
    /// the exact certified execution, including all generated syntax.
    pub(super) fn matches(&self, pins: &Pins, run: &Run, stages: &[rebind::Bound<'_>]) -> bool {
        let id = pins.identity();
        let (Some(cert), Some(base)) = (self.certificate(&id), self.baseline.get(&id)) else {
            return false;
        };
        let attempts = self.attempts(&id);
        let Some(last) = attempts.get(attempts.len().saturating_sub(3)..) else { return false };
        if !last.iter().map(|f| f.execution).eq(cert.executions.iter().copied()) { return false; }
        let original = &last[0];
        if original.execution != run.execution || original.receipt != digest(&run.receipt)
            || original.report != digest(&run.accepted.archive().raw)
            || original.trace != digest(&run.trace) || original.source != digest(run.source.as_bytes())
            || !original.materials.iter().eq(run.objects.keys())
            || run.objects.iter().any(|(key, bytes)| digest(bytes) != *key)
            || run.accepted.generated().len() != original.outputs.len()
            || run.accepted.generated().iter().any(|(name, text)|
                original.outputs.get(name) != Some(&digest(text.as_bytes())))
        { return false; }
        let mut files = BTreeSet::new();
        let mut orders = BTreeSet::new();
        for stage in stages {
            if !stage.unresolved.is_empty() { return false; }
            for (file, nodes) in &stage.stage.files {
                let Some(reference) = base.structure.get(file) else { return false };
                let Some(current) = stage.package.syntax.get(file) else { return false };
                if !files.insert(file) || nodes.iter().any(|node| !orders.insert(node.key.order))
                    || reference.package != stage.package.fingerprint || reference.nodes != current.nodes
                    || reference.facts != current.lexical.facts { return false; }
            }
        }
        files.len() == base.structure.len() && orders == pins.finals
    }

    pub fn object(&self, id: &Id) -> Option<&[u8]> { self.objects.get(id).map(Vec::as_slice) }
    pub fn attempts(&self, id: &Id) -> &[Frozen] {
        self.frozen.get(id).map_or(&[], Vec::as_slice)
    }
    pub fn certificate(&self, id: &Id) -> Option<&Certificate> {
        self.verified.get(id)
    }
    pub fn blocked(&self, id: &Id) -> bool { self.blocked.contains(id) }

    fn store(&mut self, raw: &[u8]) -> Id {
        let id = digest(raw);
        self.objects.entry(id).or_insert_with(|| raw.to_vec());
        id
    }

    fn freeze(&mut self, input: Id, run: &Run, ordinal: usize) -> Result<()> {
        let mut outputs = BTreeMap::new();
        for (name, text) in run.accepted.generated() {
            outputs.insert(name.clone(), self.store(text.as_bytes()));
        }
        let mut materials = BTreeSet::new();
        for (id, bytes) in &run.objects {
            if self.store(bytes) != *id { return Err(Error::Inputs); }
            materials.insert(*id);
        }
        let record = Frozen {
            execution: run.execution, ordinal, receipt: self.store(&run.receipt),
            report: self.store(&run.accepted.archive().raw), trace: self.store(&run.trace),
            source: self.store(run.source.as_bytes()), outputs, materials,
        };
        self.frozen.entry(input).or_default().push(record);
        Ok(())
    }

    pub fn verify(&mut self, pins: &Pins, original: Run, host: &impl Host) -> Result<&Certificate> {
        let input = pins.identity();
        if self.blocked.contains(&input) { return Err(Error::Blocked); }
        self.verified.remove(&input);
        let result = self.compare_runs(pins, original, host, input);
        match result {
            Ok(verified) => {
                self.verified.insert(input, verified);
                Ok(&self.verified[&input])
            }
            Err(error) => {
                if matches!(error, Error::OutputDrift | Error::MappingDrift | Error::StructureDrift) {
                    self.blocked.insert(input);
                }
                Err(error)
            }
        }
    }

    fn compare_runs(&mut self, pins: &Pins, original: Run, host: &impl Host, input: Id)
        -> Result<Certificate>
    {
        if pins.finals.is_empty() || pins.tools.is_empty() { return Err(Error::Inputs); }
        let mut original = Some(original);
        let mut ids = [[0; 32]; 3];
        let mut receipts = BTreeSet::new();
        for ordinal in 0..3 {
            let run = original.take().or_else(|| host.replay(pins, ordinal)).ok_or(Error::MissingRun)?;
            if run.receipt.is_empty() || !host.authentic(pins, &run, ordinal) { return Err(Error::Authority); }
            if ids[..ordinal].contains(&run.execution) || !receipts.insert(digest(&run.receipt)) {
                return Err(Error::Duplicate);
            }
            ids[ordinal] = run.execution;
            self.freeze(input, &run, ordinal)?;
            let primary = self.attempts(&input).last().ok_or(Error::MissingRun)?.outputs.clone();
            if self.baseline.get(&input).is_some_and(|prior| prior.primary != primary) {
                return Err(Error::OutputDrift);
            }
            let collected = intake(pins, &run, host)?;
            let mut current = Comparison {
                primary, outputs: collected.generated.clone(), mappings: collected.expansions.clone(),
                actions: collected.steps().map(|step| serde_json::to_vec(&step.action)
                    .map_err(|_| Error::Incomplete)).collect::<Result<_>>()?,
                structure: BTreeMap::new(),
            };
            // Catch changed bytes or mappings before attempting to parse a
            // drifting output that may no longer be syntactically valid.
            if let Some(reference) = self.baseline.get(&input) {
                if reference.outputs != current.outputs { return Err(Error::OutputDrift); }
                if reference.mappings != current.mappings || reference.actions != current.actions {
                    return Err(Error::MappingDrift);
                }
            }
            if !collected.gaps.is_empty() { return Err(Error::Incomplete); }
            current.structure = structure(pins, &run, &collected, host)?;
            if let Some(reference) = self.baseline.get(&input) {
                reference.compare(&current)?;
            } else {
                self.baseline.insert(input, current);
            }
        }
        Ok(Certificate { input, executions: ids })
    }
}

fn intake(pins: &Pins, run: &Run, host: &impl Host) -> Result<Collection> {
    if run.accepted.archive().invocation.fingerprint() != pins.invocation
        || run.tools != pins.tools || run.environment != pins.environment || run.search != pins.search
        || pins.visible.values().any(|id| !run.objects.contains_key(id))
    {
        return Err(Error::Inputs);
    }
    if !host.closed(pins, run) { return Err(Error::OpenReads); }
    let materials = run.objects.iter().map(|(&id, bytes)| (id, bytes.as_slice())).collect();
    let collection = collect(&run.accepted, &run.source, Some(&run.trace), &materials,
        |invocation, report, trace| invocation == pins.invocation
            && report == digest(&run.accepted.archive().raw) && trace == digest(&run.trace))
        .map_err(|_| Error::Incomplete)?;
    for step in collection.steps() {
        let action = &step.action;
        if !pins.tools.contains_key(&(action.generator.clone(), action.version.clone())) {
            return Err(Error::Inputs);
        }
        for read in action.reads.as_ref().ok_or(Error::OpenReads)? {
            let id = read.digest.ok_or(Error::OpenReads)?;
            if pins.visible.get(&read.key) != Some(&id) { return Err(Error::OpenReads); }
        }
    }
    Ok(collection)
}

fn structure(pins: &Pins, run: &Run, collection: &Collection, host: &impl Host)
    -> Result<BTreeMap<File, Structure>>
{
    let mut seen = BTreeSet::new();
    let mut scopes = Scopes::new();
    let mut structures = BTreeMap::new();
    for stage in host.stages(run) {
        let bound = collection.rebind(stage.unit, &stage.phase, &stage.outputs, stage.grammar, host)
            .map_err(|_| Error::Scope)?;
        if !bound.unresolved.is_empty() { return Err(Error::Scope); }
        for (file, actions) in &stage.outputs {
            for &order in actions {
                if !seen.insert(order) { return Err(Error::Scope); }
            }
            let syntax = bound.package.syntax.get(file).ok_or(Error::Scope)?;
            let record = Structure { package: bound.package.fingerprint,
                nodes: syntax.nodes.clone(), facts: syntax.lexical.facts.clone() };
            if structures.insert(file.clone(), record).is_some() { return Err(Error::Scope); }
        }
        for occurrence in bound.generated.values().filter(|o| o.declaration) {
            for origin in &occurrence.origins {
                let key = &origin.key;
                if scopes.insert((key.order, key.start, key.end), occurrence.scope.clone()).is_some() {
                    return Err(Error::Scope);
                }
            }
        }
    }
    if seen != pins.finals || scopes != pins.scopes { return Err(Error::Scope); }
    Ok(structures)
}
