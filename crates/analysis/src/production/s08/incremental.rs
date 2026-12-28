//! S08 maintenance over independently replayed, directional exchanges. The
//! package source always belongs to the new capture. Only the derived
//! field-to-consumer mapping may be reused.
use super::{
    Error, Id, Label, Result, Syntax,
    link::{Checked, Codec, Gap, Key, Transfer},
    trace::{Access, Control, Location, Op, Trace},
};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range, sync::Arc};

/// Frozen semantic inputs outside the observed frame, including negative
/// lookups. Index 0 is the sender, 1 the receiver. A cursor is an absolute
/// byte offset; it is never interpreted as a protocol field number.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Subscriptions {
    pub rules: Id,
    pub unknown: [Id; 2],
    pub tags: [BTreeMap<u32, Id>; 2],
    pub cursors: [BTreeMap<usize, Id>; 2],
    pub sites: BTreeMap<Id, Id>,
}

#[derive(Debug, Default)]
pub struct Changes {
    pub from: Option<usize>,
    pub tags: BTreeSet<u32>,
    pub unknown: BTreeSet<u32>,
    pub endpoints: BTreeSet<Id>,
    pub consumers: BTreeSet<Id>,
    pub sites: BTreeSet<Id>,
    pub rebind: bool,
}

impl Changes {
    fn suffix(&mut self, offset: usize) {
        self.from = Some(self.from.map_or(offset, |old| old.min(offset)));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Branch { Tagged(u32), Cursor(usize) }

#[derive(PartialEq, Eq)]
struct Field {
    name: String,
    spelling: String,
    label: Label,
    default: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Tagged {
    scope: String,
    syntax: Syntax,
    reserved: Vec<Range<u32>>,
    names: BTreeSet<String>,
    fields: BTreeMap<u32, Field>,
}

#[derive(PartialEq, Eq)]
struct Touch {
    bytes: Range<usize>,
    value: Range<usize>,
    site: Id,
    access: Access,
    payload: Id,
}

#[derive(Default, PartialEq, Eq)]
struct Partition {
    touches: Vec<(usize, Touch)>,
    rules: Vec<Id>,
    layout: Vec<(usize, Id)>,
    bindings: Vec<(Id, Option<Id>)>,
}

type Partitions = BTreeMap<Branch, Partition>;

fn digest(value: &impl serde::Serialize) -> Result<Id> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Invalid)?;
    Ok(Sha256::digest(bytes).into())
}

// Index only the executed arm. Consume the checked control stream rather
// than trusting a second, possibly different interpretation of the prefix.
struct Positions<'a, 'b> {
    trace: &'a Trace<'b>,
    side: usize,
    step: usize,
    control: usize,
    pos: usize,
    parts: &'a mut Partitions,
}

impl Positions<'_, '_> {
    fn advance(&mut self, bytes: Range<usize>, key: Id) -> Result<()> {
        if bytes.start != self.pos || bytes.start > bytes.end { return Err(Error::Invalid); }
        self.parts.entry(Branch::Cursor(self.pos)).or_default().layout.push((self.side, key));
        self.pos = bytes.end;
        Ok(())
    }

    fn walk(&mut self, plan: &[Op]) -> Result<()> {
        for op in plan {
            if let Op::Fixed { .. } | Op::Blob { .. } = op {
                let span = self.trace.steps.get(self.step).ok_or(Error::Invalid)?.event.bytes.clone();
                self.step += 1;
                self.advance(span, digest(op)?)?;
                continue;
            }
            let control = self.trace.controls.get(self.control).ok_or(Error::Invalid)?;
            self.control += 1;
            match (op, control) {
                (Op::Align(n), Control::Padding(bytes)) => {
                    self.advance(bytes.clone(), digest(&("align", n, bytes.end))?)?;
                }
                (Op::Array { count: prefix, element }, Control::Count { bytes, count }) => {
                    let count = *count;
                    self.advance(bytes.clone(), digest(&("array", prefix, count, bytes.end))?)?;
                    for _ in 0..count { self.walk(element)?; }
                }
                (Op::Switch { selector: prefix, arms }, Control::Branch { bytes, selector }) => {
                    let body = arms.get(selector).ok_or(Error::Invalid)?;
                    self.advance(bytes.clone(), digest(&("switch", prefix, selector, bytes.end))?)?;
                    self.walk(body)?;
                }
                _ => return Err(Error::Invalid),
            }
        }
        Ok(())
    }
}

pub struct Index {
    pin: Id,
    evidence: Id,
    endpoints: [Id; 2],
    tagged: [Option<Tagged>; 2],
    unknown: [Id; 2],
    rejected: Option<Range<usize>>,
    parts: Partitions,
    by_site: BTreeMap<Id, BTreeSet<Branch>>,
    groups: BTreeMap<Branch, Arc<Vec<Transfer>>>,
    consumers: BTreeMap<Id, Arc<Vec<Transfer>>>,
    pending: Vec<(Range<usize>, Gap)>,
}

fn branch(key: &Key, offset: usize) -> Branch {
    match key {
        Key::Tag { number, .. } => Branch::Tagged(*number),
        Key::Site(_) => Branch::Cursor(offset),
    }
}

impl Index {
    pub fn evidence(&self) -> Id { self.evidence }
    pub fn consumers(&self) -> &BTreeMap<Id, Arc<Vec<Transfer>>> { &self.consumers }
    pub fn pending(&self) -> &[(Range<usize>, Gap)] { &self.pending }
    pub fn branches(&self, site: Id) -> Option<&BTreeSet<Branch>> { self.by_site.get(&site) }
    pub fn groups(&self) -> &BTreeMap<Branch, Arc<Vec<Transfer>>> { &self.groups }

