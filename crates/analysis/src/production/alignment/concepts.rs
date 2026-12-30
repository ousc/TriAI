//! Version-local concept index. Exact spelling, definition resolution and
//! sharing a topic are intentionally different projections. No public facts.
use super::*;
use crate::production::denominator;
use serde_json::{Value, json};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

const VERSION: &str = "concept-ledger-3";
#[derive(Default)]
struct Trie {
    terminal: bool,
    next: Map<u8, Trie>,
}
impl Trie {
    fn add(&mut self, word: &str) {
        if word.is_empty() || word.len() > 192 || !word.chars().any(char::is_alphabetic) {
            return;
        }
        let mut p = self;
        for b in word.bytes() {
            p = p.next.entry(b.to_ascii_lowercase()).or_default()
        }
        p.terminal = true;
    }
    // All overlapping matches. Folding preserves source byte counts.
    fn scan(&self, s: &str, mut emit: impl FnMut(usize, usize)) {
        for (i, _) in s.char_indices() {
            let mut p = self;
            for (j, b) in s.as_bytes()[i..].iter().enumerate() {
                let Some(node) = p.next.get(&b.to_ascii_lowercase()) else {
                    break;
                };
                p = node;
                if node.terminal {
                    emit(i, i + j + 1)
                }
            }
        }
    }
}
fn ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}
fn tokens(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_ascii() || !ident(c as u8))
        .filter(|w| w.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
}
fn simple(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= 48
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
}
#[derive(Serialize)]
struct Definition {
    doc: usize,
    start: usize,
    end: usize,
    line: usize,
    text: String,
    kind: &'static str,
    scope: usize,
    global: bool,
}
#[derive(Serialize)]
struct Occurrence {
    doc: usize,
    start: usize,
    end: usize,
    line: usize,
    text: String,
    role: &'static str,
    scope: usize,
    language: &'static str,
    definition: Option<usize>,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    alternatives: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    duties: Vec<usize>,
}
struct Row<'a> {
    start: usize,
    line: usize,
    s: &'a str,
    doc: usize,
    scope: usize,
    language: &'static str,
    role: &'static str,
    duties: Vec<usize>,
}
fn rows<'a>(docs: &'a [(File, String)], duties: &[(usize, Duty)]) -> (Vec<Row<'a>>, Vec<Value>) {
    let mut rows = vec![];
    let mut headings = vec![Value::Null];
    for (doc, (_, text)) in docs.iter().enumerate() {
        let mut offset = 0;
        let mut stack = vec![0; 7];
        let mut en = false;
        let mut block = None;
        let mut comment = false;
        let mut keyword_table = false;
        let mut bilingual = Map::<usize, &'static str>::new();
        let mut list = vec![];
        for (i, raw) in text.split_inclusive('\n').enumerate() {
            let s = raw.trim_end_matches(['\n', '\r']);
            let body = s.trim_start_matches('\u{feff}').trim();
            if !body.starts_with('|') {
                keyword_table = false
            }
            let role = if let Some((mark, len, kind)) = block {
                if body.len() >= len && body.chars().all(|c| c == mark) {
                    block = None;
                    "fence"
                } else {
                    kind
                }
            } else if comment || body.contains("<!--") {
                comment = !body.contains("-->");
                "comment"
            } else if body.starts_with("~~~") || body.starts_with("```") {
                let m = body.as_bytes()[0] as char;
                let tag = body.trim_start_matches(m);
                let grammar = matches!(
                    tag.split_whitespace().next(),
                    Some("antlr" | "antlr4" | "g4" | "bnf" | "ebnf")
                );
                // Fenced bilingual samples identify physical rows relative to the fence.
                bilingual.clear();
                if let Some((_, selection)) = tag.split_once('[') {
                    let mut ids = vec![];
                    for spec in selection.trim_end_matches(']').split(',') {
                        let mut p = spec.split(':');
                        if let Some(n) = p.next().and_then(|x| x.parse::<usize>().ok()) {
                            if let Some(pos) = i.checked_add(n) {
                                ids.push(pos)
                            }
                        }
                        if let Some(locale) = p.next() {
                            for k in ids.drain(..) {
                                bilingual.insert(k, if locale == "en" { "en" } else { "source" });
                            }
                        }
                    }
                }
                block = Some((
                    m,
                    body.len() - tag.len(),
                    if grammar { "grammar" } else { "example" },
                ));
                "fence"
            } else if body.starts_with(":::") {
                if body == ":::en" {
                    en = true
                } else if body == ":::" {
                    en = false
                }
                "directive"
            } else if body.starts_with('#') && !en {
                let content = body.trim_start_matches('#');
                let depth = (body.len() - content.len()).min(6);
                let id = headings.len();
                headings.push(json!({"doc":doc,"start":offset,"line":i+1,"title":content.trim(),"parent":stack[depth-1]}));
                stack[depth..].fill(id);
                "heading"
            } else if body.starts_with('|') {
                if body.contains("关键字") || body.to_ascii_lowercase().contains("keyword") {
                    keyword_table = body.split('|').filter(|s| !s.trim().is_empty()).count() == 1;
                    "cell"
                } else if keyword_table {
                    "keyword"
                } else {
                    "cell"
                }
            } else if body.starts_with("[^") {
                "footnote"
            } else if body.starts_with(['>', '!'])
                || body.starts_with("例如")
                || body.starts_with("For example")
            {
                "example"
            } else {
                "prose"
            };
            list.push(Row {
                doc,
                start: offset,
                line: i + 1,
                s,
                language: if en {
                    "en"
                } else if role == "example" {
                    bilingual.get(&i).copied().unwrap_or("source")
                } else {
                    "source"
                },
                scope: stack[6],
                role,
                duties: vec![],
            });
            offset += raw.len();
        }
        for (k, (_, d)) in duties.iter().enumerate().filter(|(_, x)| x.0 == doc) {
            let first = list
                .partition_point(|row| row.start <= d.span.start)
                .saturating_sub(1);
            for r in list[first..]
                .iter_mut()
                .take_while(|r| r.start < d.span.end)
            {
                r.duties.push(k)
            }
        }
        rows.extend(list);
    }
    (rows, headings)
}
fn heading_subject(s: &str) -> &str {
    let s = s.trim_matches(['`', '*', ' ']);
    for suffix in [" 类型", " Type", " type"] {
        if let Some(head) = s.strip_suffix(suffix) {
            if head.bytes().all(ident) {
                return head;
            }
        }
    }
    s
}
fn definitions(
    docs: &[(File, String)],
    rows: &[Row<'_>],
    trie: &mut Trie,
) -> (Vec<Definition>, Vec<Value>) {
    let mut defs = Vec::new();
    let mut aliases = Vec::new();
    let mut inventory = Map::<_, Vec<_>>::new();
    for (doc, (file, s)) in docs.iter().enumerate() {
        for item in denominator::inventory(&file.path, s) {
            if matches!(
                item.kind.as_str(),
                "term" | "production" | "reference" | "defined_term" | "heading"
            ) {
                for token in tokens(&item.name).filter(|w| w.len() >= 3) {
                    trie.add(token)
                }
                if simple(&item.name) && item.name.chars().count() > 1 {
                    trie.add(&item.name)
                }
                inventory.entry((doc, item.line)).or_default().push(item);
            }
        }
    }
    for row in rows {
        let s = row.s;
        if matches!(row.role, "example" | "comment" | "directive" | "fence") || row.language == "en"
        {
            continue;
        }
        let mut seen = Set::new();
        let mut add = |start: usize,
                       term: &str,
                       kind: &'static str,
                       alias: Option<(usize, &str)>| {
            if !simple(term) || !seen.insert((start, term.len())) {
                return;
            }
            let definition = defs.len();
            let global = kind == "definition"
                && (["本规范中", "贯穿本文", "throughout this specification"]
                    .iter()
                    .any(|k| s.contains(k)));
            defs.push(Definition {
                doc: row.doc,
                start: row.start + start,
                end: row.start + start + term.len(),
                line: row.line,
                text: term.into(),
                kind,
                scope: row.scope,
                global,
            });
            trie.add(term);
            if let Some((index, a)) = alias.filter(|(_, a)| simple(a) && *a != term) {
                trie.add(a);
                aliases.push(json!({"definition":definition,"text":a,"start":row.start+index,"end":row.start+index+a.len(),
                 "status":if kind=="heading"{"parallel_title"}else{"parenthetical_candidate"}}));
            }
        };
        if row.role == "heading" {
            let h = s.trim_start().trim_start_matches('#').trim();
            let (title, en) = h.split_once(":en{").unwrap_or((h, ""));
            let term = heading_subject(title);
            let other = heading_subject(en.trim_end_matches("}:"));
            if let Some(at) = s.find(term) {
                add(at, term, "heading", s.rfind(other).map(|a| (a, other)))
            }
            continue;
        }
        for item in inventory.get(&(row.doc, row.line)).into_iter().flatten() {
            let kind = match item.kind.as_str() {
                "defined_term" => "definition",
                "production" => "production",
                _ => continue,
            };
            let needle = if kind == "production" {
                item.name.clone()
            } else {
                format!("`{}`", item.name)
            };
            if let Some(offset) = s.find(&needle) {
                if kind == "production" {
                    add(offset, &item.name, kind, None)
                } else if !is_illustration(&s[..offset]) {
                    add(offset + 1, &item.name, kind, None)
                }
            } else if kind == "definition" {
                if let Some(offset) = s.find(&format!("**{}**", item.name)) {
                    if !is_illustration(&s[..offset]) {
                        add(offset + 2, &item.name, kind, None)
                    }
                }
            }
        }
        if row.role == "grammar" {
            continue;
        }
        // Declarative defined terms. Parentheses alone do not imply synonymy.
        for mark in ["**", "`"] {
            let mut rest = s;
            while let Some((_, tail)) = rest.split_once(mark) {
                let Some((name, after)) = tail.split_once(mark) else {
                    break;
                };
                rest = after;
                let start = s.len() - tail.len();
                let prefix = s[..start - mark.len()].trim_end();
                if is_illustration(prefix) {
                    continue;
                }
                let mut suffix = after.trim_start();
                // "使用 `Ctor<T>` 表示 `Ctor` 类型" introduces the constructor,
                // not its type parameter or a title that happens to name it.
                if let Some((ctor, params)) = name.split_once('<') {
                    if !ctor.is_empty()
                        && params.ends_with('>')
                        && ctor.bytes().all(ident)
                        && prefix.ends_with("类型")
                        && suffix.starts_with(&format!("表示 `{ctor}` 类型"))
                    {
                        add(start, ctor, "constructor_definition", None);
                    }
                }
                let mut alias = None;
                if let Some(inner) = suffix
                    .strip_prefix('（')
                    .or_else(|| suffix.strip_prefix('('))
                {
                    if let Some((a, b)) = inner.split_once(['）', ')']) {
                        alias = Some((s.len() - inner.len(), a));
                        suffix = b.trim_start();
                    }
                }
                let lead = prefix
                    .rsplit(['。', '，', '；', '：', ';'])
                    .next()
                    .unwrap_or_default()
                    .trim();
                if (matches!(
                    lead,
                    "" | "术语" | "the term" | "The term" | "The" | "A" | "An" | "-" | "*"
                ) && [
                    "是指",
                    "定义为",
                    "指的是",
                    "的定义是",
                    "表示的是",
                    "means ",
                    "is defined as ",
                    "refers to ",
                ]
                .iter()
                .any(|k| suffix.starts_with(k)))
                    || ["称为", "叫做", "called ", "称作"]
                        .iter()
                        .any(|k| prefix.ends_with(k.trim_end()))
                {
                    add(start, name, "definition", alias);
                } else if alias.is_some() && mark == "**" {
                    add(start, name, "term", alias)
                }
            }
        }
    }
    (defs, aliases)
}

/// Direct raw scan, independent of the inventory, alias table and ranking.
/// Used as the denominator when auditing a supplied concept. Includes embedded
/// spellings and translations. Ranges are UTF-8 half-open byte intervals.
pub fn literal(docs: &[(File, String)], word: &str) -> Vec<(usize, usize, usize)> {
    if word.is_empty() {
        return vec![];
    }
    docs.iter()
        .enumerate()
        .flat_map(|(doc, (_, src))| {
            src.as_bytes()
                .windows(word.len())
                .enumerate()
                .filter_map(move |(at, bytes)| {
                    bytes.eq_ignore_ascii_case(word.as_bytes()).then_some((
                        doc,
                        at,
                        at + word.len(),
                    ))
                })
        })
        .collect()
}
fn is_illustration(prefix: &str) -> bool {
    let last = prefix.rsplit(['。', '；', ';']).next().unwrap_or_default();
    ["例如", "比如", "例子", "举例", "for example", "e.g."]
        .iter()
        .any(|cue| last.contains(cue))
}

fn role(row: &Row<'_>, a: usize, b: usize) -> &'static str {
    if matches!(
        row.role,
        "comment" | "fence" | "directive" | "example" | "grammar"
    ) {
        return row.role;
    }
    let left = &row.s[..a];
    let right = &row.s[b..];
    if left
        .rsplit_once("](")
        .is_some_and(|(_, t)| !t.contains(')'))
    {
        return "link_destination";
    }
    if left.rsplit_once('[').is_some_and(|(_, t)| !t.contains(']')) && right.contains("](") {
        return "link_label";
    }
    if left
        .rsplit_once("例如")
        .is_some_and(|(_, tail)| !tail.contains('。'))
    {
        return "example";
    }
    if row.role == "heading" {
        return "heading";
    }
    if left.ends_with('$') {
        return "value_argument";
    }
    if right.starts_with('<') && right.contains('>') {
        return "constructor";
    }
    if left
        .rsplit_once('<')
        .is_some_and(|(_, t)| !t.contains(['>', '`']))
        && right.contains('>')
    {
        return "type_argument";
    }
    if right.starts_with('(') {
        return "call_shape";
    }
    if left.bytes().filter(|b| *b == 96).count() % 2 == 1 {
        return "inline";
    }
    row.role
}
fn within(mut scope: usize, ancestor: usize, headings: &[Value]) -> bool {
    while scope != 0 && scope != ancestor {
        scope = headings[scope]["parent"].as_u64().unwrap_or(0) as usize;
    }
    scope == ancestor
}
fn same_version(a: &File, b: &File) -> bool {
    a.repo == b.repo && a.commit == b.commit && a.config == b.config
}
fn relationships(
    docs: &[(File, String)],
    duties: &[(usize, Duty)],
    occ: &[Occurrence],
    defs: &[Definition],
) -> (Vec<Value>, Vec<Value>) {
    let mut groups: Map<(&str, &str), Set<usize>> = Map::new();
    let mut declarations: Map<usize, Set<usize>> = Map::new();
    // Subject may be inherited from a numbered introduction rather than
    // spelled in the covered byte interval. Keep these memberships separate
    // from direct occurrence evidence.
    for (id, (_, d)) in duties.iter().enumerate() {
        if !d.subject.is_empty() {
            groups
                .entry((&d.subject, &d.action))
                .or_default()
                .insert(id);
        }
    }
    for item in occ {
        if item.language == "en"
            || matches!(
                item.role,
                "example"
                    | "comment"
                    | "link_destination"
                    | "fragment"
                    | "fence"
                    | "directive"
                    | "grammar"
            )
        {
            continue;
        }
        if item.role == "definition" {
            if let Some(k) = item.definition {
                declarations.entry(k).or_default().extend(&item.duties)
            }
        }
        if item.alternatives.is_empty() && item.definition.is_none() {
            continue;
        }
        for &d in &item.duties {
            groups
                .entry((&item.text, &duties[d].1.action))
                .or_default()
                .insert(d);
        }
    }
    let mut relations = vec![];
    let mut visited = Set::new();
    for (idx, item) in occ.iter().enumerate() {
        if item.language == "en"
            || matches!(
                item.role,
                "example"
                    | "comment"
                    | "link_destination"
                    | "link_label"
                    | "fragment"
                    | "definition"
                    | "grammar"
            )
        {
            continue;
        }
        for &from in &item.duties {
            for k in item.alternatives.iter().copied().chain(item.definition) {
                if defs[k].text != item.text {
                    continue;
                }
                for &to in declarations.get(&k).into_iter().flatten() {
                    if from == to
                        || (duties[from].0 == duties[to].0
                            && duties[from].1.span == duties[to].1.span)
                        || !visited.insert((from, to, k))
                    {
                        continue;
                    }
                    relations.push(json!({"kind":"definition_use","from":from,"to":to,"concept":item.text,
                         "occurrence":idx,"definition":k,"status":if item.status=="bound"{"bound"}else{"candidate"}}));
                }
            }
        }
    }
    let mut rules = vec![];
    for ((concept, action), ids) in groups {
        rules.push(json!({"concept":concept,"action":action,"duties":ids}));
        // Only compare different clauses to an explicit, unique, unqualified
        // base in the same concept/action bucket. Shared topics are not edges.
        if action.is_empty() || ids.len() < 2 {
            continue;
        }
        let bases: Vec<_> = ids
            .iter()
            .copied()
            .filter(|&i| {
                let d = &duties[i].1;
                d.exceptions.is_empty() && d.conditions.is_empty() && d.subject == concept
            })
            .collect();
        let [to] = bases.as_slice() else { continue };
        let base = &duties[*to];
        for &from in &ids {
            let (doc, d) = &duties[from];
            if from == *to || d.subject != concept || !same_version(&docs[*doc].0, &docs[base.0].0)
            {
                continue;
            }
            let kind = if !d.exceptions.is_empty() {
                "exception"
            } else if d.modality != base.1.modality {
                "check_compatibility"
            } else if !d.conditions.is_empty() {
                "refinement"
            } else {
                continue;
            };
            relations.push(json!({"kind":kind,"from":from,"to":to,"concept":concept,"status":"candidate",
                "requires":["same_subject","common_domain","applicability","condition_entailment"]}));
        }
    }
    (rules, relations)
}
fn arguments(r: &Row<'_>, start: usize, occurrence: usize) -> Option<Value> {
    let mut depth = 0usize;
    let mut at = start + 1;
    let mut args = Vec::new();
    for (pos, c) in r.s[start..].char_indices() {
        let k = start + pos;
        match c {
            '<' => depth += 1,
            '`' | ';' | '。' => return None,
            ',' | '>' if depth == 1 => {
                let arg = r.s[at..k].trim();
                if arg.is_empty() {
                    return None;
                }
                let from = r.start + k - r.s[at..k].trim_start().len();
                let kind = if arg.starts_with('$') || arg.as_bytes()[0].is_ascii_digit() {
                    "value"
                } else {
                    "type_candidate"
                };
                args.push(json!({"start":from,"end":from+arg.len(),"kind":kind,"text":arg}));
                if c == '>' {
                    return Some(
                        json!({"occurrence":occurrence,"end":r.start+k+1,"arguments":args}),
                    );
                }
                at = k + 1
            }
            '>' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn parallel(rows: &[Row<'_>]) -> Vec<Value> {
    let mut groups = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        if r.role == "directive" && r.s.trim() == ":::en" {
            let Some(source) = rows[..i].iter().rev().find(|x| !x.s.trim().is_empty()) else {
                continue;
            };
            if source.doc != r.doc || source.scope != r.scope || source.role == "directive" {
                continue;
            }
            let lines: Vec<_> = rows[i + 1..]
                .iter()
                .take_while(|x| x.doc == r.doc && x.role != "directive" && x.language == "en")
                .filter(|x| !x.s.trim().is_empty())
                .map(|x| x.line)
                .collect();
            if !lines.is_empty() {
                groups.push(json!({"doc":r.doc,"source":source.line,"translations":lines,"basis":"language_block"}))
            }
        }
        if r.role == "example" && r.language == "en" && i > 0 {
            let source = &rows[i - 1];
            let code = |s: &str| s.split("//").next().unwrap_or("").trim().to_string();
            if source.doc == r.doc
                && source.role == "example"
                && source.language == "source"
                && !code(r.s).is_empty()
                && code(r.s) == code(source.s)
            {
                groups.push(json!({"doc":r.doc,"source":source.line,"translations":[r.line],"basis":"fence_lines"}))
            }
        }
    }
    groups
}

// A second, independent scan starts at every raw ASCII identifier. It never
// consults the trie, bindings, task list, language switches or prior edges.
// Compare case-folded raw counts to all index spellings with >=3 ASCII bytes,
// including substrings inside longer tokens. Short symbols stay separate.
fn census(docs: &[(File, String)], by_spelling: &Map<String, Vec<usize>>) -> Value {
    let mut raw: Map<String, usize> = Map::new();
    for (_, src) in docs {
        for token in src.split(|c: char| !c.is_ascii() || !ident(c as u8)) {
            if token.as_bytes().iter().any(u8::is_ascii_alphabetic) {
                *raw.entry(token.to_ascii_lowercase()).or_default() += 1;
            }
        }
    }
    let mut probes: Map<&str, usize> = by_spelling
        .keys()
        .filter(|k| k.len() >= 3 && k.bytes().all(ident))
        .map(|k| (k.as_str(), 0))
        .collect();
    let lengths: Set<_> = probes.keys().map(|s| s.len()).collect();
    for (token, n) in &raw {
        for &len in lengths.range(..=token.len()) {
            for at in 0..=token.len() - len {
                if let Some(total) = probes.get_mut(&token[at..at + len]) {
                    *total += *n;
                }
            }
        }
    }
    let misses: Map<_, _> = probes
        .iter()
        .filter(|(k, n)| by_spelling[**k].len() != **n)
        .map(|(k, n)| (*k, *n))
        .collect();
    json!({"raw_identifiers":raw,"ascii_substrings":probes,"mismatches":misses})
}

pub fn build(docs: &[(File, String)], duties: &[(usize, Duty)]) -> Value {
    let (rows, headings) = rows(docs, duties);
    let mut trie = Trie::default();
    let (defs, aliases) = definitions(docs, &rows, &mut trie);
    let mut names: Map<String, Set<usize>> = Map::new();
    for (id, d) in defs.iter().enumerate() {
        names
            .entry(d.text.to_ascii_lowercase())
            .or_default()
            .insert(id);
    }
    for a in &aliases {
        let id = a["definition"].as_u64().unwrap() as usize;
        names
            .entry(a["text"].as_str().unwrap().to_ascii_lowercase())
            .or_default()
            .insert(id);
    }
    for (_, d) in duties {
        for s in d.terms.iter().chain([&d.subject]) {
            if simple(s) && s.chars().count() >= 2 {
                trie.add(s)
            }
        }
    }
    let mut by_spelling: Map<String, Vec<usize>> = Map::new();
    let mut by_definition: Map<usize, Vec<usize>> = Map::new();
    let mut occ = vec![];
    let mut applications = vec![];
    let mut counts: Map<&str, usize> = Map::new();
    for r in &rows {
        trie.scan(r.s, |a, b| {
            let text = &r.s[a..b];
            let start = r.start + a;
            let end = r.start + b;
            let fragment = (a > 0 && ident(r.s.as_bytes()[a - 1]) && ident(r.s.as_bytes()[a]))
                || (b < r.s.len() && ident(r.s.as_bytes()[b]) && ident(r.s.as_bytes()[b - 1]));
            // A one-letter local metavariable inside a word is not an occurrence.
            if fragment && text.len() < 3 {
                return;
            }
            let key = text.to_ascii_lowercase();
            let mut role = if fragment { "fragment" } else { role(r, a, b) };
            let mut status = "unbound";
            let mut alternatives = vec![];
            let mut definition = None;
            if !matches!(
                role,
                "fragment" | "example" | "comment" | "fence" | "directive" | "link_destination"
            ) {
                for &id in names.get(&key).into_iter().flatten() {
                    let d = &defs[id];
                    if d.doc == r.doc && d.start == start && d.end == end {
                        definition = Some(id);
                        status = d.kind;
                        if matches!(
                            d.kind,
                            "definition" | "production" | "constructor_definition"
                        ) {
                            role = "definition"
                        }
                        alternatives.clear();
                        break;
                    }
                    if same_version(&docs[r.doc].0, &docs[d.doc].0)
                        && (d.kind == "production") == (role == "grammar")
                    {
                        alternatives.push(id);
                    }
                }
                // A heading is navigational, not a competing definition of its
                // own constructor. Bind only exact source spellings inside the
                // declaring section. Local shadows and aliases block resolution.
                if matches!(role, "inline" | "constructor" | "type_argument") && r.language != "en"
                {
                    let mut meanings = alternatives
                        .iter()
                        .copied()
                        .filter(|&id| defs[id].kind != "heading");
                    if let Some(id) = meanings.next() {
                        let d = &defs[id];
                        if meanings.next().is_none()
                            && d.kind == "constructor_definition"
                            && d.text == text
                            && d.doc == r.doc
                            && within(r.scope, d.scope, &headings)
                            && d.start < start
                            && !r.s[b..].trim_start().starts_with('=')
                        {
                            definition = Some(id);
                            alternatives.clear();
                            status = "bound";
                        }
                    }
                }
                if !alternatives.is_empty() {
                    status = "ambiguous";
                    if let [id] = alternatives.as_slice() {
                        let d = &defs[*id];
                        status = "scope_unresolved";
                        let scope_ok =
                            d.global || (d.doc == r.doc && within(r.scope, d.scope, &headings));
                        if d.text == text
                            && d.kind == "definition"
                            && scope_ok
                            && r.language != "en"
                            && matches!(role, "inline" | "prose" | "cell" | "footnote")
                            && text.chars().count() > 1
                        {
                            definition = Some(*id);
                            alternatives.clear();
                            status = "bound";
                        }
                    }
                }
            }
            let language = if r.role == "heading" && r.s.find(":en{").is_some_and(|i| a > i) {
                "en"
            } else {
                r.language
            };
            let ids = r
                .duties
                .iter()
                .copied()
                .filter(|&k| {
                    let span = &duties[k].1.span;
                    span.start <= start && end <= span.end
                })
                .collect();
            let id = occ.len();
            if !fragment
                && r.s[b..].starts_with('<')
                && !matches!(role, "comment" | "link_destination" | "grammar")
            {
                if let Some(item) = arguments(r, b, id) {
                    applications.push(item)
                }
            }
            if let Some(k) = definition {
                by_definition.entry(k).or_default().push(id)
            }
            by_spelling.entry(key).or_default().push(id);
            *counts.entry(status).or_default() += 1;
            occ.push(Occurrence {
                doc: r.doc,
                line: r.line,
                start,
                end,
                role,
                text: text.to_string(),
                definition,
                alternatives,
                scope: r.scope,
                language,
                duties: ids,
                status,
                reason: if fragment {
                    Some("embedded_identifier")
                } else {
                    None
                },
            });
        });
    }
    let (rules, relations) = relationships(docs, duties, &occ, &defs);
    json!({"version":VERSION,"docs":docs.iter().map(|d|&d.0).collect::<Vec<_>>(),
          "parallel":parallel(&rows),"applications":applications,"headings":headings,"definitions":defs,"aliases":aliases,"occurrences":occ,
          "by_spelling":by_spelling,"by_definition":by_definition,"rules":rules,"relations":relations,
          "audit":{"independent":census(docs,&by_spelling),"count":occ.len(),"statuses":counts,"spelling_count":by_spelling.len(),"ranking_limit":null}})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(path: &str, src: &str) -> (File, String) {
        (
            File {
                path: path.into(),
                repo: "docs".into(),
                commit: "fixed".into(),
                config: "release".into(),
            },
            src.into(),
        )
    }
    fn duty(doc: usize, text: &str) -> (usize, Duty) {
        (
            doc,
            Duty {
                span: span(text, 0, text.len()),
                subject: "Parcel".into(),
                action: "open".into(),
                ..Default::default()
            },
        )
    }
    #[test]
    fn forward_use_does_not_cross_versions_and_ambiguous_alias_is_not_an_identity() {
        let use_site = "禁止打开 `Parcel`。";
        let definition = "**Parcel** means an opaque message throughout this specification.";
        let docs = [file("a.md", use_site), file("b.md", definition)];
        let duties = [duty(0, use_site), duty(1, definition)];
        let result = build(&docs, &duties);
        assert_eq!(result["relations"][0]["status"], "bound");
        assert_eq!(result["relations"][0]["from"], 0);
        assert_eq!(result["relations"][0]["to"], 1);
        assert_eq!(result["by_definition"]["0"].as_array().unwrap().len(), 2);
        let mut expanded = docs.to_vec();
        expanded.push(file("c.md", "**Parcel** means a geographic region."));
        let result = build(&expanded, &duties);
        assert_eq!(result["occurrences"][0]["status"], "ambiguous");
        assert!(result["occurrences"][0]["definition"].is_null());
        expanded[1].0.commit = "earlier".into();
        expanded[2].0.repo = "different".into();
        let result = build(&expanded, &duties);
        assert_eq!(result["occurrences"][0]["status"], "unbound");
    }
    #[test]
    fn complete_occurrences_include_nested_arguments_examples_translations_and_fragments() {
        let docs = [
            file(
                "types.md",
                "## Capsule 类型:en{Capsule Type}:\r\n`Capsule<Parcel,$Count>`\n:::en\nCapsule\n:::\n```lang\nmakeCapsule()\n```\n`Parcel` `Count`\nCAPSULE",
            ),
            file("guide.md", &"Capsule\n".repeat(30)),
        ];
        let result = build(&docs, &[]);
        let rows = &result["occurrences"];
        let hits = result["by_spelling"]["capsule"].as_array().unwrap();
        assert_eq!(result["applications"][0]["arguments"][1]["text"], "$Count");
        for arg in result["applications"][0]["arguments"].as_array().unwrap() {
            assert_eq!(
                docs[0].1.get(
                    arg["start"].as_u64().unwrap() as usize..arg["end"].as_u64().unwrap() as usize
                ),
                arg["text"].as_str()
            );
        }
        let indexed = hits
            .iter()
            .map(|i| {
                let row = &rows[i.as_u64().unwrap() as usize];
                (
                    row["doc"].as_u64().unwrap() as usize,
                    row["start"].as_u64().unwrap() as usize,
                    row["end"].as_u64().unwrap() as usize,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(indexed, literal(&docs, "CAPSULE"));
        assert_eq!(
            result["audit"]["independent"]["ascii_substrings"]["capsule"],
            hits.len()
        );
        assert_eq!(result["audit"]["independent"]["mismatches"], json!({}));
        assert!(hits.len() > 20);
        assert!(
            rows.as_array()
                .unwrap()
                .iter()
                .any(|r| r["role"] == "value_argument" && r["text"] == "Count")
        );
        assert!(
            rows.as_array()
                .unwrap()
                .iter()
                .any(|r| r["role"] == "type_argument" && r["text"] == "Parcel")
        );
        assert!(
            rows.as_array()
                .unwrap()
                .iter()
                .any(|r| r["role"] == "fragment" && r["definition"].is_null())
        );
        assert!(
            rows.as_array()
                .unwrap()
                .iter()
                .any(|r| r["language"] == "en" && r["text"] == "Capsule")
        );
    }
    #[test]
    fn visible_term_requires_scope_even_at_document_root() {
        let docs = [
            file("a.md", "**Parcel** means a message."),
            file("b.md", "Use `Parcel` here."),
        ];
        let r = build(&docs, &[]);
        assert!(r["occurrences"][1]["definition"].is_null());
        assert_eq!(r["occurrences"][1]["status"], "scope_unresolved");
    }
    #[test]
    fn titles_and_parenthetical_labels_are_not_validated_aliases() {
        let rows = build(
            &[file(
                "a.md",
                "# 容器:en{Container}:\n**封装**（Wrapper）是一项操作。\nWrapper Container\n",
            )],
            &[],
        );
        assert_eq!(rows["aliases"].as_array().unwrap().len(), 2);
        for row in rows["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["line"] == 3)
        {
            assert!(row["definition"].is_null())
        }
    }
}
