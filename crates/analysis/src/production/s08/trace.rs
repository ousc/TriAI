//! Replay a single frozen codec invocation. Cursor math comes from the
//! captured frame and selected layout. Only the host's recorded operations
//! can establish a writer, a consumer or an unknown-field policy.
use super::{Error, Id, Inventory, Label, MAX_DEPTH, Result, varint};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range};

const MAX_STEPS: usize = 65536;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Side { Encode, Decode }

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub invocation: Id,
    pub version: Id,
    /// Inventory object for tagged messages, frozen codec plan for sequences.
    pub definition: Id,
    pub object: Id,
    pub side: Side,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Access {
    Write { origin: Id },
    /// Reading into a buffer need not result in an actual field use.
    Read { consumer: Option<Id> },
    Skip,
    Retain { encoded_object: Id },
    Reject,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub site: Id,
    pub access: Access,
    /// Actual range touched by this operation, including the key and prefix.
    pub bytes: Range<usize>,
    pub value: Range<usize>,
}

/// Resolve by invocation and absolute offset in the frozen operation log.
/// The host checks the operation's field identity, origin/use chain and
/// selected policy against its own instrumentation. No inferred consumers.
pub trait Recorder {
    fn event(&self, frame: &Frame, offset: usize, field: &Location<'_>) -> Option<Event>;
    fn complete(&self, frame: &Frame, scope: Option<&str>, steps: usize) -> bool;
}

/// The digest must come independently from the authorized collector.
/// One log contains exactly one codec invocation and one message scope.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Log {
    pub frame: Frame,
    pub scope: Option<String>,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub number: Option<u32>,
    pub declaration: Option<String>,
    pub event: Event,
}

pub struct Capture(Log);

impl Capture {
    pub fn open(bytes: &[u8], approved: Id) -> Result<Self> {
        if bytes.len() > 16 * 1024 * 1024 { return Err(Error::Limit); }
        if Id::from(Sha256::digest(bytes)) != approved { return Err(Error::Digest); }
        let log: Log = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        if log.operations.len() > MAX_STEPS { return Err(Error::Limit); }
        if log.operations.windows(2).any(|p| p[0].event.bytes.start >= p[1].event.bytes.start) {
            return Err(Error::Collision);
        }
        Ok(Self(log))
    }
}

impl Recorder for Capture {
    fn event(&self, frame: &Frame, offset: usize, field: &Location<'_>) -> Option<Event> {
        if frame != &self.0.frame { return None; }
        let i = self.0.operations.binary_search_by_key(&offset, |op| op.event.bytes.start).ok()?;
        let op = &self.0.operations[i];
        match *field {
            Location::Tagged { scope, number, declaration, .. }
                if self.0.scope.as_deref() == Some(scope) && op.number == Some(number)
                    && op.declaration.as_deref() == declaration => Some(op.event.clone()),
            Location::Sequential { site }
                if self.0.scope.is_none() && op.number.is_none() && op.declaration.is_none()
                    && op.event.site == site => Some(op.event.clone()),
            _ => None,
        }
    }
    fn complete(&self, frame: &Frame, scope: Option<&str>, steps: usize) -> bool {
        &self.0.frame == frame && self.0.scope.as_deref() == scope && self.0.operations.len() == steps
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location<'a> {
    Tagged { scope: &'a str, number: u32, wire: u8, declaration: Option<&'a str> },
    Sequential { site: Id },
}

#[derive(Debug)]
pub struct Step<'a> {
    pub field: Location<'a>,
    pub event: Event,
    /// Tag for protobuf, empty for ordered fields (padding is a Control).
    pub lead: Range<usize>,
    pub length: Option<Range<usize>>,
}

#[derive(Debug)]
pub enum Control {
    Count { bytes: Range<usize>, count: usize },
    Branch { bytes: Range<usize>, selector: u64 },
    Padding(Range<usize>),
}

#[derive(Debug)]
pub struct Trace<'a> {
    pub frame: Frame,
    pub steps: Vec<Step<'a>>,
    pub controls: Vec<Control>,
    /// A rejection records the unconsumed suffix, even when it is empty.
    pub rejected: Option<Range<usize>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Prefix { Byte, Le16, Be16, Le32, Be32, Varint }

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Op {
    Fixed { site: Id, bytes: usize },
    Blob { site: Id, length: Prefix },
    Align(usize),
    Array { count: Prefix, element: Vec<Op> },
    Switch { selector: Prefix, arms: BTreeMap<u64, Vec<Op>> },
}

struct Cursor<'a, 'b> {
    raw: &'b [u8],
    recorder: &'b dyn Recorder,
    pos: usize,
    fuel: usize,
    trace: Trace<'a>,
}