    fn scan(checked: &Checked<'_>, deps: &Subscriptions) -> Result<Self> {
        let ex = checked.exchange();
        let endpoints = [ex.sender, ex.receiver];
        let pin = digest(&(deps.rules, ex.protocol, ex.run, ex.transaction, endpoints,
            ex.encode.invocation, ex.decode.invocation, ex.encode.version, ex.decode.version))?;
        let mut tagged = [None, None];
        let mut parts = Partitions::new();
        let mut by_site: BTreeMap<Id, BTreeSet<Branch>> = BTreeMap::new();
        let traces = [checked.writer(), checked.reader()];
        for (side, codec) in checked.codecs().into_iter().enumerate() {
            let trace = traces[side];
            match codec {
                Codec::Tagged { inventory, scope } => {
                    if !deps.cursors[side].is_empty() { return Err(Error::Invalid); }
                    let m = inventory.messages.get(scope).ok_or(Error::Invalid)?;
                    let mut fields = BTreeMap::new();
                    for (&n, f) in &m.fields {
                        parts.entry(Branch::Tagged(n)).or_default();
                        fields.insert(n, Field { name: f.name.clone(), spelling: f.ty.clone(),
                            label: f.label, default: f.default.clone() });
                    }
                    tagged[side] = Some(Tagged { scope: scope.to_owned(), syntax: m.syntax,
                        reserved: m.reserved.clone(), names: m.reserved_names.clone(), fields });
                    for (&n, &binding) in &deps.tags[side] {
                        if !(1..super::END).contains(&n) { return Err(Error::Invalid); }
                        parts.entry(Branch::Tagged(n)).or_default().layout.push((side, binding));
                    }
                }
                Codec::Ordered { plan } => {
                    if !deps.tags[side].is_empty() { return Err(Error::Invalid); }
                    let mut cursor = Positions { trace, side, step: 0, control: 0, pos: 0, parts: &mut parts };
                    cursor.walk(plan)?;
                    if cursor.step != trace.steps.len() || cursor.control != trace.controls.len()
                        || cursor.pos != checked.raw().len() { return Err(Error::Invalid); }
                    for (&offset, &binding) in &deps.cursors[side] {
                        if offset > checked.raw().len() { return Err(Error::Invalid); }
                        parts.entry(Branch::Cursor(offset)).or_default().layout.push((side, binding));
                    }
                }
            }
            for step in &trace.steps {
                let event = &step.event;
                let key = match step.field {
                    Location::Tagged { number, .. } => Branch::Tagged(number),
                    Location::Sequential { .. } => Branch::Cursor(event.bytes.start),
                };
                let part = parts.entry(key).or_default();
                let raw = checked.raw().get(event.bytes.clone()).ok_or(Error::Invalid)?;
                part.touches.push((side, Touch { site: event.site, access: event.access,
                    bytes: event.bytes.clone(), value: event.value.clone(),
                    payload: Sha256::digest(raw).into() }));
                let mut subscribe = |id: Id| {
                    by_site.entry(id).or_default().insert(key);
                    part.bindings.push((id, deps.sites.get(&id).copied()));
                };
                subscribe(event.site);
                match event.access {
                    Access::Write { origin } => subscribe(origin),
                    Access::Read { consumer: Some(id) } => subscribe(id),
                    _ => {}
                }
            }
        }
        // Include dormant rules: a condition can change false -> true.
        let mut site_rules: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for rule in &ex.rules {
            let conditions = rule.conditions.keys().map(|k| (k, ex.conditions.get(k))).collect::<Vec<_>>();
            let signature = digest(&(rule, conditions))?;
            for key in [&rule.source, &rule.target] {
                match key {
                    Key::Tag { number, .. } => parts.entry(Branch::Tagged(*number))
                        .or_default().rules.push(signature),
                    Key::Site(id) => site_rules.entry(*id).or_default().push(signature),
                }
            }
        }
        for (site, mut rules) in site_rules {
            rules.sort_unstable();
            let signature = digest(&rules)?;
            for key in by_site.get(&site).into_iter().flatten() {
                parts.entry(*key).or_default().rules.push(signature);
            }
        }
        Ok(Self {
            pin, evidence: checked.evidence(), endpoints, tagged, unknown: deps.unknown, parts, by_site,
            rejected: checked.reader().rejected.clone(), groups: BTreeMap::new(),
            consumers: BTreeMap::new(), pending: checked.pending().to_vec(),
        })
    }

