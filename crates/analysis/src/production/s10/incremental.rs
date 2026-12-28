//! Incremental maintenance within a frozen rule set. Registry traffic is
//! append-only. A build change or a rewritten recording must use collect().
use super::{Binding, Error, Event, EventIndex, EventKey, History, Kind, Report, Service,
    request::{self, Code, Resolver, Rules}};
use crate::{nodes::Span, production::observation::Id, syntax::{Parsed, Version}};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct Intervals {
    pub opened: BTreeSet<EventKey>,
    pub closed: BTreeMap<EventKey, EventKey>,
}

/// Host-owned stable use-site IDs key the complete new domain. Registry
/// fingerprints cover the selection range (including a failed search);
/// resolver pins include grammar, lexical scope and immutable binding rules.
#[derive(Clone, Debug)]
pub struct Use {
    pub operand: Span,
    pub rules: Rules,
    pub resolver: Id,
    pub service: Service,
    pub registration_scope: Id,
    pub proxy_factory: Id,
    pub dispatch_table: Id,
    pub request_codec: Id,
    pub response_codec: Option<Id>,
}

#[derive(Default, Debug)]
pub struct Changes {
    pub removed: BTreeSet<Id>,
    pub recomputed: BTreeSet<Id>,
    pub renumbered: BTreeSet<Id>,
    pub bindings: BTreeSet<Id>,
    pub dispatch: BTreeSet<Id>,
    pub requests: BTreeSet<Id>,
    pub responses: BTreeSet<Id>,
}

pub struct Index {
    version: Version,
    source: String,
    sites: BTreeMap<Id, (Use, Code)>,
}

/// Compare complete originals instead of trusting caller-supplied changed
/// ranges. Multiple splices conservatively cover the intervening region.
struct Splice {
    start: usize,
    before: usize,
    after: usize,
}

impl Splice {
    fn between(old: &[u8], new: &[u8]) -> Self {
        let start = old.iter().zip(new).take_while(|(a,b)| a == b).count();
        let suffix = old[start..].iter().rev().zip(new[start..].iter().rev())
            .take_while(|(a,b)| a == b).count();
        Self { start, before: old.len() - suffix, after: new.len() - suffix }
    }

    fn translate(&self, span: &Span) -> Option<Span> {
        if self.start == self.before && self.start == self.after { return Some(span.clone()); }
        // An insertion exactly after an implicit member could supply its
        // first initializer. A gap immediately before a member can grow.
        if span.end < self.start { return Some(span.clone()); }
        if span.start > self.before {
            let shift = |n: usize| (n - self.before).checked_add(self.after);
            return Some(shift(span.start)?..shift(span.end)?);
        }
        None
    }

    fn reuse(&self, old: &Use, code: &Code, next: &Use, version: &Version, host: &impl Resolver)
        -> Option<Code>
    {
        if old.resolver != next.resolver || old.rules.maximum != next.rules.maximum
            || (code.uses_base && old.rules.first != next.rules.first)
            || self.translate(&old.operand)? != next.operand || code.value.is_none()
        {
            return None;
        }
        let reads = code.reads.iter().map(|r| self.translate(r)).collect::<Option<Vec<_>>>()?;
        let mut references = Vec::new();
        for (site, target) in &code.references {
            let site = self.translate(site)?;
            let target = self.translate(target)?;
            if host.declaration(version, site.clone())? != target { return None; }
            references.push((site, target));
        }
        Some(Code { value: code.value, reads, uses_base: code.uses_base, references })
    }
}

impl Index {
    pub fn build(parsed: &Parsed, sites: BTreeMap<Id, Use>, host: &impl Resolver)
        -> Result<Self, Error>
    {
        let empty = Self { version: parsed.version().clone(), source: String::new(),
            sites: BTreeMap::new() };
        empty.advance(parsed, sites, host).map(|(index, _)| index)
    }

    pub fn version(&self) -> &Version { &self.version }
    pub fn code(&self, site: &Id) -> Option<&Code> { self.sites.get(site).map(|(_, code)| code) }

