//! Reconstruct a single binding from authenticated inputs. A closed observation
//! applies to this invocation only. It never creates a static relation.
use super::{
    dispatch::{self, Conversion, Member},
    lifecycle::{self, Action, History, Reference},
    names::{self, Layer, Rank, Search},
    Error, EventKey, Nat, Report,
};
use crate::syntax::Parsed;
use std::{collections::BTreeSet, ops::Range, sync::atomic::AtomicBool};
use triai_core::{
    interpreter::{Evaluator, RequestError},
    package::{EvidenceVerifier, Package},
    plan::Plan,
};

pub struct Lookup<'a> {
    pub parsed: &'a Parsed,
    pub expression: Range<usize>,
    pub inventory: &'a Report,
}

/// Independent loader/bridge records, not claims made by the name resolver.
/// Scope order includes empty scopes. Effects include all aliases capable of
/// modifying the property through the invocation, in recorder order.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub receiver: Reference,
    pub site: String,
    pub property: String,
    pub binding: EventKey,
    pub loader: Order,
    pub members: Order,
    pub writes: Option<Vec<EventKey>>,
    pub hooks: Option<Vec<EventKey>>,
    pub arguments: Vec<Conversion>,
    pub result: Option<Conversion>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub owner: String,
    /// Loaded export version, distinct from the source expression revision.
    pub module_revision: String,
    pub loaded: EventKey,
    pub scopes: Vec<(Layer, String)>,
}

pub trait Authority {
    fn event(&self, report: &Report) -> bool;
    /// Authenticate both syntax revisions, ordered inventories, export
    /// revision and the independent conversion contract for this invocation.
    /// Missing coverage for writes or interception must be returned as None.
    fn receipt(&self, invocation: &EventKey, loader: &Lookup<'_>, members: &Lookup<'_>)
        -> Option<Receipt>;
    fn immutable(&self, parsed: &Parsed, usage: Range<usize>) -> Option<Range<usize>>;
}

fn replay(input: &Lookup<'_>, order: &Order, receiver: &Reference, loader: bool,
    host: &impl Authority) -> Result<Search, Error>
{
    let header = input.inventory.header();
    if header.build != receiver.build || header.deployment != receiver.deployment {
        return Err(Error::Stream);
    }
    let slice = names::fold(input.parsed, input.expression.clone(),
        |usage| host.immutable(input.parsed, usage))?;
    let search = names::search(slice, &order.owner, input.inventory, |report, owner, version| {
        std::ptr::eq(report, input.inventory) && owner == order.owner
            && version == input.parsed.version() && order.module_revision == receiver.revision
            && order.loaded == receiver.loaded
    })?;
    if matches!(search.scopes[0].layer, Layer::Alias | Layer::Root) != loader
        || search.scopes.iter().map(|s| (s.layer, &s.identity))
            .ne(order.scopes.iter().map(|(layer, id)| (*layer, id)))
    {
        return Err(Error::Stream);
    }
    Ok(search)
}

/// Every abstract branch must resolve. A peer tie remains uncertain even if
/// both entries spell the same function ID.
fn winners(search: &Search) -> (BTreeSet<String>, bool) {
    let mut targets = BTreeSet::new();
    let mut closed = !search.slice.limited && !search.paths.is_empty()
        && search.scopes.iter().all(|s| s.complete);
    for path in &search.paths {
        let mut first = 0;
        for visit in path {
            for hit in &visit.hits {
                match hit.rank {
                    Rank::Shadowed => continue,
                    Rank::Possible => closed = false,
                    Rank::First => first += 1,
                }
                let target = &search.scopes[visit.scope].entries[hit.entry].target;
                if !targets.contains(target) { targets.insert(target.clone()); }
            }
        }
        closed &= first == 1;
    }
    (targets, closed)
}

pub struct Checked {
    pub(super) history: History,
    pub(super) receipt: Receipt,
    pub(super) invocation: EventKey,
    pub(super) loader: Search,
    pub(super) members: Search,
    candidates: BTreeSet<String>,
    closed: bool,
}

impl Checked {
    pub fn history(&self) -> &History { &self.history }
    pub fn invocation(&self) -> &EventKey { &self.invocation }
    pub fn receipt(&self) -> &Receipt { &self.receipt }
    pub fn loader(&self) -> &Search { &self.loader }
    pub fn members(&self) -> &Search { &self.members }
    pub fn candidates(&self) -> &BTreeSet<String> { &self.candidates }
    pub fn unique_in_context(&self) -> Option<&str> {
        if self.closed { self.candidates.first().map(String::as_str) } else { None }
    }
}

