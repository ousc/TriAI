//! Incremental S09 routing. Index inputs at every reached listener, even
//! when nothing matched. Rebuild an affected path from the original request
//! so a deleted edge cannot keep its downstream supports alive.
use super::{Gateway, Id, Incoming, Request, Result, Error, authority, literal};
use crate::production::s09::{
    address, express::{Outcome, Visit}, verify::Exit,
};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

/// Selected forwarding links map a cluster to (listener, discovery proof).
/// These Envoy rules do not modify HTTP authority. Each listener is pinned
/// to the same visible origin, even when the physical upstream host differs.
pub struct Node<'a> {
    pub gateway: &'a Gateway<'a>,
    pub forward: BTreeMap<String, (Id, Id)>,
}
pub type Network<'a> = BTreeMap<Id, Node<'a>>;

pub struct Query<'a> {
    pub entry: Id,
    pub request: &'a Request,
    pub headers: &'a BTreeMap<String, String>,
    pub complete: bool,
}
pub type Queries<'a> = BTreeMap<Id, Query<'a>>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    prefix: bool,
    pattern: String,
    rewrite: Option<String>,
    cluster: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Link(Id, Id),
    Server { host: String, port: u16, source: Id, framework: Id },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Revision {
    deployment: Id,
    origin: String,
    virtual_host: Option<String>,
    routes: Id,
    discovery: Id,
    ordered: Vec<Rule>,
    targets: BTreeMap<String, Target>,
}

