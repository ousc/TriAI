//! Retrieval hints are directional. They are never accepted as proof.
use super::*;
use pairing::keys;
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
const READ: usize = 4096;
pub(super) struct Search {
    pub action: String,
    pub subject: String,
    pub terms: Vec<String>,
    pub owners: Vec<String>,
    pub actions: Vec<String>,
    pub op: String,
    pub stage: String,
}
fn words(s: &str) -> Vec<String> {
    keys(s)
        .into_iter()
        .filter(|x| {
            x.len() >= 2
                && !matches!(
                    x.as_str(),
                    "and"
                        | "using"
                        | "or"
                        | "with"
                        | "of"
                        | "the"
                        | "to"
                        | "an"
                        | "in"
                        | "is"
                        | "be"
                        | "not"
                        | "for"
                        | "as"
                        | "are"
                        | "can"
                        | "this"
                        | "must"
                        | "if"
                        | "it"
                        | "when"
                        | "that"
                        | "from"
                        | "have"
                        | "by"
                        | "then"
                        | "which"
                        | "where"
                        | "will"
                        | "otherwise"
                )
        })
        .collect()
}
impl Search {
    pub fn new(d: &Duty) -> Self {
        let owners = words(&format!("{} {}", d.subject, d.terms.join(" ")));
        let mut actions = words(&format!(
            "{} {} {} {}",
            d.action,
            d.outcome,
            d.span.text,
            d.roles
                .iter()
                .map(|r| r.kind.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        ));
        if actions.iter().any(|s| s == "index") {
            actions.extend(
                [
                    "idx",
                    "index",
                    "subscript",
                    "bound",
                    "range",
                    "lower",
                    "upper",
                ]
                .map(String::from),
            )
        }
        if actions.iter().any(|s| s == "literal") {
            actions.extend(["literal", "token", "range", "integer", "number"].map(String::from))
        }
        if actions.iter().any(|s| s == "argument") {
            actions.extend(["arg", "param", "inout", "actual", "mutable"].map(String::from))
        }
        actions.sort();
        actions.dedup();
        let mut terms = owners.clone();
        terms.extend(actions.clone());
        terms.sort();
        terms.dedup();
        Self {
            action: d.action.clone(),
            subject: d.subject.to_ascii_lowercase(),
            terms,
            owners,
            actions,
            op: d.op.clone(),
            stage: d.stage.clone(),
        }
    }
}
struct Posting {
    ids: Vec<u32>,
    digest: [u8; 32],
}
type Scope = (usize, usize);
type DispatchSites = BTreeSet<(usize, Scope)>;

pub(super) struct Index {
    // Keep the originating point on each imported dispatch. An endpoint-only
    // projection cannot distinguish callers sharing a callee.
    dispatch_sites: HashMap<Scope, DispatchSites>,
    // Incoming navigation is indexed by destination declaration and unit.
    // This is a reverse view of imported locations, never a new call binding.
    incoming: HashMap<(usize, usize), Vec<usize>>,
    // Source spans of enclosing conditions and projected inputs, only on
    // diagnostic or assertion points. This is a retrieval hint, not proof.
    control_inputs: HashMap<usize, Vec<(usize, usize, String)>>,
    control_points: HashMap<(usize, usize, usize, usize, String), Vec<usize>>,
    negative_exits: HashMap<(usize, usize), Vec<usize>>,
    decl_end: Vec<usize>,
    markers: Vec<u8>,
    pub checked_returns: BTreeMap<String, Vec<usize>>,
    ranges: Vec<(usize, usize)>,
    projected: BTreeMap<usize, usize>,
    generated: BTreeMap<(usize, usize), (usize, Vec<usize>)>,
    pub forward: BTreeMap<usize, Vec<(Call, Vec<usize>)>>,
    facets: Vec<[i8; 7]>,
    pub sites: Vec<(usize, u64)>,
    dictionary: HashMap<String, u32>,
    post: Vec<Posting>,
    features: Vec<Vec<u32>>,
    weights: Vec<u8>,
    decl: Vec<usize>,
    phases: Vec<u8>,
    families: HashMap<[u8; 3], Vec<String>>,
}
fn cmp(op: &str) -> &str {
    match op {
        "==" | "!=" => "equal",
        ">" | "<" | ">=" | "<=" => "order",
        _ => op,
    }
}
fn structural(op: &str, stage: &str) -> [String; 2] {
    [format!("op:{}", cmp(op)), format!("phase:{stage}")]
}
impl Index {
    pub fn new(tasks: &[Search]) -> Self {
        let mut dictionary = HashMap::new();
        for t in tasks {
            for k in t.terms.iter().cloned().chain(structural(&t.op, &t.stage)) {
                let n = dictionary.len() as u32;
                dictionary.entry(k).or_insert(n);
            }
        }
        let post = (0..dictionary.len())
            .map(|_| Posting {
                ids: vec![],
                digest: [0; 32],
            })
            .collect();
        let mut families = HashMap::<[u8; 3], Vec<String>>::new();
        for t in tasks {
            for w in &t.owners {
                if w.len() >= 4 && w.is_ascii() && w.bytes().all(|x| x.is_ascii_alphanumeric()) {
                    let names = families
                        .entry(w.as_bytes()[..3].try_into().unwrap())
                        .or_default();
                    if !names.contains(w) {
                        names.push(w.clone())
                    }
                }
            }
        }
        Self {
            incoming: Default::default(),
            control_inputs: Default::default(),
            control_points: Default::default(),
            dispatch_sites: Default::default(),
            negative_exits: Default::default(),
            decl_end: vec![],
            markers: vec![],
            checked_returns: Default::default(),
            ranges: vec![],
            projected: Default::default(),
            generated: Default::default(),
            forward: Default::default(),
            facets: vec![],
            sites: vec![],
            features: vec![],
            weights: vec![],
            decl: vec![],
            phases: vec![],
            families,
            dictionary,
            post,
        }
    }
    pub fn len(&self) -> usize {
        self.sites.len()
    }
    pub fn add(&mut self, i: usize, offset: u64, p: &Point) {
        self.facets.push(
            if p.terms
                .iter()
                .any(|x| x.len() >= 3 && x.as_bytes()[0].is_ascii_uppercase())
                || !p.controls.is_empty()
            {
                location::facets(p)
            } else {
                [0; 7]
            },
        );
        let id = self.sites.len() as u32;
        if p.outcome == "return" && p.effect.text.contains("&&") && p.guard.text.contains('(') {
            for name in location::negative_type_tests(p) {
                if self.dictionary.contains_key(&name) {
                    self.checked_returns
                        .entry(name)
                        .or_default()
                        .push(id as usize);
                }
            }
        }

        if p.op == "projection" && p.outcome == "call" {
            self.projected.insert(id as usize, p.effect.start);
        }
        if p.outcome == "generate"
            && !p.controls.is_empty()
            && matches!(p.op.as_str(), "<" | ">" | "<=" | ">=" | "==" | "!=")
        {
            self.generated
                .entry((i, p.decl.start))
                .or_insert_with(|| (p.decl.end, vec![]))
                .1
                .push(id as usize);
        }
        self.sites.push((i, offset));
        self.decl.push(p.decl.start);
        self.decl_end.push(p.decl.end);
        let g = &p.guard.text;
        let typed = g.contains('<') && g.contains('>') && g.contains('(');
        let discriminant = typed || g.contains("::") || g.contains(".Is");
        let outcome = p.outcome.starts_with("diagnostic") || p.outcome == "throw";
        if (outcome || p.outcome == "assertion") && !p.controls.is_empty() {
            let mut inputs = vec![];
            for operand in p.operands.iter().filter(|v| {
                !v.owner.is_empty() && (v.span.text.contains('.') || v.span.text.contains("->"))
            }) {
                for c in &p.controls {
                    if (p.outcome != "assertion"
                        || (c.start <= p.guard.start && p.guard.end <= c.end))
                        && inputs.len() < 16
                    {
                        inputs.push((c.start, c.end, operand.owner.clone()));
                    }
                }
            }
            if !inputs.is_empty() {
                if p.outcome == "assertion" {
                    for (a, b, name) in inputs {
                        self.control_points
                            .entry((i, p.decl.start, a, b, name))
                            .or_default()
                            .push(id as usize);
                    }
                } else {
                    self.control_inputs.insert(id as usize, inputs);
                }
            }
        }
        self.markers.push(
            u8::from(discriminant)
                | (u8::from(typed) << 1)
                | (u8::from(outcome) << 2)
                | (u8::from(p.outcome == "generate") << 3)
                | (u8::from(
                    p.op == "projection" || p.outcome == "type" || p.outcome == "return" && typed,
                ) << 5)
                | (u8::from(p.outcome == "assertion" && !p.controls.is_empty()) << 6)
                | (u8::from(
                    (p.outcome == "return"
                        && p.guard.text.starts_with('!')
                        && p.guard.text.contains('('))
                        || (p.outcome == "branch"
                            && p.effect.text.contains("return ")
                            && p.effect.text.contains('('))
                        || (outcome && p.guard.text.starts_with('!')),
                ) << 7),
        );
        if self.markers[id as usize] & 128 != 0 {
            self.negative_exits
                .entry((i, p.decl.start))
                .or_default()
                .push(id as usize);
        }
        self.ranges.push((
            p.guard.start.min(p.effect.start),
            p.guard.end.max(p.effect.end),
        ));
        self.phases.push(match p.stage.as_str() {
            "parse" => 1,
            "typecheck" => 2,
            "analysis" => 3,
            "generation" => 4,
            "runtime" => 5,
            _ => 0,
        });
        let mut tokens = keys(&p.terms.join(" "));
        for w in &p.terms {
            // Preserve compound type references behind common predicate prefixes.
            for prefix in [
                "Is", "Get", "Set", "Has", "Check", "Met", "IsMet", "As", "To", "From",
            ] {
                if let Some(suffix) = w
                    .strip_prefix(prefix)
                    .filter(|t| t.as_bytes().first().is_some_and(u8::is_ascii_uppercase))
                {
                    tokens.extend(keys(suffix));
                }
            }
        }
        // Control guards often carry the only owning type. Use identifier tokens,
        // excluding comments and strings; none of these hints proves a binding.
        for span in &p.controls {
            if span.text.len() <= 512 && !span.text.contains(['"', '/', '\'']) {
                tokens.extend(keys(&span.text))
            }
        }
        let mut ids = Vec::new();
        for w in &p.terms {
            if w.len() < 4 || !w.is_ascii() {
                continue;
            }
            let lower = w.to_ascii_lowercase();
            for (i, b) in lower.as_bytes().windows(3).enumerate() {
                if i > 0 && !w.as_bytes()[i].is_ascii_uppercase() && w.as_bytes()[i - 1] != b'_' {
                    continue;
                }
                if let Some(names) = self.families.get(b) {
                    for name in names {
                        if lower[i..].starts_with(name)
                            && w.as_bytes().get(i + name.len()).is_none_or(|c| {
                                *c == b'_' || c.is_ascii_uppercase() || c.is_ascii_digit()
                            })
                        {
                            ids.push(self.dictionary[name])
                        }
                    }
                }
            }
        }
        ids.extend(
            tokens
                .into_iter()
                .chain(keys(&p.outcome))
                .chain(structural(&p.op, &p.stage))
                .filter_map(|k| self.dictionary.get(&k).copied()),
        );
        ids.sort_unstable();
        ids.dedup();
        for &j in &ids {
            self.post[j as usize].ids.push(id)
        }
        self.features.push(ids);
        self.weights.push(match p.outcome.as_str() {
            "branch" => 1,
            "return" => 2,
            "diagnostic" | "diagnostic-build" | "throw" | "generate" => 6,
            _ => 1,
        });
    }
    // Navigation guides retrieval only. A hit cannot authorize a call binding.
    pub fn navigation(
        &mut self,
        edges: &HashMap<usize, Vec<Call>>,
        locate: impl Fn(&File) -> Option<usize>,
    ) {
        // Join exact existing source navigation endpoints. No lookup by spelling.
        for (i, start) in std::mem::take(&mut self.projected) {
            let unit = self.sites[i].0;
            let Some(es) = edges.get(&unit) else { continue };
            let first = es.partition_point(|e| e.site.start < start);
            for edge in es[first..].iter().take_while(|e| e.site.start == start) {
                let Some(destination) = locate(&edge.callee) else {
                    continue;
                };
                let Some((&(other, _), (end, targets))) = self
                    .generated
                    .range(..=(destination, edge.definition.start))
                    .next_back()
                else {
                    continue;
                };
                if other == destination && edge.definition.end <= *end {
                    self.forward
                        .entry(i)
                        .or_default()
                        .push((edge.clone(), targets.clone()));
                }
            }
        }
        self.generated.clear();
        let targets: std::collections::BTreeSet<_> = edges
            .values()
            .flatten()
            .filter_map(|e| locate(&e.callee))
            .collect();
        let mut destinations = BTreeMap::new();
        for (i, &(unit, _)) in self.sites.iter().enumerate() {
            if targets.contains(&unit) {
                destinations.insert((unit, self.decl[i]), self.decl_end[i]);
            }
        }
        self.decl_end.clear();
        self.decl_end.shrink_to_fit();
        for (i, (a, b)) in self.ranges.drain(..).enumerate() {
            if let Some(es) = edges.get(&self.sites[i].0) {
                let n = es.partition_point(|e| e.site.start < a);
                for edge in es[n..].iter().take_while(|edge| edge.site.start < b) {
                    self.markers[i] |= 16;
                    let Some(unit) = locate(&edge.callee) else {
                        continue;
                    };
                    let site = &edge.site;
                    let def = &edge.definition;
                    if site.start >= site.end || site.end > b || def.start >= def.end {
                        continue;
                    }
                    let Some((&key, &end)) = destinations.range(..=(unit, def.start)).next_back()
                    else {
                        continue;
                    };
                    if key.0 == unit && def.end <= end {
                        if self.markers[i] & 128 != 0 {
                            self.dispatch_sites
                                .entry((self.sites[i].0, self.decl[i]))
                                .or_default()
                                .insert((i, key));
                        }
                        let ids = self.incoming.entry(key).or_default();
                        if ids.last() != Some(&i) {
                            ids.push(i)
                        }
                    }
                }
            }
        }
        self.ranges.shrink_to_fit();
    }
    fn same(&self, i: usize, j: usize) -> bool {
        self.sites[i].0 == self.sites[j].0 && self.decl[i] == self.decl[j]
    }
    pub fn neighbors(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        (id.saturating_sub(10)..(id + 11).min(self.len()))
            .filter(move |&j| id != j && self.same(id, j))
    }
    pub fn context(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        (i.saturating_sub(64)..i)
            .rev()
            .filter(move |&j| self.same(i, j) && self.markers[j] & 1 != 0)
            .take(8)
    }
    pub fn seal(&mut self) {
        for p in &mut self.post {
            let mut h = Sha256::new();
            for n in &p.ids {
                h.update(n.to_le_bytes())
            }
            p.digest = h.finalize().into()
        }
    }
    // A lexical seed can reach a diagnostic even when neither downstream
    // declaration survived lexical top-k. Follow two actual site occurrences
    // and require a terminal rejection in the exact destination scope.
    fn rejection_paths(
        &self,
        starts: impl Iterator<Item = Scope>,
        trace: &mut Vec<(String, usize, [u8; 32])>,
        cuts: &mut Vec<(String, usize, usize)>,
    ) -> Vec<[usize; 3]> {
        const WIDTH: usize = 8;
        const MAX_MIDDLES: usize = 32;
        let mut reads = BTreeMap::new();
        let mut exits = BTreeMap::new();
        let mut paths = Vec::new();
        let mut seen = BTreeSet::new();
        let mut expanded = 0;
        for start in starts {
            if !seen.insert(start) {
                continue;
            }
            let first = self.dispatch_sites.get(&start);
            reads.insert(start, first);
            let Some(first) = first else { continue };
            if first.len() > WIDTH {
                cuts.push(("dispatch_first".into(), first.len(), WIDTH))
            }
            for &(call, middle) in first.iter().take(WIDTH) {
                if start == middle {
                    continue;
                }
                expanded += 1;
                if expanded > MAX_MIDDLES {
                    continue;
                }
                let next = self.dispatch_sites.get(&middle);
                reads.insert(middle, next);
                let Some(next) = next else { continue };
                if next.len() > WIDTH {
                    cuts.push(("dispatch_second".into(), next.len(), WIDTH))
                }
                for &(dispatch, sink) in next.iter().take(WIDTH) {
                    if sink == middle || sink == start {
                        continue;
                    }
                    let ids = self.negative_exits.get(&sink);
                    exits.insert(sink, ids);
                    let Some(ids) = ids else { continue };
                    if ids.len() > 32 {
                        cuts.push(("dispatch_exits".into(), ids.len(), 32))
                    }
                    for &id in ids.iter().take(32) {
                        if self.markers[id] & 4 != 0 {
                            paths.push([call, dispatch, id]);
                        }
                    }
                }
            }
        }
        if expanded > MAX_MIDDLES {
            cuts.push(("dispatch_middles".into(), expanded, MAX_MIDDLES))
        }
        let count = reads.len() + exits.len();
        let bytes = serde_json::to_vec(&(
            reads.into_iter().collect::<Vec<_>>(),
            exits.into_iter().collect::<Vec<_>>(),
            &paths,
        ))
        .unwrap();
        trace.push((
            "rejection_paths".into(),
            count,
            Sha256::digest(bytes).into(),
        ));
        paths
    }

