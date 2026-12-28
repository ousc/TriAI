//! Immutable S12 snapshots. The inputs are complete authorized collections,
//! not producer-supplied dirty lists. Reuse only the normalized answer;
//! source and lease lookups always refer to the successor snapshot.
use super::{
    Collection, Consumer, Domain, Id, Nat, Send, Subscription, Task,
    attempts::{History, Message, Parent, Position},
    routing::{Error, Pending, Scheduler, Window, matches_topic},
};
use crate::runtime::EventKey;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Attempt {
    pub message: Message,
    pub number: Nat,
}

#[derive(Debug, Default)]
pub struct Changes {
    /// Includes removed keys, for withdrawing old supports.
    pub queues: BTreeSet<Id>,
    pub publishers: BTreeSet<Id>,
    pub events: BTreeSet<EventKey>,
    pub attempts: BTreeSet<Attempt>,
    /// Source-only changes (including an archive growing around an unchanged
    /// excerpt) invalidate explanation bindings, not the attempt result.
    pub rebind: BTreeSet<EventKey>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub eligible: Option<Window>,
    pub pending: BTreeSet<Pending>,
}

/// (group, consumer, subscription) preserves group competition and all
/// independently matching subscriptions. None means an inactive submission.
pub type Choices = Option<BTreeMap<(String, Id, Id), Choice>>;
pub type Local = BTreeMap<Id, Option<Window>>;

type TopicIndex = BTreeMap<Domain, BTreeMap<String, BTreeSet<Id>>>;
type Source = (String, String, Nat, Nat, Id, usize, usize);

pub struct Index<'a> {
    rule: Id,
    inputs: &'a [Collection],
    history: &'a History,
    scheduler: &'a Scheduler,
    tasks: BTreeMap<Id, (&'a Collection, &'a Task)>,
    queues: BTreeMap<Id, BTreeSet<Id>>,
    bodies: BTreeMap<(Id, usize, usize), BTreeSet<Id>>,
    sends: BTreeMap<Id, &'a Send>,
    topics: TopicIndex,
    consumers: BTreeMap<Id, &'a Consumer>,
    subscriptions: BTreeMap<Id, (&'a Consumer, &'a Subscription)>,
    groups: BTreeMap<(Domain, String), BTreeSet<Id>>,
    sources: BTreeMap<EventKey, BTreeSet<Source>>,
    content: BTreeMap<EventKey, (Nat, Nat, Id)>,
    children: BTreeMap<EventKey, BTreeSet<EventKey>>,
    sites: BTreeMap<Id, BTreeSet<EventKey>>,
    routes: BTreeMap<Id, Arc<Choices>>,
    local: BTreeMap<Id, Arc<Local>>,
}

fn changed<K: Ord + Clone, V: PartialEq>(
    old: &BTreeMap<K, V>, new: &BTreeMap<K, V>,
) -> BTreeSet<K> {
    old.keys().chain(new.keys()).filter(|key| old.get(*key) != new.get(*key)).cloned().collect()
}

