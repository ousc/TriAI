//! Intraprocedural role summaries are instantiated per existing call occurrence.
//! A summary describes source flow, never an assertion about binary behaviour.
use super::*;
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

pub const VERSION: &str = "contextual-slot-summary/v1";

// The cached part is only parameterized syntax: no call stack, argument,
// receiver, path selection or result of a previous invocation can leak out.
struct Cached {
    file: File,
    def: Span,
    source: String,
    parsed: Rc<Vec<Span>>,
}
thread_local! {static CACHE:RefCell<VecDeque<Cached>>= const {RefCell::new(VecDeque::new())};}
pub(super) fn declaration(edge: &Call, body: &str, end: usize) -> Rc<Vec<Span>> {
    let range = &body[edge.definition.start..end];
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(hit) = cache
            .iter()
            .find(|e| e.file == edge.callee && e.def == edge.definition && e.source == range)
        {
            return Rc::clone(&hit.parsed);
        }
        let mut t = tokens(body, edge.definition.start, end, edge.definition.line);
        if let Some(brace) = t.iter().position(|s| s.text == "{")
            && let Some(stop) = close(&t, brace)
        {
            t.truncate(stop + 1);
        }
        let result = Rc::new(t);
        if cache.len() >= 8 {
            cache.pop_front();
        }
        cache.push_back(Cached {
            file: edge.callee.clone(),
            def: edge.definition.clone(),
            source: range.into(),
            parsed: Rc::clone(&result),
        });
        result
    })
}

pub(super) fn role(out: &mut Slice, kind: &str, n: usize, owner: &str, span: Span, unit: &str) {
    if out.sources.len() >= MAX_STATES {
        gap(out, format!("source-budget:{}", span.start));
        return;
    }
    let r = Role {
        kind: format!("{kind}:{n}"),
        owner: owner.into(),
        unit: unit.into(),
        span,
    };
    if !out.sources.contains(&r) {
        out.sources.push(r)
    }
}
pub(super) fn trusted(c: &Call) -> bool {
    c.confirmed && !c.id.is_empty() && !c.id.starts_with("navigation:")
}

pub(super) fn call_context(
    walk: &Walk<'_, '_>,
    out: &mut Slice,
    n: usize,
    edge: &Call,
    open: usize,
    end: usize,
    projection: Option<usize>,
) {
    let t = &walk.t;
    let site = t.partition_point(|s| s.start < edge.site.start);
    if site >= open {
        return;
    }
    let stack = serde_json::to_string(&walk.stack).unwrap();
    role(
        out,
        "invoke",
        n,
        &edge.id,
        region(walk.text, t, site, end + 1),
        &stack,
    );
    if site >= 2 && matches!(token(t, site - 1), "." | "->") && ident(token(t, site - 2)) {
        let mut base = site - 2;
        while base >= 2 && matches!(token(t, base - 1), "." | "->") && ident(token(t, base - 2)) {
            base -= 2
        }
        role(
            out,
            "receiver",
            n,
            &edge.id,
            region(walk.text, t, base, site - 1),
            "owner-unproven",
        );
    }
    let sink = if let Some(k) = projection {
        format!("tuple:{k}")
    } else if site > 0 && token(t, site - 1) == "return" {
        "return".into()
    } else {
        "value".into()
    };
    role(
        out,
        "result",
        n,
        &edge.id,
        region(walk.text, t, site, end + 1),
        &sink,
    );
    if site >= 2
        && token(t, site - 1) == "="
        && ident(token(t, site - 2))
        && matches!(token(t, end + 1), ";" | "")
    {
        role(
            out,
            "receive",
            n,
            &edge.id,
            t[site - 2].clone(),
            "assignment",
        );
    }
}

