//! Detached R31 base records. The producer owns identity *keys*; only the
//! release dictionary allocator can turn them into query-domain numbers.
//! No record grants a producer permission to publish under another owner.
use crate::{
    production::{observation::Id, s04, s07::verify},
    publish::Key,
    runtime::{EventKey, Kind, Report},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::{Nat, Row, identity_key};

mod signature;

#[derive(Debug)]
pub enum Error {
    Artifact(s04::Error),
    Plugin(verify::Error),
    Unauthorized,
    Scope,
    Conflict,
    Dictionary,
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Debugger, Loader }

#[derive(Debug, Clone)]
pub enum Origin {
    /// Exact archived LLVM signature, DISubprogram or ELF dynamic symbol.
    Object(Id, Range<usize>),
    /// Includes original bytes, authenticated header and excerpt bounds.
    Report(Report),
}

#[derive(Debug)]
pub struct Record {
    pub table: &'static str,
    pub values: Vec<Key>,
    /// These locations jointly support this row.
    pub origins: Vec<Origin>,
}

#[derive(Default, Debug)]
pub struct Projection {
    pub records: Vec<Record>,
    pub unresolved: BTreeSet<Gap>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    Signature(Id, usize),
    Export(Id, usize),
    Debug(Id, usize),
    Load(EventKey),
}

impl Projection {
    pub fn keys(&self) -> BTreeSet<Key> {
        self.records.iter().flat_map(|row| row.values.iter().cloned()).collect()
    }

    /// Preserve the record order for provenance binding by the host.
    pub fn rows(&self, dictionary: &BTreeMap<Key, Nat>) -> Result<Vec<Row>, Error> {
        let mut used = BTreeSet::new();
        for key in self.keys() {
            if !used.insert(dictionary.get(&key).ok_or(Error::Dictionary)?) {
                return Err(Error::Dictionary);
            }
        }
        Ok(self.records.iter().map(|row| {
            (row.table.to_owned(), row.values.iter().map(|k| dictionary[k].clone()).collect())
        }).collect())
    }
}

fn hex(id: Id) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for byte in id {
        result.push(char::from(DIGITS[usize::from(byte >> 4)]));
        result.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    result
}

fn key(role: &str, target: Id, parts: &[&str]) -> Key {
    let scope = hex(target);
    let mut values = vec![scope.as_str()];
    values.extend_from_slice(parts);
    (role.into(), identity_key(&values))
}

fn function(target: Id, module: Id, index: usize) -> Key {
    key("native-function", target, &[&hex(module), &index.to_string()])
}

fn library(target: Id, image: Id) -> Key {
    key("native-library", target, &[&hex(image)])
}

fn symbol(target: Id, name: &str) -> Key {
    key("native-symbol", target, &[name])
}

type Definition = (Id, usize);
type Export = (Id, usize);

#[derive(Default)]
struct Extracted {
    projection: Projection,
    definitions: BTreeMap<Export, Definition>,
}

fn extract(inv: &s04::Inventory, objects: &BTreeMap<Id, Vec<u8>>) -> Extracted {
    let mut out = Extracted::default();
    let mut signatures = BTreeMap::new();
    for (&module, functions) in &inv.modules {
        let analysis = inv.abi(module, objects).ok();
        for (index, f) in functions.iter().enumerate() {
            if !f.visible || !f.definition && !inv.callers.contains(&module) { continue; }
            let Some(parts) = analysis.as_ref().and_then(|a| a.signatures.get(index))
                .and_then(|s| s.as_ref().ok()).and_then(|s| signature::keys(inv, f, s)) else {
                out.projection.unresolved.insert(Gap::Signature(module, index));
                continue;
            };
            if f.definition {
                signatures.insert((module, index), parts);
            } else {
                let mut values = vec![function(inv.target, module, index), symbol(inv.target, &f.symbol)];
                values.extend(parts);
                out.projection.records.push(Record {
                    table: "foreignSig", values, origins: vec![Origin::Object(module, f.span.clone())],
                });
            }
        }
    }
    for (&image, lib) in &inv.libraries {
        // R31 joins on (library,symbol). Reject multiple default exports
        // instead of combining a signature from one with another's origin.
        let mut names = BTreeMap::<&[u8], usize>::new();
        for exported in lib.symbols.iter().filter(|s| s.executable) {
            *names.entry(exported.name.as_slice()).or_default() += 1;
        }
        for (number, exported) in lib.symbols.iter().enumerate() {
            if !exported.executable { continue; }
            let resolved = lib.candidates.get(&number).and_then(|candidates| {
                let &[def] = candidates.as_slice() else { return None };
                let parts = signatures.get(&def)?;
                (names.get(exported.name.as_slice()) == Some(&1)).then_some((def, parts))
            });
            let Some(((module, index), parts)) = resolved else {
                out.projection.unresolved.insert(Gap::Export(image, number));
                continue;
            };
            let f = &inv.modules[&module][index];
            let mut values = vec![library(inv.target, image), symbol(inv.target, &f.symbol)];
            values.extend(parts.iter().cloned());
            out.projection.records.push(Record {
                table: "exportSig", values,
                origins: vec![Origin::Object(image, exported.span.clone()), Origin::Object(module, f.span.clone())],
            });
            out.definitions.insert((image, number), (module, index));
            out.projection.unresolved.insert(Gap::Debug(image, number));
        }
    }
    out
}

impl Extracted {
    fn debug(&mut self, inv: &s04::Inventory, export: Export, def: Definition, report: &Report) {
        let (image, number) = export;
        if self.definitions.get(&export) != Some(&def) { return; }
        let (module, index) = def;
        let f = &inv.modules[&module][index];
        let Some(span) = &f.debug else { return };
        let entry = &inv.libraries[&image].symbols[number];
        self.projection.records.push(Record {
            table: "debugOrigin",
            values: vec![library(inv.target, image), symbol(inv.target, &f.symbol), function(inv.target, module, index)],
            origins: vec![
                Origin::Report(report.clone()), Origin::Object(image, entry.span.clone()),
                Origin::Object(module, f.span.clone()), Origin::Object(module, span.clone()),
            ],
        });
        self.projection.unresolved.remove(&Gap::Debug(image, number));
    }

    fn loaded(&mut self, inv: &s04::Inventory, export: Export, caller: Definition,
        instance: Key, evidence: Vec<Origin>) {
        let (image, number) = export;
        let (module, index) = caller;
        let f = &inv.modules[&module][index];
        let mut origins = evidence;
        origins.push(Origin::Object(module, f.span.clone()));
        origins.push(Origin::Object(image, inv.libraries[&image].symbols[number].span.clone()));
        self.projection.records.push(Record {
            table: "loaded",
            values: vec![instance, function(inv.target, module, index), library(inv.target, image)],
            origins,
        });
    }
}

/// Same independent symbolizer receipt used by S04 handles.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    target: Id,
    library: Id,
    address: u64,
    module: Id,
    subprogram: usize,
}