pub fn check(events: &[Report], invocation: &EventKey, module: Lookup<'_>,
    property: Lookup<'_>, host: &impl Authority) -> Result<Checked, Error>
{
    let history = lifecycle::collect(events, |r| host.event(r))?;
    let trace = dispatch::trace(&history)?;
    let call = trace.calls.iter().find(|c| c.invoked == invocation).ok_or(Error::Lifecycle)?;
    let receipt = host.receipt(invocation, &module, &property).ok_or(Error::Unauthorized)?;
    let r = &receipt.receiver;
    if call.receiver != r || call.binding != &receipt.binding || call.site != receipt.site
        || call.property != receipt.property
        || call.arguments.iter().map(|(_, value)| *value).ne(receipt.arguments.iter())
        || call.result.map(|(_, value)| value) != receipt.result.as_ref()
    {
        return Err(Error::Stream);
    }
    let loader = replay(&module, &receipt.loader, r, true, host)?;
    let members = replay(&property, &receipt.members, r, false, host)?;
    if !members.slice.cases.iter().any(|case| case.pattern.accepts(call.property)) {
        return Err(Error::Stream);
    }
    let (modules, complete_modules) = winners(&loader);
    let (mut candidates, complete_members) = winners(&members);
    if complete_modules && !modules.contains(&r.module) {
        return Err(Error::Stream);
    }
    let mut writes = Vec::new();
    let mut hooks = Vec::new();
    for (key, owner) in history.uses() {
        if key.sequence > invocation.sequence || owner != Some(r) { continue; }
        if let Action::Member { operation, .. } = &history.events()[key].action {
            match operation {
                Member::Write { property, .. } if property == call.property => writes.push(key.clone()),
                Member::Intervene { property, .. }
                    if property.as_deref().is_none_or(|p| p == call.property) => hooks.push(key.clone()),
                _ => {}
            }
        }
    }
    let covered = receipt.writes.as_ref() == Some(&writes)
        && receipt.hooks.as_ref() == Some(&hooks) && hooks.is_empty();
    let agrees = call.targets.len() == 1 && call.targets.iter().all(|id| candidates.contains(*id));
    candidates.extend(call.targets.iter().map(|id| (*id).to_owned()));
    let closed = complete_modules && modules.len() == 1 && complete_members && agrees
        && candidates.len() == 1 && covered && !call.open && trace.gaps.is_empty()
        && call.result.is_some() && history.current(r);
    Ok(Checked { history, receipt, invocation: invocation.clone(), loader, members,
        candidates, closed })
}

/// Declaration identity is independent of the implementation reached via
/// dispatch. A foreign declaration may also be a distinct bridge symbol.
#[derive(serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coordinates {
    pub target: Nat,
    pub reference: Nat,
    pub declaration: Nat,
    pub site: Nat,
    pub implementation: Nat,
    /// Instance, foreign declaration and native implementation.
    pub foreign: Option<[Nat; 3]>,
}

pub trait Archive: EvidenceVerifier {
    /// Bind every coordinate (including whether this crosses a language
    /// boundary) to the exact observed context and authorized package.
    fn binds(&self, checked: &Checked, package: &Package, keys: &Coordinates) -> bool;
}

#[derive(Debug)]
pub enum Failure { Unauthorized, Archive, Query(RequestError) }

pub struct Relations {
    pub binding: bool,
    pub dispatch: bool,
    pub foreign: Option<bool>,
}

/// Evaluate the three predicates independently. R18 is membership in a
/// possible target set. Even three successes do not certify uniqueness.
pub fn relations(checked: &Checked, package: &Package, keys: &Coordinates,
    host: &impl Archive, budget: usize, cancel: &AtomicBool) -> Result<Relations, Failure>
{
    if !host.binds(checked, package, keys) { return Err(Failure::Unauthorized); }
    package.verify_evidence(host).map_err(|_| Failure::Archive)?;
    let plan = Plan::embedded().map_err(|_| Failure::Archive)?;
    let eval = Evaluator::new(&plan, &package.ids, &package.rows, budget)
        .map_err(|e| Failure::Query(RequestError::Evaluation(e)))?.with_cancellation(cancel);
    let ask = |rule: &str, args: &[Nat]| eval.member(rule, args).map_err(Failure::Query);
    Ok(Relations {
        binding: ask("R10", &[keys.target.clone(), keys.reference.clone(), keys.declaration.clone()])?,
        dispatch: ask("R18", &[keys.target.clone(), keys.site.clone(), keys.implementation.clone()])?,
        foreign: keys.foreign.as_ref().map(|args| ask("R31", args)).transpose()?,
    })
}