// Look at uses of each distinct parameter. Record possible outputs, without
// deriving caller-side alias equality from an address or a field spelling.
pub(super) fn writes(
    out: &mut Slice,
    n: usize,
    body: &str,
    t: &[Span],
    range: std::ops::Range<usize>,
    param: usize,
    owner: &str,
) {
    for j in range {
        if t[j].text != t[param].text || matches!(token(t, j - 1), "." | "->" | "::") {
            continue;
        }
        let mut end = j + 1;
        while matches!(token(t, end), "." | "->") && ident(token(t, end + 1)) {
            end += 2
        }
        if matches!(token(t, end), "=" | "+=" | "-=" | "++" | "--") {
            if !advance(out, t[j].start) {
                break;
            }
            role(
                out,
                "output-write",
                n,
                owner,
                region(body, t, j, end + 1),
                "alias-open",
            );
            gap(out, "output-alias-open")
        }
    }
}

// Evidence for dereference, construction or container operations is local to
// a specific access path. A mutation here does not prove object continuity.
pub(super) fn projections_before(
    w: &Walk<'_, '_>,
    out: &mut Slice,
    n: usize,
    body: usize,
    before: usize,
    name: &str,
) {
    let t = &w.t;
    let root = name.split(['.', '-', ':']).next().unwrap_or("");
    if root.is_empty() {
        return;
    }
    let mut found = 0;
    for i in (body..before).rev().take(512) {
        if t[i].text != root || i > 0 && matches!(token(t, i - 1), "." | "->" | "::") {
            continue;
        }
        let mut j = i + 1;
        while matches!(token(t, j), "." | "->") && ident(token(t, j + 1)) {
            j += 2
        }
        if j <= i + 2 || j >= before || token(t, j) != "(" {
            continue;
        }
        if !matches!(
            token(t, j - 1),
            "push_back"
                | "push"
                | "append"
                | "emplace_back"
                | "insert"
                | "erase"
                | "clear"
                | "resize"
                | "pop_back"
                | "remove"
                | "extend"
                | "add"
        ) {
            continue;
        }
        if (i..j - 2).map(|k| token(t, k)).collect::<String>() != name {
            continue;
        }
        let Some(stop) = close(t, j) else { continue };
        if stop >= before {
            continue;
        }
        if found == MAX_PATHS {
            gap(out, format!("mutation-budget:{}", t[i].start));
            break;
        }
        if !advance(out, t[i].start) {
            break;
        }
        found += 1;
        role(
            out,
            "mutation-site",
            n,
            name,
            region(w.text, t, i, stop + 1),
            "receiver-candidate",
        );
        gap(out, "collection-effect-unproven");
        if before.saturating_sub(body) > 512 {
            gap(out, format!("mutation-budget:{}", t[before - 512].start));
        }
    }
}

