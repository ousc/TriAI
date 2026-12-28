//! S10 delivery witnesses. Verify two separately authorized observations
//! before matching their bytes. A deployment may include different builds.
//! There is no fallback from a missing event to discovery or equal results.
use super::{Branch, Declaration, EventKey, History, Interface, Kind, Nat, Report, Service,
    endpoint, reply::Mode};
use crate::{production::{observation::Id, s08::{self, trace::{self, Access, Frame, Location,
    Op, Side}}}, runtime::Direction};
use serde::Deserialize;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unauthorized, Event, Identity, Declaration, Generation, Direction, Token, Protocol,
    Codec(s08::Error), OneWay,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leg { Request, Reply, Callback }

/// IPC transaction codes are numeric wire values; RPC uses a separate
/// release operation dictionary keyed by the full service/verb/path/version.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transaction { Ipc(u32), Rpc(Nat) }

/// Only actual writes and successful checks, not descriptor declarations.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Token {
    Written { interface: Interface, site: Id },
    Checked { interface: Interface, site: Id },
}

/// The trusted recorder binds the operation log digest to this invocation.
/// registry_cut is the last registry event applied at this endpoint. It is
/// never computed by comparing clocks of the two reporting processes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub service: Service,
    pub generation: EventKey,
    pub registry_cut: EventKey,
    pub transport: Nat,
    pub endpoint: Nat,
    pub transaction: Transaction,
    pub request: Nat,
    pub process: Nat,
    pub peer_process: Nat,
    pub mode: Mode,
    pub leg: Leg,
    pub direction: Direction,
    pub token: Option<Token>,
    pub frame: Frame,
    pub log: Id,
}

pub enum Layout<'a> {
    Ordered(&'a [Op]),
    Tagged { format: s08::Format, schema: &'a [u8], scope: &'a str },
}

pub struct Endpoint<'a> {
    pub event: &'a Report,
    pub log: &'a [u8],
    pub layout: Layout<'a>,
}

pub struct Pair<'a> {
    pub writer: Endpoint<'a>,
    pub reader: Endpoint<'a>,
    /// Both independent frame digests must attest precisely these bytes.
    pub payload: &'a [u8],
}

#[derive(Debug)]
pub struct Field {
    pub bytes: Range<usize>,
    pub value: Range<usize>,
    pub number: Option<u32>,
    pub origin: Id,
    pub writer: Id,
    pub reader: Id,
    pub consumer: Option<Id>,
}

#[derive(Debug)]
pub struct Witness {
    pub sent: Report,
    pub received: Report,
    pub leg: Leg,
    pub fields: Vec<Field>,
}

/// The private inputs bind a reply to this verified request. Absence of
/// a reply witness is not an assertion that no reply was produced.
pub struct Delivery<'h> {
    history: &'h History,
    request: Witness,
    client: Transfer,
    server: Transfer,
}

struct Observation<'a> {
    key: &'a EventKey,
    event: Transfer,
}

fn observe<'a>(
    service: &Service, report: &'a Report, direction: Direction, leg: Leg,
    authorize: &mut impl FnMut(&Service, &Report) -> bool,
) -> Result<Observation<'a>> {
    if !authorize(service, report) { return Err(Error::Unauthorized); }
    let Kind::Event(key) = &report.header().kind else { return Err(Error::Event) };
    let event: Transfer = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Event)?;
    let encoding = direction == Direction::Send;
    if event.direction != direction || event.leg != leg || (event.frame.side == Side::Encode) != encoding {
        return Err(Error::Direction);
    }
    if &event.service != service || event.process == event.peer_process {
        return Err(Error::Identity);
    }
    match (&event.token, direction) {
        (Some(Token::Written { interface, .. }), Direction::Send)
        | (Some(Token::Checked { interface, .. }), Direction::Receive)
            if interface == &service.interface => {}
        (None, _) if leg != Leg::Request => {}
        _ => return Err(Error::Token),
    }
    Ok(Observation { key, event })
}

fn correlate(a: &Observation<'_>, b: &Observation<'_>) -> Result<()> {
    let (left, right) = (&a.event, &b.event);
    if a.key.run != b.key.run || a.key.attempt != b.key.attempt || a.key.instance == b.key.instance
        || left.request != right.request || left.generation != right.generation
        || left.generation.run != a.key.run || left.transport != right.transport
        || left.transaction != right.transaction || left.mode != right.mode
        || left.process != right.peer_process || right.process != left.peer_process
        || left.frame.invocation == right.frame.invocation
    {
        return Err(Error::Identity);
    }
    if left.frame.version != right.frame.version || left.frame.object != right.frame.object {
        return Err(Error::Protocol);
    }
    Ok(())
}