    /// Stage an independent replacement. A failed extraction cannot change
    /// the parent. Explicit initializers cut the predecessor dependency chain.
    pub fn advance(&self, parsed: &Parsed, sites: BTreeMap<Id, Use>, host: &impl Resolver)
        -> Result<(Self, Changes), Error>
    {
        if parsed.version().file != self.version.file || !parsed.diagnostics().is_empty()
            || (!self.sites.is_empty() && parsed.version() == &self.version && parsed.source() != self.source)
        {
            return Err(Error::Invalid);
        }
        let splice = Splice::between(self.source.as_bytes(), parsed.source().as_bytes());
        let mut changes = Changes::default();
        changes.removed.extend(self.sites.keys().filter(|id| !sites.contains_key(*id)).copied());
        let mut updated = BTreeMap::new();
        for (id, next) in sites {
            if !super::valid(&next.service) || next.rules.first > next.rules.maximum {
                return Err(Error::Invalid);
            }
            let old = self.sites.get(&id);
            let reuse = old.and_then(|(site, code)| splice.reuse(site, code, &next, parsed.version(), host));
            let code = match reuse {
                Some(code) => code,
                None => {
                    changes.recomputed.insert(id);
                    request::transaction(parsed, &next.operand, next.rules, host)?
                }
            };
            if old.is_none_or(|(_, prior)| prior.value != code.value) {
                changes.renumbered.insert(id);
            }
            let service_changed = old.is_none_or(|(site, _)| site.service != next.service);
            if service_changed || old.is_none_or(|(site, _)| site.registration_scope != next.registration_scope
                || site.proxy_factory != next.proxy_factory)
            {
                changes.bindings.insert(id);
            }
            if changes.bindings.contains(&id) || changes.renumbered.contains(&id)
                || old.is_none_or(|(site, _)| site.dispatch_table != next.dispatch_table)
                || code.value.is_none()
            {
                changes.dispatch.insert(id);
            }
            if changes.dispatch.contains(&id)
                || old.is_none_or(|(site, _)| site.request_codec != next.request_codec)
            {
                changes.requests.insert(id);
            }
            if old.is_some_and(|(site, _)| site.response_codec != next.response_codec)
                || (changes.dispatch.contains(&id) && next.response_codec.is_some())
            {
                changes.responses.insert(id);
            }
            updated.insert(id, (next, code));
        }
        Ok((Self { version: parsed.version().clone(), source: parsed.source().into(),
            sites: updated }, changes))
    }
}

impl History {
    /// Half-open validity. Both keys must identify events in this exact
    /// capture; equal sequence numbers in a different run never qualify.
    pub fn binding_at(&self, generation: &EventKey, cut: &EventKey) -> Option<&Binding> {
        let binding = self.bindings.get(&generation.sequence)?;
        let (actual, _) = self.events.get(&cut.sequence)?;
        (&binding.generation == generation && actual == cut && cut >= generation
            && binding.ended.as_ref().is_none_or(|end| cut < end)).then_some(binding)
    }

    /// Apply only new observations. State::apply is shared with the full
    /// collector. No prefix observation, lookup or registration is replayed.
    pub fn append(&mut self, reports: &[Report], mut authorize: impl FnMut(&Report) -> bool)
        -> Result<Intervals, Error>
    {
        if reports.is_empty() { return Ok(Intervals::default()); }
        let (tail, _) = self.events.values().next_back().ok_or(Error::Stream)?;
        let header = self.sources(tail).first().ok_or(Error::Stream)?.header();
        let mut index = EventIndex::default();
        let mut keys = BTreeSet::new();
        for report in reports {
            if !authorize(report) { return Err(Error::Unauthorized); }
            let h = report.header();
            let Kind::Event(key) = &h.kind else { return Err(Error::Stream) };
            if key.attempt != tail.attempt || key.run != tail.run || key.instance != tail.instance
                || h.build != header.build || h.deployment != header.deployment
            {
                return Err(Error::Stream);
            }
            index.insert(report.clone()).map_err(|_| Error::Conflict)?;
            keys.insert(key.clone());
        }
        let first = keys.first().ok_or(Error::Stream)?.sequence.clone();
        let mut prior = tail;
        let mut decoded: Vec<(EventKey, Event)> = Vec::new();
        for key in &keys {
            if &prior.sequence.0 + 1u32 != key.sequence.0 { return Err(Error::Stream); }
            prior = key;
            let report = index.sources(key).first().ok_or(Error::Stream)?;
            let event = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Decode)?;
            decoded.push((key.clone(), event));
        }
        let gaps = self.gaps.len();
        let mut next = self.state.clone();
        self.suffixes.insert(first.clone(), index);
        for (key, event) in decoded {
            if let Err(error) = next.apply(self, &key, &event) {
                // The only prefix mutation permitted by State is closing
                // a previously live binding. All other writes are suffixes.
                self.suffixes.remove(&first);
                drop(self.events.split_off(&first));
                drop(self.bindings.split_off(&first));
                drop(self.hits.split_off(&first));
                self.gaps.truncate(gaps);
                for binding in self.bindings.values_mut() {
                    if binding.ended.as_ref().is_some_and(|end| end.sequence >= first) {
                        binding.ended = None;
                    }
                }
                return Err(error);
            }
            self.events.insert(key.sequence.clone(), (key, event));
        }
        self.state = next;
        let mut delta = Intervals::default();
        for binding in self.bindings.values() {
            if binding.generation.sequence >= first {
                delta.opened.insert(binding.generation.clone());
            }
            if let Some(end) = binding.ended.as_ref().filter(|end| end.sequence >= first) {
                delta.closed.insert(binding.generation.clone(), end.clone());
            }
        }
        Ok(delta)
    }
}