impl<'a, 'b> Cursor<'a, 'b> {
    fn new(frame: Frame, raw: &'b [u8], recorder: &'b dyn Recorder) -> Result<Self> {
        if raw.len() > 8 * 1024 * 1024 { return Err(Error::Limit); }
        if Id::from(Sha256::digest(raw)) != frame.object { return Err(Error::Digest); }
        Ok(Self { raw, recorder, pos: 0, fuel: MAX_STEPS,
            trace: Trace { frame, steps: vec![], controls: vec![], rejected: None } })
    }

    fn charge(&mut self) -> Result<()> {
        self.fuel = self.fuel.checked_sub(1).ok_or(Error::Limit)?;
        Ok(())
    }

    fn advance(&mut self, n: usize) -> Result<Range<usize>> {
        let start = self.pos;
        if n > self.raw.len() - start { return Err(Error::Invalid); }
        self.pos += n;
        Ok(start..self.pos)
    }

    fn prefix(&mut self, kind: Prefix) -> Result<(Range<usize>, usize)> {
        let start = self.pos;
        let size = match kind {
            Prefix::Byte => 1,
            Prefix::Le16 | Prefix::Be16 => 2,
            Prefix::Le32 | Prefix::Be32 => 4,
            Prefix::Varint => {
                let n = varint(self.raw, &mut self.pos)?;
                return Ok((start..self.pos, n as usize));
            }
        };
        let span = self.advance(size)?;
        let mut n = 0usize;
        for (i, b) in self.raw[span.clone()].iter().enumerate() {
            let shift = if matches!(kind, Prefix::Be16 | Prefix::Be32) { size-1-i } else { i };
            n |= usize::from(*b) << (8*shift);
        }
        Ok((span, n))
    }

    fn record(&mut self, field: Location<'a>, lead: Range<usize>,
        length: Option<Range<usize>>, value: Range<usize>, event: Event) -> Result<()> {
        let span = lead.start..self.pos;
        if event.bytes != span || event.value != value { return Err(Error::Invalid); }
        let unknown = matches!(field, Location::Tagged { declaration: None, .. });
        match (self.trace.frame.side, unknown, event.access) {
            (Side::Encode, false, Access::Write { .. })
            | (Side::Decode, false, Access::Read { .. })
            | (Side::Decode, true, Access::Skip) => {}
            (Side::Decode, true, Access::Retain { encoded_object }) => {
                if Id::from(Sha256::digest(&self.raw[span])) != encoded_object {
                    return Err(Error::Digest);
                }
            }
            (Side::Decode, true, Access::Reject) => {
                self.trace.rejected = Some(self.pos..self.raw.len());
            }
            _ => return Err(Error::Invalid),
        }
        self.trace.steps.push(Step { field, event, lead, length });
        Ok(())
    }

    fn sequence(&mut self, ops: &[Op], depth: usize) -> Result<()> {
        if depth > MAX_DEPTH { return Err(Error::Limit); }
        for op in ops {
            self.charge()?;
            let start = self.pos;
            match op {
                Op::Align(n) => {
                    if !n.is_power_of_two() { return Err(Error::Invalid); }
                    let pad = self.advance(start.wrapping_neg() & (*n-1))?;
                    self.trace.controls.push(Control::Padding(pad));
                }
                Op::Array { count, element } => {
                    let (bytes, count) = self.prefix(*count)?;
                    if count > self.fuel || element.is_empty() { return Err(Error::Limit); }
                    self.trace.controls.push(Control::Count { bytes, count });
                    for _ in 0..count { self.sequence(element, depth+1)?; }
                }
                Op::Switch { selector, arms } => {
                    let (bytes, n) = self.prefix(*selector)?;
                    let selector = n as u64;
                    let body = arms.get(&selector).ok_or(Error::Unsupported)?;
                    self.trace.controls.push(Control::Branch { bytes, selector });
                    self.sequence(body, depth+1)?;
                }
                Op::Fixed { site, .. } | Op::Blob { site, .. } => {
                    let field = Location::Sequential { site: *site };
                    let (length, n) = match op {
                        Op::Fixed { bytes, .. } if *bytes != 0 => (None, *bytes),
                        Op::Blob { length, .. } => {
                            let (bytes, n) = self.prefix(*length)?;
                            (Some(bytes), n)
                        }
                        _ => return Err(Error::Invalid),
                    };
                    let value = self.advance(n)?;
                    let event = self.recorder.event(&self.trace.frame, start, &field).ok_or(Error::Invalid)?;
                    if event.site != *site { return Err(Error::Invalid); }
                    self.record(field, start..start, length, value, event)?;
                }
            }
        }
        Ok(())
    }

    fn scalar(&mut self, wire: u8, end: usize) -> Result<()> {
        match wire {
            0 => {
                for i in 0..10 {
                    let b = *self.raw[..end].get(self.pos).ok_or(Error::Invalid)?;
                    if i == 9 && b > 1 { return Err(Error::Invalid); }
                    self.pos += 1;
                    if b < 128 { return Ok(()); }
                }
                return Err(Error::Invalid);
            }
            1 | 5 => {
                let n = if wire == 1 { 8 } else { 4 };
                if n > end - self.pos { return Err(Error::Invalid); }
                self.advance(n)?;
            }
            _ => return Err(Error::Unsupported),
        }
        Ok(())
    }
}

