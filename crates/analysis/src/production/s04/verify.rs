//! Independent replay for S04. The loader must provide its complete ordered
//! lookup scope and the recorder its complete access footprint. Neither an
//! Agent response nor a static candidate is accepted as a witness.
use super::{
    abi::{self, Action, Layout, Passing, Shape, Signature},
    handles::{self, Recovery, Site}, Error, Function, Id, Inventory, Result, Target,
};
use crate::runtime::{EventKey, Report};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

/// A complete access at the indicated formal. Sequence numbers are in the
/// binding recorder's domain. The interval of validity is [begin,end).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Access {
    formal: usize,
    base: u64,
    extent: u64,
    address: u64,
    length: u64,
    begin: Nat,
    end: Nat,
    mode: Mode,
    representation: String,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all="snake_case")]
enum Mode { Read, Copy, Return }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lookup {
    target: Id,
    site: Site,
    at: EventKey,
    /// Load event identities in search order, not sorted by load time.
    search: Vec<Nat>,
    accesses: Vec<Access>,
}

pub(super) fn search_order(report: &Report, site: &Site) -> Result<(EventKey, Vec<Nat>)> {
    if report.excerpt().len() > 65536 { return Err(Error::Limit); }
    let lookup: Lookup = report.declaration().map_err(|_| Error::Invalid)?;
    if &lookup.site != site { return Err(Error::Invalid); }
    Ok((lookup.at, lookup.search))
}

pub struct Verified {
    recovery: Recovery,
    binding: usize,
    lookup: Report,
}

impl Verified {
    pub fn recovery(&self) -> &Recovery { &self.recovery }
    pub fn binding(&self) -> &handles::Binding { &self.recovery.bindings[self.binding] }
    pub fn lookup(&self) -> &Report { &self.lookup }
}

// Restrict replay to the default ELF first-definition policy. Unknown image,
// duplicate definition, ambiguous version, protected or weak winner => unresolved.
fn loader(inv: &Inventory, recovery: &Recovery, binding: &handles::Binding,
    images: BTreeMap<Nat,Id>, order: &[Nat]) -> Result<()>
{
    let name = &inv.modules[&recovery.site.module][recovery.declaration].symbol;
    let selected = &recovery.candidates[binding.candidate];
    if order.len() != images.len() || order.iter().collect::<BTreeSet<_>>().len() != order.len()
        || order.iter().any(|s| images.get(s).is_none_or(|id| !inv.libraries.contains_key(id)))
    { return Err(Error::Missing); }
    let mut scanned = BTreeSet::new();
    for seq in order {
        let image = images[seq];
        if !scanned.insert(image) { continue; }
        let mut exports = inv.libraries[&image].symbols.iter().enumerate()
            .filter(|(_,s)| s.name == name.as_bytes() && !s.version_hidden
                && matches!(s.visibility,0|3) && s.binding != 0
                && s.defined);
        let Some((n,symbol)) = exports.next() else { continue };
        if exports.next().is_some() || symbol.kind != 2 || !symbol.executable
            || symbol.visibility != 0 || symbol.binding != 1
        { return Err(Error::Unsupported); }
        if image != selected.library || n != selected.symbol || &binding.loaded.sequence != seq {
            return Err(Error::Invalid);
        }
        return Ok(());
    }
    Err(Error::Missing)
}

// The deployment subset requires exactly the same ABI attributes at the
// call, external declaration and definition. Strip only the final operand.
fn parameters(f: &Function) -> Result<Vec<&str>> {
    let mut parts = abi::split(&f.parameters)?;
    for p in &mut parts {
        if let Some((ty,name)) = (*p).rsplit_once(' ') {
            if name.starts_with('%') { *p = ty.trim_end(); }
        }
    }
    Ok(parts)
}

fn callsite(line: &str, decl: &Function, body: &Function) -> Result<()> {
    if decl.convention != "ccc" || body.convention != decl.convention || body.result != decl.result
        || body.symbol != decl.symbol || !body.definition || body.debug.is_none()
    { return Err(Error::Unsupported); }
    let declaration = parameters(decl)?;
    if declaration != parameters(body)? { return Err(Error::Invalid); }
    let instruction = line.split(';').next().ok_or(Error::Missing)?.trim();
    let rhs = instruction.split_once(" = ").map_or(instruction, |(_,s)| s);
    let prefix = format!("call {} @{}(", decl.result, decl.symbol);
    let rest = rhs.strip_prefix(prefix.as_str()).ok_or(Error::Unsupported)?;
    let (raw,suffix) = rest.rsplit_once(')').ok_or(Error::Invalid)?;
    if !suffix.is_empty() && !suffix.starts_with(", !dbg !") { return Err(Error::Unsupported); }
    let actual = abi::split(raw)?;
    if actual.len() != declaration.len() { return Err(Error::Invalid); }
    for (arg,formal) in actual.into_iter().zip(declaration) {
        let (ty,value) = arg.rsplit_once(' ').ok_or(Error::Invalid)?;
        if ty != formal || value.is_empty() || matches!(value,"undef"|"poison"|"null")
            || !(value.starts_with('%') || value.starts_with('@') || value.parse::<i128>().is_ok())
        { return Err(Error::Unsupported); }
    }
    Ok(())
}

