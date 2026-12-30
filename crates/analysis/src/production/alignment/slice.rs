//! Bounded, call-site-local source slices for the S14 inspection view.
//! Never select a callee from its spelling. Navigation remains an open end.
//! Only the exact target of the existing closed S02 call can transfer slots.
use super::*;
#[path = "static_archive.rs"]
mod static_archive;
pub use static_archive::StaticArchive;
#[path = "summary.rs"]
mod summary;
use crate::workspace::sync_language::{SourceIndex, SymbolRole};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub use summary::frontier;
use triai_core::package::Nat;

const MAX_STATES: usize = 64;
const MAX_PATHS: usize = 8;
const MAX_BODY: usize = 65536;

/// `files` is the release's fileIn projection (not a map by display name).
/// Keep each unresolved overload and its occurrence separate.
pub fn from_index(
    index: &SourceIndex,
    files: &BTreeMap<Nat, File>,
    caller: &File,
    text: &str,
    load: &dyn Fn(&File) -> Option<String>,
) -> Vec<Call> {
    let definitions: BTreeMap<_, _> = index
        .symbols
        .iter()
        .filter(|s| matches!(s.role, SymbolRole::Declaration))
        .map(|s| (&s.occurrence, s))
        .collect();
    let mut out = vec![];
    for s in &index.symbols {
        let SymbolRole::UnresolvedCall { site, start, end } = &s.role else {
            continue;
        };
        if files.get(&s.file) != Some(caller)
            || text.get(*start..*end).is_none()
            || text.get(s.start..s.end) != Some(&s.spelling)
        {
            continue;
        }
        let Some(binding) = index.links.calls.get(site) else {
            continue;
        };
        if binding.reference != s.occurrence {
            continue;
        }
        for target in binding.target.iter().chain(&binding.candidates) {
            let Some(d) = definitions.get(target) else {
                continue;
            };
            let Some(callee) = files.get(&d.file) else {
                continue;
            };
            let loaded;
            let raw = if callee == caller {
                text
            } else {
                let Some(bytes) = load(callee) else { continue };
                loaded = bytes;
                &loaded
            };
            if raw.get(d.start..d.end) != Some(&d.spelling) {
                continue;
            }
            out.push(Call {
                id: format!(
                    "s02:{}:{}:{}:{}",
                    index.release, index.snapshot, site.0, target.0
                ),
                site: span(text, *start, *end),
                callee: callee.clone(),
                definition: span(raw, d.start, d.end),
                confirmed: binding.target.as_ref() == Some(target)
                    && binding.reason.is_none()
                    && binding.candidates.is_empty(),
            });
        }
    }
    out
}