// Summaries index the enclosing serialized point, sources and calls by local
// ordinal. Both directions use the same witness and the same full call stack.
pub fn frontier(p: &Point, s: &Slice) -> Value {
    let mut links = vec![];
    let mut breaks = vec![];
    let mut frame_index = MapFrames::new();
    for (index, role) in s.sources.iter().enumerate() {
        if role.kind.starts_with("invoke:") {
            frame_index
                .entry(role.owner.as_str())
                .or_default()
                .push(index);
        }
    }
    let mut work = vec![];
    for (ci, c) in s.calls.iter().enumerate() {
        let frames = frame_index.get(c.id.as_str());
        let open = if !trusted(c) {
            Some("target-binding")
        } else if frames.is_none() {
            Some("missing-frame")
        } else if frames.unwrap().len() != 1 {
            Some("context-ambiguous")
        } else {
            None
        };
        if let Some(missing) = open {
            breaks.push(json!({"from":["site",ci],"to":["declaration",ci],"missing":missing,"range":[c.site.start,c.site.end]}));
            continue;
        }
        let frame = frames.unwrap()[0];
        let mut slots = 0;
        let prefix = format!("{}@", c.id);
        for (i, r) in s.sources.iter().enumerate() {
            if let Some(slot) = r.owner.strip_prefix(&prefix)
                && r.kind.starts_with("argument:")
            {
                let Some((j, _)) = s.sources.iter().enumerate().find(|(_, v)| {
                    v.kind.starts_with("formal:")
                        && v.owner == r.owner
                        && v.kind.split_once(':').map(|v| v.1)
                            == r.kind.split_once(':').map(|v| v.1)
                }) else {
                    continue;
                };
                slots += 1;
                links.push(json!({"kind":"parameter","entry":i,"exit":j,"slot":slot,"frame":frame,"call":ci}));
                for (ret, v) in
                    s.sources.iter().enumerate().filter(|(_, v)| {
                        v.owner == r.owner && v.kind.starts_with("return-argument:")
                    })
                {
                    if v.span == r.span {
                        links.push(json!({"kind":"identity-return","entry":j,"exit":ret,"slot":slot,"frame":frame,"call":ci}));
                    }
                }
            }
            if r.owner == c.id && r.kind.starts_with("return:") {
                if let Some((j, _)) = s
                    .sources
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.owner == c.id && v.kind.starts_with("result:"))
                {
                    links.push(json!({"kind":"return","entry":i,"exit":j,"frame":frame,"call":ci}));
                }
            }
        }
        work.push(json!({"frame":frame,"call":ci,"slots":slots,"target":c.definition.start}));
    }
    for (i, r) in s.sources.iter().enumerate() {
        if r.kind.starts_with("open-call:")
            || r.kind.starts_with("mutation-site:")
            || r.kind.starts_with("field:")
        {
            breaks.push(json!({"from":["source",i],"to":"operand","missing":if r.kind.starts_with("field:"){"owner-identity"}else if r.kind.starts_with("open-call:"){"target-binding"}else{"collection-semantics"},"range":[r.span.start,r.span.end]}))
        }
    }
    wrappers(s, &mut links);
    local_links(p, s, &mut links, &mut breaks);
    if breaks.is_empty()
        && let Some(gap) = s.unknown.first()
    {
        breaks.push(json!({"from":"declaration","to":"predicate","missing":gap,"range":[p.decl.start,p.effect.end.max(p.guard.end)]}));
    }
    let reverse: Vec<_> = links
        .iter()
        .enumerate()
        .map(|(i, l)| json!([l["exit"], l["entry"], i]))
        .collect();
    let cursor = s
        .unknown
        .iter()
        .filter(|s| s.contains("budget:"))
        .collect::<Vec<_>>();
    json!({"version":VERSION,"source":"enclosing point.file and slice.sources","root":[p.decl.start,p.guard.start,p.effect.start],"conditions":s.controls.len(),"truth":p.truth,"frames":work,"forward":links,"reverse":reverse,"breaks":breaks,"excluded":s.unknown,"resume":cursor,"scope":"local witnesses only","first_missing":breaks.first(),"control_indices":(0..s.controls.len()).collect::<Vec<_>>()})
}
type MapFrames<'a> = BTreeMap<&'a str, Vec<usize>>;

