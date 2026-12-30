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
pub(super) struct Index {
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
        let g = &p.guard.text;
        let typed = g.contains('<') && g.contains('>') && g.contains('(');
        let discriminant = typed || g.contains("::") || g.contains(".Is");
        let outcome = p.outcome.starts_with("diagnostic") || p.outcome == "throw";
        self.markers.push(
            u8::from(discriminant)
                | (u8::from(typed) << 1)
                | (u8::from(outcome) << 2)
                | (u8::from(p.outcome == "generate") << 3),
        );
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
        same_file: impl Fn(usize, &File) -> bool,
    ) {
        // Join exact existing source navigation endpoints. No lookup by spelling.
        for (i, start) in std::mem::take(&mut self.projected) {
            let unit = self.sites[i].0;
            let Some(es) = edges.get(&unit) else { continue };
            let first = es.partition_point(|e| e.site.start < start);
            for edge in es[first..].iter().take_while(|e| e.site.start == start) {
                if !same_file(unit, &edge.callee) {
                    continue;
                }
                let Some((&(other, _), (end, targets))) = self
                    .generated
                    .range(..=(unit, edge.definition.start))
                    .next_back()
                else {
                    continue;
                };
                if other == unit && edge.definition.end <= *end {
                    self.forward
                        .entry(i)
                        .or_default()
                        .push((edge.clone(), targets.clone()));
                }
            }
        }
        self.generated.clear();
        for (i, (a, b)) in self.ranges.drain(..).enumerate() {
            if let Some(es) = edges.get(&self.sites[i].0) {
                let n = es.partition_point(|e| e.site.start < a);
                if es.get(n).is_some_and(|e| e.site.start < b) {
                    self.markers[i] |= 16;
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