/// Bound even unselected arms before serializing the host's plan.
pub fn plan_digest(plan: &[Op]) -> Result<Id> {
    fn check(ops: &[Op], depth: usize, left: &mut usize) -> Result<()> {
        if depth > MAX_DEPTH { return Err(Error::Limit); }
        *left = left.checked_sub(ops.len()).ok_or(Error::Limit)?;
        for op in ops {
            match op {
                Op::Array { element, .. } => check(element, depth+1, left)?,
                Op::Switch { arms, .. } => {
                    *left = left.checked_sub(arms.len()).ok_or(Error::Limit)?;
                    for body in arms.values() { check(body, depth+1, left)?; }
                }
                _ => {}
            }
        }
        Ok(())
    }
    let mut budget = MAX_STEPS;
    check(plan, 1, &mut budget)?;
    let bytes = serde_json::to_vec(plan).map_err(|_| Error::Invalid)?;
    Ok(Sha256::digest(bytes).into())
}

/// Ordered plans come from the trusted host. No position in this trace is
/// convertible to a tagged slot. The plan digest must be that of this frame.
pub fn ordered(frame: Frame, raw: &[u8], plan: &[Op],
    recorder: &dyn Recorder) -> Result<Trace<'static>> {
    if plan_digest(plan)? != frame.definition { return Err(Error::Digest); }
    let mut c = Cursor::new(frame, raw, recorder)?;
    c.sequence(plan, 1)?;
    if c.pos != raw.len() || !recorder.complete(&c.trace.frame, None, c.trace.steps.len()) {
        return Err(Error::Invalid);
    }
    Ok(c.trace)
}

fn wire_type(ty: &str) -> Option<u8> {
    match ty {
        "int32" | "int64" | "uint32" | "uint64" | "sint32" | "sint64" | "bool" => Some(0),
        "fixed64" | "sfixed64" | "double" => Some(1),
        "string" | "bytes" => Some(2),
        "fixed32" | "sfixed32" | "float" => Some(5),
        _ => None,
    }
}

/// Replay one message scope. Nested payloads are bounded opaque bytes here;
/// their own codec invocations must be replayed against the nested scope.
pub fn tagged<'a>(frame: Frame, raw: &[u8], inventory: &'a Inventory, scope: &str,
    recorder: &dyn Recorder) -> Result<Trace<'a>> {
    if frame.version != inventory.version || frame.definition != inventory.object { return Err(Error::Digest); }
    let (scope, message) = inventory.messages.get_key_value(scope).ok_or(Error::Invalid)?;
    let mut c = Cursor::new(frame, raw, recorder)?;
    while c.pos < raw.len() {
        c.charge()?;
        let start = c.pos;
        let key = varint(raw, &mut c.pos)?;
        let lead = start..c.pos;
        let number = key >> 3;
        let wire = (key & 7) as u8;
        if number == 0 || !matches!(wire, 0 | 1 | 2 | 5) { return Err(Error::Unsupported); }
        let declaration = message.fields.get(&number);
        let field = Location::Tagged { scope, number, wire, declaration: declaration.map(|d| d.name.as_str()) };
        let event = recorder.event(&c.trace.frame, start, &field).ok_or(Error::Invalid)?;
        if event.access == Access::Reject && event.bytes.end == c.pos {
            c.record(field, lead, None, c.pos..c.pos, event)?;
            break;
        }
        let mut packed = None;
        if let Some(d) = declaration {
            let expected = if let Some(w) = wire_type(&d.ty) {
                w
            } else if d.ty.strip_prefix('.').is_some_and(|name| inventory.messages.contains_key(name))
                || inventory.messages.contains_key(&format!("{scope}.{}", d.ty)) {
                2
            } else {
                return Err(Error::Unsupported);
            };
            if wire != expected {
                if wire == 2 && d.label == Label::Repeated && expected != 2 { packed = Some(expected); }
                else { return Err(Error::Invalid); }
            }
        }
        let (length, value) = if wire == 2 {
            let (prefix, n) = c.prefix(Prefix::Varint)?;
            let start = c.pos;
            if n > raw.len() - start { return Err(Error::Invalid); }
            if let Some(kind) = packed {
                while c.pos < start+n {
                    c.charge()?;
                    c.scalar(kind, start+n)?;
                }
                if c.pos != start+n { return Err(Error::Invalid); }
            } else {
                c.advance(n)?;
            }
            (Some(prefix), start..c.pos)
        } else {
            let start = c.pos;
            c.scalar(wire, raw.len())?;
            (None, start..c.pos)
        };
        c.record(field, lead, length, value, event)?;
        if c.trace.rejected.is_some() { break; }
    }
    if !recorder.complete(&c.trace.frame, Some(scope), c.trace.steps.len()) { return Err(Error::Invalid); }
    Ok(c.trace)
}