// Construct a local path only from byte-checked definitions in one scope.
// Branch alternatives and mutable aliases remain gaps. Never compare field
// spellings between translation units as a substitute for an object key.
pub(super) fn local_links(p: &Point, s: &Slice, links: &mut Vec<Value>, open: &mut Vec<Value>) {
    for (i, r) in s.sources.iter().enumerate() {
        let Some((kind, slot)) = r.kind.split_once(':') else {
            continue;
        };
        let Ok(n) = slot.parse::<usize>() else {
            continue;
        };
        let Some(op) = p.operands.get(n) else {
            continue;
        };
        if !matches!(
            kind,
            "definition" | "parameter" | "field-assignment" | "mutation-site" | "move"
        ) {
            continue;
        }
        if r.owner.is_empty() || r.span.end > op.span.start {
            continue;
        }
        let mut candidates = s.sources.iter().enumerate().filter(|(j, v)| {
            *j != i
                && v.span.start >= r.span.end
                && v.kind
                    .split_once(':')
                    .is_some_and(|(k, u)| u == slot && matches!(k, "operand" | "definition"))
                && (v.span.text == r.owner
                    || v.span.text.starts_with(&format!("{}.", r.owner))
                    || v.span.text.starts_with(&format!("{}->", r.owner)))
        });
        if let Some((j, to)) = candidates.next() {
            let plain = to.span.text == r.owner
                && candidates.next().is_none()
                && matches!(kind, "parameter" | "definition")
                && !s.unknown.iter().any(|x| {
                    matches!(
                        x.as_str(),
                        "parameter-reassigned"
                            | "conditional-or-compound-write"
                            | "initializer-scope-open"
                    )
                });
            if plain {
                links.push(json!({"kind":"lexical-use","entry":i,"exit":j,"operand":n,"binding":"local-only"}));
            } else {
                open.push(json!({"from":["source",i],"to":["source",j],"missing":"object-identity-or-reaching-definition","range":[r.span.start,to.span.end]}));
            }
        }
    }
}

// Join nested returns only when the parent's entire returned expression
// is the child invocation. Equal offsets from two different units cannot join.
fn wrappers(s: &Slice, links: &mut Vec<Value>) {
    for (i, r) in s
        .sources
        .iter()
        .enumerate()
        .filter(|(_, v)| v.kind.starts_with("invoke:"))
    {
        let Ok(stack) = serde_json::from_str::<Vec<String>>(&r.unit) else {
            continue;
        };
        let Some(parent) = stack.last() else { continue };
        if parent == &r.owner {
            continue;
        }
        let Some((outer, ret)) =
            s.sources.iter().enumerate().find(|(_, v)| {
                v.kind.starts_with("return:") && &v.owner == parent && v.span == r.span
            })
        else {
            continue;
        };
        if !links
            .iter()
            .any(|v| v["entry"] == outer && v["kind"] == "return")
        {
            continue;
        }
        let Some(inner) = links
            .iter()
            .find(|v| v["frame"] == i && v["kind"] == "return")
            .map(|v| v["exit"].clone())
        else {
            continue;
        };
        links.push(
            json!({"kind":"wrapper-result","entry":inner,"exit":outer,"frame":i,"owner":ret.owner}),
        );
    }
}

// Structural observations only: a constructor argument is not proof of
// identity with an interned value. A key comparison plus a conditional
// insert/new must still be discharged by a separate alias/key verifier.
pub(super) fn construction(w: &Walk<'_, '_>, out: &mut Slice, p: &Point, body: usize) {
    let t = &w.t;
    if body < 2 || body >= t.len() {
        return;
    }
    // Constructor initializer list, including repeated formal/member spellings.
    if let Some(end) = (0..body)
        .find(|&k| token(t, k) == "(")
        .and_then(|k| close(t, k))
        && token(t, end + 1) == ":"
    {
        let mut i = end + 2;
        while i + 1 < t.len() && ident(token(t, i)) && matches!(token(t, i + 1), "(" | "{") {
            let Some(j) = close(t, i + 1) else { break };
            if !advance(out, t[i].start) {
                break;
            }
            role(
                out,
                "member-initializer",
                p.operands.len(),
                token(t, i),
                region(w.text, t, i, j + 1),
                "this-candidate",
            );
            gap(out, "construction-owner-open");
            if token(t, j + 1) != "," {
                break;
            }
            i = j + 2
        }
    }
    if !p.effect.text.starts_with("return") && !p.guard.text.contains("new ") {
        return;
    }
    let start = body.max(t.len().saturating_sub(512));
    let mut created = false;
    let mut seeds = Vec::new();
    for i in start..t.len() {
        if token(t, i) == "new" && i > 0 && token(t, i - 1) == "=" && ident(token(t, i + 1)) {
            created = true;
            seeds.push(("allocation", i - 2, i));
        }
        if i >= 2
            && token(t, i) == "."
            && token(t, i - 1) != ""
            && matches!(
                token(t, i + 1),
                "find" | "insert" | "emplace" | "get" | "put"
            )
            && token(t, i + 2) == "("
        {
            seeds.push(("key-operation", i - 1, i + 1));
        }
        if i >= 2
            && token(t, i - 1) == "::"
            && token(t, i - 2) == "std"
            && token(t, i) == "forward"
            && token(t, i + 1) == "<"
        {
            seeds.push(("pack-forward", i - 2, i));
        }
    }
    if !created {
        return;
    }
    let mut keyed = false;
    for (kind, lo, i) in seeds {
        let Some(open) = (i..(i + 12).min(t.len())).find(|&k| matches!(token(t, k), "(" | "{"))
        else {
            continue;
        };
        let Some(stop) = close(t, open) else { continue };
        if !advance(out, t[lo].start) {
            break;
        }
        if kind == "key-operation" {
            keyed = true
        }
        role(
            out,
            kind,
            p.operands.len(),
            token(t, lo),
            region(w.text, t, lo, stop + 1),
            "construction-candidate",
        );
    }
    if keyed {
        gap(out, "cache-key-and-object-identity-open")
    }
}