// A read may reference one complete, naturally aligned scalar leaf. This
// helper is never used for byval copies or the return buffer.
fn scalar(layout: &Layout, offset: usize) -> Option<&Layout> {
    match &layout.shape {
        Shape::Array(count, item) if item.size != 0 && offset/item.size < *count =>
            scalar(item,offset%item.size),
        Shape::Record(fields) => fields.iter().find_map(|(start,field)| {
            let inner = offset.checked_sub(*start)?;
            if inner < field.size { scalar(field,inner) } else { None }
        }),
        Shape::Scalar(_) if offset == 0 => Some(layout),
        _ => None,
    }
}

fn layouts(a: &Signature, b: &Signature, observation: &Lookup) -> Result<()> {
    if a.variadic || b.variadic || a.slots.len() != b.slots.len() ||
        a.direct_result != b.direct_result { return Err(Error::Invalid); }
    let mut regions = Vec::new();
    let mut accesses = observation.accesses.iter();
    for (x,y) in a.slots.iter().zip(&b.slots) {
        if x.formal != y.formal || x.input != y.input || x.passing != y.passing
            || x.register != y.register || x.required_alignment != y.required_alignment
            || x.representation != y.representation || x.pointee != y.pointee
        { return Err(Error::Invalid); }
        if x.passing == Passing::Value { continue; }
        let object = x.pointee.as_ref().ok_or(Error::Unsupported)?;
        let access = accesses.next().ok_or(Error::Missing)?;
        let end = access.base.checked_add(access.extent).ok_or(Error::Invalid)?;
        let limit = access.address.checked_add(access.length).ok_or(Error::Invalid)?;
        let align = object.alignment.max(x.required_alignment.unwrap_or(1));
        if access.formal != x.formal || access.base == 0 || access.base % align as u64 != 0
            || access.extent < object.size as u64 || access.length == 0
            || access.address < access.base || limit > end
            || access.begin > observation.at.sequence || observation.at.sequence >= access.end
        { return Err(Error::Invalid); }
        match x.passing {
            Passing::Address => {
                let offset = usize::try_from(access.address-access.base).map_err(|_| Error::Invalid)?;
                let leaf = scalar(object,offset).ok_or(Error::Unsupported)?;
                let Shape::Scalar(ty) = &leaf.shape else { return Err(Error::Invalid) };
                if access.mode != Mode::Read || &access.representation != ty
                    || access.address % leaf.alignment as u64 != 0 || access.length != leaf.size as u64
                { return Err(Error::Invalid); }
            }
            Passing::ByVal | Passing::ReturnBuffer => {
                let mode = if x.passing == Passing::ByVal { Mode::Copy } else { Mode::Return };
                if access.mode != mode || access.representation != "object"
                    || access.address != access.base || access.length != object.size as u64
                { return Err(Error::Invalid); }
            }
            Passing::Value => return Err(Error::Invalid),
        }
        regions.push((access.base,end));
    }
    regions.sort_unstable();
    if accesses.next().is_some() || regions.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err(Error::Invalid);
    }
    Ok(())
}

/// The host authenticates the recorder, debugger and loader separately, including
/// the complete scope of the lookup and the memory generations at bind time.
/// This yields a binding only. It does not assert that control reached the body.
pub fn binding(target: &Target, objects: &BTreeMap<Id,Vec<u8>>, events: &[Report],
    mappings: &[Report], lookup: &Report, mut authorize: impl FnMut(&Report)->bool)
    -> Result<Verified>
{
    if !authorize(lookup) { return Err(Error::Unauthorized); }
    if lookup.excerpt().len() > 65536 { return Err(Error::Limit); }
    let witness: Lookup = lookup.declaration().map_err(|_| Error::Invalid)?;
    if witness.target != target.id { return Err(Error::Invalid); }
    let recovery = handles::recover(target,objects,witness.site.clone(),events,mappings,&mut authorize)?;
    let index = recovery.bindings.iter().position(|b| b.at == witness.at).ok_or(Error::Missing)?;
    let binding = &recovery.bindings[index];
    let header = recovery.events[&binding.at].header();
    if lookup.header().build != header.build || lookup.header().deployment != header.deployment {
        return Err(Error::Invalid);
    }
    let inv = super::extract(target,objects)?;
    let images = handles::loaded_images(target.id,events,&binding.at,&mut authorize)?;
    loader(&inv,&recovery,binding,images,&witness.search)?;
    let selected = &recovery.candidates[binding.candidate];
    let caller = witness.site.module;
    let source = inv.abi(caller,objects)?;
    let dest = inv.abi(selected.implementation,objects)?;
    let functions = &inv.modules[&selected.implementation];
    let body = functions.iter().position(|f| f.span.start == selected.definition)
        .ok_or(Error::Missing)?;
    let step = source.steps.iter().find(|s| s.span.start == witness.site.offset)
        .ok_or(Error::Missing)?;
    let line = std::str::from_utf8(&objects[&caller][step.span.clone()]).map_err(|_| Error::Invalid)?;
    callsite(line,&inv.modules[&caller][recovery.declaration],&functions[body])?;
    layouts(source.signatures[recovery.declaration].as_ref().map_err(|&e| e)?,
        dest.signatures[body].as_ref().map_err(|&e| e)?, &witness)?;
    Ok(Verified { recovery, binding:index, lookup:lookup.clone() })
}