/// A successful binding observed by the loader, not a list of mapped files.
/// The event names both sides, the relocated address and load generation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolution {
    target: Id,
    caller: Id,
    declaration: usize,
    library: Id,
    symbol: usize,
    address: u64,
    bias: u64,
    generation: Nat,
}

fn instance(target: Id, report: &Report, event: &EventKey, generation: &Nat) -> Key {
    let h = report.header();
    key("native-instance", target, &[
        &h.build.to_string(), &h.deployment.to_string(), &event.run.to_string(),
        &event.instance.to_string(), &event.attempt.to_string(), &generation.to_string(),
    ])
}

/// Host authorizes the target and each producer separately for the stated
/// role. One call covers a single build and deployment. Nonmatches are gaps.
pub fn collect(
    target: &s04::Target, objects: &BTreeMap<Id, Vec<u8>>,
    mappings: &[Report], bindings: &[Report],
    mut authorize: impl FnMut(Role, &Report) -> bool,
) -> Result<Projection, Error> {
    if mappings.len() > 16384 || bindings.len() > 65536 { return Err(Error::Limit); }
    let inv = s04::extract(target, objects).map_err(Error::Artifact)?;
    let mut out = extract(&inv, objects);
    let scope = bindings.first().or_else(|| mappings.first()).map(Report::header);
    let mut debug = BTreeMap::new();
    let mut budget = 16 * 1024 * 1024usize;
    let mut events = BTreeSet::new();
    let mut instances = BTreeMap::new();
    for (role, reports) in [(Role::Debugger, mappings), (Role::Loader, bindings)] {
        for report in reports {
            if !authorize(role, report) { return Err(Error::Unauthorized); }
            let header = report.header();
            if scope.is_some_and(|h| h.build != header.build || h.deployment != header.deployment) {
                return Err(Error::Scope);
            }
            budget = budget.checked_sub(report.excerpt().len()).ok_or(Error::Limit)?;
            if report.excerpt().len() > 8192 { return Err(Error::Limit); }
            if role == Role::Debugger {
                let map: Mapping = report.declaration().map_err(|_| Error::Scope)?;
                if map.target != target.id { return Err(Error::Scope); }
                debug.entry((map.library, map.address)).and_modify(|v| *v = None)
                    .or_insert(Some((map.module, map.subprogram, report)));
                continue;
            }
            let Kind::Event(event) = &header.kind else { return Err(Error::Scope) };
            if !events.insert(event.clone()) { return Err(Error::Conflict); }
            let r: Resolution = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Scope)?;
            if r.target != target.id { return Err(Error::Scope); }
            let caller = (r.caller, r.declaration);
            let export = (r.library, r.symbol);
            let valid = inv.callers.contains(&r.caller) && out.definitions.contains_key(&export)
                && inv.modules.get(&r.caller).and_then(|m| m.get(r.declaration)).is_some_and(|f| {
                    let s = &inv.libraries[&r.library].symbols[r.symbol];
                    !f.definition && f.visible && f.symbol.as_bytes() == s.name.as_slice()
                        && r.address.checked_sub(r.bias) == Some(s.address)
                });
            if !valid {
                out.projection.unresolved.insert(Gap::Load(event.clone()));
                continue;
            }
            let id = instance(inv.target, report, event, &r.generation);
            if instances.insert((id.clone(), caller), export).is_some_and(|old| old != export) {
                return Err(Error::Conflict);
            }
            out.loaded(&inv, export, caller, id, vec![Origin::Report(report.clone())]);
        }
    }
    for (&(image, number), &(module, index)) in &out.definitions.clone() {
        let address = inv.libraries[&image].symbols[number].address;
        if let Some(Some((origin, start, source))) = debug.get(&(image, address)) {
            if *origin == module && inv.modules[&module][index].debug.as_ref().is_some_and(|s| s.start == *start) {
                out.debug(&inv, (image, number), (module, index), source);
            }
        }
    }
    Ok(out.projection)
}