    pub fn lookup(&self, q: &Search) -> Hits {
        let lookup = |name: &String| self.dictionary[name] as usize;
        let mut words = q.terms.clone();
        words.sort_by_key(|s| self.post[lookup(s)].ids.len());
        let mut trace = vec![];
        let mut pool = Vec::new();
        let mut cuts = vec![];
        let structures = structural(&q.op, &q.stage);
        let mut lists = vec![];
        for k in words.iter().chain(&structures) {
            let p = &self.post[lookup(k)];
            trace.push((k.clone(), p.ids.len(), p.digest));
            if p.ids.is_empty() {
                continue;
            }
            if !k.contains(':') {
                lists.push(&p.ids)
            }
        }
        // Probe rare terms first. Broad lists are sampled across the whole posting,
        // not just the first checkout. Preserve the segment size for continuation.
        let mut collect = |k: &str, ids: &[u32], limit: usize| {
            if ids.len() > limit {
                cuts.push((k.to_string(), ids.len(), limit));
            }
            for n in 0..ids.len().min(limit) {
                pool.push(ids[n * ids.len() / ids.len().min(limit)])
            }
        };
        let mut intersect = vec![];
        if lists.len() >= 2 {
            for &i in lists[0].iter().take(READ) {
                if lists[1].binary_search(&i).is_ok() {
                    intersect.push(i)
                }
            }
            collect("intersection", &intersect, READ)
        }
        for (idx, key) in words
            .iter()
            .filter(|s| !self.post[lookup(s)].ids.is_empty())
            .enumerate()
        {
            let ids = &self.post[lookup(key)].ids;
            collect(
                key,
                ids,
                if idx < 2 || *key == q.subject || (q.owners.contains(key) && ids.len() <= READ) {
                    READ
                } else if idx < 5 {
                    768
                } else {
                    96
                },
            );
        }
        for key in &structures {
            if !key.ends_with(':') && !key.ends_with(":unknown") {
                collect(key, &self.post[lookup(key)].ids, 512)
            }
        }
        // Recover guards, projections and exits adjacent to a sparse owner hit.
        let mut neighbors = BTreeSet::new();
        if let Some(key) = self
            .dictionary
            .get(&q.subject)
            .filter(|_| q.terms.contains(&q.subject))
        {
            let seeds = &self.post[*key as usize].ids;
            if seeds.len() <= READ {
                for &i in seeds {
                    let i = i as usize;
                    for j in i.saturating_sub(8)..(i + 9).min(self.len()) {
                        if self.same(i, j)
                            && self.features[j].binary_search(key).is_err()
                            && (self.weights[j] > 1 || self.markers[j] != 0)
                        {
                            neighbors.insert(j as u32);
                        }
                    }
                }
                collect(
                    "declaration_neighborhood",
                    &neighbors.iter().copied().collect::<Vec<_>>(),
                    READ,
                );
            }
        }
        pool.sort_unstable();
        pool.dedup();
        let active: Vec<_> = words
            .iter()
            .map(|w| {
                let id = lookup(w);
                let freq = self.post[id].ids.len();
                let rarity = ((self.len() + 1) / (freq + 1)).ilog2() as i64 + 1;
                (
                    id as u32,
                    rarity,
                    q.owners.contains(w),
                    q.actions.contains(w),
                )
            })
            .collect();
        let op = lookup(&structures[0]) as u32;
        let phase = lookup(&structures[1]) as u32;
        let facet = [
            "length",
            "index",
            "identity",
            "return",
            "argument",
            "constraint",
            "literal",
        ]
        .iter()
        .position(|&a| a == q.action);
        let mut scores: [Vec<(Reverse<i64>, usize)>; 12] = Default::default();
        for &idx in &pool {
            let id = idx as usize;
            let features = &self.features[id];
            let has = |k| features.binary_search(&k).is_ok();
            let mut lexical = 0;
            let mut owner = 0;
            let mut action = 0;
            let mut matched = 0;
            for &(key, weight, subject, verb) in &active {
                if has(key) {
                    lexical += weight;
                    matched += 1;
                    if subject {
                        owner += weight
                    }
                    if verb && !subject {
                        action += weight
                    }
                }
            }
            let op_match = !q.op.is_empty() && has(op);
            let phase_match = q.stage != "unknown"
                && (has(phase)
                    || match q.stage.as_str() {
                        "compile" => matches!(self.phases[id], 1..=3),
                        "runtime" => matches!(self.phases[id], 4 | 5),
                        _ => false,
                    });
            let primary = self.dictionary.get(&q.subject).is_some_and(|key| has(*key));
            let outcome = i64::from(self.weights[id]);
            let shape = if op_match { 6 } else { 0 }
                + if phase_match { 4 } else { 0 }
                + i64::from(self.weights[id]);
            let evidence = facet.map_or(0, |f| self.facets[id][f] as i64);
            let routed_location = if evidence > 0 && (primary || owner >= 12) {
                80 + evidence * 12
                    + lexical
                    + owner * 4
                    + shape
                    + if primary { 140 } else { 0 }
                    + if phase_match && q.stage == "runtime" {
                        100
                    } else {
                        0
                    }
            } else {
                0
            };
            let specific = if primary { 24 } else { 0 };
            let joint = if owner > 0 && action > 0 {
                owner * 2 + action + shape + specific
            } else {
                0
            };
            let routed = if owner > 0 && (phase_match || primary) {
                specific + action + owner + outcome * 3 + shape
            } else {
                0
            };
            let structural = if op_match && action > 0 {
                action + shape + outcome * 2 + if phase_match { 16 } else { 0 }
            } else {
                0
            };
            let rare = if matched >= 2 { lexical + shape } else { 0 };
            for (n, value) in [
                lexical,
                joint,
                rare,
                if owner > 0 { owner + shape + action } else { 0 },
                if op_match || phase_match {
                    shape + lexical
                } else {
                    0
                },
                routed,
                structural,
                routed_location,
                if primary && self.markers[id] & 4 != 0 {
                    evidence * 16 + shape + action + if self.markers[id] & 2 != 0 { 50 } else { 0 }
                } else {
                    0
                },
                if (primary || neighbors.contains(&idx)) && evidence > 0 {
                    evidence * 10 + shape + action + outcome * 2 + if phase_match { 18 } else { 0 }
                } else {
                    0
                },
                if self.markers[id] & 16 != 0 && (primary || owner > 0 && action > 0) {
                    specific + shape + evidence * 10 + action + owner
                } else {
                    0
                },
                if q.stage == "runtime" && self.phases[id] == 4 && evidence > 0 {
                    specific + shape + action + evidence * 10 + owner + if primary { 90 } else { 0 }
                } else {
                    0
                },
            ]
            .into_iter()
            .enumerate()
            {
                if value > 0 {
                    scores[n].push((Reverse(value), id))
                }
            }
        }
        let mut fused = BTreeMap::<usize, (i64, Vec<String>)>::new();
        let mut routes = BTreeMap::new();
        let mut first = BTreeSet::new();
        let mut lex = vec![];
        for (n, items) in scores.iter_mut().enumerate() {
            let name = [
                "lexical",
                "object_action",
                "word_pair",
                "identifier",
                "predicate",
                "stage_outcome",
                "comparison",
                "local_operation",
                "exit_slice",
                "owner_neighborhood",
                "call_context",
                "target_operation",
            ][n];
            let limit = [20, 8, 12, 8, 8, 12, 8, 16, 10, 10, 6, 6][n];
            let raw = items.len();
            if items.len() > limit {
                cuts.push((name.into(), items.len(), limit))
            }
            let window = limit * 10;
            if items.len() > window {
                items.select_nth_unstable(window);
                items.truncate(window)
            }
            items.sort_unstable();
            let before = items
                .iter()
                .enumerate()
                .map(|(j, (_, i))| (*i, j + 1))
                .collect::<HashMap<_, _>>();
            if n > 0 {
                let mut seen = HashMap::new();
                items.retain(|(_, id)| {
                    let freq = seen.entry((self.sites[*id].0, self.decl[*id])).or_insert(0);
                    *freq += 1;
                    *freq <= if n == 7 { 5 } else { 2 }
                });
            }
            items.truncate(limit);
            routes.insert(
                name,
                (
                    raw,
                    items
                        .iter()
                        .map(|(_, i)| (*i, before[i]))
                        .collect::<Vec<_>>(),
                ),
            );
            for (k, &(_, id)) in items.iter().enumerate() {
                if n == 0 {
                    lex.push(id)
                }
                if k == 0 {
                    first.insert(id);
                }
                let row = fused.entry(id).or_default();
                if n == 7 {
                    row.0 += 115000 - 3000 * k as i64;
                }
                row.0 += 1_000_000 / (61 + k as i64);
                row.1.push(name.into());
            }
        }
        let mut order: Vec<_> = fused.keys().copied().collect();
        order.sort_by_key(|id| (!first.contains(id), Reverse(fused[id].0), *id));
        let mut ranked = order.clone();
        ranked.truncate(20);

        // The operation and the branch governing it can be different points.
        // Keep the original ranking intact and retain a separate, bounded
        // candidate frontier for the verifier. No proof depends on proximity.
        let rare: Vec<_> = active
            .iter()
            .filter_map(|&(key, _, owner, _)| {
                (owner && (1..=READ).contains(&self.post[key as usize].ids.len())).then_some(key)
            })
            .collect();
        if !rare.is_empty() && facet.is_some() {
            let mut frontier = BTreeMap::new();
            let mut record = |id: usize, score: i64| {
                if !fused.contains_key(&id) {
                    frontier
                        .entry(id)
                        .and_modify(|n: &mut i64| *n = (*n).max(score))
                        .or_insert(score);
                }
            };
            let owns = |id: usize| {
                rare.iter()
                    .any(|k| self.features[id].binary_search(k).is_ok())
            };
            for (rank, &id) in ranked.iter().enumerate() {
                if !owns(id) {
                    continue;
                }
                let priority = 20 - rank as i64;
                if let Some(sites) = self.incoming.get(&(self.sites[id].0, self.decl[id])) {
                    for &site in sites {
                        record(
                            site,
                            100 + priority + 10 * i64::from(self.markers[site] & 32 != 0),
                        );
                    }
                }
                for j in id.saturating_sub(20)..(id + 21).min(self.len()) {
                    if !self.same(id, j) {
                        continue;
                    }
                    let m = self.markers[j];
                    let weight = if m & 64 != 0 && self.markers[id] & 4 != 0 {
                        80
                    } else if m & 32 != 0 && (owns(j) || id.abs_diff(j) <= 4) {
                        60
                    } else if m & 16 != 0 && owns(j) {
                        40
                    } else {
                        continue;
                    };
                    record(j, weight + priority - id.abs_diff(j) as i64);
                }
            }
            // Include independently retrieved transfer or constructor sites.
            // Require both an owner and an action or another concept slot.
            for &raw in &pool {
                let i = raw as usize;
                if !owns(i) || self.markers[i] & 32 == 0 {
                    continue;
                }
                let mut parents = 0;
                let mut verbs = 0;
                for &(key, w, owner, action) in &active {
                    if self.features[i].binary_search(&key).is_ok() {
                        if owner {
                            parents += 1;
                        } else if action {
                            verbs += w
                        }
                    }
                }
                if parents >= 2 && verbs > 0 {
                    record(i, 40 + (parents * 6 + verbs).min(36));
                }
            }
            // Resolve a bounded set of failure returns, dispatch arms and
            // rejection exits within declarations already reached independently.
            // Keep the same frontier budget and never promote on distance.
            let mut scanned = BTreeSet::new();
            let mut partitions = vec![];
            for (rank, &seed) in order.iter().enumerate() {
                let key = (self.sites[seed].0, self.decl[seed]);
                if let Some(inputs) = self.control_inputs.get(&seed) {
                    for (a, b, name) in inputs {
                        let k = (key.0, key.1, *a, *b, name.clone());
                        let ids = self
                            .control_points
                            .get(&k)
                            .map(Vec::as_slice)
                            .unwrap_or_default();
                        partitions.push((k, ids));
                        for &j in ids.iter().take(READ) {
                            record(j, 160 - rank as i64);
                        }
                    }
                }
                if !scanned.insert(key) {
                    continue;
                }
                let ids = self
                    .negative_exits
                    .get(&key)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                partitions.push(((key.0, key.1, 0, 0, String::new()), ids));
                for &j in ids.iter().take(READ) {
                    record(
                        j,
                        66 - rank as i64 + 8 * i64::from(self.markers[j] & 4 != 0),
                    );
                }
            }
            // The single-seed route shares the existing 16-point budget.
            // Explicitly matched two-seed routes retain precedence.
            let starts = order
                .iter()
                .copied()
                .filter(|&i| owns(i))
                .chain(
                    order
                        .iter()
                        .copied()
                        .filter(|&i| !owns(i) && self.markers[i] & 128 != 0),
                )
                .map(|i| (self.sites[i].0, self.decl[i]));
            for [call, dispatch, exit] in self.rejection_paths(starts, &mut trace, &mut cuts) {
                record(call, 143);
                record(dispatch, 143);
                record(exit, 142);
            }
            // Two independently retrieved scopes can be connected by a
            // rejection return and an intermediate dispatch. Retrieve the
            // bridge by occurrence, retaining only two hops and a bounded
            // fan-in. Neither navigation nor this route proves a binding.
            let mut visits = BTreeMap::new();
            // Ranking can elide the terminal diagnostic even when the caller
            // and dispatch scopes independently survive. Inspect one extra
            // navigation step from those scopes; still require two seeds.
            let mut sinks = scanned.clone();
            let mut downstream = vec![];
            for middle in &scanned {
                let sites = self.dispatch_sites.get(middle);
                downstream.push((middle, sites));
                if let Some(sites) = sites {
                    let targets: BTreeSet<_> = sites.iter().map(|&(_, dest)| dest).collect();
                    sinks.extend(targets.into_iter().take(32));
                }
            }
            trace.push((
                "dispatch_targets".into(),
                downstream.len(),
                Sha256::digest(serde_json::to_vec(&downstream).unwrap()).into(),
            ));
            for sink in sinks {
                if !scanned.contains(&sink) {
                    partitions.push((
                        (sink.0, sink.1, 0, 0, String::new()),
                        self.negative_exits
                            .get(&sink)
                            .map(Vec::as_slice)
                            .unwrap_or_default(),
                    ));
                }
                let Some(exits) = self.negative_exits.get(&sink) else {
                    continue;
                };
                if !exits.iter().any(|&id| self.markers[id] & 4 != 0) {
                    continue;
                }
                let into = self
                    .incoming
                    .get(&sink)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                visits.insert(sink, into);
                for &dispatch in into.iter().take(32) {
                    if self.markers[dispatch] & 128 == 0 {
                        continue;
                    }
                    let middle = (self.sites[dispatch].0, self.decl[dispatch]);
                    if middle == sink || (!scanned.contains(&sink) && !scanned.contains(&middle)) {
                        continue;
                    }
                    let callers = self
                        .incoming
                        .get(&middle)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    visits.insert(middle, callers);
                    for &call in callers.iter().take(32) {
                        let start = (self.sites[call].0, self.decl[call]);
                        if self.markers[call] & 128 == 0
                            || start == middle
                            || start == sink
                            || !scanned.contains(&start)
                        {
                            continue;
                        }
                        record(dispatch, 148);
                        record(call, 148);
                        for &j in exits
                            .iter()
                            .take(32)
                            .filter(|&&id| self.markers[id] & 4 != 0)
                        {
                            record(j, 145);
                        }
                    }
                }
            }
            trace.push((
                "dispatch_reads".into(),
                visits.len(),
                Sha256::digest(
                    serde_json::to_vec(&visits.into_iter().collect::<Vec<_>>()).unwrap(),
                )
                .into(),
            ));
            trace.push((
                "scope_reads".into(),
                partitions.len(),
                Sha256::digest(serde_json::to_vec(&partitions).unwrap()).into(),
            ));
            let mut candidates: Vec<_> = frontier.into_iter().collect();
            candidates.sort_by_key(|&(id, w)| (Reverse(w), id));
            let total = candidates.len();
            let limit = 16;
            let name = "operand_context";
            trace.push((
                name.into(),
                total,
                Sha256::digest(serde_json::to_vec(&candidates).unwrap()).into(),
            ));
            if total > limit {
                cuts.push((name.into(), total, limit))
            }
            let mut picked = vec![];
            for (rank, (i, _)) in candidates.into_iter().take(limit).enumerate() {
                order.push(i);
                fused.insert(i, (0, vec![name.into()]));
                picked.push((i, rank + 1));
            }
            routes.insert(name, (total, picked));
        }
        Hits {
            ranked,
            order,
            lex,
            trace,
            cuts,
            routes,
            channels: fused,
            pool: pool.len(),
        }
    }
}
pub(super) struct Hits {
    pub routes: BTreeMap<&'static str, (usize, Vec<(usize, usize)>)>,
    pub ranked: Vec<usize>,
    pub order: Vec<usize>,
    pub lex: Vec<usize>,
    pub trace: Vec<(String, usize, [u8; 32])>,
    pub cuts: Vec<(String, usize, usize)>,
    pub channels: BTreeMap<usize, (i64, Vec<String>)>,
    pub pool: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_seed_requires_both_dispatches_and_a_distinct_rejection_scope() {
        let mut index = Index::new(&[]);
        let (start, middle, end) = ((0, 10), (1, 10), (2, 10));
        index
            .dispatch_sites
            .insert(start, BTreeSet::from([(0, middle)]));
        index
            .dispatch_sites
            .insert(middle, BTreeSet::from([(1, end), (2, start)]));
        index.negative_exits.insert(end, vec![3, 4]);
        index.negative_exits.insert(start, vec![5]);
        index.markers = vec![128, 128, 128, 132, 128, 132];
        let lookup = |index: &Index| {
            let mut trace = vec![];
            let paths = index.rejection_paths(std::iter::once(start), &mut trace, &mut vec![]);
            (paths, trace)
        };
        let original = lookup(&index);
        assert_eq!(original.0, vec![[0, 1, 3]]);
        let removed = index.dispatch_sites.remove(&middle).unwrap();
        let missing = lookup(&index);
        assert!(missing.0.is_empty());
        assert_ne!(original.1, missing.1);
        index.dispatch_sites.insert(middle, removed);
        assert_eq!(lookup(&index), original);
        index.negative_exits.remove(&end);
        assert!(lookup(&index).0.is_empty());
    }