fn live(history: &History, event: &Transfer) -> Result<()> {
    let Some(binding) = history.binding_at(&event.generation, &event.registry_cut) else {
        return Err(Error::Generation);
    };
    if binding.service != event.service || !history.conversion(&event.generation).is_some_and(|c|
            matches!(&c.branch, Branch::Remote { transport } if *transport == event.transport))
    {
        return Err(Error::Generation);
    }
    Ok(())
}

/// Separate encoder/decoder plans may use different source sites. Preserve
/// widths, byte order, padding, count/branch semantics and every arm.
fn same_shape(a: &[Op], b: &[Op]) -> bool {
    use Op::*;
    let prefix = |x: &trace::Prefix, y: &trace::Prefix|
        std::mem::discriminant(x) == std::mem::discriminant(y);
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| match (x, y) {
        (Fixed { bytes: x, .. }, Fixed { bytes: y, .. }) | (Align(x), Align(y)) => x == y,
        (Blob { length: x, .. }, Blob { length: y, .. }) => prefix(x, y),
        (Array { count: x, element: a }, Array { count: y, element: b }) =>
            prefix(x, y) && same_shape(a, b),
        (Switch { selector: x, arms: a }, Switch { selector: y, arms: b }) =>
            prefix(x, y) && a.len() == b.len() && a.iter().all(|(key, body)|
                b.get(key).is_some_and(|other| same_shape(body, other))),
        _ => false,
    })
}

fn fields(a: trace::Trace<'_>, b: trace::Trace<'_>) -> Result<Vec<Field>> {
    if a.rejected.is_some() || b.rejected.is_some() || a.steps.len() != b.steps.len() {
        return Err(Error::Protocol);
    }
    let mut result = Vec::new();
    for (write, read) in a.steps.into_iter().zip(b.steps) {
        if write.event.bytes != read.event.bytes || write.event.value != read.event.value
            || write.lead != read.lead || write.length != read.length
        {
            return Err(Error::Protocol);
        }
        let number = match (write.field, read.field) {
            (Location::Sequential { .. }, Location::Sequential { .. }) => None,
            (Location::Tagged { number, .. }, _) if write.field == read.field => Some(number),
            _ => return Err(Error::Protocol),
        };
        let (Access::Write { origin }, Access::Read { consumer }) =
            (write.event.access, read.event.access) else { return Err(Error::Protocol) };
        result.push(Field { bytes: write.event.bytes, value: write.event.value, number,
            origin, writer: write.event.site, reader: read.event.site, consumer });
    }
    Ok(result)
}

fn replay(pair: &Pair<'_>, a: &Transfer, b: &Transfer) -> Result<Witness> {
    let writer = trace::Capture::open(pair.writer.log, a.log).map_err(Error::Codec)?;
    let reader = trace::Capture::open(pair.reader.log, b.log).map_err(Error::Codec)?;
    let raw = pair.payload;
    let verified = match (&pair.writer.layout, &pair.reader.layout) {
        (Layout::Ordered(p), Layout::Ordered(q)) => {
            // ordered bounds the recursion depth of both plans first.
            let w = trace::ordered(a.frame.clone(), raw, p, &writer).map_err(Error::Codec)?;
            let r = trace::ordered(b.frame.clone(), raw, q, &reader).map_err(Error::Codec)?;
            if !same_shape(p, q) { return Err(Error::Protocol); }
            fields(w, r)?
        }
        (Layout::Tagged { format, schema, scope }, Layout::Tagged { format: f, schema: s, scope: t })
            if format == f && schema == s && scope == t && a.frame.definition == b.frame.definition =>
        {
            let inventory = s08::extract(a.frame.version, a.frame.definition, *format, schema)
                .map_err(Error::Codec)?;
            let w = trace::tagged(a.frame.clone(), raw, &inventory, scope, &writer).map_err(Error::Codec)?;
            let r = trace::tagged(b.frame.clone(), raw, &inventory, t, &reader).map_err(Error::Codec)?;
            fields(w, r)?
        }
        _ => return Err(Error::Protocol),
    };
    Ok(Witness { sent: pair.writer.event.clone(), received: pair.reader.event.clone(),
        leg: a.leg, fields: verified })
}