/// Independent recorder's serialized history for a single cell generation.
/// The host accepts only complete, synchronized histories with no racing
/// writers outside this module. A write's IR offset alone supplies no order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    target: Id,
    module: Id,
    call: usize,
    read: usize,
    generation: EventKey,
    writes: Vec<(Nat,usize)>,
    /// Observed branches not taken before this read. Absence of a write
    /// from the history alone is not evidence that its branch was skipped.
    skipped: Vec<usize>,
    observed: Nat,
    destroyed: Nat,
}

pub(super) fn slot_site(report: &Report) -> Result<(Id,usize)> {
    if report.excerpt().len() > 65536 { return Err(Error::Limit); }
    let h: History = report.declaration().map_err(|_| Error::Invalid)?;
    Ok((h.module,h.call))
}

pub struct Selection {
    pub generation: EventKey,
    pub cell: abi::Cell,
    pub write: usize,
    pub symbol: String,
    pub evidence: Report,
}

/// Recompute a possible function-table selection separately from direct
/// linkage. A selected address does not establish a loaded implementation.
pub fn slot(target: &Target, objects: &BTreeMap<Id,Vec<u8>>, history: &Report,
    authorize: impl FnOnce(&Report)->bool) -> Result<Selection>
{
    if !authorize(history) { return Err(Error::Unauthorized); }
    if history.excerpt().len() > 65536 { return Err(Error::Limit); }
    let h: History = history.declaration().map_err(|_| Error::Invalid)?;
    if h.target != target.id || h.observed >= h.destroyed { return Err(Error::Invalid); }
    let inv = super::extract(target,objects)?;
    let ir = inv.abi(h.module,objects)?;
    let call = ir.steps.iter().find(|s| s.span.start == h.call).ok_or(Error::Missing)?;
    let Action::Indirect { read } = &call.action else { return Err(Error::Unsupported) };
    let source = &ir.steps[*read];
    if source.span.start != h.read || source.function != call.function { return Err(Error::Invalid); }
    let Action::Read { cell } = &source.action else { return Err(Error::Invalid) };
    let mut possible = BTreeMap::new();
    let mut initial = None;
    for &step in ir.initializers(*read).ok_or(Error::Missing)? {
        let writer = &ir.steps[step];
        let Action::Initialize { cell:dest, value } = &writer.action else { return Err(Error::Invalid) };
        if dest != cell || possible.insert(writer.span.start,value).is_some() {
            return Err(Error::Invalid);
        }
        if writer.function.is_none() && initial.replace(writer.span.start).is_some() {
            return Err(Error::Invalid);
        }
    }
    let mut last = &h.generation.sequence;
    let mut selected = None;
    let mut covered = BTreeSet::new();
    for (sequence,offset) in &h.writes {
        if sequence <= last || sequence >= &h.observed { return Err(Error::Invalid); }
        if let Some(global) = initial {
            if (*offset == global) != selected.is_none() { return Err(Error::Invalid); }
        }
        last = sequence;
        selected = Some((*offset,*possible.get(offset).ok_or(Error::Invalid)?));
        covered.insert(*offset);
    }
    for &offset in &h.skipped {
        if !possible.contains_key(&offset) || !covered.insert(offset) {
            return Err(Error::Invalid);
        }
    }
    if covered.len() != possible.len() { return Err(Error::Missing); }
    let (write,value) = selected.ok_or(Error::Missing)?;
    let name = value.strip_prefix('@').ok_or(Error::Unsupported)?;
    if inv.modules[&h.module].iter().filter(|f| f.symbol == name).count() != 1 {
        return Err(Error::Missing);
    }
    Ok(Selection { generation:h.generation, cell:cell.clone(), write, symbol:name.to_owned(),
        evidence:history.clone() })
}