    #[test]
    fn cross_unit_navigation_requires_bound_revision_and_spans() {
        let target = File {
            path: "q.cpp".into(),
            commit: "abc".into(),
            ..Default::default()
        };
        let query = Search::new(&Duty {
            subject: "Matrix".into(),
            action: "length".into(),
            ..Default::default()
        });
        let a = "outer(int x) { inner(x); }";
        let b = "inner(int x) { return x > 0; }";
        for (rev, end, expected) in [("abc", 5, true), ("def", 5, false), ("abc", 15, false)] {
            let mut index = Index::new(std::slice::from_ref(&query));
            index.add(
                0,
                0,
                &Point {
                    decl: span(a, 0, 12),
                    guard: span(a, 15, 20),
                    effect: span(a, 15, 23),
                    op: "projection".into(),
                    outcome: "call".into(),
                    ..Default::default()
                },
            );
            index.add(
                1,
                10,
                &Point {
                    decl: span(b, 0, 12),
                    guard: span(b, 22, 27),
                    effect: span(b, 15, 28),
                    op: ">".into(),
                    outcome: "generate".into(),
                    controls: vec![span(b, 6, 11)],
                    terms: vec!["Matrix".into()],
                    ..Default::default()
                },
            );
            let edge = Call {
                site: span(a, 15, 20),
                definition: span(b, 0, end),
                callee: File {
                    commit: rev.into(),
                    ..target.clone()
                },
                ..Default::default()
            };
            index.navigation(&HashMap::from([(0, vec![edge])]), |file| {
                (file == &target).then_some(1)
            });
            index.seal();
            assert_eq!(index.incoming.contains_key(&(1, 0)), expected);
            assert_eq!(index.forward.contains_key(&0), expected);
            let hits = index.lookup(&query);
            assert_eq!(hits.routes["operand_context"].1.contains(&(0, 1)), expected);
        }
    }