/// The host authenticates both endpoint instrumentation streams and the
/// sender's declaration for this namespace. The receiver declaration must
/// already belong to the authenticated registration history.
pub fn delivered<'h>(history: &'h History, sender: &Declaration<'_>, pair: &Pair<'_>,
    mut authorize: impl FnMut(&Service, &Report) -> bool) -> Result<Delivery<'h>>
{
    let service = &sender.service;
    if !authorize(service, sender.report) { return Err(Error::Unauthorized); }
    let a = observe(service, pair.writer.event, Direction::Send, Leg::Request, &mut authorize)?;
    let b = observe(service, pair.reader.event, Direction::Receive, Leg::Request, &mut authorize)?;
    correlate(&a, &b)?;
    live(history, &a.event)?;
    live(history, &b.event)?;
    let link = &history.bindings[&a.event.generation.sequence];
    let client = pair.writer.event.header();
    let server = pair.reader.event.header();
    if link.client != a.key.instance || link.instance != b.key.instance
        || link.deployment != client.deployment || link.deployment != server.deployment
        || link.build != server.build || sender.report.header().build != client.build
        || sender.report.header().deployment != client.deployment
    {
        return Err(Error::Identity);
    }
    let (instance, id, descriptor) = endpoint(sender, Direction::Send).map_err(|_| Error::Declaration)?;
    // IPC carries its numeric transaction in descriptor.code. For RPC the
    // release operation dictionary supplies the transaction identity.
    let same_transaction = match (&service.interface, &a.event.transaction) {
        (Interface::Ipc { .. }, Transaction::Ipc(code)) =>
            descriptor.get(2) == Some(&Nat::from(u64::from(*code))),
        (Interface::Rpc { .. }, Transaction::Rpc(operation)) => descriptor.first() == Some(operation),
        _ => false,
    };
    if instance != link.client || id != a.event.endpoint || !same_transaction
        || !history.declarations(service, &link.instance).iter().any(|report| {
            let peer = Declaration { service: service.clone(), report };
            endpoint(&peer, Direction::Receive).is_ok_and(|(instance, id, fields)|
                instance == link.instance && id == b.event.endpoint && fields == descriptor)
        })
    {
        return Err(Error::Declaration);
    }
    let request = replay(pair, &a.event, &b.event)?;
    Ok(Delivery { history, request, client: a.event, server: b.event })
}

impl Delivery<'_> {
    pub fn request(&self) -> &Witness { &self.request }

    pub(super) fn into_request(self) -> Witness { self.request }

    pub fn response(&self, pair: &Pair<'_>,
        mut authorize: impl FnMut(&Service, &Report) -> bool) -> Result<Witness>
    {
        let leg = match self.client.mode {
            Mode::OneWay => return Err(Error::OneWay),
            Mode::Synchronous => Leg::Reply,
            Mode::Asynchronous => Leg::Callback,
        };
        let service = &self.client.service;
        let a = observe(service, pair.writer.event, Direction::Send, leg, &mut authorize)?;
        let b = observe(service, pair.reader.event, Direction::Receive, leg, &mut authorize)?;
        correlate(&a, &b)?;
        for (next, prior, response, request) in [
            (&a, &self.server, pair.writer.event, &self.request.received),
            (&b, &self.client, pair.reader.event, &self.request.sent),
        ] {
            live(self.history, &next.event)?;
            let Kind::Event(original) = &request.header().kind else { return Err(Error::Event) };
            if next.key.instance != original.instance || next.key.run != original.run
                || next.key.attempt != original.attempt || next.key.sequence <= original.sequence
                || next.event.request != prior.request || next.event.mode != prior.mode
                || next.event.generation != prior.generation || next.event.transaction != prior.transaction
                || next.event.registry_cut < prior.registry_cut || next.event.transport != prior.transport
                || next.event.process != prior.process || next.event.endpoint != prior.endpoint
                || response.header().build != request.header().build
                || response.header().deployment != request.header().deployment
                || next.event.frame.invocation == self.client.frame.invocation
                || next.event.frame.invocation == self.server.frame.invocation
            {
                return Err(Error::Identity);
            }
        }
        replay(pair, &a.event, &b.event)
    }
}