    fn changes(&self, next: &Self) -> Changes {
        let mut out = Changes { rebind: self.evidence != next.evidence, ..Changes::default() };
        let mut reset = self.pin != next.pin || self.rejected != next.rejected;
        for side in 0..2 {
            match (&self.tagged[side], &next.tagged[side]) {
                (Some(a), Some(b)) => {
                    reset |= a.scope != b.scope || a.syntax != b.syntax;
                    for n in a.fields.keys().chain(b.fields.keys()) {
                        if a.fields.get(n) != b.fields.get(n) { out.tags.insert(*n); }
                        if a.fields.contains_key(n) != b.fields.contains_key(n) {
                            out.unknown.insert(*n);
                        }
                    }
                    if a.reserved != b.reserved || a.names != b.names || self.unknown[side] != next.unknown[side] {
                        for key in self.parts.keys().chain(next.parts.keys()) {
                            if let Branch::Tagged(n) = key
                                && (!a.fields.contains_key(n) || !b.fields.contains_key(n))
                            {
                                out.unknown.insert(*n);
                                out.tags.insert(*n);
                            }
                        }
                        out.endpoints.extend(self.endpoints);
                        out.endpoints.extend(next.endpoints);
                    }
                }
                (None, None) => {}
                _ => reset = true,
            }
        }
        for &key in self.parts.keys().chain(next.parts.keys()) {
            if reset || self.parts.get(&key) != next.parts.get(&key) {
                match key {
                    Branch::Cursor(pos) => out.suffix(pos),
                    Branch::Tagged(n) => { out.tags.insert(n); }
                }
            }
            if let Branch::Tagged(n) = key && out.tags.contains(&n)
                && self.tagged.iter().chain(&next.tagged).flatten().any(|m| !m.fields.contains_key(&n))
            { out.unknown.insert(n); }
        }
        if reset || out.from.is_some() || !out.tags.is_empty() || self.pending != next.pending {
            out.endpoints.extend(self.endpoints);
            out.endpoints.extend(next.endpoints);
        }
        for index in [self, next] {
            for (site, keys) in &index.by_site {
                if keys.iter().any(|key| out.affects(*key)) { out.sites.insert(*site); }
            }
        }
        out
    }

    fn update(&mut self, checked: &Checked<'_>, previous: Option<&Self>, changes: &mut Changes) {
        let mut current: BTreeMap<Branch, Vec<&Transfer>> = BTreeMap::new();
        for mapping in checked.transfers() {
            current.entry(branch(&mapping.source, mapping.bytes.start)).or_default().push(mapping);
        }
        // Never keep a mapping because its new group is absent. Use both
        // ends of the difference so deletion of the last consumer retracts it.
        if let Some(old) = previous {
            for (&key, group) in &old.groups {
                if !changes.affects(key) && current.get(&key)
                    .is_some_and(|v| v.iter().copied().eq(group.iter()))
                {
                    self.groups.insert(key, Arc::clone(group));
                } else {
                    changes.consumers.extend(group.iter().map(|m| m.consumer));
                }
            }
        }
        for (key, rows) in current {
            if self.groups.contains_key(&key) { continue; }
            changes.consumers.extend(rows.iter().map(|row| row.consumer));
            self.groups.insert(key, Arc::new(rows.into_iter().cloned().collect()));
        }
        if let Some(old) = previous {
            for (id, answers) in &old.consumers {
                if !changes.consumers.contains(id) { self.consumers.insert(*id, Arc::clone(answers)); }
            }
        }
        // Keep wire order across repeated tags. A consumer may also read
        // unaffected fields, so rebuild its answer from all its current uses.
        let mut rebuild: BTreeMap<Id, Vec<Transfer>> = BTreeMap::new();
        for mapping in checked.transfers() {
            if changes.consumers.contains(&mapping.consumer) {
                rebuild.entry(mapping.consumer).or_default().push(mapping.clone());
            }
        }
        self.consumers.extend(rebuild.into_iter().map(|(id, rows)| (id, Arc::new(rows))));
    }

    pub fn build(checked: &Checked<'_>, deps: &Subscriptions) -> Result<Self> {
        let mut index = Self::scan(checked, deps)?;
        index.update(checked, None, &mut Changes::default());
        Ok(index)
    }

    pub fn refresh(&self, checked: &Checked<'_>, deps: &Subscriptions) -> Result<(Self, Changes)> {
        let mut next = Self::scan(checked, deps)?;
        let mut delta = self.changes(&next);
        next.update(checked, Some(self), &mut delta);
        Ok((next, delta))
    }
}

impl Changes {
    pub fn affects(&self, key: Branch) -> bool {
        match key {
            Branch::Tagged(n) => self.tags.contains(&n),
            Branch::Cursor(offset) => self.from.is_some_and(|first| first <= offset),
        }
    }
}