fn revisions(network: &Network<'_>) -> Result<BTreeMap<Id, Revision>> {
    let mut all = BTreeMap::new();
    for (&id, node) in network {
        let g = node.gateway;
        let key = authority(&g.listener.origin)?;
        let host = g.domains.get(&key).map(|&i| &g.config.virtual_hosts[i]);
        let mut ordered = Vec::new();
        for r in host.into_iter().flat_map(|h| &h.routes) {
            let pattern = r.matcher.prefix.as_ref().or(r.matcher.path.as_ref()).ok_or(Error::Invalid)?;
            ordered.push(Rule {
                prefix: r.matcher.prefix.is_some(), pattern: pattern.clone(),
                rewrite: r.route.prefix_rewrite.clone(), cluster: r.route.cluster.clone(),
            });
        }
        let mut targets = BTreeMap::new();
        for (key, &(next, proof)) in &node.forward {
            if g.backends.contains_key(key) { return Err(Error::Invalid); }
            targets.insert(key.clone(), Target::Link(next, proof));
        }
        for (key, target) in &g.backends {
            targets.insert(key.clone(), Target::Server {
                host: target.host.clone(), port: target.port, source: target.service.source,
                framework: target.service.manifest,
            });
        }
        all.insert(id, Revision {
            deployment: g.listener.deployment, origin: g.listener.origin.to_ascii_lowercase(),
            virtual_host: host.map(|h| h.name.clone()), routes: g.listener.routes,
            discovery: g.listener.discovery, ordered, targets,
        });
    }
    Ok(all)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Scope {
    pub deployment: Id,
    pub listener: Id,
    pub origin: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hop {
    pub listener: Id,
    pub before: String,
    pub selected: Option<Selected>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    pub index: usize,
    pub cluster: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    MissingListener,
    NoMatch,
    MissingTarget,
    Cycle,
    Dispatch {
        host: String,
        port: u16,
        registrations: Vec<Range<usize>>,
        guards: Vec<(Range<usize>, bool)>,
        exit: Exit,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub input: Id,
    pub deployment: Id,
    pub origin: String,
    pub method: String,
    pub hops: Vec<Hop>,
    pub end: End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Support {
    pub input: Id,
    pub source: Id,
    pub configuration: Id,
    /// All required objects for this path, in traversal order. A second
    /// path remains a separate group even if it ends at the same callback.
    pub objects: Vec<Id>,
}

type Subscribers = BTreeMap<String, BTreeMap<String, BTreeSet<Id>>>;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct State {
    revisions: BTreeMap<Id, Revision>,
    paths: BTreeMap<Id, Path>,
    supports: BTreeMap<Id, Support>,
    // Scope -> incoming path -> method -> query identities.
    watches: BTreeMap<Scope, Subscribers>,
    services: BTreeMap<(Id, String), BTreeSet<Id>>,
}

pub struct Refresh {
    pub current: State,
    pub recomputed: BTreeSet<Id>,
    pub retired: BTreeSet<Id>,
    pub support_changes: BTreeSet<Id>,
}

struct Start {
    input: Id,
    origin: String,
    method: String,
    path: String,
}

fn start(q: &Query<'_>) -> Result<Start> {
    let r = q.request;
    let url = r.url.resolved.as_deref().ok_or(Error::Unsupported)?;
    let addr = address(url).ok_or(Error::Unsupported)?;
    authority(&addr.origin)?;
    if !literal(&addr.path) { return Err(Error::Unsupported); }
    let raw = r.method.resolved.as_deref().ok_or(Error::Unsupported)?;
    let method = raw.to_ascii_uppercase();
    match method.as_str() {
        "HEAD" | "GET" if r.body.is_none() => {}
        "POST" | "PUT" | "DELETE" | "OPTIONS" => {}
        "PATCH" if raw == "PATCH" => {}
        _ => return Err(Error::Unsupported),
    }
    let bytes = serde_json::to_vec(&("triai-s09-query/1", q.entry, r.input.deployment,
        r.input.source, r.input.environment, &r.send, url, raw,
        r.body.as_ref().map(|v| &v.resolved), q.headers, q.complete)).map_err(|_| Error::Invalid)?;
    Ok(Start { input: Sha256::digest(bytes).into(), origin: addr.origin.to_ascii_lowercase(),
        method, path: addr.path })
}

fn walk(network: &Network<'_>, q: &Query<'_>, start: Start, fuel: &mut usize) -> Result<Path> {
    let mut out = Path {
        input: start.input, deployment: q.request.input.deployment, origin: start.origin,
        method: start.method, hops: vec![], end: End::MissingListener,
    };
    let mut current = q.entry;
    let mut before = start.path;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert((current, before.clone())) { out.end = End::Cycle; break; }
        if out.hops.len() >= 128 { return Err(Error::Limit); }
        *fuel = fuel.checked_sub(1).ok_or(Error::Limit)?;
        out.hops.push(Hop { listener: current, before: before.clone(), selected: None });
        let Some(node) = network.get(&current) else { break };
        let gateway = node.gateway;
        if gateway.listener.deployment != out.deployment
            || !gateway.listener.origin.eq_ignore_ascii_case(&out.origin)
        { break; }
        let authority = authority(&out.origin)?;
        let Some(&i) = gateway.domains.get(&authority) else { out.end = End::NoMatch; break };
        let mut chosen = None;
        for (index, route) in gateway.config.virtual_hosts[i].routes.iter().enumerate() {
            *fuel = fuel.checked_sub(1).ok_or(Error::Limit)?;
            if let Some(after) = route.rewrite(&before)? {
                chosen = Some(Selected { index, cluster: route.route.cluster.clone(), after });
                break;
            }
        }
        let Some(rule) = chosen else { out.end = End::NoMatch; break };
        let next = node.forward.get(&rule.cluster);
        let target = gateway.backends.get(&rule.cluster);
        before = rule.after.clone();
        out.hops.last_mut().ok_or(Error::Invalid)?.selected = Some(rule);
        if let Some(&(id, _)) = next { current = id; continue; }
        let Some(target) = target else { out.end = End::MissingTarget; break };
        let result = target.service.dispatch(&Incoming {
            method: &out.method, path: &before, headers: q.headers, headers_complete: q.complete,
        })?;
        let mut registrations = vec![];
        let mut guards = vec![];
        for visit in result.visits {
            match visit {
                Visit::Compare { matched: true, layer, .. } => registrations.push(layer.registration.clone()),
                Visit::Gate { condition, terminated } => guards.push((condition, terminated)),
                _ => {}
            }
        }
        let exit = match result.outcome {
            Outcome::Handler { definition, status, .. } => Exit::Handler(definition, status),
            Outcome::Reject { definition, status, .. } => Exit::Reject(definition, status),
            Outcome::Fallback { definition, status, .. } => Exit::Fallback(definition, status),
            Outcome::Redirect { definition, status, location, .. } =>
                Exit::Redirect(definition, status, location.to_owned()),
            Outcome::Fallthrough => Exit::Fallthrough,
        };
        out.end = End::Dispatch { host: target.host.clone(), port: target.port, registrations, guards, exit };
        break;
    }
    Ok(out)
}

fn scope(id: Id, node: &Revision) -> Scope {
    Scope { deployment: node.deployment, listener: id, origin: node.origin.clone() }
}

impl State {
    pub fn paths(&self) -> &BTreeMap<Id, Path> { &self.paths }
    pub fn supports(&self) -> &BTreeMap<Id, Support> { &self.supports }

    /// This includes prior misses. Limit by verb only for changes that
    /// actually restrict the method. Envoy path rules here apply to all.
    pub fn subscribers(&self, key: &Scope, prefix: &str, method: Option<&str>) -> BTreeSet<Id> {
        let mut ids = BTreeSet::new();
        if let Some(paths) = self.watches.get(key) {
            for (_, methods) in paths.range(prefix.to_owned()..).take_while(|(p,_)| p.starts_with(prefix)) {
                if let Some(verb) = method {
                    if let Some(group) = methods.get(verb) { ids.extend(group); }
                } else {
                    ids.extend(methods.values().flatten());
                }
            }
        }
        ids
    }

    fn changed(&self, next: &BTreeMap<Id, Revision>) -> BTreeSet<Id> {
        let mut dirty = BTreeSet::new();
        let listeners: BTreeSet<_> = self.revisions.keys().chain(next.keys()).copied().collect();
        for id in listeners {
            let old = self.revisions.get(&id);
            let new = next.get(&id);
            if old == new { continue; }
            let (a,b) = match (old,new) {
                (Some(a),Some(b)) if a.deployment == b.deployment && a.origin == b.origin
                    && a.virtual_host == b.virtual_host => (a,b),
                _ => {
                    for n in [old,new].into_iter().flatten() {
                        dirty.extend(self.subscribers(&scope(id,n), "", None));
                    }
                    continue;
                }
            };
            let key = scope(id,a);
            let mut patterns = BTreeSet::new();
            for i in 0..a.ordered.len().max(b.ordered.len()) {
                let pair = [a.ordered.get(i), b.ordered.get(i)];
                if pair[0] == pair[1] { continue; }
                // Compare ordinals, not just set membership. Both match
                // domains count even if the old winner shadowed this rule.
                for rule in pair.into_iter().flatten() {
                    patterns.insert((rule.prefix, rule.pattern.as_str()));
                }
            }
            for (prefix, pattern) in patterns {
                if prefix {
                    dirty.extend(self.subscribers(&key, pattern, None));
                } else if let Some(methods) = self.watches.get(&key).and_then(|p| p.get(pattern)) {
                    dirty.extend(methods.values().flatten());
                }
            }
            for cluster in a.targets.keys().chain(b.targets.keys()) {
                if a.targets.get(cluster) != b.targets.get(cluster) {
                    if let Some(ids) = self.services.get(&(id,cluster.clone())) { dirty.extend(ids); }
                }
            }
        }
        dirty
    }

    fn record(&mut self, id: Id, request: &Request, path: Path) {
        let mut support = Support { input: path.input, source: request.input.source,
            configuration: request.input.environment, objects: vec![] };
        for hop in &path.hops {
            let key = Scope {
                deployment: path.deployment, listener: hop.listener, origin: path.origin.clone(),
            };
            self.watches.entry(key).or_default().entry(hop.before.clone()).or_default()
                .entry(path.method.clone()).or_default().insert(id);
            let Some(node) = self.revisions.get(&hop.listener) else { continue };
            if node.deployment != path.deployment || node.origin != path.origin { continue; }
            support.objects.extend([node.discovery, node.routes]);
            if let Some(selected) = &hop.selected {
                self.services.entry((hop.listener,selected.cluster.clone())).or_default().insert(id);
                match node.targets.get(&selected.cluster) {
                    Some(Target::Link(_, proof)) => support.objects.push(*proof),
                    Some(Target::Server { source, framework, .. }) => support.objects.extend([*source,*framework]),
                    None => {}
                }
            }
        }
        self.supports.insert(id,support);
        self.paths.insert(id,path);
    }

    pub fn build(network: &Network<'_>, queries: &Queries<'_>, fuel: usize) -> Result<Self> {
        Ok(Self::default().refresh(network, queries, fuel)?.current)
    }

    /// Independent of the previous frontier and subscriptions. Compare
    /// misses, rejected paths, intermediate rewrites and proof groups as
    /// well as final handlers. Run only when reserving a full replay.
    pub fn matches_full(&self, network: &Network<'_>, queries: &Queries<'_>, fuel: usize)
        -> Result<bool> {
        let rebuilt = Self::build(network, queries, fuel)?;
        Ok(self == &rebuilt)
    }

    /// Recompute deterministic rewrite chains until they select a terminal,
    /// miss, or repeat the exact state. A growing chain that exceeds the
    /// budget aborts this refresh; the previous state remains usable.
    pub fn refresh(&self, network: &Network<'_>, queries: &Queries<'_>, mut fuel: usize)
        -> Result<Refresh> {
        let mut current = State { revisions: revisions(network)?, ..State::default() };
        let dirty = self.changed(&current.revisions);
        let retired = self.paths.keys().filter(|id| !queries.contains_key(*id)).copied().collect();
        let mut recomputed = BTreeSet::new();
        let mut support_changes = BTreeSet::new();
        for (&id, q) in queries {
            let input = start(q)?;
            let path = match self.paths.get(&id) {
                Some(old) if !dirty.contains(&id) && old.input == input.input => old.clone(),
                _ => {
                    recomputed.insert(id);
                    walk(network, q, input, &mut fuel)?
                }
            };
            // Rebind authorized provenance on all retained paths. A comment-
            // only config edit need not repeat dispatch but changes its proof.
            current.record(id, q.request, path);
            if self.supports.get(&id) != current.supports.get(&id) { support_changes.insert(id); }
        }
        Ok(Refresh { current, recomputed, retired, support_changes })
    }
}
