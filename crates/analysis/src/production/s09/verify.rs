//! Replay a frozen client and dispatcher. Internal dispatch, the premises
//! of a public protocol binding and observed delivery are independent checks.
use super::{
    Error, Id, Input, Result, express::{Outcome, Visit}, gateway::{Gateway, Path},
};
use crate::{contract::Checked, runtime::{EventKey, Report, causality, events::Events, rpc}};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range};
use triai_core::package::Nat;

/// The declared application exit. Never follow a redirect automatically:
/// the next request may change method, target, headers and deployment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Exit {
    Handler(Range<usize>, u16),
    Reject(Range<usize>, u16),
    Fallback(Range<usize>, u16),
    Redirect(Range<usize>, u16, String),
    Fallthrough,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub path: Path,
    pub version: Nat,
    pub exit: Exit,
    pub guards: Vec<(Range<usize>, bool)>,
    /// Compare the actual matched registrations too: two routes may lead
    /// to one callback even though their ordering or guards have changed.
    pub registrations: Vec<Range<usize>>,
}

/// Trusted release dictionary bindings for the selected deployment. Source
/// digests, send site and receiver callback are taken from the replay, not
/// from any model answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub instance: Nat,
    pub build: Nat,
    pub endpoint: Option<Nat>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// Binds dictionary identities to the exact sender, selected listener,
    /// gateway rule, receiver, code revisions and outcome in this decision.
    pub decision_digest: Id,
    pub deployment: Nat,
    pub caller: Endpoint,
    pub receiver: Endpoint,
    pub version: Nat,
    pub protocol: Option<Protocol>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protocol {
    pub operation: Nat,
    /// Normalized service, verb, path, version, in descriptor order.
    pub descriptor: [Nat; 4],
}

pub struct Replay {
    decision: Decision,
    selection: Selection,
    conditional: bool,
}

impl Decision {
    pub fn digest(&self) -> Result<Id> {
        let bytes = serde_json::to_vec(&("triai-s09-dispatch/1", self)).map_err(|_| Error::Invalid)?;
        Ok(Sha256::digest(bytes).into())
    }
}

/// Reconstruct the sender from original bytes, then use its exact method,
/// URL and guard assignment for both gateway and receiver. The host supplies
/// an independently recorded target decision and version for comparison.
pub fn replay(gateway: &Gateway<'_>, expected: &Decision, selection: Selection,
    source: &[u8], environment: &[u8], headers: &BTreeMap<String, String>,
    complete_headers: bool) -> Result<Replay> {
    if selection.version != expected.version
        || selection.protocol.as_ref().is_some_and(|p| p.descriptor[3] != selection.version)
    { return Err(Error::Invalid); }
    let path = &expected.path;
    let requests = super::extract(Input {
        deployment: path.listener.deployment, source: path.client, environment: path.environment,
    }, source, environment)?;
    let mut candidates = requests.iter().filter(|r| r.send == path.send);
    let sender = candidates.next().ok_or(Error::Invalid)?;
    if candidates.next().is_some() { return Err(Error::Invalid); }
    let hit = gateway.intersect(sender, headers, complete_headers)?.ok_or(Error::Invalid)?;
    let decision = summarize(hit, selection.version.clone());
    if &decision != expected || decision.digest()? != selection.decision_digest {
        return Err(Error::Invalid);
    }
    // A possible branch on an unknown key is not an execution witness.
    let env: super::Environment = serde_json::from_slice(environment).map_err(|_| Error::Invalid)?;
    let conditional = sender.guards.iter().any(|g| !env.contains_key(&g.key))
        || sender.body.as_ref().is_some_and(|body| body.resolved.is_none());
    Ok(Replay { decision, selection, conditional })
}

pub(super) fn summarize(hit: super::gateway::Intersection<'_>, version: Nat) -> Decision {
    let exit = match hit.dispatch.outcome {
        Outcome::Handler { definition, status, .. } => Exit::Handler(definition, status),
        Outcome::Reject { definition, status, .. } => Exit::Reject(definition, status),
        Outcome::Fallback { definition, status, .. } => Exit::Fallback(definition, status),
        Outcome::Redirect { definition, status, location, .. } =>
            Exit::Redirect(definition, status, location.to_owned()),
        Outcome::Fallthrough => Exit::Fallthrough,
    };
    let mut decision = Decision {
        path: hit.path, version, exit,
        guards: vec![], registrations: vec![],
    };
    for visit in hit.dispatch.visits {
        match visit {
            Visit::Gate { condition, terminated } => decision.guards.push((condition, terminated)),
            Visit::Compare { layer, matched: true, .. } => decision.registrations.push(layer.registration.clone()),
            _ => {}
        }
    }
    decision
}

