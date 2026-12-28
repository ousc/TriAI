//! Independent S07 replay. Symbol binding and dispatch have different
//! witnesses; neither an agent proposal nor a completed load proves either.
use super::{
    Discovery, Id, Layout, discover,
    registration::{self, Registrations, dispatch::Slot},
    s04::{self, abi::{Analysis, Signature}},
};
use crate::{
    production::s03::rebind::Bound,
    runtime::{EventKey, Report},
    workspace::frozen::Frozen,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use triai_core::package::Nat;

/// Actual loader observation, accepted only while this exact load is ready.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resolved {
    pub load: Nat,
    pub instance: u64,
    pub image: Id,
    pub caller: Id,
    pub opening: usize,
    probe: usize,
    declaration: usize,
    symbol: usize,
    bias: u64,
    address: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    target: Id,
    fact: Fact,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Fact {
    Debug { image: Id, address: u64, module: Id, definition: usize },
    Registry {
        load: EventKey, package: Id, occurrence: Nat, registry: Id,
        key: String, factory: Id, image: Id,
    },
    Interface { slot: Slot, declaration: usize },
}

#[derive(Debug)]
pub enum Error {
    Discovery(super::Error),
    Replay(registration::Error),
    Unauthorized,
    Scope,
    Limit,
}

pub struct Inputs<'a, 'b> {
    pub frozen: &'a Frozen,
    pub cmake: &'a str,
    pub flags: &'a BTreeMap<String, bool>,
    pub layout: &'a Layout,
    pub target: &'a s04::Target,
    pub objects: &'a BTreeMap<Id, Vec<u8>>,
    pub generated: &'a Bound<'b>,
    pub events: &'a [Report],
    pub declarations: &'a [Report],
}

#[derive(Debug)]
pub struct Link {
    pub loaded: EventKey,
    pub image: Id,
    pub caller: Id,
    pub declaration: usize,
    pub symbol: usize,
    pub implementation: (Id, usize),
    pub mapping: usize,
}

#[derive(Debug)]
pub struct Execution {
    pub registration: EventKey,
    pub constructed: EventKey,
    pub binding: EventKey,
    pub registry_report: usize,
    pub interface_report: usize,
    pub implementation: (Id, usize),
}

#[derive(Debug)]
pub struct Checked {
    pub discovery: Discovery,
    pub replay: Registrations,
    pub declarations: Vec<Report>,
    /// R31 witnesses by observation, never a permanent flag on the image.
    pub links: BTreeMap<EventKey, Link>,
    pub executions: BTreeMap<EventKey, Execution>,
    pub unresolved: BTreeMap<EventKey, Gap>,
}

#[derive(Debug, Clone, Copy)]
pub enum Gap { Lookup, DebugOrigin, Signature, Registry, Interface }

fn compatible(a: &Signature, b: &Signature) -> bool {
    !a.variadic && !b.variadic && a.direct_result == b.direct_result
        && a.slots.len() == b.slots.len()
        && a.slots.iter().zip(&b.slots).all(|(x, y)| {
            x.formal == y.formal && x.input == y.input && x.passing == y.passing
                && x.representation == y.representation && x.pointee == y.pointee
                && x.required_alignment == y.required_alignment && x.register == y.register
        })
}

#[derive(Default)]
struct Signatures(BTreeMap<Id, Option<Analysis>>);

impl Signatures {
    fn check(
        &mut self, discovery: &Discovery, objects: &BTreeMap<Id, Vec<u8>>,
        caller: (Id, usize), body: (Id, usize),
    ) -> Option<()> {
        let inventory = &discovery.inventory;
        let a = inventory.modules.get(&caller.0)?.get(caller.1)?;
        let b = inventory.modules.get(&body.0)?.get(body.1)?;
        if !inventory.callers.contains(&caller.0) || a.definition || !a.visible || !b.definition
            || a.convention != b.convention {
            return None;
        }
        for id in [caller.0, body.0] {
            self.0.entry(id).or_insert_with(|| inventory.abi(id, objects).ok());
        }
        let left = self.0[&caller.0].as_ref()?.signatures.get(caller.1)?.as_ref().ok()?;
        let right = self.0[&body.0].as_ref()?.signatures.get(body.1)?.as_ref().ok()?;
        compatible(left, right).then_some(())
    }
}

type DebugMap = BTreeMap<(Id, u64), Option<(Id, usize, usize)>>;
type Owners = BTreeMap<(EventKey, Id, Nat), Option<(Id, String, Id, Id, usize)>>;

#[derive(Default)]
struct Evidence {
    debug: DebugMap,
    owners: Owners,
    interfaces: BTreeMap<Slot, Option<(usize, usize)>>,
}

fn unique<K: Ord, V>(map: &mut BTreeMap<K, Option<V>>, key: K, value: V) {
    map.entry(key).and_modify(|v| *v = None).or_insert(Some(value));
}

fn declarations(
    input: &Inputs<'_, '_>, authorize: &mut impl FnMut(&Report) -> bool,
) -> Result<Evidence, Error> {
    if input.declarations.len() > 16384 { return Err(Error::Limit); }
    let mut evidence = Evidence::default();
    for (i, report) in input.declarations.iter().enumerate() {
        if !authorize(report) { return Err(Error::Unauthorized); }
        if report.excerpt().len() > 8192 { return Err(Error::Limit); }
        let info: Declaration = report.declaration().map_err(|_| Error::Scope)?;
        if info.target != input.target.id || input.events.first().is_some_and(|first| {
            first.header().build != report.header().build
                || first.header().deployment != report.header().deployment
        }) {
            return Err(Error::Scope);
        }
        match info.fact {
            Fact::Debug { image, address, module, definition } => {
                unique(&mut evidence.debug, (image, address), (module, definition, i));
            }
            Fact::Registry { load, package, occurrence, registry, key, factory, image } => {
                unique(&mut evidence.owners, (load, package, occurrence), (registry, key, factory, image, i));
            }
            Fact::Interface { slot, declaration } => {
                unique(&mut evidence.interfaces, slot, (declaration, i));
            }
        }
    }
    Ok(evidence)
}

/// The host authenticates each original recorder, debugger, registry and
/// interface report for its specific role. Recompute on corrected streams:
/// an unload before lookup/use invalidates the replay, including stale links.
pub fn check(
    input: &Inputs<'_, '_>, mut authorize: impl FnMut(&Report) -> bool,
) -> Result<Checked, Error> {
    let discovery = discover(input.frozen, input.cmake, input.flags, input.layout,
        input.target, input.objects).map_err(Error::Discovery)?;
    let replay = discovery.registrations(input.objects, input.generated, input.events, &mut authorize)
        .map_err(Error::Replay)?;
    let evidence = declarations(input, &mut authorize)?;
    let mut signatures = Signatures::default();
    let mut unresolved = BTreeMap::new();
    let mut links = BTreeMap::new();
    let mut executions = BTreeMap::new();
    let mut probes = BTreeMap::new();
    for probe in &discovery.probes {
        let opening = &discovery.openings[probe.opening];
        unique(&mut probes, (probe.site.module, opening.site.bytes.start, probe.site.bytes.start), probe);
    }
    for (event, (loaded, binding)) in &replay.resolutions {
        let caller = (binding.caller, binding.declaration);
        let Some(probe) = probes.get(&(caller.0, binding.opening, binding.probe)).copied().flatten() else {
            unresolved.insert(event.clone(), Gap::Lookup);
            continue;
        };
        let library = &discovery.inventory.libraries[&binding.image];
        let Some(symbol) = library.symbols.get(binding.symbol).filter(|symbol| {
            symbol.executable && binding.address.checked_sub(binding.bias) == Some(symbol.address)
                && probe.exports.binary_search(&binding.symbol).is_ok()
                && discovery.inventory.modules[&caller.0].get(caller.1)
                    .is_some_and(|f| f.symbol.as_bytes() == symbol.name.as_slice())
        }) else {
            unresolved.insert(event.clone(), Gap::Lookup);
            continue;
        };
        let Some((module, definition, mapping)) = evidence.debug.get(&(binding.image, symbol.address))
            .copied().flatten().filter(|&(module, definition, _)| {
                library.candidates.get(&binding.symbol).is_some_and(|defs| {
                    defs.binary_search(&(module, definition)).is_ok()
                })
            }) else {
                unresolved.insert(event.clone(), Gap::DebugOrigin);
                continue;
            };
        if signatures.check(&discovery, input.objects, caller, (module, definition)).is_none() {
            unresolved.insert(event.clone(), Gap::Signature);
            continue;
        }
        links.insert(event.clone(), Link {
            loaded: loaded.clone(), image: binding.image, caller: caller.0, declaration: caller.1,
            symbol: binding.symbol, implementation: (module, definition), mapping,
        });
    }
    for (event, call) in &replay.extensions.invocations {
        let attempt = &replay.extensions.attempts[&call.constructed];
        let owner = (attempt.load.clone(), attempt.package, attempt.occurrence.clone());
        let Some((registry, key, factory, image, report)) = evidence.owners.get(&owner).and_then(Option::as_ref)
            else { unresolved.insert(event.clone(), Gap::Registry); continue };
        if *registry != attempt.registry || *key != attempt.key || *factory != attempt.factory
            || *image != attempt.image {
            unresolved.insert(event.clone(), Gap::Registry);
            continue;
        }
        let Some((declaration, interface_report)) = evidence.interfaces.get(&call.slot).copied().flatten()
            else { unresolved.insert(event.clone(), Gap::Interface); continue };
        let body = (call.module, call.definition);
        if signatures.check(&discovery, input.objects, (call.slot.caller, declaration), body).is_none() {
            unresolved.insert(event.clone(), Gap::Signature);
            continue;
        }
        executions.insert(event.clone(), Execution {
            registration: attempt.registration.clone(), constructed: call.constructed.clone(),
            binding: call.binding.clone(), registry_report: *report,
            interface_report, implementation: body,
        });
    }
    Ok(Checked { discovery, replay, declarations: input.declarations.to_vec(), links, executions, unresolved })
}