fn current(text: &str, s: &Span) -> bool {
    s.start < s.end && text.get(s.start..s.end) == Some(s.text.as_str())
}
fn token(t: &[Span], i: usize) -> &str {
    t.get(i).map_or("", |x| x.text.as_str())
}
fn ident(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c == '_' || c.is_alphabetic())
        && !matches!(
            s,
            "true"
                | "false"
                | "nullptr"
                | "null"
                | "return"
                | "const"
                | "static_cast"
                | "dynamic_cast"
                | "as"
                | "is"
                | "in"
                | "let"
                | "var"
                | "auto"
        )
}
fn region(text: &str, t: &[Span], a: usize, b: usize) -> Span {
    let (start, end) = (t[a].start, t[b - 1].end);
    Span {
        start,
        end,
        line: t[a].line,
        text: text[start..end].into(),
    }
}
fn tokens(text: &str, a: usize, b: usize, line: usize) -> Vec<Span> {
    let mut t = points::tokens(&text[a..b]);
    for s in &mut t {
        s.start += a;
        s.end += a;
        s.line += line.saturating_sub(1)
    }
    t
}
fn close(t: &[Span], i: usize) -> Option<usize> {
    let (left, right) = match token(t, i) {
        "(" => ("(", ")"),
        "[" => ("[", "]"),
        "{" => ("{", "}"),
        _ => return None,
    };
    let mut depth = 0;
    for (j, v) in t.iter().enumerate().skip(i) {
        if v.text == left {
            depth += 1
        }
        if v.text == right {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
    }
    None
}
fn args(t: &[Span], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut list = Vec::new();
    let mut a = start;
    let mut i = a;
    while i < end {
        if let Some(j) = close(t, i) {
            i = j + 1;
            continue;
        }
        if token(t, i) == "," {
            if a < i {
                list.push((a, i))
            }
            a = i + 1;
        }
        i += 1;
    }
    if a < end {
        list.push((a, end))
    }
    list
}
fn parameter(t: &[Span], a: usize, b: usize) -> Option<(usize, usize, usize)> {
    let b = (a..b).find(|&i| token(t, i) == "=").unwrap_or(b);
    if let Some(colon) = (a + 1..b).find(|&i| token(t, i) == ":") {
        return (colon + 1 < b).then_some((colon - 1, colon + 1, b));
    }
    let name = (a..b).rev().find(|&i| ident(token(t, i)))?;
    (a < name).then_some((name, a, name))
}
fn add(out: &mut Slice, kind: &str, n: usize, owner: &str, s: Span) {
    if out.sources.len() >= MAX_STATES {
        gap(out, format!("source-budget:{}", s.start));
        return;
    }
    let role = Role {
        kind: format!("{kind}:{n}"),
        owner: owner.into(),
        span: s,
        unit: String::new(),
    };
    if !out.sources.contains(&role) {
        out.sources.push(role)
    }
}
fn gap(out: &mut Slice, s: impl Into<String>) {
    let msg = s.into();
    if !out.unknown.contains(&msg) {
        out.unknown.push(msg)
    }
}
fn advance(out: &mut Slice, offset: usize) -> bool {
    if out.states >= MAX_STATES {
        gap(out, format!("state-budget:{offset}"));
        false
    } else {
        out.states += 1;
        true
    }
}
fn boundary(t: &[Span], start: usize, end: usize) -> usize {
    let mut i = start;
    while i < end {
        if matches!(token(t, i), ";" | "}")
            || (i > start
                && t[i].line > t[i - 1].line
                && !matches!(token(t, i - 1), "=" | "," | "&&" | "||" | "." | "->")
                && !matches!(token(t, i), "." | "->"))
        {
            break;
        }
        if let Some(j) = close(t, i) {
            i = (j + 1).min(end)
        } else {
            i += 1
        }
    }
    i
}

struct Walk<'a, 'e> {
    stack: Vec<String>,
    lookup: &'a dyn Fn(&File) -> &'e [Call],
    file: &'a File,
    text: &'a str,
    t: Vec<Span>,
    calls: &'a [Call],
    load: &'a dyn Fn(&File) -> Option<String>,
}

impl Walk<'_, '_> {
    // Only enter a body from an already selected call occurrence. Retain the
    // edge identity in the source role so coincident offsets do not join.
    fn transfer(
        &self,
        out: &mut Slice,
        n: usize,
        edge: &Call,
        depth: usize,
        projection: Option<usize>,
    ) {
        if !summary::trusted(edge) {
            gap(out, "unconfirmed-call");
            return;
        }
        if self.stack.contains(&edge.id) {
            gap(out, "recursive-summary-open");
            return;
        }
        if depth >= 2 {
            gap(out, "call-depth");
            return;
        }
        if edge.callee.config != self.file.config
            || edge.callee.repo == self.file.repo && edge.callee.commit != self.file.commit
        {
            gap(out, "call-configuration");
            return;
        }
        let same = edge.callee == *self.file;
        let loaded;
        let body = if same {
            self.text
        } else {
            let Some(data) = (self.load)(&edge.callee) else {
                gap(out, "callee-missing");
                return;
            };
            loaded = data;
            &loaded
        };
        if !current(body, &edge.definition) {
            gap(out, "callee-stale");
            return;
        }
        let mut end = body
            .len()
            .min(edge.definition.start.saturating_add(MAX_BODY));
        while !body.is_char_boundary(end) {
            end -= 1
        }
        let t = summary::declaration(edge, body, end);
        let Some(open) = t.iter().position(|s| s.text == "(") else {
            gap(out, "signature");
            return;
        };
        let Some(last) = close(&t, open) else {
            gap(out, "signature");
            return;
        };
        let Some(brace) = (last + 1..t.len()).find(|&i| matches!(token(&t, i), "{" | ";")) else {
            gap(out, "body");
            return;
        };
        let Some(stop) = close(&t, brace) else {
            gap(out, "body-open");
            return;
        };
        let u = &self.t;
        let Some(start) = u
            .iter()
            .position(|s| s.start >= edge.site.start && s.text == "(")
        else {
            gap(out, "call-arguments");
            return;
        };
        let Some(finish) = close(u, start) else {
            gap(out, "call-arguments");
            return;
        };
        summary::call_context(self, out, n, edge, start, finish, projection);
        let formal = args(&t, open + 1, last);
        let actual = args(u, start + 1, finish);
        if formal.iter().any(|&(lo, hi)| {
            (lo..hi)
                .any(|i| token(&t, i) == "..." || token(&t, i) == "." && token(&t, i + 1) == ".")
        }) {
            gap(out, "parameter-pack-expansion");
            for (pos, &(x, y)) in actual.iter().take(MAX_PATHS).enumerate() {
                if !advance(out, u[x].start) {
                    break;
                }
                summary::role(
                    out,
                    "pack-actual",
                    n,
                    &format!("{}@{pos}", edge.id),
                    region(self.text, u, x, y),
                    "substitution-open",
                );
            }
            return;
        }
        if formal.len() != actual.len()
            || actual
                .iter()
                .any(|&(a, b)| (a..b).any(|i| matches!(token(u, i), ":" | "=")))
        {
            gap(out, "argument-expansion");
            return;
        }
        for (i, (&(a, b), &(x, y))) in formal.iter().zip(&actual).enumerate() {
            if !advance(out, u[x].start) {
                return;
            }
            let owner = format!("{}@{i}", edge.id);
            add(out, "argument", n, &owner, region(self.text, u, x, y));
            add(out, "formal", n, &owner, region(body, &t, a, b));
            if (a..b).any(|k| matches!(token(&t, k), "&" | "*" | "inout" | "out"))
                && let Some((p, _, _)) = parameter(&t, a, b)
            {
                summary::writes(out, n, body, &t, brace + 1..stop, p, &owner)
            }
        }
        let mut exits = 0;
        let mut nested = Vec::new();
        for i in brace + 1..stop {
            if token(&t, i) == "{"
                && i > brace + 1
                && matches!(token(&t, i - 1), "]" | "=>")
                && let Some(stop) = close(&t, i)
            {
                nested.push(stop)
            }
            if token(&t, i) != "return" || nested.last().is_some_and(|&stop| stop >= i) {
                continue;
            }
            if exits >= MAX_PATHS {
                gap(out, format!("return-budget:{}", t[i].start));
                break;
            }
            if !advance(out, t[i].start) {
                return;
            }
            exits += 1;
            let mut a = i + 1;
            let mut b = boundary(&t, a, stop);
            if a == b {
                gap(out, "void-return");
                continue;
            }
            if let Some(k) = projection {
                if !matches!(token(&t, a), "{" | "(") || close(&t, a) != Some(b - 1) {
                    gap(out, "projection-open");
                    continue;
                }
                let slots = args(&t, a + 1, b - 1);
                let Some(&(lo, hi)) = slots.get(k) else {
                    gap(out, "projection-arity");
                    continue;
                };
                a = lo;
                b = hi;
            }
            add(out, "return", n, &edge.id, region(body, &t, a, b));
            // Retain the actual slot from THIS call, not that of a sibling
            // caller of the same routine. Do not infer an identity transfer
            // through reassignment, a reference escape, or a conditional.
            if b == a + 1 {
                for (pos, &(lo, hi)) in formal.iter().enumerate() {
                    let Some((p, _, _)) = parameter(&t, lo, hi) else {
                        continue;
                    };
                    if t[p].text != t[a].text {
                        continue;
                    }
                    if (brace + 1..i).any(|j| t[j].text == t[a].text)
                        || (lo..hi).any(|j| matches!(token(&t, j), "&" | "*" | "inout"))
                    {
                        gap(out, "return-alias-open");
                        continue;
                    }
                    let (x, y) = actual[pos];
                    add(
                        out,
                        "return-argument",
                        n,
                        &format!("{}@{pos}", edge.id),
                        region(self.text, u, x, y),
                    );
                }
            }
            let edges = (self.lookup)(&edge.callee);
            if !edges.is_sorted_by_key(|e| e.site.start) {
                gap(out, "unordered-callee-sites");
                continue;
            }
            if same || !edges.is_empty() {
                let mut stack = self.stack.clone();
                stack.push(edge.id.clone());
                let inner = Walk {
                    stack,
                    lookup: self.lookup,
                    file: &edge.callee,
                    text: body,
                    t: t[..b].to_vec(),
                    calls: if edges.is_empty() { self.calls } else { edges },
                    load: self.load,
                };
                inner.follow(out, n, &region(body, &t, a, b), depth + 1, None);
            } else if (a..b).any(|j| token(&t, j) == "(") {
                gap(out, "callee-edge-set-unavailable")
            }
        }
        match exits {
            0 => gap(out, "missing-return"),
            1 => {}
            _ => gap(out, "multiple-returns"),
        }
        if (brace + 1..stop).any(|i| {
            matches!(
                token(&t, i),
                "if" | "for" | "while" | "switch" | "match" | "try" | "catch" | "["
            )
        }) {
            gap(out, "callee-path-open");
        }
    }
    fn follow(&self, out: &mut Slice, n: usize, s: &Span, depth: usize, projection: Option<usize>) {
        let start = self.calls.partition_point(|c| c.site.start < s.start);
        let calls = &self.calls[start..self.calls.partition_point(|c| c.site.start < s.end)];
        let a = self.t.partition_point(|q| q.start < s.start);
        let b = self.t.partition_point(|q| q.start < s.end);
        for i in a..b {
            let t = &self.t[i];
            if ident(&t.text)
                && token(&self.t, i + 1) == "("
                && !calls
                    .iter()
                    .any(|c| c.site.start <= t.start && c.site.end >= t.end)
            {
                gap(out, "unbound-call");
                if !advance(out, t.start) {
                    break;
                }
                let stack = self.stack.last().map_or("", String::as_str);
                add(out, "open-call", n, stack, t.clone());
            }
        }
        for edge in calls.iter().take_while(|c| c.site.start < s.end) {
            if !advance(out, edge.site.start) {
                return;
            }
            if edge.site.end > s.end || !current(self.text, &edge.site) {
                gap(out, "call-stale");
                continue;
            }
            let mut record = edge.clone();
            record.confirmed = summary::trusted(edge);
            if !out.calls.contains(&record) {
                out.calls.push(record)
            }
            let same_site = calls
                .iter()
                .filter(|c| c.site.start == edge.site.start && c.confirmed)
                .count();
            if same_site > 1 {
                gap(out, "call-ambiguity");
                continue;
            }
            self.transfer(out, n, edge, depth, projection);
        }
    }
}

fn projections(t: &[Span], a: usize, b: usize) -> Vec<(String, usize)> {
    let mut result = Vec::new();
    let mut i = a;
    while i < b {
        if !ident(token(t, i)) || i > 0 && matches!(token(t, i - 1), "." | "->" | "::") {
            i += 1;
            continue;
        }
        let mut name = token(t, i).to_owned();
        let pos = i;
        i += 1;
        if token(t, i) != "(" {
            result.push((name.clone(), pos))
        }
        while i + 1 < b && matches!(token(t, i), "." | "->" | "::") && ident(token(t, i + 1)) {
            name.push_str(token(t, i));
            name.push_str(token(t, i + 1));
            i += 2;
            if token(t, i) != "(" {
                result.push((name.clone(), pos))
            }
        }
    }
    result
}

impl Walk<'_, '_> {
    fn local(
        &self,
        out: &mut Slice,
        n: usize,
        operand: &Role,
        body: usize,
        formal: &[(usize, usize)],
    ) {
        let t = &self.t;
        let a = t.partition_point(|v| v.start < operand.span.start);
        let b = t.partition_point(|v| v.start < operand.span.end);
        if a >= b {
            gap(out, "operand-open");
            return;
        }
        add(out, "operand", n, &operand.owner, operand.span.clone());
        self.follow(out, n, &operand.span, 0, None);
        let mut q = VecDeque::from(projections(t, a, b));
        let mut seen = BTreeSet::new();
        while let Some((name, before)) = q.pop_front() {
            if !seen.insert((name.clone(), before)) {
                continue;
            }
            if !advance(out, t[before].start) {
                return;
            }
            let mut found = false;
            if name.contains('.') || name.contains("->") {
                let count = name.matches('.').count()
                    + name.matches("->").count()
                    + name.matches("::").count();
                let finish = (before + 2 * count + 1).min(t.len());
                add(out, "field", n, &name, region(self.text, t, before, finish));
                gap(out, "field-owner-unproven");
            }
            if a < b && before + 1 < t.len() && matches!(token(t, before + 1), "." | "->") {
                summary::projections_before(self, out, n, body, before, &name);
            }
            let mut paths = 0;
            for eq in (body..before).rev() {
                if token(t, eq) == "{"
                    && eq >= body + 2
                    && token(t, eq - 1) == name
                    && (ident(token(t, eq - 2)) || matches!(token(t, eq - 2), "auto" | ">"))
                    && !matches!(
                        token(t, eq - 2),
                        "else" | "if" | "class" | "struct" | "switch"
                    )
                    && let Some(stop) = close(t, eq)
                    && stop < before
                    && token(t, stop + 1) == ";"
                {
                    if !advance(out, t[eq].start) {
                        return;
                    }
                    let rhs = region(self.text, t, eq, stop + 1);
                    add(out, "definition", n, &name, rhs.clone());
                    add(out, "type", n, &name, t[eq - 2].clone());
                    self.follow(out, n, &rhs, 0, None);
                    q.extend(projections(t, eq + 1, stop));
                    found = true;
                    if (stop + 1..before).any(|k| matches!(token(t, k), "}" | "#")) {
                        gap(out, "initializer-scope-open");
                        continue;
                    }
                    break;
                }
                if !matches!(token(t, eq), "=" | "+=" | "-=") || eq == 0 {
                    continue;
                }
                let mut projection = None;
                let mut lhs = eq - 1;
                if matches!(token(t, lhs), "]" | ")") {
                    let Some(open) = (body..lhs)
                        .rev()
                        .find(|&i| matches!(token(t, i), "[" | "(") && close(t, i) == Some(lhs))
                    else {
                        continue;
                    };
                    if open == 0 || !matches!(token(t, open - 1), "auto" | "var" | "let") {
                        continue;
                    }
                    projection = args(t, open + 1, lhs)
                        .iter()
                        .position(|&(lo, hi)| hi == lo + 1 && token(t, lo) == name);
                    if projection.is_none() {
                        continue;
                    }
                    lhs = open;
                } else {
                    while lhs >= body + 2 && matches!(token(t, lhs - 1), "." | "->" | "::") {
                        lhs -= 2
                    }
                    if (lhs..eq).map(|i| token(t, i)).collect::<String>() != name {
                        continue;
                    }
                }
                if paths >= MAX_PATHS {
                    gap(out, format!("write-budget:{}", t[eq].start));
                    break;
                }
                if !advance(out, t[eq].start) {
                    return;
                }
                // A write cannot be its own reaching definition. In
                // x = refine(x) the inner x still denotes the preceding value.
                let end = boundary(t, eq + 1, t.len());
                if end <= eq + 1 || end > before {
                    continue;
                }
                paths += 1;
                let rhs = region(self.text, t, eq + 1, end);
                let owner = if let Some(p) = projection {
                    format!("{name}[{p}]")
                } else {
                    name.clone()
                };
                add(out, "definition", n, &owner, rhs.clone());
                if lhs > 0 && (name.contains('.') || name.contains("->")) {
                    summary::role(
                        out,
                        "field-assignment",
                        n,
                        &name,
                        region(self.text, t, lhs, eq),
                        "owner-open",
                    );
                }
                if eq + 6 < end
                    && token(t, eq + 1) == "std"
                    && token(t, eq + 2) == "::"
                    && token(t, eq + 3) == "move"
                    && token(t, eq + 4) == "("
                    && close(t, eq + 4) == Some(end - 1)
                {
                    summary::role(
                        out,
                        "move",
                        n,
                        &name,
                        region(self.text, t, eq + 5, end - 1),
                        "candidate",
                    );
                    gap(out, "move-identity-unconfirmed");
                }
                self.follow(out, n, &rhs, 0, projection);
                for source in projections(t, eq + 1, end) {
                    q.push_back(source)
                }
                found = true;
                if lhs > body
                    && ident(token(t, lhs - 1))
                    && !matches!(token(t, lhs - 1), "if" | "else" | "for" | "while")
                {
                    add(out, "type", n, &name, t[lhs - 1].clone());
                }
                if (lhs..before).any(|i| matches!(token(t, i), "}" | "{" | "?" | "#" | "else"))
                    || (body..lhs)
                        .rev()
                        .take_while(|&i| !matches!(token(t, i), ";" | "{" | "}"))
                        .any(|i| matches!(token(t, i), "if" | "for" | "while" | "case"))
                    || token(t, eq) != "="
                {
                    gap(out, "conditional-or-compound-write");
                } else {
                    break;
                }
            }
            for &(lo, hi) in formal {
                if let Some((arg, x, y)) = parameter(t, lo, hi)
                    && token(t, arg) == name
                {
                    if found {
                        gap(out, "parameter-reassigned")
                    }
                    add(out, "parameter", n, &name, t[arg].clone());
                    add(out, "type", n, &name, region(self.text, t, x, y));
                    found = true;
                }
            }
            if !found {
                gap(out, format!("origin-open:{name}"))
            }
        }
    }
}

// Preserve the guard and transfer as separate witnesses. A prior
// branch can only constrain continuation when its enclosing lexical block
// still contains the use. More complex exits stay open for CFG replay.
fn early_exits(out: &mut Slice, text: &str, t: &[Span], body: usize, until: usize) {
    let mut blocks = vec![];
    let mut pending = vec![];
    let mut jump = false;
    for i in body..until {
        match token(t, i) {
            "{" => blocks.push(i),
            "}" => {
                blocks.pop();
            }
            "goto" | "switch" | "catch" | "#" => jump = true,
            "if" if token(t, i + 1) == "(" => {
                if i == 0 || !matches!(token(t, i - 1), "{" | "}" | ";" | "else") {
                    continue;
                }
                let Some(close_paren) = close(t, i + 1) else {
                    continue;
                };
                let mut first = close_paren + 1;
                if first >= until || first <= i + 3 {
                    continue;
                }
                let limit = if token(t, first) == "{" {
                    let Some(stop) = close(t, first) else {
                        continue;
                    };
                    first += 1;
                    stop
                } else {
                    until
                };
                if limit > until || first >= limit {
                    continue;
                }
                let mut j = first;
                while j < limit && j - first < 96 {
                    if matches!(token(t, j), "return" | "throw") {
                        let last = boundary(t, j + 1, limit);
                        let owner = blocks.last().copied();
                        pending.push((owner, i, close_paren, j, last));
                        break;
                    }
                    if matches!(
                        token(t, j),
                        "if" | "for"
                            | "else"
                            | "while"
                            | "{"
                            | "}"
                            | "switch"
                            | "goto"
                            | "break"
                            | "continue"
                            | "#"
                            | "try"
                            | "["
                    ) || first == i + 3
                        || token(t, first - 1) != "{"
                    {
                        break;
                    }
                    j += 1;
                }
            }
            _ => {}
        }
    }
    for (block, i, close_paren, ret, last) in pending.into_iter().rev() {
        if block.is_none_or(|b| !blocks.contains(&b)) {
            continue;
        }
        if out.controls.len() >= MAX_PATHS {
            gap(out, format!("exit-budget:{}", t[i].start));
            break;
        }
        if !advance(out, t[i].start) {
            break;
        }
        let guard = region(text, t, i + 2, close_paren);
        let exit = region(text, t, ret, last);
        // An else-if may be bypassed via the preceding true branch.
        let nested = token(t, i - 1) == "else" || jump;
        if nested {
            gap(out, "conditional-early-exit")
        }
        let role = if nested {
            "prior-exit-candidate"
        } else {
            "continue-if-false"
        };
        add(out, role, guard.start, "", exit);
        out.controls.push(guard);
    }
}

/// The caller supplies only outgoing edges for this versioned unit. No
/// substring or symbol lookup is performed to recover missing callees.
pub fn trace(
    file: &File,
    text: &str,
    point: &Point,
    calls: &[Call],
    load: &dyn Fn(&File) -> Option<String>,
) -> Slice {
    trace_with_edges(file, text, point, calls, load, &|_| &[])
}

pub fn trace_with_edges<'e>(
    file: &File,
    text: &str,
    point: &Point,
    calls: &[Call],
    load: &dyn Fn(&File) -> Option<String>,
    lookup: &dyn Fn(&File) -> &'e [Call],
) -> Slice {
    let mut out = Slice {
        controls: point.controls.clone(),
        ..Slice::default()
    };
    if !current(text, &point.decl)
        || !current(text, &point.guard)
        || point.decl.start > point.guard.start
    {
        gap(&mut out, "declaration-or-guard-stale");
        return out;
    }
    let begin = point.decl.start;
    let mut end = point.guard.end.max(point.decl.end);
    if current(text, &point.effect) && point.effect.end.saturating_sub(begin) <= MAX_BODY {
        end = end.max(point.effect.end);
    }
    if end - begin > MAX_BODY {
        gap(&mut out, format!("body-budget:{begin}"));
        return out;
    }
    let t = tokens(text, begin, end, point.decl.line);
    let body = t.partition_point(|v| v.start < point.decl.end);
    let formal = (0..body)
        .find(|&i| token(&t, i) == "(")
        .and_then(|a| close(&t, a).map(|b| args(&t, a + 1, b)))
        .unwrap_or_default();
    early_exits(
        &mut out,
        text,
        &t,
        body,
        t.partition_point(|v| v.start < point.guard.start),
    );
    let mut sorted;
    let calls = if calls.is_sorted_by_key(|c| c.site.start) {
        calls
    } else {
        sorted = calls.to_vec();
        sorted.sort_by_key(|c| c.site.start);
        &sorted
    };
    let walk = Walk {
        stack: Vec::new(),
        lookup,
        file,
        text,
        t,
        calls,
        load,
    };
    for (n, operand) in point.operands.iter().enumerate() {
        if !current(text, &operand.span) || operand.span.start < begin || operand.span.end > end {
            gap(&mut out, "stale-operand");
            continue;
        }
        if operand.kind == "receiver" {
            summary::receiver(&walk, &mut out, operand, n, body);
        }
        walk.local(&mut out, n, operand, body, &formal);
    }
    summary::construction(&walk, &mut out, point, body);

    // A boolean helper's call encloses its operands. It is not a child of
    // any individual argument and must remain scoped to the whole guard.
    if current(text, &point.effect)
        && point.effect.start >= begin
        && point.effect.end <= end
        && point.effect.start >= point.guard.end
        && calls
            .iter()
            .any(|e| e.site.start >= point.effect.start && e.site.end <= point.effect.end)
    {
        walk.follow(&mut out, point.operands.len() + 1, &point.effect, 0, None);
    }
    // A missing binding must remain visible even with no navigation rows.
    if !point.operands.iter().any(|o| o.span == point.guard) {
        let first = walk.t.partition_point(|v| v.start < point.guard.start);
        let last = walk.t.partition_point(|v| v.start < point.guard.end);
        for i in first..last {
            let v = &walk.t[i];
            if ident(&v.text)
                && token(&walk.t, i + 1) == "("
                && !point
                    .operands
                    .iter()
                    .any(|o| v.start >= o.span.start && v.end <= o.span.end)
                && !calls
                    .iter()
                    .any(|e| e.site.start <= v.start && e.site.end >= v.end)
            {
                if !advance(&mut out, v.start) {
                    break;
                }
                add(&mut out, "open-call", point.operands.len(), "", v.clone());
                gap(&mut out, "unbound-call");
            }
        }
        let unmatched = calls
            .iter()
            .filter(|c| {
                c.site.start >= point.guard.start
                    && c.site.end <= point.guard.end
                    && !point
                        .operands
                        .iter()
                        .any(|o| c.site.start >= o.span.start && c.site.end <= o.span.end)
            })
            .cloned()
            .collect::<Vec<_>>();
        if !unmatched.is_empty() {
            Walk {
                calls: &unmatched,
                t: walk.t.clone(),
                stack: walk.stack.clone(),
                ..walk
            }
            .follow(&mut out, point.operands.len(), &point.guard, 0, None)
        }
    }
    static_archive::incoming(file, text, point, &mut out, lookup(file), load);
    summary::typed_context(&walk, point, &mut out);
    static_archive::bind_local(file, text, point, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(s: &str, x: &str) -> Span {
        let i = s.find(x).unwrap();
        span(s, i, i + x.len())
    }
    fn demo(text: &str, approved: bool) -> (Point, Call) {
        let p = Point {
            decl: find(text, "bool use(int n)"),
            guard: find(text, "a != n"),
            operands: vec![
                Role {
                    span: span(
                        text,
                        text.find("a !").unwrap(),
                        text.find("a !").unwrap() + 1,
                    ),
                    ..Role::default()
                },
                Role {
                    span: span(
                        text,
                        text.find("!= n").unwrap() + 3,
                        text.find("!= n").unwrap() + 4,
                    ),
                    ..Role::default()
                },
            ],
            ..Point::default()
        };
        let c = Call {
            id: "s02:slot".into(),
            site: find(text, "pair(n)"),
            definition: find(text, "pair(int x)"),
            confirmed: approved,
            ..Call::default()
        };
        (p, c)
    }
    #[test]
    fn verified_occurrence_only() {
        let text = "auto pair(int x) { return {x, x + 1}; } bool use(int n) { auto [b,a] = pair(n); if (a != n) return false; }";
        for approved in [false, true] {
            let (p, c) = demo(text, approved);
            let r = trace(&File::default(), text, &p, &[c], &|_| None);
            assert_eq!(r.calls.len(), 1);
            assert!(
                r.sources
                    .iter()
                    .any(|s| s.kind == "type:1" && s.span.text == "int")
            );
            assert_eq!(
                r.sources
                    .iter()
                    .any(|s| s.kind == "return:0" && s.span.text == "x + 1"),
                approved
            );
            assert_eq!(
                r.sources
                    .iter()
                    .any(|s| s.kind == "argument:0" && s.span.text == "n"),
                approved
            );
            assert_eq!(
                r.sources
                    .iter()
                    .any(|s| s.kind == "formal:0" && s.span.text == "int x"),
                approved
            );
            assert_eq!(r.unknown.iter().any(|x| x == "unconfirmed-call"), !approved);
            assert!(r.sources.iter().all(|r| current(text, &r.span)));
        }
    }
    #[test]
    fn callsite_and_owner_do_not_merge() {
        let text = "int test(T x, T y) { x.f=2; y.f=7; /* x.f=3; */ if(x.f == 7) return 1; }";
        let guard = find(text, "x.f == 7");
        let p = Point {
            decl: find(text, "int test(T x, T y)"),
            operands: vec![Role {
                span: span(text, guard.start, guard.start + 3),
                ..Role::default()
            }],
            guard,
            ..Point::default()
        };
        let r = trace(&File::default(), text, &p, &[], &|_| None);
        assert_eq!(
            r.sources
                .iter()
                .filter(|s| s.kind == "definition:0")
                .map(|s| s.span.text.as_str())
                .collect::<Vec<_>>(),
            vec!["2"]
        );
        assert!(r.unknown.iter().any(|x| x == "field-owner-unproven"));
    }
    #[test]
    fn self_update_uses_previous_definition() {
        let text = "int test(int x) { auto n=x; n=refine(n); if(n < x) return 1; }";
        let guard = find(text, "n < x");
        let p = Point {
            decl: find(text, "int test(int x)"),
            operands: vec![Role {
                span: span(text, guard.start, guard.start + 1),
                ..Role::default()
            }],
            guard,
            ..Point::default()
        };
        let r = trace(&File::default(), text, &p, &[], &|_| None);
        assert_eq!(
            r.sources
                .iter()
                .filter(|s| s.kind == "definition:0")
                .map(|s| s.span.text.as_str())
                .collect::<Vec<_>>(),
            vec!["refine(n)", "x"]
        );
        assert!(r.unknown.iter().any(|x| x == "unbound-call"));
    }
    #[test]
    fn prior_exit_is_scoped_and_polarized() {
        let text = "int test(int x) { if(x>0){ if(x==2) return 3; } if(x<0){return 1;} if(x==4) return 2; }";
        let p = Point {
            decl: find(text, "int test(int x)"),
            guard: find(text, "x==4"),
            ..Point::default()
        };
        let s = trace(&File::default(), text, &p, &[], &|_| None);
        assert_eq!(s.controls, vec![find(text, "x<0")]);
        assert!(
            s.sources
                .iter()
                .any(|r| r.kind.starts_with("continue-if-false:") && r.span.text == "return 1")
        );
    }
    #[test]
    fn preserve_branch_definitions() {
        let text = "int test(int x) { int n=2; if(x) { n=5; } if(n < x) return 1; }";
        let guard = find(text, "n < x");
        let p = Point {
            decl: find(text, "int test(int x)"),
            operands: vec![Role {
                span: span(text, guard.start, guard.start + 1),
                ..Role::default()
            }],
            guard,
            ..Point::default()
        };
        let r = trace(&File::default(), text, &p, &[], &|_| None);
        assert_eq!(
            r.sources
                .iter()
                .filter(|s| s.kind == "definition:0")
                .map(|s| s.span.text.as_str())
                .collect::<Vec<_>>(),
            vec!["5", "2"]
        );
        assert!(
            r.unknown
                .iter()
                .any(|x| x == "conditional-or-compound-write")
        );
    }
}

#[cfg(test)]
mod contextual {
    use super::*;
    fn at(t: &str, x: &str) -> Span {
        let i = t.find(x).unwrap();
        span(t, i, i + x.len())
    }
    fn code(t: &str, guard: &str) -> Point {
        let g = at(t, guard);
        Point {
            decl: at(t, "int test(int n)"),
            guard: g.clone(),
            operands: vec![Role {
                span: g,
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    fn edge(
        id: &str,
        caller: &str,
        site: &str,
        target: &str,
        definition: &str,
        path: &str,
    ) -> Call {
        Call {
            id: format!("s02:{id}"),
            site: at(caller, site),
            definition: at(target, definition),
            callee: File {
                path: path.into(),
                ..Default::default()
            },
            confirmed: true,
        }
    }
    #[test]
    fn wrapper_keeps_versioned_call_stack_and_reverse_witness() {
        let src = "int test(int n){ return wrap(n); }";
        let wrap = "int wrap(int x){ return select(x); }";
        let leaf = "int select(int y){ return y; }";
        let c = edge("one", src, "wrap(n)", wrap, "wrap(int x)", "wrapper.cpp");
        let d = edge("two", wrap, "select(x)", leaf, "select(int y)", "leaf.cpp");
        let file = File {
            path: "main.cpp".into(),
            ..Default::default()
        };
        let p = code(src, "wrap(n)");
        let load = |f: &File| match f.path.as_str() {
            "wrapper.cpp" => Some(wrap.into()),
            "leaf.cpp" => Some(leaf.into()),
            _ => None,
        };
        let child = vec![d];
        let r = trace_with_edges(&file, src, &p, &[c], &load, &|f| {
            if f.path == "wrapper.cpp" { &child } else { &[] }
        });
        let view = frontier(&p, &r);
        assert_eq!(r.calls.len(), 2);
        assert_eq!(
            view["forward"].as_array().unwrap().len(),
            view["reverse"].as_array().unwrap().len()
        );
        assert!(
            view["forward"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["kind"] == "wrapper-result"),
            "{view}"
        );
        assert!(
            r.sources
                .iter()
                .any(|v| v.kind == "invoke:0" && v.owner == "s02:two" && v.unit == "[\"s02:one\"]")
        );
        assert!(r.sources.iter().any(|v| v.kind == "return-argument:0"
            && v.owner == "s02:two@0"
            && v.span.text == "x"));
    }
    #[test]
    fn navigation_even_with_bad_trust_flag_has_no_slots() {
        let src = "int test(int n){return f(n);} int f(int x){return x;}";
        let mut c = edge("bad", src, "f(n)", src, "f(int x)", "");
        c.id = "navigation:untrusted".into();
        let p = code(src, "f(n)");
        let r = trace(&File::default(), src, &p, &[c], &|_| None);
        assert!(!r.calls[0].confirmed);
        let view = frontier(&p, &r);
        assert!(view["forward"].as_array().unwrap().is_empty());
        assert_eq!(view["first_missing"]["missing"], "target-binding");
    }
    #[test]
    fn brace_initializer_and_container_mutation_do_not_bind_siblings() {
        let src = "int test(int n){ Count x{n}; bucket.rows.push(x); other.rows.push(n); return bucket.rows.size(); }";
        let p = code(src, "bucket.rows.size()");
        let r = trace(&File::default(), src, &p, &[], &|_| None);
        assert_eq!(
            r.sources
                .iter()
                .filter(|r| r.kind.starts_with("mutation-site:"))
                .map(|v| v.span.text.as_str())
                .collect::<Vec<_>>(),
            vec!["bucket.rows.push(x)"]
        );
        let p = code(src, "bucket.rows.push(x)");
        let r = trace(&File::default(), src, &p, &[], &|_| None);
        assert!(
            r.sources
                .iter()
                .any(|s| s.kind == "definition:0" && s.span.text == "{n}")
        );
    }
    #[test]
    fn sibling_return_sites_never_exchange_values() {
        let src = "int test(int n){ return f(n)+f(2); } int f(int x){return x;}";
        let a = edge("first", src, "f(n)", src, "f(int x)", "");
        let b = edge("second", src, "f(2)", src, "f(int x)", "");
        let p = code(src, "f(n)+f(2)");
        let r = trace(&File::default(), src, &p, &[a, b], &|_| None);
        let f = frontier(&p, &r);
        let links = f["forward"].as_array().unwrap();
        assert_eq!(links.iter().filter(|v| v["kind"] == "return").count(), 2);
        for v in links.iter().filter(|v| v["kind"] == "return") {
            let left = &r.sources[v["entry"].as_u64().unwrap() as usize];
            let right = &r.sources[v["exit"].as_u64().unwrap() as usize];
            assert_eq!(left.owner, right.owner);
        }
    }
}