    #[test]
    fn enclosing_projection_survives_unrelated_points_but_not_owner_or_unit_changes() {
        let query = Search::new(&Duty {
            subject: "Matrix".into(),
            action: "length".into(),
            ..Default::default()
        });
        let source = "check(State x){ if (x.ready) { assert(ok); if(x.count<0) report(); } }";
        let projection = |name: &str| {
            let start = source.find(name).unwrap();
            span(source, start, start + name.len())
        };
        for (unit, owner, expected) in [(0, "x", true), (0, "y", false), (1, "x", false)] {
            let mut index = Index::new(std::slice::from_ref(&query));
            let ready = projection("x.ready");
            let operand = |owner: &str, span| Role {
                owner: owner.into(),
                span,
                ..Default::default()
            };
            let mut gate = Point {
                decl: projection("check(State x)"),
                guard: ready.clone(),
                controls: vec![ready.clone()],
                operands: vec![operand(owner, ready)],
                outcome: "assertion".into(),
                effect: projection("assert(ok)"),
                ..Default::default()
            };
            index.add(unit, 0, &gate);
            for i in 1..50 {
                index.add(0, i, &Point::default())
            }
            gate.outcome = "diagnostic-build".into();
            gate.effect = projection("report()");
            gate.guard = projection("x.count<0");
            gate.operands = vec![operand("x", projection("x.count"))];
            gate.terms = vec!["Matrix".into()];
            index.add(0, 50, &gate);
            index.seal();
            let hits = index.lookup(&query);
            assert_eq!(hits.order.contains(&0), expected);
            assert!(hits.trace.iter().any(|(k, _, _)| k == "scope_reads"));
        }
    }
}