// A declaration of a stateful receiver and a prior observation on it are
// evidence of object continuity, not a dominance assertion.
pub(super) fn receiver(w: &Walk<'_, '_>, s: &mut Slice, r: &Role, n: usize, body: usize) {
    let t = &w.t;
    let end = t.partition_point(|v| v.start < r.span.start);
    for i in (body + 1..end).rev() {
        if t[i].text != r.span.text {
            continue;
        }
        if token(t, i + 1) == "=" || token(t, i - 1) == "&" {
            gap(s, "receiver-reassigned");
            break;
        }
        if ident(token(t, i - 1))
            && token(t, i + 1) == "("
            && let Some(last) = close(t, i + 1)
            && last < end
            && token(t, last + 1) == ";"
        {
            if !advance(s, t[i].start) {
                break;
            }
            add(
                s,
                "definition",
                n,
                &r.span.text,
                region(w.text, t, i - 1, last + 1),
            );
            add(s, "type", n, &r.span.text, t[i - 1].clone());
            for k in last + 1..end {
                if t[k].text == r.span.text
                    && token(t, k + 1) == "."
                    && ident(token(t, k + 2))
                    && token(t, k + 3) == "("
                    && let Some(stop) = close(t, k + 3)
                    && stop < end
                {
                    if !advance(s, t[k].start) {
                        break;
                    }
                    add(
                        s,
                        "prior-use",
                        n,
                        &r.span.text,
                        region(
                            w.text,
                            t,
                            if token(t, k - 1) == "!" { k - 1 } else { k },
                            stop + 1,
                        ),
                    );
                }
            }
            break;
        }
    }
}
fn push_role(s: &mut Slice, k: &str, owner: &str, v: Span) {
    if !advance(s, v.start) || s.sources.len() >= MAX_STATES {
        gap(s, "role-budget");
        return;
    }
    s.sources.push(Role {
        kind: k.to_owned(),
        span: v,
        owner: owner.into(),
        unit: "source-local".into(),
    });
}
fn split_field(t: &str) -> Option<(&str, &str)> {
    let (base, suffix) = t.split_at(t.find(['.', '-'])?);
    let f = suffix.strip_prefix('.').or_else(|| suffix.strip_prefix("->"))?;
    let key = f.split(['.', '-', '[', '(']).next()?;
    Some((base, key))
}
pub(super) fn typed_context(w: &Walk<'_, '_>, p: &Point, s: &mut Slice) {
    if p.outcome != "diagnostic-build"
        || !p.truth
        || !p.operands.iter().any(|v| v.kind == "template")
    {
        return;
    }
    let Some(value) = p.operands.iter().find(|v| v.kind == "type") else {
        return;
    };
    let owner = &value.span.text;
    let t = &w.t;
    let end = t.partition_point(|v| v.start < p.guard.start);
    if !current(w.text, &p.effect) || !current(w.text, &value.span) {
        return;
    }
    push_role(s, "predicate:type", owner, p.guard.clone());
    push_role(s, "effect:diagnostic-build", owner, p.effect.clone());
    for c in &p.controls {
        if !current(w.text, c) {
            continue;
        }
        let lo = t.partition_point(|v| v.start < c.start);
        let hi = t.partition_point(|v| v.start < c.end);
        if lo < 2 || token(t, lo - 2) != "if" || token(t, lo - 1) != "(" || token(t, hi) != ")" {
            continue;
        }
        let mut direction = None;
        if s.sources
            .iter()
            .any(|v| v.kind == format!("continue-if-false:{}", c.start))
        {
            direction = Some(false)
        }
        if token(t, hi + 1) == "{" {
            let matching = close(t, hi + 1);
            if matching.is_none() && hi + 1 < end {
                direction = Some(true)
            }
            if matching.is_some_and(|k| {
                k + 3 < end && token(t, k + 1) == "else" && token(t, k + 2) == "if" && k + 4 == end
            }) {
                direction = Some(false)
            }
        }
        if let Some(b) = direction {
            push_role(
                s,
                if b { "control:true" } else { "control:false" },
                owner,
                c.clone(),
            );
        }
    }
    // A projected result must be paired with a sibling indexed parameter
    // projection on this very object, not an unrelated name in the same file.
    let Some((base, _)) = split_field(owner) else {
        return;
    };
    let root = s
        .sources
        .iter()
        .find(|v| v.kind.starts_with("parameter:") && v.owner == base);
    let Some(param) = root else { return };
    let input = s
        .sources
        .iter()
        .find(|v| v.kind.starts_with("caller-input:") && v.owner == param.owner)
        .cloned();
    let Some(result) = input.as_ref().map(|v| v.span.clone()).or_else(|| {
        s.sources
            .iter()
            .find(|v| {
                v.kind.starts_with("field:")
                    && owner.starts_with(&v.span.text)
                    && p.effect.text.contains(&v.span.text)
            })
            .map(|v| v.span.clone())
    }) else {
        return;
    };
    let Some((object, member)) = split_field(&result.text) else {
        return;
    };
    let lower = member.to_ascii_lowercase();
    if !["ret", "return", "result", "output"]
        .iter()
        .any(|x| lower.starts_with(x))
    {
        return;
    }
    let start = result.start.saturating_sub(3072);
    let start = (start..=result.start)
        .find(|i| w.text.is_char_boundary(*i))
        .unwrap();
    let prev = tokens(w.text, start, result.start, 1);
    for j in (0..prev.len()).rev() {
        if token(&prev, j) != object
            || !matches!(token(&prev, j + 1), "." | "->")
            || token(&prev, j + 3) != "["
        {
            continue;
        }
        let m = token(&prev, j + 2).to_ascii_lowercase();
        if !m.starts_with("param") && !m.starts_with("arg") && !m.starts_with("input") {
            continue;
        }
        let Some(mut last) = close(&prev, j + 3) else {
            continue;
        };
        while matches!(token(&prev, last + 1), "." | "->") && ident(token(&prev, last + 2)) {
            last += 2
        }
        if input.is_none() && prev[j].start < p.decl.end {
            continue;
        }
        if input.is_some() && prev[last + 1..].iter().any(|v| v.text == "return") {
            continue;
        }
        let param_span = span(w.text, prev[j].start, prev[last].end);
        push_role(s, "slot:parameter", owner, param_span);
        push_role(s, "slot:return", owner, result);
        break;
    }
}
