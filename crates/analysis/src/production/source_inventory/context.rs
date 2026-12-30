//! Clause retrieval over a fixed tree, mount and document directory.
//! Scores are for ordering review, never proof. Same-span translated titles
//! share a destination. Related terms in two sections never become aliases.
use super::*;
type Domain<'a> = (&'a str, Option<&'a str>, &'a str);
fn domain(s: &Site) -> Domain<'_> {
    (&s.tree, s.slot.as_deref(), directory(&s.path))
}
const LIMIT: usize = 6;
const BRANCH: usize = 32;
const VISITS: usize = 512;
#[derive(Default)]
pub(super) struct Context<'a>(BTreeMap<Domain<'a>, Partition<'a>>, bool);
#[derive(Default)]
struct Partition<'a> {
    titles: BTreeMap<&'a str, BTreeMap<usize, Vec<&'a Site>>>,
    bodies: BTreeMap<&'a str, BTreeMap<usize, Vec<&'a Site>>>,
    postings: BTreeMap<String, Vec<&'a Site>>,
    scoped: BTreeMap<(String, bool, u8), Vec<&'a Site>>,
    clauses: BTreeMap<String, Vec<&'a Site>>,
    quoted: BTreeMap<String, Vec<&'a Site>>,
    digest: Id,
}
#[derive(Debug, Default, Serialize)]
pub struct Ranking {
    pub domain: Id,
    pub reads: Vec<(String, usize)>,
    pub visited: usize,
    pub truncated: bool,
    pub scores: Vec<(String, i32)>,
    pub negative: bool,
    pub qualifier: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<String>,
}
fn han(c: char) -> bool {
    matches!(c, '㐀'..='鿿')
}
fn tokens(s: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for word in s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if word.len() >= 4
            && !matches!(
                word.to_ascii_lowercase().as_str(),
                "that"
                    | "will"
                    | "when"
                    | "then"
                    | "with"
                    | "this"
                    | "from"
                    | "must"
                    | "does"
                    | "only"
                    | "have"
                    | "else"
                    | "which"
                    | "their"
                    | "they"
                    | "following"
                    | "cannot"
            )
        {
            set.insert(word.to_ascii_lowercase());
        }
    }
    let mut last = None;
    for c in s.chars() {
        if han(c) {
            if let Some(prev) = last {
                set.insert(format!("{prev}{c}"));
            }
            last = Some(c)
        } else {
            last = None
        }
    }
    set
}
pub(super) fn list(s: &str) -> bool {
    let s = s.trim_start();
    s.starts_with("- ")
        || s.starts_with("* ")
        || s.starts_with("+ ")
        || s.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && [". ", "．", "、"].iter().any(|x| {
                s.trim_start_matches(|c: char| c.is_ascii_digit())
                    .starts_with(x)
            })
}
fn roles(text: &str) -> (bool, bool, u8) {
    let t = text.to_ascii_lowercase();
    let has = |v: &[&str]| v.iter().any(|s| t.contains(s));
    let negative = has(&[
        "不允许",
        "不支持",
        "不会",
        "不能",
        "不得",
        "禁止",
        "不适用",
        "除非",
        " not ",
        "never ",
        "unless ",
        "cannot ",
    ]);
    let qualifier = has(&[
        "如果", "只有", "仅当", "除非", "when ", "if ", "only ", "unless ",
    ]);
    let mut actions = 0;
    for (i, cues) in [
        &["声明", "declar"][..],
        &["调用", "call", "invok"],
        &["返回", "return"],
        &["访问", "access", "遮盖", "shadow", "hide"],
        &["转换", "convert"],
        &["继承", "inherit"],
        &["抛出", "throw"],
        &["绑定", "bind"],
    ]
    .iter()
    .enumerate()
    {
        if has(cues) {
            actions |= 1 << i;
        }
    }
    (negative, qualifier, actions)
}
// Quoted rule names are only local anchors. A word occurring in a snippet
// or an unrelated chapter must not promote a paragraph into a definition.
fn quoted(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (open, close) in [('“', '”'), ('「', '」'), ('"', '"')] {
        let mut rest = text;
        while let Some((_, suffix)) = rest.split_once(open) {
            let Some((name, tail)) = suffix.split_once(close) else {
                break;
            };
            if (3..=64).contains(&name.chars().count())
                && name.chars().all(|c| c.is_alphanumeric() || c == ' ')
            {
                names.insert(name.to_lowercase());
            }
            rest = tail;
        }
    }
    names
}
// Broad concepts cannot support cross-file retrieval on their own.
// The file partition is a sorted range, not a prefix of global matches.
fn local<'a, 'b>(rows: &'b [&'a Site], focus: &Site) -> &'b [&'a Site] {
    let a = rows.partition_point(|s| s.path < focus.path);
    let b = rows.partition_point(|s| s.path <= focus.path);
    &rows[a..b]
}
fn example(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    text.ends_with([':', '：'])
        && ["示例", "举例", "例如", "example", "illustrat"]
            .iter()
            .any(|x| lower.contains(x))
}
impl<'a> Context<'a> {
    pub fn new(sites: &'a [Site], modern: bool) -> Self {
        let mut out = Self::default();
        out.1 = modern;
        for s in sites {
            if !matches!(
                s.kind.as_str(),
                "heading"
                    | "defined_term"
                    | "definition"
                    | "condition"
                    | "exception"
                    | "binding"
                    | "obligation"
                    | "prose-anchor"
            ) {
                continue;
            }
            let p = out.0.entry(domain(s)).or_default();
            if modern && !matches!(s.kind.as_str(), "heading" | "defined_term") {
                for name in quoted(&s.name) {
                    p.quoted.entry(name).or_default().push(s);
                }
            }
            if s.kind == "prose-anchor" {
                continue;
            }
            if s.kind == "heading" {
                p.titles
                    .entry(&s.path)
                    .or_default()
                    .entry(s.line)
                    .or_default()
                    .push(s);
            } else {
                p.bodies
                    .entry(&s.path)
                    .or_default()
                    .entry(s.line)
                    .or_default()
                    .push(s);
            }
            if !matches!(s.kind.as_str(), "defined_term" | "heading")
                && p.bodies[s.path.as_str()][&s.line].len() == 1
            {
                let (_, _, actions) = roles(&s.name);
                let language = s.name.chars().any(han);
                for k in tokens(&s.name) {
                    if modern {
                        for bit in (0..8).filter(|i| actions & (1 << i) != 0) {
                            p.scoped
                                .entry((k.clone(), language, bit))
                                .or_default()
                                .push(s);
                        }
                        // A scoped comparison is also possible without an action word.
                        let role = match s.kind.as_str() {
                            "exception" => 8,
                            "binding" => 9,
                            "condition" => 10,
                            _ => 11,
                        };
                        p.scoped
                            .entry((k.clone(), language, role))
                            .or_default()
                            .push(s);
                    }
                    p.clauses.entry(k).or_default().push(s);
                }
            }
            if matches!(s.kind.as_str(), "defined_term" | "heading") {
                for k in tokens(&s.name) {
                    p.postings.entry(k).or_default().push(s);
                }
            }
        }
        for (key, p) in &mut out.0 {
            if modern {
                for rows in p.postings.values_mut().chain(p.scoped.values_mut()) {
                    rows.sort_unstable();
                }
                continue;
            }
            p.digest = fingerprint((
                "section-retrieval/2",
                key,
                &p.titles,
                &p.bodies,
                &p.postings,
                LIMIT,
                BRANCH,
                VISITS,
            ));
        }
        out
    }
    // Markdown membership is a navigation hint even when no normative
    // lead-in was indexed. It cannot establish a governing rule.
    pub(super) fn section(&self, f: &Site) -> Option<(&'a Site, Id)> {
        let text = f.name.trim();
        if self.1 && example(text) {
            return None;
        }
        if !(list(text) || text.ends_with([':', '：'])) || text.starts_with("- [") {
            return None;
        }
        let p = self.0.get(&domain(f))?;
        let (&line, aliases) = p.titles.get(f.path.as_str())?.range(..f.line).next_back()?;
        if f.line - line > 96 {
            return None;
        }
        let s = aliases
            .iter()
            .copied()
            .find(|s| s.name.chars().any(han) == text.chars().any(han))?;
        Some((s, fingerprint(("list-context/1", p.digest, f, s))))
    }
    pub(super) fn links(&self, f: &Site) -> Vec<&'a Site> {
        if !self.1 || !f.name.contains("](") {
            return vec![];
        }
        self.0
            .get(&domain(f))
            .map(|p| super::link_target::targets(f, &p.titles))
            .unwrap_or_default()
    }
    pub fn retrieve(&self, f: &Site) -> (Vec<&'a Site>, Vec<Vec<&'a Site>>, Ranking) {
        let mut r = Ranking::default();
        let Some(p) = self.0.get(&domain(f)) else {
            return (vec![], vec![], r);
        };
        r.domain = p.digest;
        let modern = self.1;
        let mut inspected = Vec::new();
        let mut ranked = Vec::new();
        if modern {
            let links = super::link_target::targets(f, &p.titles);
            r.reads.push(("link".into(), links.len()));
            for s in links {
                ranked.push((500, "link", s, vec![]));
            }
            for name in quoted(&f.name) {
                let hits = p
                    .quoted
                    .get(&name)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|s| s.path == f.path && s.line < f.line && f.line - s.line <= 96)
                    .collect::<Vec<_>>();
                r.reads.push((format!("quoted/{name}"), hits.len()));
                if hits.len() > BRANCH || r.visited + hits.len() > 64 {
                    r.cuts.push("quoted".into());
                    continue;
                }
                for s in hits {
                    r.visited += 1;
                    inspected.push(s);
                    ranked.push((160, "quoted", s, vec![]));
                }
            }
        }
        let text = f.name.trim();
        if (text.starts_with('|')
            || text.starts_with("- [")
            || text.starts_with("![")
            || modern && example(text))
            && ranked.is_empty()
        {
            return (vec![], vec![], r);
        }
        let (neg, q, actions) = roles(text);
        r.negative = neg;
        r.qualifier = q;
        let query = tokens(text);
        let mut scores = BTreeMap::<&Site, (usize, i32)>::new();
        let mut keys = query
            .iter()
            .map(|k| (p.postings.get(k).map_or(0, Vec::len), k))
            .collect::<Vec<_>>();
        keys.sort();
        for (df, k) in keys {
            r.reads.push((k.clone(), df));
            if df == 0 {
                continue;
            }
            let bucket = if modern && df > BRANCH {
                let scoped = local(&p.postings[k], f);
                r.reads.push((format!("local-title/{k}"), scoped.len()));
                scoped
            } else {
                &p.postings[k][..]
            };
            if bucket.len() > BRANCH || r.visited + bucket.len() > if modern { 128 } else { VISITS }
            {
                if modern {
                    r.cuts.push("title".into());
                }
                r.truncated = true;
                continue;
            }
            for &s in bucket {
                if modern {
                    inspected.push(s);
                }
                r.visited += 1;
                if f.path == s.path && f.line == s.line {
                    continue;
                }
                let (count, score) = scores.entry(s).or_default();
                *count += 1;
                *score += if df <= 3 { 4 } else { 2 };
            }
        }
        let anchor = p
            .titles
            .get(f.path.as_str())
            .and_then(|m| m.range(..f.line).next_back());
        for (s, (n, weight)) in scores {
            let title = tokens(&s.name);
            if n < 2 || n * 2 < title.len() || weight < 6 {
                continue;
            }
            let attrs = roles(&s.name);
            let score = weight
                + if s.kind == "defined_term" { 3 } else { 0 }
                + if attrs.2 & actions != 0 { 2 } else { 0 };
            ranked.push((score, "phrase", s, vec![]));
        }
        if let Some((title, _)) = self.section(f) {
            ranked.push((13, "list", title, vec![]));
        }
        // A list item can inherit a lead-in only within the nearest section.
        // Require an actual lead-in or overlapping objects, never proximity alone.
        if let Some((&line, aliases)) =
            anchor.filter(|(line, _)| f.line - **line <= 96 && list(text))
        {
            let chinese = text.chars().any(han);
            let title = aliases
                .iter()
                .copied()
                .find(|s| s.name.chars().any(han) == chinese)
                .unwrap_or(aliases[0]);
            if let Some(lines) = p.bodies.get(f.path.as_str()) {
                let mut sibling = false;
                for (_, group) in lines.range((line + 1)..f.line).rev().take(BRANCH) {
                    let Some(&lead) = group.iter().find(|s| s.name.chars().any(han) == chinese)
                    else {
                        continue;
                    };
                    if list(&lead.name) {
                        sibling = true;
                        continue;
                    }
                    let name = lead.name.trim_end();
                    let shared = tokens(name).intersection(&query).count();
                    if name.ends_with([':', '：']) || shared >= 3 {
                        ranked.push((24, "list", title, vec![lead]));
                    }
                    break;
                }
                if sibling && title.name.chars().any(han) == chinese {
                    ranked.push((14, "list", title, vec![]));
                }
            }
        }
        // Match related clauses by rare objects and action. Opposite polarity
        // is useful for comparison but never evidence of contradiction.
        // Select an object by its rare postings first. Common terms are
        // checked directly against each retrieved clause, never expanded.
        // Keep the stop-list decision and frequencies in the read trace.
        if query.len() >= 5 && (!modern || actions != 0 || neg || q) {
            let mut probes = vec![];
            for k in &query {
                let all = p.clauses.get(k).map(Vec::as_slice).unwrap_or_default();
                if modern && all.len() > BRANCH {
                    r.reads.push((format!("partition/{k}"), all.len()));
                    let role = match f.kind.as_str() {
                        "exception" => 8,
                        "binding" => 9,
                        _ => 10,
                    };
                    let language = text.chars().any(han);
                    for bit in (0u8..8).filter(|i| actions & (1 << i) != 0).chain([role]) {
                        let bucket = p
                            .scoped
                            .get(&(k.clone(), language, bit))
                            .map(Vec::as_slice)
                            .unwrap_or_default();
                        probes.push((bucket.len(), k, bit, bucket));
                    }
                } else {
                    probes.push((all.len(), k, 12u8, all));
                }
            }
            probes.sort_by_key(|(count, k, bit, _)| (*count, *k, *bit));
            let mut hits = BTreeMap::<&Site, BTreeSet<&str>>::new();
            for (df, k, bit, bucket) in probes {
                r.reads.push((
                    if bit == 12 {
                        format!("clause/{k}")
                    } else {
                        format!("role/{bit}/{k}")
                    },
                    df,
                ));
                if df == 0 {
                    continue;
                }
                let bucket = if modern && df > BRANCH {
                    let scoped = local(bucket, f);
                    r.reads
                        .push((format!("local-role/{bit}/{k}"), scoped.len()));
                    scoped
                } else {
                    bucket
                };
                if bucket.len() > BRANCH || r.visited + bucket.len() > VISITS {
                    if modern {
                        r.cuts.push("body".into());
                    }
                    r.truncated = true;
                    continue;
                }
                for &s in bucket {
                    if modern {
                        inspected.push(s);
                    }
                    r.visited += 1;
                    if (s.path != f.path || s.line != f.line)
                        && s.name != text
                        && text.chars().any(han) == s.name.chars().any(han)
                    {
                        hits.entry(s).or_default().insert(k);
                    }
                }
            }
            for (s, n) in hits {
                if n.len() < 2 {
                    continue;
                }
                let other = tokens(&s.name);
                let shared = other.intersection(&query).count();
                let (sn, sq, sa) = roles(&s.name);
                if shared >= 5
                    && shared * 5 >= 2 * other.len().min(query.len())
                    && (sa & actions != 0 || sn != neg || q && sq)
                    && (!modern
                        || sa & actions != 0
                        || shared >= 8
                            && (sn != neg || q && sq)
                            && (f.path == s.path || f.kind == s.kind))
                {
                    ranked.push((
                        shared.min(20) as i32 + i32::from(sa & actions != 0) * 3,
                        "contrast",
                        s,
                        vec![],
                    ));
                }
            }
        }
        // Bounded second hop: lexical title -> defining clause in its own section.
        for (score, channel, s, body) in &mut ranked {
            if *channel != "phrase" || !body.is_empty() {
                continue;
            }
            let end = p
                .titles
                .get(s.path.as_str())
                .and_then(|m| m.range(s.line + 1..).next())
                .map_or(s.line + 13, |(&l, _)| l.min(s.line + 13));
            let Some(lines) = p.bodies.get(s.path.as_str()) else {
                continue;
            };
            for (_, group) in lines.range(s.line..end) {
                let Some(&d) = group
                    .iter()
                    .find(|d| d.kind == "definition" && (d.path != f.path || d.line != f.line))
                else {
                    continue;
                };
                if d.name.chars().any(han) != s.name.chars().any(han) {
                    continue;
                }
                let (dn, dq, da) = roles(&d.name);
                if da & actions != 0 {
                    *score += 2 + i32::from(dn == neg) + i32::from(dq && q);
                }
                body.push(d);
                break;
            }
        }
        ranked.sort_by_key(|(score, _, s, _)| (std::cmp::Reverse(*score), *s));
        let mut spans = BTreeSet::new();
        ranked.retain(|(_, _, s, _)| spans.insert((&s.path, s.line)));
        if modern {
            if ranked.len() > LIMIT {
                r.cuts.push("top-k".into())
            }
            r.cuts.sort();
            r.cuts.dedup();
            r.truncated |= !r.cuts.is_empty();
            // Order, empty reads, active postings and ties are reproduced
            // before reuse. Never bind model output to the entire corpus.
            let id = |s: &Site| (&s.blob).clone();
            let mut members = inspected
                .iter()
                .map(|s| (&s.path, s.line, &s.kind, s.occurrence, &s.blob))
                .collect::<Vec<_>>();
            members.sort();
            members.dedup();
            let order = ranked
                .iter()
                .map(|(score, channel, s, _)| (score, channel, &s.path, s.line, id(s)))
                .collect::<Vec<_>>();
            r.domain = fingerprint((
                "scope/2",
                &f.slot,
                directory(&f.path),
                members,
                order,
                LIMIT,
                BRANCH,
                VISITS,
            ));
        }
        r.truncated |= ranked.len() > LIMIT;
        r.scores = ranked
            .iter()
            .map(|(score, channel, _, _)| (channel.to_string(), *score))
            .collect();
        ranked.truncate(LIMIT);
        let (choices, defs) = ranked.into_iter().map(|(_, _, s, b)| (s, b)).unzip();
        (choices, defs, r)
    }
}

