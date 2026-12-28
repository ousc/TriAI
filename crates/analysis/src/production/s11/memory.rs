//! Replay mappings at their original positions in the descriptor trace.
//! A mapping captures its resource at mmap, not when an access occurs.
use super::{Error, EventKey, Fd, Nat, Resource, Trace, fd};
use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Shared,
    Private,
    CopyOnWrite,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub mapping: EventKey,
    pub mode: Mode,
    pub resource: Resource,
    pub bytes: Range<u64>,
}

#[derive(Debug)]
pub struct Copy {
    /// Both lists describe the same length in transfer order. Segment
    /// boundaries can differ. Sources are observed before any writes.
    pub source: Vec<Region>,
    pub destination: Vec<Region>,
}

#[derive(Default, Debug)]
pub struct Operation {
    pub reads: Vec<Region>,
    pub writes: Vec<Region>,
    /// Page snapshots precede the explicit write, including a memcpy store.
    pub detached: Vec<Copy>,
    pub transfer: Option<Copy>,
}

pub struct Memory<'a> {
    pub trace: &'a Trace,
    pub page_size: u64,
    pub operations: BTreeMap<EventKey, Operation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pointer {
    base: u64,
    displacement: i64,
}

impl Pointer {
    fn at(self) -> Result<u64, Error> {
        self.base.checked_add_signed(self.displacement).ok_or(Error::InvalidTrace)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Access {
    Read { pointer: Pointer, length: u64 },
    Write { pointer: Pointer, length: u64 },
    Copy { source: Pointer, destination: Pointer, length: u64 },
}

pub(super) enum Observation {
    Map {base: u64, len: u64, offset: u64, handle: Option<Fd>, mode: Mode,
        permissions: (bool, bool), replace: bool},
    Unmap(u64, u64),
    Protect(u64, u64, (bool, bool)),
    Load(u64, u64),
    Store(u64, u64),
    Modify(u64, u64),
    Copy {from: u64, to: u64, len: u64, overlap: bool},
}

/// Valgrind Lackey L/S/M records or an archived instrumentation record
/// retaining pointer arithmetic instead of just the final virtual address.
pub(super) fn access(line: &str) -> Result<Observation, Error> {
    if line.starts_with('{') {
        let op: Access = serde_json::from_str(line).map_err(|_| Error::InvalidTrace)?;
        return Ok(match op {
            Access::Read {pointer, length} => Observation::Load(pointer.at()?, length),
            Access::Write {pointer, length} => Observation::Store(pointer.at()?, length),
            Access::Copy {source, destination, length} => Observation::Copy {
                from: source.at()?, to: destination.at()?, len: length, overlap: true,
            },
        });
    }
    let (kind, operands) = line.split_once(' ').ok_or(Error::InvalidTrace)?;
    let (address, len) = operands.trim().split_once(',').ok_or(Error::InvalidTrace)?;
    let address = u64::from_str_radix(address, 16).map_err(|_| Error::InvalidTrace)?;
    let len = number(len)?;
    match kind {
        "L" => Ok(Observation::Load(address, len)),
        "S" => Ok(Observation::Store(address, len)),
        "M" => Ok(Observation::Modify(address, len)),
        _ => Err(Error::InvalidTrace),
    }
}

fn number(s: &str) -> Result<u64, Error> {
    match s.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => s.parse(),
    }.map_err(|_| Error::InvalidTrace)
}

fn permissions(s: &str) -> Result<(bool, bool), Error> {
    if s == "PROT_NONE" { return Ok((false, false)); }
    let mut rights = (false, false);
    for flag in s.split('|') {
        match flag {
            "PROT_READ" => rights.0 = true,
            "PROT_WRITE" => rights.1 = true,
            "PROT_EXEC" => {}
            _ => return Err(Error::Unsupported),
        }
    }
    Ok(rights)
}

pub(super) fn native(name: &str, args: &str, result: &str) -> Result<Observation, Error> {
    let parts: Vec<_> = args.split(',').map(str::trim).collect();
    match (name, parts.as_slice()) {
        ("mmap", [hint, len, prot, flags, handle, offset]) => {
            let base = number(result)?;
            let mut shared = None;
            let mut anonymous = false;
            let mut replace = false;
            for flag in flags.split('|') {
                match flag {
                    "MAP_SHARED" | "MAP_SHARED_VALIDATE" | "MAP_PRIVATE" if shared.is_none() =>
                        shared = Some(flag != "MAP_PRIVATE"),
                    "MAP_ANONYMOUS" | "MAP_ANON" => anonymous = true,
                    "MAP_FIXED" => replace = true,
                    "MAP_FIXED_NOREPLACE" | "MAP_POPULATE" | "MAP_NORESERVE" | "MAP_DENYWRITE"
                        | "MAP_STACK" | "MAP_NONBLOCK" => {}
                    _ => return Err(Error::Unsupported),
                }
            }
            if (replace || flags.split('|').any(|f| f == "MAP_FIXED_NOREPLACE"))
                && number(hint)? != base
            {
                return Err(Error::InvalidTrace);
            }
            let mode = match (shared.ok_or(Error::InvalidTrace)?, anonymous) {
                (true, _) => Mode::Shared,
                (false, true) => Mode::Private,
                (false, false) => Mode::CopyOnWrite,
            };
            let offset = number(offset)?;
            if anonymous && offset != 0 { return Err(Error::InvalidTrace); }
            Ok(Observation::Map {base, len: number(len)?, offset, mode, replace,
                handle: if anonymous { None } else { Some(fd(handle)?) },
                permissions: permissions(prot)?})
        }
        ("munmap", [base, len]) if result == "0" =>
            Ok(Observation::Unmap(number(base)?, number(len)?)),
        ("mprotect", [base, len, prot]) if result == "0" =>
            Ok(Observation::Protect(number(base)?, number(len)?, permissions(prot)?)),
        ("memcpy" | "memmove", [to, from, len]) if number(result)? == number(to)? =>
            Ok(Observation::Copy {from: number(from)?, to: number(to)?, len: number(len)?,
                overlap: name == "memmove"}),
        _ => Err(Error::Unsupported),
    }
}

#[derive(Clone)]
struct View {
    end: u64,
    offset: u64,
    mapping: EventKey,
    mode: Mode,
    resource: Resource,
    permissions: (bool, bool),
}

impl View {
    fn region(&self, delta: u64, len: u64) -> Region {
        // Both ends are bounded by the checked mapping and resource ends.
        let start = self.offset + delta;
        Region {mapping: self.mapping.clone(), mode: self.mode,
            resource: self.resource.clone(), bytes: start..start + len}
    }
}

type Views = BTreeMap<u64, View>;

fn end(start: u64, len: u64) -> Result<u64, Error> {
    if len == 0 { return Err(Error::InvalidTrace); }
    start.checked_add(len).ok_or(Error::InvalidTrace)
}

fn ceiling(n: u64, page: u64) -> Result<u64, Error> {
    n.checked_next_multiple_of(page).ok_or(Error::InvalidTrace)
}

fn split(views: &mut Views, at: u64) {
    if let Some((&base, left)) = views.range_mut(..at).next_back()
        && at < left.end
    {
        let mut right = left.clone();
        right.offset += at - base;
        left.end = at;
        views.insert(at, right);
    }
}

fn erase(views: &mut Views, base: u64, limit: u64) {
    split(views, base);
    split(views, limit);
    let removed: Vec<_> = views.range(base..limit).map(|(&k, _)| k).collect();
    for k in removed { views.remove(&k); }
}

fn translate(views: &Views, address: u64, len: u64, write: bool) -> Result<Vec<Region>, Error> {
    let limit = end(address, len)?;
    let mut at = address;
    let mut out = Vec::new();
    while at < limit {
        let (&base, view) = views.range(..=at).next_back().ok_or(Error::InvalidTrace)?;
        let allowed = if write { view.permissions.1 } else { view.permissions.0 };
        if !allowed || at >= view.end { return Err(Error::InvalidTrace); }
        let next = view.end.min(limit);
        out.push(view.region(at - base, next - at));
        at = next;
    }
    Ok(out)
}

fn store(views: &mut Views, address: u64, len: u64, page: u64, op: &mut Operation)
    -> Result<(), Error>
{
    translate(views, address, len, true)?;
    let lo = address - address % page;
    let hi = ceiling(end(address, len)?, page)?;
    split(views, lo);
    split(views, hi);
    for (&base, view) in views.range_mut(lo..hi) {
        if view.mode != Mode::CopyOnWrite { continue; }
        let length = view.end - base;
        let source = view.region(0, length);
        view.mode = Mode::Private;
        view.resource = Resource {origin: view.mapping.clone(), ordinal: 0, external: false};
        op.detached.push(Copy {
            source: vec![source], destination: vec![view.region(0, length)],
        });
    }
    op.writes = translate(views, address, len, true)?;
    Ok(())
}

/// The host authenticates page geometry for this trace. An observation of
/// shared bytes does not establish which write a load actually observed.
pub fn project<'a>(trace: &'a Trace, page: u64, verify: impl FnOnce(&Trace, u64) -> bool)
    -> Result<Memory<'a>, Error>
{
    if !page.is_power_of_two() || !verify(trace, page) { return Err(Error::Unauthorized); }
    let mut spaces = BTreeMap::<Nat, Views>::new();
    let mut operations = BTreeMap::new();
    for (key, observation) in &trace.memory {
        let views = spaces.entry(key.instance.clone()).or_default();
        let mut op = Operation::default();
        match *observation {
            Observation::Map {base, len, offset, handle, mode, permissions, replace} => {
                if base % page != 0 || offset % page != 0 { return Err(Error::InvalidTrace); }
                let limit = end(base, len)?;
                let ceiling = ceiling(limit, page)?;
                end(offset, len)?;
                let resource = match handle {
                    Some(fd) => trace.at(&key.instance, fd, &key.sequence)
                        .ok_or(Error::ConflictingLifetime)?.resource.clone(),
                    None => Resource {origin: key.clone(), ordinal: 0, external: false},
                };
                if replace { erase(views, base, ceiling); }
                if views.range(..ceiling).next_back().is_some_and(|(_, v)| v.end > base) {
                    return Err(Error::ConflictingLifetime);
                }
                views.insert(base, View {end: limit, offset, mapping: key.clone(),
                    mode, resource, permissions});
                continue;
            }
            Observation::Unmap(base, len) | Observation::Protect(base, len, _) => {
                if base % page != 0 { return Err(Error::InvalidTrace); }
                let limit = ceiling(end(base, len)?, page)?;
                if let Observation::Protect(_, _, permissions) = *observation {
                    split(views, base);
                    split(views, limit);
                    let mut cursor = base;
                    for (&start, view) in views.range_mut(base..limit) {
                        if start != cursor { return Err(Error::InvalidTrace); }
                        view.permissions = permissions;
                        cursor = ceiling(view.end, page)?;
                    }
                    if cursor != limit { return Err(Error::InvalidTrace); }
                } else {
                    erase(views, base, limit);
                }
                continue;
            }
            Observation::Load(at, len) => op.reads = translate(views, at, len, false)?,
            Observation::Store(at, len) => store(views, at, len, page, &mut op)?,
            Observation::Modify(at, len) => {
                op.reads = translate(views, at, len, false)?;
                store(views, at, len, page, &mut op)?;
            }
            Observation::Copy {from, to, len, overlap} => {
                if len == 0 { continue; }
                if !overlap && from < end(to, len)? && to < end(from, len)? {
                    return Err(Error::InvalidTrace);
                }
                op.reads = translate(views, from, len, false)?;
                store(views, to, len, page, &mut op)?;
                if !overlap && op.reads.iter().any(|r| op.writes.iter().any(|w| {
                    r.resource == w.resource && r.bytes.start < w.bytes.end
                        && w.bytes.start < r.bytes.end
                })) {
                    return Err(Error::InvalidTrace);
                }
                op.transfer = Some(Copy {source: op.reads.clone(), destination: op.writes.clone()});
            }
        }
        operations.insert(key.clone(), op);
    }
    Ok(Memory {trace, page_size: page, operations})
}