pub struct Declaration<'a> {
    pub language: &'a Checked,
    pub protocol: &'a Report,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Binding {
    Internal,
    /// Both endpoint annotations and both independent descriptions match.
    /// Diagnostic only: the language and protocol owners retain their rows.
    Matched,
}

impl Replay {
    pub fn decision(&self) -> &Decision { &self.decision }
    pub fn conditional(&self) -> bool { self.conditional }

    pub fn binding(&self, caller: Option<Declaration<'_>>, receiver: Option<Declaration<'_>>) -> Result<Binding> {
        let (Some(caller), Some(receiver), Exit::Handler(..)) = (caller, receiver, &self.decision.exit)
            else { return Ok(Binding::Internal) };
        let selected = &self.selection;
        let Some(protocol) = &selected.protocol else { return Ok(Binding::Internal) };
        for (input, endpoint, object, role) in [
            (caller, &selected.caller, self.decision.path.client, Nat::from(0u64)),
            (receiver, &selected.receiver, self.decision.path.server, Nat::from(1u64)),
        ] {
            let binding = rpc::project(input.protocol).map_err(|_| Error::Invalid)?;
            if input.language.origin().digest != object || binding.instance != endpoint.instance
                || binding.deployment != selected.deployment || binding.build != endpoint.build
            { return Err(Error::Invalid); }
            let Ok(rows) = binding.for_language(&endpoint.build, input.language) else {
                return Ok(Binding::Internal);
            };
            let [entity, attr] = binding.annotation.1.as_slice() else { return Err(Error::Invalid) };
            let tagged = rows.iter().any(|(name, args)| name == "protocolTag" &&
                matches!(args.as_slice(), [a, op, r] if a == attr && op == &protocol.operation && r == &role));
            let description = |predicate: &str, id: &Nat| rows.iter().any(|(name, args)| {
                name == predicate && args.split_first().is_some_and(|(key, rest)|
                    key == id && rest == protocol.descriptor.as_slice())
            });
            if endpoint.endpoint.as_ref() != Some(entity) || !tagged
                || !description("descriptor", &protocol.operation) || !description("endpointSpec", entity)
            { return Ok(Binding::Internal); }
        }
        Ok(Binding::Matched)
    }
}

/// Independent collector bindings. Attempts are local to each endpoint;
/// the correlation is directional and must occur in this exact run.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRef {
    pub id: Nat,
    pub attempt: Nat,
    pub sequence: Nat,
    pub excerpt: Id,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub decision: Decision,
    pub selection: Selection,
    pub run: Nat,
    pub send: EventRef,
    pub receive: EventRef,
    pub role: Nat,
    pub correlations: Id,
}

pub struct Observation {
    object: Id,
    receipt: Receipt,
}

impl Observation {
    pub fn object(&self) -> Id { self.object }
    pub fn receipt(&self) -> &Receipt { &self.receipt }
}

fn matches_event(events: &Events, event: &EventRef, endpoint: &Endpoint, run: &Nat,
    deployment: &Nat) -> bool {
    let key = EventKey {
        run: run.clone(), instance: endpoint.instance.clone(),
        attempt: event.attempt.clone(), sequence: event.sequence.clone(),
    };
    events.key(&event.id) == Some(&key) && events.sources(&event.id).iter().any(|source| {
        &source.header().deployment == deployment && source.header().build == endpoint.build
            && Id::from(Sha256::digest(source.excerpt())) == event.excerpt
    })
}

impl Replay {
    /// The approved receipt digest and authorized event inventory must come
    /// from the host. A route match, timing proximity or equal payloads
    /// cannot substitute for the independently recorded correlation.
    pub fn observe(&self, approved: Id, raw: &[u8], events: &Events,
        correlations: &Report) -> Result<Observation> {
        if self.conditional { return Err(Error::Unsupported); }
        if raw.len() > 1024*1024 || correlations.excerpt().len() > 8*1024*1024 {
            return Err(Error::Limit);
        }
        if Id::from(Sha256::digest(raw)) != approved { return Err(Error::Digest); }
        let r: Receipt = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
        if r.decision != self.decision || r.selection != self.selection || r.send.id == r.receive.id
            || correlations.header().deployment != self.selection.deployment
            || Id::from(Sha256::digest(correlations.excerpt())) != r.correlations
            || !matches_event(events, &r.send, &self.selection.caller, &r.run, &self.selection.deployment)
            || !matches_event(events, &r.receive, &self.selection.receiver, &r.run, &self.selection.deployment)
        { return Err(Error::Invalid); }
        let links = causality::project(events, correlations, None, |_| false).map_err(|_| Error::Invalid)?;
        if !links.runtime.iter().any(|(name, args)| name == "correlation" &&
            matches!(args.as_slice(), [run, send, receive, role]
                if run == &r.run && send == &r.send.id && receive == &r.receive.id && role == &r.role))
        { return Err(Error::Invalid); }
        Ok(Observation { object: approved, receipt: r })
    }
}