#[cfg(test)]
mod tests {
    use super::super::clauses::{Decision, Discovery, Local};
    use super::*;
    #[test]
    fn empty_partition_and_new_translated_heading_replay_cleanly() {
        let mut sites = vec![];
        collect(
            &mut sites,
            "tree",
            None,
            "docs/usage.md".into(),
            "- If a borrowed handle expires, access must fail.",
        );
        sites.sort();
        let old = Discovery::new(&sites);
        let first = old.run(&mut Local, &BTreeMap::new()).unwrap();
        let focus = sites.iter().find(|s| s.kind == "condition").unwrap();
        let task = old.discover(focus).unwrap();
        assert!(task.choices.is_empty());
        assert!(
            task.ranking
                .unwrap()
                .reads
                .iter()
                .any(|(key, n)| key == "borrowed" && *n == 0)
        );
        let cache = first.iter().map(|r| (r.input, r.clone())).collect();
        collect(
            &mut sites,
            "tree",
            None,
            "docs/owner.md".into(),
            "# 借用:en{Borrowed handle}:",
        );
        sites.sort();
        let d = Discovery::new(&sites);
        let f = sites.iter().find(|s| s.kind == "condition").unwrap();
        assert!(d.check(f, &first[0]).is_err());
        assert_eq!(d.discover(f).unwrap().choices.len(), 1);
        let inc = d.run(&mut Local, &cache).unwrap();
        assert_eq!(inc, d.run(&mut Local, &BTreeMap::new()).unwrap());
        assert!(inc.iter().all(|r| r.decision == Decision::Abstain));
    }
}