/// Replay S07 directly. Only a witnessed resolution for a live generation
/// contributes loaded. An extension body entry does not manufacture R31.
pub fn plugins(
    inputs: &verify::Inputs<'_, '_>, authorize: impl FnMut(&Report) -> bool,
) -> Result<(Projection, verify::Checked), Error> {
    let checked = verify::check(inputs, authorize).map_err(Error::Plugin)?;
    let inv = &checked.discovery.inventory;
    let mut out = extract(inv, inputs.objects);
    let mut mapped = BTreeSet::new();
    for (key, link) in &checked.links {
        let export = (link.image, link.symbol);
        if out.definitions.get(&export) != Some(&link.implementation) {
            out.projection.unresolved.insert(Gap::Load(key.clone()));
            continue;
        }
        let load = &checked.replay.reports[&link.loaded];
        let resolution = &checked.replay.reports[key];
        let id = instance(inv.target, load, &link.loaded, &link.loaded.sequence);
        out.loaded(inv, export, (link.caller, link.declaration), id,
            vec![Origin::Report(load.clone()), Origin::Report(resolution.clone())]);
        if mapped.insert(export) {
            out.debug(inv, export, link.implementation, &checked.declarations[link.mapping]);
        }
    }
    for event in checked.unresolved.keys() {
        out.projection.unresolved.insert(Gap::Load(event.clone()));
    }
    Ok((out.projection, checked))
}