impl<'a> Index<'a> {
    fn index(rule: Id, inputs: &'a [Collection], scheduler: &'a Scheduler, history: &'a History)
        -> Result<Self, Error>
    {
        let mut index = Self {
            rule, inputs, history, scheduler, tasks: BTreeMap::new(), queues: BTreeMap::new(),
            bodies: BTreeMap::new(), sends: BTreeMap::new(), topics: TopicIndex::new(),
            consumers: BTreeMap::new(), subscriptions: BTreeMap::new(), groups: BTreeMap::new(),
            sources: BTreeMap::new(), content: BTreeMap::new(),
            children: BTreeMap::new(), sites: BTreeMap::new(),
            routes: BTreeMap::new(), local: BTreeMap::new(),
        };
        for input in inputs {
            for task in &input.tasks {
                if index.tasks.insert(task.id, (input, task)).is_some() { return Err(Error::DuplicateSite); }
                index.queues.entry(task.queue_id).or_default().insert(task.id);
                let span = &task.callback.entry;
                index.bodies.entry((task.queue_id, span.start, span.end)).or_default().insert(task.id);
            }
            for send in &input.sends {
                if index.sends.insert(send.id, send).is_some() { return Err(Error::DuplicateSite); }
                index.topics.entry(send.domain.clone()).or_default()
                    .entry(send.topic.value.clone()).or_default().insert(send.id);
            }
            for receiver in &input.consumers {
                if index.consumers.insert(receiver.id, receiver).is_some() { return Err(Error::DuplicateSite); }
                index.groups.entry((receiver.domain.clone(), receiver.group.value.clone()))
                    .or_default().insert(receiver.id);
                for sub in &receiver.subscriptions {
                    if index.subscriptions.insert(sub.id, (receiver, sub)).is_some() {
                        return Err(Error::DuplicateSite);
                    }
                }
            }
        }
        // Hash a shared archived trace once. A new excerpt with the same
        // transport identity still changes the support for its event.
        let mut archives = BTreeMap::new();
        for (key, group) in history.events() {
            for source in history.sources(key) {
                let h = source.header();
                index.content.entry(key.clone()).or_insert_with(||
                    (h.build.clone(), h.deployment.clone(), Sha256::digest(source.excerpt()).into()));
                let raw = source.raw();
                let hash = *archives.entry((raw.as_ptr(), raw.len()))
                    .or_insert_with(|| Id::from(Sha256::digest(raw)));
                index.sources.entry(key.clone()).or_default().insert((
                    h.producer.clone(), h.version.clone(), h.build.clone(), h.deployment.clone(),
                    hash, h.lo, h.hi,
                ));
            }
            for (item, member) in group.members.iter().enumerate() {
                if let Parent::Observed(parent) = &member.parent {
                    index.children.entry(parent.event.clone()).or_default().insert(key.clone());
                }
                if let Some(probe) = history.probe(&Position { event: key.clone(), item }) {
                    index.sites.entry(probe.site).or_default().insert(key.clone());
                }
            }
        }
        Ok(index)
    }

    pub fn build(rule: Id, inputs: &'a [Collection], scheduler: &'a Scheduler, history: &'a History)
        -> Result<Self, Error>
    {
        let mut index = Self::index(rule, inputs, scheduler, history)?;
        index.evaluate(None, &Changes::default())?;
        Ok(index)
    }

    pub fn routes(&self) -> &BTreeMap<Id, Arc<Choices>> { &self.routes }
    pub fn local(&self) -> &BTreeMap<Id, Arc<Local>> { &self.local }
    pub fn history(&self) -> &History { self.history }

    pub fn body(&self, queue: Id, start: usize, end: usize) -> Option<&BTreeSet<Id>> {
        self.bodies.get(&(queue, start, end))
    }

    pub fn group(&self, domain: &Domain, group: &str) -> Option<&BTreeSet<Id>> {
        self.groups.get(&(domain.clone(), group.to_owned()))
    }

    fn evaluate(&mut self, previous: Option<&Index<'_>>, changes: &Changes) -> Result<(), Error> {
        for (id, send) in &self.sends {
            if !changes.publishers.contains(id)
                && let Some(old) = previous.and_then(|p| p.routes.get(id))
            {
                self.routes.insert(*id, Arc::clone(old));
                continue;
            }
            let result = self.scheduler.routes(send, self.inputs)?.map(|routes| {
                let mut choices = BTreeMap::new();
                for (group, members) in routes.groups {
                    for (consumer, reasons) in members {
                        for candidate in reasons {
                            choices.insert((group.clone(), consumer, candidate.subscription.id),
                                Choice { eligible: candidate.eligible, pending: candidate.pending });
                        }
                    }
                }
                choices
            });
            self.routes.insert(*id, Arc::new(result));
        }
        for (queue, tasks) in &self.queues {
            if !changes.queues.contains(queue)
                && let Some(old) = previous.and_then(|p| p.local.get(queue))
            {
                self.local.insert(*queue, Arc::clone(old));
                continue;
            }
            let first = tasks.first().ok_or(Error::InvalidSchedule)?;
            let owner = self.tasks[first].0;
            let result = self.scheduler.local(owner, *queue)?.into_iter()
                .map(|local| (local.task.id, local.eligible)).collect();
            self.local.insert(*queue, Arc::new(result));
        }
        Ok(())
    }

    fn overlap(&self, consumer: &Consumer, sub: &Subscription, affected: &mut BTreeSet<Id>) {
        let Some(topics) = self.topics.get(&consumer.domain) else { return };
        if !sub.pattern {
            if let Some(ids) = topics.get(&sub.topic.value) { affected.extend(ids); }
            return;
        }
        for (topic, ids) in topics {
            if matches_topic(sub, topic) != Some(false) { affected.extend(ids); }
        }
    }

    /// Probe both sides even for an empty old answer. Time windows and
    /// filters deliberately do not narrow the invalidation lookup.
    fn changes(&self, next: &Index<'_>) -> Changes {
        let mut change = Changes::default();
        let before = self.scheduler.source().header();
        let after = next.scheduler.source().header();
        let reset = self.rule != next.rule || self.scheduler.clock() != next.scheduler.clock()
            || before.producer != after.producer || before.version != after.version
            || before.build != after.build || before.deployment != after.deployment;
        let mut sites = BTreeSet::new();
        for index in [self, next] {
            for (id, (_, task)) in &index.tasks {
                if reset || self.tasks.get(id).map(|(_, t)| *t) != next.tasks.get(id).map(|(_, t)| *t)
                    || self.scheduler.timing(id) != next.scheduler.timing(id)
                {
                    change.queues.insert(task.queue_id);
                    sites.insert(*id);
                }
            }
            for id in index.sends.keys() {
                if reset || self.sends.get(id) != next.sends.get(id)
                    || self.scheduler.timing(id) != next.scheduler.timing(id)
                {
                    change.publishers.insert(*id);
                }
            }
            for (id, (consumer, sub)) in &index.subscriptions {
                if reset || self.subscriptions.get(id) != next.subscriptions.get(id)
                    || self.scheduler.lease(id) != next.scheduler.lease(id)
                {
                    index.overlap(consumer, sub, &mut change.publishers);
                    sites.insert(consumer.id);
                }
            }
        }
        sites.extend(changed(&self.consumers, &next.consumers));
        sites.extend(change.publishers.iter().copied());
        change.events = changed(self.history.events(), next.history.events());
        change.events.extend(changed(&self.content, &next.content));
        change.rebind = changed(&self.sources, &next.sources);
        for index in [self, next] {
            if self.rule != next.rule { change.events.extend(index.history.events().keys().cloned()); }
            for site in &sites {
                if let Some(keys) = index.sites.get(site) { change.events.extend(keys.iter().cloned()); }
            }
        }
        // Traverse forward only. A new retry reads an old submission; it
        // does not invalidate that submission or its earlier failed attempt.
        let mut work: VecDeque<_> = change.events.iter().cloned().collect();
        while let Some(key) = work.pop_front() {
            for index in [self, next] {
                if let Some(group) = index.history.events().get(&key) {
                    for member in &group.members {
                        change.attempts.insert(Attempt {
                            message: member.message.clone(), number: key.attempt.clone(),
                        });
                    }
                }
                for child in index.children.get(&key).into_iter().flatten() {
                    if change.events.insert(child.clone()) { work.push_back(child.clone()); }
                }
            }
        }
        let mut rebind: VecDeque<_> = change.rebind.iter().cloned().collect();
        while let Some(key) = rebind.pop_front() {
            for index in [self, next] {
                for child in index.children.get(&key).into_iter().flatten() {
                    if change.rebind.insert(child.clone()) { rebind.push_back(child.clone()); }
                }
            }
        }
        change.rebind.retain(|key| !change.events.contains(key));
        change
    }

    pub fn refresh<'b>(&self, rule: Id, inputs: &'b [Collection], scheduler: &'b Scheduler,
        history: &'b History) -> Result<(Index<'b>, Changes), Error>
    {
        let mut next = Index::index(rule, inputs, scheduler, history)?;
        let changes = self.changes(&next);
        next.evaluate(Some(self), &changes)?;
        Ok((next, changes))
    }
}
