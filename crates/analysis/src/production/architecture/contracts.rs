//! AR04. Static resource ports and proofs are separate. A replacement PATH
//! entry can change selection with every line of source held fixed. Preserve
//! ordered and empty reads, aliases and guards; never infer loading from names.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A frozen selector observation, in resolution order (effective cache first).
/// An unknown predecessor prevents an unconditional selection, even if the
/// later item alone is ABI-compatible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub possible: Vec<usize>,
    pub selected: Option<usize>,
    pub reads: usize,
    pub fallback_possible: bool,
}

pub fn replay_ordered(slots: &[Option<bool>]) -> Selection {
    let mut result = Selection {
        possible: Vec::new(),
        selected: None,
        reads: 0,
        fallback_possible: true,
    };
    for (i, state) in slots.iter().enumerate() {
        result.reads += 1;
        match state {
            Some(false) => continue,
            None => result.possible.push(i),
            Some(true) => {
                if result.possible.is_empty() {
                    result.selected = Some(i);
                }
                result.possible.push(i);
                result.fallback_possible = false;
                break;
            }
        }
    }
    result
}

/// Each complete table row enumerates legal outputs, including error,
/// termination and visible effects. Omitted rows in a closed offer are refused.
pub type Domain = BTreeMap<String, BTreeSet<String>>;
#[derive(PartialEq, Eq, Debug)]
pub enum Verdict {
    Compatible,
    Refused(Vec<String>),
    Unknown,
}

pub fn finite_contract(demand: &Domain, offer: &Domain, closed: bool) -> Verdict {
    if !closed || demand.is_empty() {
        return Verdict::Unknown;
    }
    let mut open = false;
    for (input, allowed) in demand {
        let Some(outputs) = offer.get(input) else {
            return Verdict::Refused(vec![input.clone()]);
        };
        if outputs.is_empty() || allowed.is_empty() {
            open = true;
            continue;
        }
        if let Some(bad) = outputs.difference(allowed).next() {
            return Verdict::Refused(vec![input.clone(), bad.clone()]);
        }
    }
    if open {
        Verdict::Unknown
    } else {
        Verdict::Compatible
    }
}

/// Finite closed interfaces. A visible label has one sender per state pair.
/// Empty labels are internal steps. BFS counts all steps and retains a shortest
/// rejection trace. Absence of refusal proves neither progress nor fairness.
#[derive(Default)]
pub struct Interface {
    pub send: BTreeMap<(usize, String), Vec<usize>>,
    pub receive: BTreeMap<(usize, String), Vec<usize>>,
}
pub fn protocol(a: &Interface, b: &Interface, closed: bool, budget: usize) -> Verdict {
    if !closed || budget == 0 {
        return Verdict::Unknown;
    }
    let mut work = VecDeque::from([(0, 0)]);
    let mut seen = BTreeMap::from([((0, 0), None::<((usize, usize), String)>)]);
    let mut active = false;
    while let Some((x, y)) = work.pop_front() {
        for (sender, receiver, i, j, reverse) in [(a, b, x, y, false), (b, a, y, x, true)] {
            for ((_, label), dst) in sender
                .send
                .range((i, String::new())..)
                .take_while(|((n, _), _)| *n == i)
            {
                if dst.is_empty() {
                    return Verdict::Unknown;
                }
                let local = [j];
                let peer = if label.is_empty() {
                    &local[..]
                } else {
                    active = true;
                    receiver
                        .receive
                        .get(&(j, label.clone()))
                        .map_or(&[][..], Vec::as_slice)
                };
                let step = format!("{}:{label}", if reverse { "b" } else { "a" });
                if peer.is_empty() {
                    let mut path = vec![step];
                    let mut cur = (x, y);
                    while let Some((prev, act)) = &seen[&cur] {
                        path.push(act.clone());
                        cur = *prev;
                    }
                    path.reverse();
                    return Verdict::Refused(path);
                }
                for &u in dst {
                    for &v in peer {
                        let next = if reverse { (v, u) } else { (u, v) };
                        if seen.contains_key(&next) {
                            continue;
                        }
                        if seen.len() >= budget {
                            return Verdict::Unknown;
                        }
                        seen.insert(next, Some(((x, y), step.clone())));
                        work.push_back(next);
                    }
                }
            }
        }
    }
    if active {
        Verdict::Compatible
    } else {
        Verdict::Unknown
    }
}

use super::super::{alignment, boundary_inventory, lowering_evidence};
use super::{digest, Evidence, Fact, File};

pub const VERSION: &str = "ports-1.3";
/// Adapters consume only the supplied frozen file. Each endpoint refers to a
/// concrete occurrence, not a repository stereotype.
pub type Adapter = fn(&File, &str, &mut Vec<Fact>);
pub const ADAPTERS: &[Adapter] = &[interfaces, build, requirements];

pub fn scan(f: &File, text: &str, out: &mut Vec<Fact>) {
    let before = out.len();
    for adapt in ADAPTERS {
        adapt(f, text, out);
    }
    // Reuse raw predicate occurrences only. Never consume AR03 capability
    // summaries or infer an effect from a function or repository name.
    for i in 0..before {
        let raw = &out[i];
        if raw.kind != "entry_effect" || raw.evidence.len() < 2 || &raw.evidence[0].file != f {
            continue;
        }
        let effect = attr(raw, "effects");
        if !matches!(
            effect,
            "throw" | "diagnostic" | "assertion" | "diagnostic-build" | "generate"
        ) {
            continue;
        }
        let mut v = port(
            &raw.evidence[0],
            "offer",
            "behavior",
            attr(raw, "input"),
            effect,
            attr(raw, "input"),
        );
        v.evidence.clone_from(&raw.evidence);
        for key in ["predicate", "truth", "entry", "output", "open"] {
            v.attrs.insert(key.into(), attr(raw, key).to_string());
        }
        v.status = "candidate".into();
        v.gap = "entry-reachability-and-predicate-domain".into();
        out.push(v);
    }
    // Retain the first continuation position in unusually dense generated files.
    // No complete enumeration or negative conclusion follows from these probes.
    if out.len() - before > 256 {
        let mut frontier = out[before + 256].clone();
        frontier.kind = "port_frontier".into();
        frontier.status = "unknown".into();
        frontier.gap = "per-file-port-budget".into();
        frontier
            .attrs
            .insert("omitted".into(), (out.len() - before - 256).to_string());
        out.truncate(before + 256);
        out.push(frontier);
    }
}

fn port(e: &Evidence, direction: &str, kind: &str, key: &str, role: &str, condition: &str) -> Fact {
    let stage = match kind {
        "tool" | "parameter" | "environment" | "directory" | "config" => "host",
        "requirement" => "normative",
        "protocol" | "format" => "wire",
        _ => "target",
    };
    let dynamic = key.is_empty() || key.contains(['$', '{', '}']);
    Fact {
        stage: "AR04".into(),
        kind: direction.into(),
        subject: e.file.path.clone(),
        object: key.into(),
        repo: e.file.repo.clone(),
        status: if dynamic { "unknown" } else { "declared" }.into(),
        gap: if dynamic { "unresolved-expression" } else { "" }.into(),
        attrs: BTreeMap::from([
            ("resource_kind".into(), kind.into()),
            ("role".into(), role.into()),
            ("stage".into(), stage.into()),
            ("rule".into(), VERSION.into()),
        ]),
        condition: condition.into(),
        evidence: vec![e.clone()],
        ..Fact::default()
    }
}
fn evidence(f: &File, raw: &str, line: usize, start: usize) -> Evidence {
    let t = raw.trim();
    let start = start + raw.len() - raw.trim_start().len();
    Evidence {
        file: f.clone(),
        line,
        text: t.into(),
        start,
        end: start + t.len(),
    }
}

fn requirements(f: &File, text: &str, out: &mut Vec<Fact>) {
    if !matches!(ext(f).as_str(), "md" | "markdown") {
        return;
    }
    let file = alignment::File {
        repo: f.repo.clone(),
        commit: f.commit.clone(),
        config: f.config.clone(),
        path: f.path.clone(),
    };
    // Keep exact per-line offsets. Bounded windows deliberately leave
    // paragraph scope and applicability open for subsequent S14 refinement.
    let mut offset = 0;
    let mut budget = 24usize;
    let mut fence = None;
    let mut in_translation = false;
    let mut omitted = 0;
    let mut first_skip = None;
    for (i, raw) in text.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += raw.len();
        let t = raw.trim();
        if let Some((marker, shell)) = fence {
            if t.starts_with(marker) {
                fence = None;
            } else if shell && !t.starts_with('#') && t.len() <= 512 {
                let args: Vec<_> = t
                    .trim_start_matches("$ ")
                    .split_whitespace()
                    .take_while(|s| !s.starts_with('#'))
                    .collect();
                if args.first().is_some_and(|x| {
                    !x.contains(['=', '(', ')'])
                        && !matches!(
                            *x,
                            "cd" | "echo"
                                | "if"
                                | "then"
                                | "fi"
                                | "for"
                                | "done"
                                | "export"
                                | "set"
                        )
                }) {
                    let n = out.len();
                    command(
                        &evidence(f, raw, i + 1, start),
                        &args,
                        "instruction-only",
                        out,
                    );
                    for row in &mut out[n..] {
                        row.status = "candidate".into();
                        row.gap = "guidance-not-execution".into();
                        row.attrs.insert("modality".into(), "guidance".into());
                    }
                }
            }
            continue;
        }
        if let Some(mark) = ["```", "~~~"].into_iter().find(|x| t.starts_with(x)) {
            fence = Some((
                mark,
                matches!(
                    t[mark.len()..].trim(),
                    "bash" | "sh" | "shell" | "console" | "zsh"
                ),
            ));
            continue;
        }
        if t == ":::en" {
            in_translation = true;
        }
        if t == ":::" {
            in_translation = false;
        }
        if in_translation || t.is_empty() || t.starts_with(['#', '|', '<']) {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        if ![
            "必须",
            "禁止",
            "不能",
            "应当",
            "不允许",
            "不得",
            "仅可",
            "应满足",
            "编译错误",
            "编译期报错",
            "must ",
            "shall ",
            "forbidden",
            "not allowed",
            "required to",
            "compile-time error",
        ]
        .iter()
        .any(|m| lower.contains(m))
        {
            continue;
        }
        if budget == 0 || raw.len() > 768 {
            omitted += 1;
            if first_skip.is_none() {
                let len = raw.char_indices().nth(40).map_or(raw.len(), |p| p.0);
                first_skip = Some(evidence(f, &raw[..len], i + 1, start));
            }
            continue;
        }
        budget -= 1;
        for duty in alignment::prose::extract(&file, raw) {
            let mut s = duty.span;
            s.start += start;
            s.end += start;
            s.line += i;
            if text.get(s.start..s.end) != Some(s.text.as_str()) {
                continue;
            }
            let mut fact = port(
                &Evidence {
                    file: f.clone(),
                    start: s.start,
                    end: s.end,
                    line: s.line,
                    text: s.text,
                },
                "demand",
                "requirement",
                &duty.subject,
                &duty.action,
                &duty
                    .conditions
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" && "),
            );
            fact.attrs.insert("modality".into(), duty.modality);
            fact.attrs.insert(
                "exceptions".into(),
                duty.exceptions
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<Vec<_>>()
                    .join("; "),
            );
            fact.attrs.insert("operator".into(), duty.op);
            fact.attrs.insert("outcome".into(), duty.outcome);
            fact.status = "candidate".into();
            fact.gap = "scope-and-normativity-unchecked".into();
            out.push(fact);
        }
    }
    if let Some(e) = first_skip {
        let mut row = port(
            &e,
            "port_frontier",
            "requirement",
            "",
            "obligation-window",
            "",
        );
        row.attrs
            .insert("omitted_lines".into(), omitted.to_string());
        row.gap = "normative-line-budget".into();
        out.push(row);
    }
}
fn ext(f: &File) -> String {
    f.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}
fn ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn strip_lit(s: &str) -> &str {
    s.trim_matches(['\'', '"', ';', ',', '(', ')'])
}

// Only compare scalar spelling and order. Neither C long, pointer/aggregate
// layouts nor calling conventions can be decided by a shared source name.
fn scalar(t: &str) -> Option<&'static str> {
    Some(match t.trim() {
        "void" | "Unit" => "unit",
        "int8_t" | "Int8" => "i8",
        "uint8_t" | "UInt8" => "u8",
        "int16_t" | "Int16" => "i16",
        "uint16_t" | "UInt16" => "u16",
        "int32_t" | "Int32" => "i32",
        "uint32_t" | "UInt32" => "u32",
        "int64_t" | "Int64" => "i64",
        "uint64_t" | "UInt64" => "u64",
        "Float32" => "f32",
        "Float64" => "f64",
        _ => return None,
    })
}
fn signature(head: &str, name: &str, cj: bool) -> Option<String> {
    let (before, tail) = head.split_once(name)?;
    let (args, after) = tail.trim_start().strip_prefix('(')?.split_once(')')?;
    let ret = if cj {
        scalar(
            after
                .trim_start()
                .strip_prefix(':')?
                .split([';', '{'])
                .next()?,
        )?
    } else {
        scalar(before.split_whitespace().next_back()?)?
    };
    let mut inputs = Vec::new();
    if !(args.trim().is_empty() && cj || args.trim() == "void" && !cj) {
        for a in args.split(',') {
            let t = if cj {
                a.split_once(':')?.1
            } else {
                let mut words = a.split_whitespace();
                let t = words.next()?;
                if words.next().is_some_and(|n| !ident(n)) || words.next().is_some() {
                    return None;
                }
                t
            };
            let ty = scalar(t)?;
            if ty == "unit" {
                return None;
            }
            inputs.push(ty);
        }
    }
    Some(format!("({})->{}", inputs.join(","), ret))
}

fn interfaces(f: &File, text: &str, out: &mut Vec<Fact>) {
    let lang = ext(f);
    let cj = lang == "cj";
    let c = matches!(
        lang.as_str(),
        "h" | "hh" | "hpp" | "hxx" | "cc" | "c" | "cpp" | "cxx" | "inc"
    );
    let ffi = matches!(
        lang.as_str(),
        "ll" | "rs" | "kt" | "java" | "s" | "asm" | "td"
    );
    if !(c || cj || ffi || lang == "proto") {
        return;
    }
    let mut observations = BTreeMap::<usize, Vec<_>>::new();
    if lang == "ll" && !text.contains("dllexport") && !text.contains("dllimport") {
        return;
    }
    if (cj || c || ffi)
        && [
            "extern",
            "foreign",
            "@C",
            "native ",
            "external ",
            "declare ",
            "JNIEXPORT",
            "dllexport",
        ]
        .iter()
        .any(|k| text.contains(k))
    {
        for obs in boundary_inventory::inventory(&f.path, text) {
            if obs.kind == "external-symbol" {
                observations.entry(obs.line).or_default().push(obs);
            }
        }
    }
    if c || ffi {
        for mut obs in lowering_evidence::inspect(&f.path, text) {
            obs.kind = obs.kind.trim_start_matches("lowering-").to_string();
            if matches!(
                obs.kind.as_str(),
                "c-alias" | "asm-set" | "intrinsic-map" | "tablegen-input"
            ) {
                observations.entry(obs.line).or_default().push(obs);
            }
        }
    }
    if (ffi || c) && observations.is_empty() {
        return;
    }
    let mut cond = Vec::<String>::new();
    let mut package = String::new();
    let mut namespace = None;
    let mut depth = 0i64;
    let mut pos = 0;
    let mut block = false;
    for (i, raw) in text.split_inclusive('\n').enumerate() {
        let begin = pos;
        pos += raw.len();
        let e = || evidence(f, raw, i + 1, begin);
        let mut line = raw.trim();
        if block {
            if let Some((_, rest)) = line.split_once("*/") {
                block = false;
                line = rest.trim_start();
            } else {
                continue;
            }
        }
        if let Some((before, after)) = line.split_once("/*") {
            block = !after.contains("*/");
            line = before.trim_end();
        }
        let line = line.split("//").next().unwrap_or("").trim();
        if line.is_empty() || line.len() > 8192 {
            continue;
        }
        if c && line.starts_with('#') {
            let mut words = line[1..].trim().splitn(2, char::is_whitespace);
            let op = words.next().unwrap_or("");
            let arg = words.next().unwrap_or("").trim();
            match op {
                "ifdef" => cond.push(format!("defined({arg})")),
                "ifndef" => cond.push(format!("!defined({arg})")),
                "if" => cond.push(arg.into()),
                "elif" => {
                    if let Some(last) = cond.last_mut() {
                        *last = format!("?elif({arg})");
                    }
                }
                "else" => {
                    if let Some(last) = cond.last_mut() {
                        *last = format!("!({last})");
                    }
                }
                "endif" => {
                    cond.pop();
                }
                "include" if arg.contains('/') && arg.starts_with(['"', '<']) => {
                    out.push(port(
                        &e(),
                        "demand",
                        "file",
                        arg.trim_matches(['<', '>', '"']),
                        "include",
                        &cond.join(" && "),
                    ));
                }
                _ => {}
            }
            continue;
        }
        if let Some(rows) = observations.get(&(i + 1)) {
            for obs in rows {
                let guard = cond.join(" && ");
                let name = &obs.name;
                match obs.kind.as_str() {
                    "external-symbol" => {
                        let Some((_, tail)) = line.split_once(name) else {
                            continue;
                        };
                        if !tail.trim_start().starts_with('(') {
                            continue;
                        }
                        let definition = tail.contains('{')
                            || cj && line.contains("@C") && !line.contains("foreign");
                        let mut rec = port(
                            &e(),
                            if definition { "offer" } else { "demand" },
                            "abi",
                            name,
                            if definition {
                                "external-definition"
                            } else {
                                "external-declaration"
                            },
                            &guard,
                        );
                        if let Some(sig) = signature(line, name, cj) {
                            rec.attrs.insert("signature".into(), sig);
                        }
                        if !tail.contains(')') || c && !definition {
                            rec.status = "candidate".into();
                            rec.gap = "declaration-or-definition".into();
                        }
                        out.push(rec);
                    }
                    "tablegen-input" => {
                        out.push(port(&e(), "demand", "file", name, "tablegen-input", &guard))
                    }
                    _ => {
                        if let Some((from, to)) = name.split_once(" -> ") {
                            let mut a = port(&e(), "offer", "abi", from, &obs.kind, &guard);
                            a.attrs.insert("maps_to".into(), to.into());
                            out.push(a);
                            out.push(port(&e(), "demand", "abi", to, "mapped-symbol", &guard));
                        }
                    }
                }
            }
        }
        if lang == "proto" {
            let mut parts = line.split_whitespace();
            let op = parts.next().unwrap_or("");
            let word = parts.next().unwrap_or("").trim_end_matches([';', '{']);
            if op == "package" {
                package = format!("{word}.");
            }
            if op == "import" {
                out.push(port(
                    &e(),
                    "demand",
                    "file",
                    strip_lit(word),
                    "schema-import",
                    "",
                ));
            }
            if matches!(op, "message" | "service" | "enum") && ident(word) {
                out.push(port(
                    &e(),
                    "offer",
                    if op == "service" {
                        "protocol"
                    } else {
                        "format"
                    },
                    &format!("{package}{word}"),
                    op,
                    "",
                ));
            }
            if let Some(rest) = line.strip_prefix("rpc ") {
                for arg in rest.split('(').skip(1).filter_map(|v| v.split_once(')')) {
                    let ty = arg.0.trim().trim_start_matches("stream ").trim();
                    let key = if ty.contains('.') {
                        ty.trim_start_matches('.').into()
                    } else {
                        format!("{package}{ty}")
                    };
                    out.push(port(&e(), "demand", "format", &key, "rpc-message", ""));
                }
            }
        }
        if cj {
            let top = depth == 0;
            depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
            if !top {
                continue;
            }
            if let Some(name) = line.strip_prefix("package ").map(str::trim) {
                if name.split('.').all(ident) {
                    namespace = Some((name, e()));
                }
            }
            if let Some(rest) = line
                .strip_prefix("import ")
                .or_else(|| line.strip_prefix("public import "))
            {
                if let Some((key, _)) = rest
                    .split(['{', ' '])
                    .next()
                    .and_then(|s| s.rsplit_once('.'))
                {
                    if key.split('.').all(ident) {
                        let mut item = port(&e(), "demand", "package", key, "import", "");
                        let member = rest
                            .trim_end_matches(';')
                            .split_whitespace()
                            .next()
                            .and_then(|x| x.rsplit_once('.'))
                            .map_or("", |x| x.1);
                        if ident(member) {
                            item.attrs.insert("member".into(), member.into());
                        }
                        out.push(item);
                    }
                }
            }
            if let Some(rest) = line.strip_prefix("public ") {
                let mut words = rest.split_whitespace();
                let op = words.next().unwrap_or("");
                let word = words
                    .next()
                    .unwrap_or("")
                    .split(['(', '<', '{', ':'])
                    .next()
                    .unwrap_or("");
                let Some((pkg, ref decl)) = namespace else {
                    continue;
                };
                if matches!(
                    op,
                    "class" | "struct" | "enum" | "interface" | "type" | "func"
                ) && ident(word)
                {
                    let mut offer = port(
                        &e(),
                        "offer",
                        if op == "func" { "api" } else { "type" },
                        &format!("{pkg}.{word}"),
                        op,
                        "",
                    );
                    offer.evidence.push(decl.clone());
                    offer.status = "candidate".into();
                    offer.gap = "public-source-shape-not-configured".into();
                    out.push(offer);
                }
            }
        }
    }
}

fn command(e: &Evidence, args: &[&str], guard: &str, out: &mut Vec<Fact>) {
    let Some((tool, rest)) = args.split_first() else {
        return;
    };
    let tool = strip_lit(tool);
    if tool.is_empty() || tool.starts_with('-') {
        return;
    }
    out.push(port(e, "demand", "tool", tool, "command", guard));
    if matches!(
        tool.rsplit('/').next().unwrap_or(""),
        "python" | "python3" | "sh" | "bash" | "zsh"
    ) {
        if let Some(script) = rest
            .first()
            .map(|s| strip_lit(s))
            .filter(|s| !s.starts_with('-') && !s.is_empty())
        {
            let mut source = port(e, "demand", "file", script, "interpreter-input", guard);
            source.attrs.insert("interpreter".into(), tool.into());
            out.push(source);
            if let Some(name) = rest.get(1).map(|s| strip_lit(s)).filter(|s| ident(s)) {
                let mut arg = port(e, "demand", "parameter", name, "subcommand", guard);
                arg.attrs.insert("command".into(), script.into());
                out.push(arg);
            }
        }
    }
    for arg in rest {
        let arg = strip_lit(arg);
        let (kind, key) = if let Some(key) = arg.strip_prefix("-D") {
            ("config", key.split('=').next().unwrap_or(""))
        } else if let Some(key) = arg.strip_prefix("-l") {
            ("library", key)
        } else if let Some(key) = arg.strip_prefix("-L") {
            ("directory", key)
        } else if arg.starts_with("--") {
            ("parameter", arg.split('=').next().unwrap_or(""))
        } else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        let mut v = port(e, "demand", kind, key, "argument", guard);
        v.attrs.insert("command".into(), tool.into());
        out.push(v);
    }
}
fn build(f: &File, text: &str, out: &mut Vec<Fact>) {
    let lang = ext(f);
    if lang == "cmake"
        || f.path
            .rsplit('/')
            .next()
            .is_some_and(|v| v.eq_ignore_ascii_case("CMakeLists.txt"))
    {
        let mut cursor = 0;
        let mut line = 1;
        // Earlier literal definitions are alternative witnesses, not resolved
        // values: calls, cache entries and conditional writes may shadow them.
        let mut assignments: BTreeMap<String, Vec<(String, String, Evidence)>> = BTreeMap::new();
        for c in super::components::cmake(text) {
            if c.start < cursor || c.end - c.start > 32768 || c.args.is_empty() {
                continue;
            }
            line += text[cursor..c.start].bytes().filter(|v| *v == 10).count();
            cursor = c.start;
            let e = Evidence {
                file: f.clone(),
                line,
                start: c.start,
                end: c.end,
                text: text[c.start..c.end].into(),
            };
            let guard = &c.condition;
            let args: Vec<_> = c.args.iter().map(String::as_str).collect();
            let first = args[0];
            for a in &args {
                for key in a
                    .split("$ENV{")
                    .skip(1)
                    .filter_map(|v| v.split_once('}').map(|x| x.0))
                    .filter(|v| ident(v))
                {
                    out.push(port(&e, "demand", "environment", key, "cmake-read", guard));
                }
            }
            let op = c.name.as_str();
            if op == "set"
                && ident(first)
                && (args.len() == 2 || args.get(2) == Some(&"CACHE"))
                && args[1].len() <= 1024
            {
                let prior = assignments.entry(first.to_string()).or_default();
                if guard.is_empty() && args.len() == 2 {
                    prior.clear();
                }
                prior.push((args[1].to_string(), guard.to_string(), e.clone()));
            }
            if op == "unset" && guard.is_empty() {
                assignments.remove(first);
            }
            match op {
                "set" if first.starts_with("ENV{") && first.ends_with('}') => out.push(port(
                    &e,
                    "offer",
                    "environment",
                    &first[4..first.len() - 1],
                    op,
                    guard,
                )),
                "option" | "set" if op == "option" || args.contains(&"CACHE") => {
                    out.push(port(&e, "offer", "config", first, "cache-variable", guard))
                }
                "configure_file" => {
                    out.push(port(&e, "demand", "file", first, "generator-input", guard))
                }
                "add_subdirectory" => out.push(port(&e, "demand", "directory", first, op, guard)),
                "find_package" => out.push(port(&e, "demand", "package", first, op, guard)),
                "find_program" | "find_library" => {
                    let start = out.len();
                    for key in args
                        .iter()
                        .skip(1)
                        .skip_while(|s| **s == "NAMES")
                        .take_while(|s| {
                            !matches!(
                                **s,
                                "HINTS"
                                    | "PATHS"
                                    | "REQUIRED"
                                    | "DOC"
                                    | "NO_CACHE"
                                    | "PATH_SUFFIXES"
                                    | "NO_DEFAULT_PATH"
                                    | "NAMES_PER_DIR"
                                    | "OPTIONAL"
                            )
                        })
                    {
                        let mut r = port(
                            &e,
                            "demand",
                            if op == "find_program" {
                                "tool"
                            } else {
                                "library"
                            },
                            key,
                            op,
                            guard,
                        );
                        if op == "find_program" && !key.starts_with('-') {
                            assignments.entry(first.to_string()).or_default().push((
                                key.to_string(),
                                guard.to_string(),
                                e.clone(),
                            ));
                        }
                        r.attrs.insert("cache_key".into(), first.into());
                        r.attrs
                            .insert("name_ordinal".into(), (out.len() - start).to_string());
                        r.attrs
                            .insert("cache_precedes_search".into(), "true".into());
                        r.attrs.insert("selection".into(), "unknown".into());
                        r.attrs.insert("selector".into(),"effective-cache or first enabled matching slot with all preceding slots ineligible".into());
                        r.attrs.insert(
                            "fallback".into(),
                            if args.contains(&"REQUIRED") {
                                "required-search-failure"
                            } else {
                                "not-found-or-caller-fallback"
                            }
                            .into(),
                        );
                        r.attrs.insert(
                            "ordered_query".into(),
                            serde_json::to_string(&args).unwrap(),
                        );
                        out.push(r);
                    }
                }
                "execute_process" | "add_custom_command" | "add_custom_target" | "add_test" => {
                    for (i, t) in args.iter().enumerate() {
                        if *t == "COMMAND" {
                            let tail = &args[i + 1..];
                            let end = tail
                                .iter()
                                .position(|v| {
                                    matches!(
                                        *v,
                                        "COMMAND"
                                            | "VERBATIM"
                                            | "DEPENDS"
                                            | "COMMENT"
                                            | "BYPRODUCTS"
                                            | "WORKING_DIRECTORY"
                                    )
                                })
                                .unwrap_or(tail.len());
                            command(&e, &tail[..end], guard, out);
                            let Some(raw_tool) = tail.first().filter(|_| end > 0) else {
                                continue;
                            };
                            let Some(key) = raw_tool
                                .strip_prefix("${")
                                .and_then(|v| v.strip_suffix('}'))
                                .filter(|v| ident(v))
                            else {
                                continue;
                            };
                            if let Some(rows) = assignments.get(key) {
                                let trace = digest(rows);
                                for (value, scope, witness) in rows.iter().rev().take(8) {
                                    let mut candidate = port(
                                        &e,
                                        "demand",
                                        "tool",
                                        value,
                                        "indirect-command",
                                        guard,
                                    );
                                    candidate.attrs.insert("lookup".into(), key.into());
                                    candidate.attrs.insert("write_guard".into(), scope.clone());
                                    candidate
                                        .attrs
                                        .insert("lookup_digest".into(), trace.clone());
                                    candidate
                                        .attrs
                                        .insert("lookup_writes".into(), rows.len().to_string());
                                    candidate.attrs.insert(
                                        "lookup_truncated".into(),
                                        (rows.len() > 8).to_string(),
                                    );
                                    candidate.evidence.push(witness.clone());
                                    candidate.status = "candidate".into();
                                    candidate.gap =
                                        "variable-scope-cache-and-search-unresolved".into();
                                    out.push(candidate);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        return;
    }
    if !matches!(lang.as_str(), "py" | "sh" | "bash" | "zsh") {
        return;
    }
    let mut pos = 0;
    let mut fence = None;
    for (i, raw) in text.split_inclusive('\n').enumerate() {
        let start = pos;
        pos += raw.len();
        let line = raw.trim();
        if let Some(q) = fence {
            if line.contains(q) {
                fence = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') || line.len() > 4096 {
            continue;
        }
        if let Some(q) = ["\"\"\"", "'''"].into_iter().find(|q| line.contains(q)) {
            if line.matches(q).count() % 2 != 0 {
                fence = Some(q);
            }
            continue;
        }
        let e = evidence(f, raw, i + 1, start);
        let n = out.len();
        if lang == "py" {
            if line.starts_with("if ")
                && line.contains("__name__")
                && line.contains("__main__")
                && line.contains("==")
            {
                out.push(port(&e, "offer", "file", &f.path, "script-entry", ""));
            }
            for (token, role) in [
                ("os.environ[", "environment"),
                ("os.getenv(", "environment"),
                ("os.environ.get(", "environment"),
                (".add_argument(", "parameter"),
                (".add_parser(", "parameter"),
                ("ctypes.CDLL(", "library"),
            ] {
                for tail in line.split(token).skip(1) {
                    let tail = tail.trim_start();
                    if !tail.starts_with(['\'', '"']) {
                        continue;
                    }
                    let Some((name, after)) = tail[1..].split_once(&tail[..1]) else {
                        continue;
                    };
                    let write = token == "os.environ["
                        && after.trim_start().strip_prefix(']').is_some_and(|s| {
                            s.trim_start().starts_with('=') && !s.trim_start().starts_with("==")
                        });
                    if !name.is_empty() {
                        out.push(port(
                            &e,
                            if write || role == "parameter" {
                                "offer"
                            } else {
                                "demand"
                            },
                            role,
                            name,
                            token,
                            "",
                        ));
                    }
                }
            }
            for token in [
                "subprocess.run(",
                "subprocess.call(",
                "subprocess.check_call(",
                "subprocess.Popen(",
            ] {
                if let Some((_, tail)) = line.split_once(token) {
                    if let Some(args) = tail.trim().strip_prefix('[') {
                        let args: Vec<_> = args
                            .split(']')
                            .next()
                            .unwrap_or("")
                            .split(',')
                            .map(str::trim)
                            .collect();
                        command(&e, &args, "", out);
                    }
                }
            }
        } else {
            let args: Vec<_> = line
                .split_whitespace()
                .take_while(|s| !s.starts_with('#'))
                .collect();
            if let Some(rest) = line.strip_prefix("export ") {
                if let Some((key, _)) = rest.split_once('=') {
                    if ident(key) {
                        out.push(port(&e, "offer", "environment", key, "export", ""));
                    }
                }
            }
            if args.first().is_some_and(|a| {
                !a.contains(['=', '(', ')', ';'])
                    && !matches!(
                        *a,
                        "if" | "fi"
                            | "then"
                            | "else"
                            | "elif"
                            | "for"
                            | "do"
                            | "done"
                            | "export"
                            | "local"
                            | "echo"
                            | "exit"
                            | "return"
                            | "cd"
                            | "case"
                            | "esac"
                            | "function"
                            | "while"
                            | "{"
                            | "}"
                            | "["
                            | "[["
                    )
            }) {
                command(&e, &args, "", out);
            }
            for x in line.split('$').skip(1) {
                let key = x
                    .trim_start_matches('{')
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("");
                if ident(key) {
                    out.push(port(
                        &e,
                        "demand",
                        "environment",
                        key,
                        "shell-expansion",
                        "",
                    ));
                }
            }
        }
        for r in &mut out[n..] {
            r.status = "candidate".into();
            r.gap = "script-scope-and-control-flow".into();
        }
    }
}

fn attr<'a>(f: &'a Fact, k: &str) -> &'a str {
    f.attrs.get(k).map(String::as_str).unwrap_or("")
}
fn derived(f: &Fact) -> Option<Fact> {
    if f.stage != "AR02" {
        return None;
    }
    let (dir, k, role) = match (f.kind.as_str(), attr(f, "kind")) {
        ("component", "executable") => ("offer", "tool", "executable"),
        ("component", "library") => ("offer", "library", "library"),
        ("component", "package" | "module") => ("offer", "package", "module"),
        ("component", "custom") => ("offer", "target", "build-target"),
        ("link", _) => ("demand", "library", "link"),
        ("order", _) => ("demand", "target", "order"),
        ("generate", _) => ("offer", "file", "generation"),
        ("member", "library" | "executable") if attr(f, "role") == "interface" => {
            ("offer", "file", "interface")
        }

        _ => return None,
    };
    let mut row = port(f.evidence.first()?, dir, k, &f.object, role, &f.condition);
    row.subject = f.subject.clone();
    row.evidence.clone_from(&f.evidence);
    row.attrs.insert("source_fact".into(), f.id());
    for key in [
        "mode",
        "target",
        "root",
        "configuration",
        "binding",
        "visibility",
    ] {
        if let Some(v) = f.attrs.get(key) {
            row.attrs.insert(key.into(), v.clone());
        }
    }
    if f.status == "unknown" || f.status == "candidate" {
        row.status = f.status.clone();
        row.gap = f.gap.clone();
    }
    Some(row)
}

fn guard_terms(raw: &str) -> impl Iterator<Item = (&str, bool)> {
    raw.split(" && ").filter_map(|mut term| {
        let mut positive = true;
        loop {
            term = term.trim();
            if let Some(v) = term.strip_prefix('!') {
                term = v;
                positive = !positive;
            } else if let Some(v) = term.strip_prefix("NOT ") {
                term = v;
                positive = !positive;
            } else if let Some(v) = term.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
                term = v;
            } else {
                break;
            }
        }
        if ident(term)
            || term
                .strip_prefix("defined(")
                .and_then(|s| s.strip_suffix(')'))
                .is_some_and(ident)
        {
            Some((term, positive))
        } else {
            None
        }
    })
}
fn exclusive(d: &Fact, o: &Fact) -> bool {
    if d.evidence[0].file != o.evidence[0].file {
        return false;
    }
    let dc = attr(d, "configuration");
    let oc = attr(o, "configuration");
    matches!((dc, oc), ("debug", "optimized") | ("optimized", "debug"))
        || guard_terms(&d.condition)
            .any(|(x, p)| guard_terms(&o.condition).any(|(y, q)| x == y && p != q))
}

fn probes(row: &Fact) -> Vec<(String, String)> {
    let kind = attr(row, "resource_kind");
    if kind == "behavior" || kind == "requirement" {
        let op = if kind == "behavior" {
            attr(row, "predicate")
        } else {
            attr(row, "operator")
        };
        let family = match op {
            "<" | ">" | "<=" | ">=" => "range",
            "==" | "!=" => "equality",
            "is" | "in" => "membership",
            _ => "predicate",
        };
        let effect = if kind == "behavior" {
            attr(row, "role")
        } else {
            attr(row, "outcome")
        };
        if !matches!(effect, "throw" | "diagnostic" | "assertion" | "generate") {
            return Vec::new();
        }
        let mut terms = alignment::pairing::keys(&row.object);
        terms.retain(|s| {
            s.len() >= 4
                && !matches!(
                    s.as_str(),
                    "this" | "type" | "value" | "true" | "false" | "return" | "null"
                )
        });
        terms.sort();
        terms.dedup();
        terms.truncate(8);
        return terms
            .into_iter()
            .map(|t| (format!("behavior:{family}:{effect}"), t))
            .collect();
    }
    let mut key = row.object.as_str();
    if kind == "library" {
        key = key.strip_prefix("-l").unwrap_or(key);
    }
    if matches!(kind, "file" | "directory" | "tool" | "library")
        && key.contains('$')
        && key.contains('/')
    {
        // The lexical basename narrows a search only. Physical namespace
        // and the substituted directories remain explicitly unresolved.
        key = key.rsplit('/').next().unwrap_or("");
    }
    if key.is_empty() || key.contains(['$', '{', '}', '*', '?']) {
        return vec![];
    }
    let mut result = vec![(kind.to_string(), key.into())];
    if kind == "package" && !attr(row, "member").is_empty() {
        let item = format!("{key}.{}", attr(row, "member"));
        result.insert(0, ("api".into(), item.clone()));
        result.insert(1, ("type".into(), item));
    }
    if matches!(kind, "library" | "tool" | "file" | "directory") {
        let leaf = key.rsplit('/').next().unwrap();
        let normalized = if kind == "library" {
            leaf.strip_suffix(".so")
                .or_else(|| leaf.strip_suffix(".a"))
                .or_else(|| leaf.strip_suffix(".dylib"))
                .map_or(leaf, |stem| stem.strip_prefix("lib").unwrap_or(stem))
        } else {
            leaf.strip_suffix(".exe").unwrap_or(leaf)
        };
        if !normalized.is_empty() && normalized != key {
            result.push((kind.into(), normalized.into()));
        }
    }
    result
}
fn fact_pair(d: &Fact, o: &Fact, read: &str, matches: usize, truncated: bool) -> Fact {
    let k = attr(d, "resource_kind");
    let mut edge = Fact {
        stage: "AR04".into(),
        kind: "contract".into(),
        repo: d.repo.clone(),
        target_repo: o.repo.clone(),
        subject: d.subject.clone(),
        object: o.subject.clone(),
        condition: format!("d({}) && o({})", d.condition, o.condition),
        evidence: d.evidence.iter().chain(&o.evidence).cloned().collect(),
        status: "candidate".into(),
        ..Fact::default()
    };
    let (mut compatibility, mut scope) = ("unknown", "possible-provider");
    edge.gap = match k {
        "tool" | "library" | "directory" | "file" => "cache-and-search-prefix-not-observed",
        "package" => "module-resolution-and-version",
        "abi" => "calling-convention-layout-or-symbol-visibility",
        "environment" | "config" => "process-and-effective-value",
        "parameter" => "command-resolution-and-argument-domain",
        "format" | "protocol" => "schema-version-and-route",
        "requirement" => "predicate-and-operands-unverified",
        _ => "missing-selection-and-applicability",
    }
    .into();
    if exclusive(d, o) {
        edge.status = "excluded".into();
        edge.gap = "guards-disjoint".into();
        scope = "guard-intersection";
    } else if k == "abi" && !attr(d, "signature").is_empty() && !attr(o, "signature").is_empty() {
        if attr(d, "signature") == attr(o, "signature") {
            compatibility = "scalar-shape-only";
        } else {
            compatibility = "scalar-shape-mismatch";
            edge.status = "conflict".into();
            edge.gap = format!("{} vs {}", attr(d, "signature"), attr(o, "signature"));
        }
        scope = "source-signature";
    } else if k == "library"
        && attr(d, "role") == "link"
        && d.object == o.object
        && attr(d, "binding") == "same-declaration-scope"
        && d.status == "declared"
        && o.status == "declared"
        && d.evidence[0].file == o.evidence[0].file
        && d.evidence[0].start > o.evidence[0].start
        && d.condition == o.condition
        && matches == 1
        && !truncated
        && attr(d, "configuration").is_empty()
    {
        edge.status = "verified".into();
        scope = "lexical-target-link-declaration";
        edge.gap.clear();
    }
    if edge.status == "candidate" && attr(d, "modality") == "guidance" {
        scope = "documented-step-candidate-only";
        edge.gap = "guidance-does-not-prove-resolved-input".into();
    } else if k == "package" && matches!(attr(o, "resource_kind"), "api" | "type") {
        scope = "qualified-import-and-public-declaration";
        edge.gap = "module-version-and-export-visibility".into();
    } else if k == "requirement" {
        scope = "normative-predicate-candidate-only";
    }
    for (key, v) in [
        ("resource_kind", k),
        ("resource_key", &d.object),
        ("offer_key", &o.object),
        ("rule", VERSION),
        ("scope", scope),
        ("selection", "unknown"),
        ("generation", "unknown"),
        ("loading", "unknown"),
        ("consumption", "unknown"),
        ("runtime", "unknown"),
        ("compatibility", compatibility),
        ("bucket", read),
    ] {
        edge.attrs.insert(key.into(), v.into());
    }
    edge.attrs.insert("offer".into(), o.id());
    edge.attrs.insert("demand".into(), d.id());
    edge.attrs.insert("matches".into(), matches.to_string());
    edge.attrs.insert("truncated".into(), truncated.to_string());
    edge
}
fn unmatched(row: &Fact, read: &str, reason: &str) -> Fact {
    let mut item = Fact {
        stage: "AR04".into(),
        kind: "open_port".into(),
        repo: row.repo.clone(),
        subject: row.subject.clone(),
        object: row.object.clone(),
        evidence: row.evidence.clone(),
        condition: row.condition.clone(),
        status: "unknown".into(),
        gap: reason.into(),
        ..Fact::default()
    };
    item.attrs.insert(row.kind.clone(), row.id());
    item.attrs.insert("bucket".into(), read.into());
    item.attrs
        .insert("resource_kind".into(), attr(row, "resource_kind").into());
    item
}

pub fn resolve(facts: &[Fact], out: &mut Vec<Fact>) {
    let derived_ports: Vec<_> = facts.iter().filter_map(derived).collect();
    let mut offers: BTreeMap<(String, String), Vec<&Fact>> = BTreeMap::new();
    let mut owners = BTreeMap::new();
    for f in facts.iter().filter(|f| {
        f.stage == "AR02" && f.kind == "member" && f.status == "declared" && !f.evidence.is_empty()
    }) {
        let e = &f.evidence[0];
        owners
            .entry((&f.repo, &e.file.commit, &e.file.config, &f.object))
            .or_insert_with(BTreeSet::new)
            .insert(f);
    }
    let mut supplied = Vec::new();
    let mut reads = BTreeSet::new();
    let mut demands = Vec::new();
    for row in facts
        .iter()
        .chain(&derived_ports)
        .filter(|r| r.stage == "AR04" && !r.evidence.is_empty())
    {
        match row.kind.as_str() {
            "demand" => demands.push(row),
            "offer" => {
                supplied.push(row);
                for probe in probes(row) {
                    offers.entry(probe).or_default().push(row);
                }
            }
            _ => {}
        }
    }
    for rows in offers.values_mut() {
        rows.sort_unstable();
        rows.dedup();
    }
    // Negative and truncated probes hash the *whole* sorted support set so
    // insertion of a new provider invalidates a previous single result.
    let hashes: BTreeMap<_, _> = offers.iter().map(|(k, v)| (k, digest(v))).collect();
    const LIMIT: usize = 8;
    for d in demands {
        let keys = probes(d);
        let read = digest(&(
            VERSION,
            &keys,
            keys.iter().map(|k| hashes.get(k)).collect::<Vec<_>>(),
        ));
        let mut hits = BTreeSet::new();
        let mut truncated = false;
        let mut count = 0;
        for key in &keys {
            reads.insert(key.clone());
            if let Some(bucket) = offers.get(key) {
                count += bucket.len();
                for &o in bucket.iter().take(LIMIT + 1) {
                    if d.subject == o.subject && d.repo == o.repo && d.evidence == o.evidence {
                        continue;
                    }
                    if hits.len() < LIMIT {
                        hits.insert(o);
                    } else if !hits.contains(o) {
                        truncated = true;
                        break;
                    }
                }
                truncated |= bucket.len() > LIMIT + 1;
            }
        }
        if hits.is_empty() {
            out.push(unmatched(
                d,
                &read,
                if keys.is_empty() {
                    "dynamic-or-missing-key"
                } else {
                    "no-indexed-provider"
                },
            ));
        } else {
            let n = hits.len();
            for o in hits {
                let mut edge = fact_pair(d, o, &read, n, truncated);
                if truncated {
                    edge.attrs
                        .insert("posting_count_upper_bound".into(), count.to_string());
                    edge.attrs.insert("resume_after_rank".into(), n.to_string());
                }
                for (side, row) in [("demand", d), ("offer", o)] {
                    let f = &row.evidence[0].file;
                    if row.subject != f.path {
                        continue;
                    }
                    let Some(group) = owners.get(&(&f.repo, &f.commit, &f.config, &f.path)) else {
                        continue;
                    };
                    if group.len() == 1 {
                        let owner = group.first().unwrap();
                        edge.attrs.insert(format!("{side}_member"), owner.id());
                        edge.evidence.extend(owner.evidence.iter().cloned());
                        if side == "demand" {
                            edge.subject.clone_from(&owner.subject);
                        } else {
                            edge.object.clone_from(&owner.subject);
                        }
                        if !owner.condition.is_empty() {
                            edge.condition
                                .push_str(&format!(" && {side}_member({})", owner.condition));
                        }
                    } else {
                        edge.attrs
                            .insert(format!("{side}_owner_alternatives"), digest(group));
                    }
                }
                out.push(edge);
            }
        }
    }
    for row in supplied {
        if probes(row).iter().any(|k| reads.contains(k)) {
            continue;
        }
        out.push(unmatched(
            row,
            &digest(&(VERSION, probes(row))),
            "no-indexed-demand",
        ));
    }
    out.extend(derived_ports);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn observe(files: &[(&str, &str, &str)]) -> Vec<Fact> {
        let mut facts = Vec::new();
        for (repo, path, text) in files {
            let f = File {
                repo: repo.to_string(),
                path: path.to_string(),
                commit: "rev".into(),
                config: "static".into(),
            };
            super::super::components::scan(&f, text, &mut facts);
            scan(&f, text, &mut facts);
            for fact in &facts {
                for e in &fact.evidence {
                    if e.file == f {
                        assert_eq!(text.get(e.start..e.end), Some(e.text.as_str()));
                    }
                }
            }
        }
        let mut derived = Vec::new();
        super::super::components::resolve(&facts, &mut derived);
        facts.extend(derived);
        let mut out = Vec::new();
        resolve(&facts, &mut out);
        out.sort();
        out
    }
    #[test]
    fn addresses_are_not_executions() {
        let src = (
            "one",
            "r/a.cmake",
            "add_custom_target(run COMMAND tool --x -DFAST=1)",
        );
        let offer = (
            "two",
            "z/b.cmake",
            "add_executable(tool t.c)\noption(FAST \"toggle\" OFF)",
        );
        let a = observe(&[src]);
        assert!(a
            .iter()
            .any(|f| f.kind == "open_port" && f.object == "tool"));
        let b = observe(&[src, offer]);
        assert_eq!(b, observe(&[offer, src]));
        assert_eq!(
            b.iter()
                .filter(|r| r.kind == "contract"
                    && r.status == "candidate"
                    && r.target_repo == "two")
                .count(),
            2
        );
        let c = observe(&[src, offer, ("three", "c.cmake", offer.2)]);
        let first = |v: &[Fact]| {
            v.iter()
                .find(|r| r.target_repo == "two" && attr(r, "resource_key") == "tool")
                .unwrap()
                .attrs["bucket"]
                .clone()
        };
        assert_ne!(first(&b), first(&c));
        assert!(!c.iter().any(|f| f.status == "verified"));
    }
    #[test]
    fn per_direction_domain_and_order() {
        let demand = Domain::from([("x".into(), BTreeSet::from(["ok".into()]))]);
        let mut offer = demand.clone();
        assert_eq!(finite_contract(&demand, &offer, true), Verdict::Compatible);
        offer.get_mut("x").unwrap().insert("trap".into());
        assert_eq!(
            finite_contract(&demand, &offer, true),
            Verdict::Refused(vec!["x".into(), "trap".into()])
        );
        assert_eq!(finite_contract(&demand, &offer, false), Verdict::Unknown);
        assert_eq!(replay_ordered(&[None, Some(true)]).selected, None);
        assert_eq!(replay_ordered(&[Some(false), Some(true)]).selected, Some(1));
        assert_eq!(replay_ordered(&[Some(true), Some(true)]).reads, 1);
        let mut a = Interface::default();
        let mut b = Interface::default();
        a.send.insert((0, "".into()), vec![1]);
        a.send.insert((1, "msg".into()), vec![2]);
        assert_eq!(
            protocol(&a, &b, true, 8),
            Verdict::Refused(vec!["a:".into(), "a:msg".into()])
        );
        b.receive.insert((0, "msg".into()), vec![2]);
        assert_eq!(protocol(&a, &b, true, 1), Verdict::Unknown);
        assert_eq!(protocol(&a, &b, true, 8), Verdict::Compatible);
    }
    #[test]
    fn symbolic_abi_witness_is_not_linkage() {
        let rows = observe(&[
            ("x", "a.cj", "foreign {\n func eq(n: UInt32): Int32\n}\n"),
            (
                "y",
                "b.cpp",
                "extern \"C\" int32_t eq(uint32_t n) { return 0; }",
            ),
        ]);
        assert!(rows.iter().any(|f| f.kind == "contract"
            && f.status == "candidate"
            && attr(f, "compatibility") == "scalar-shape-only"));
        assert_eq!(
            signature("foreign func p(v: Int64): UInt8", "p", true),
            Some("(i64)->u8".into())
        );
        assert_eq!(signature("uint8_t p(int64_t *x)", "p", false), None);
    }
    #[test]
    fn schema_and_script_candidates() {
        let rows = observe(&[
            ("x", "dir/a.proto", "package a;\nmessage M {}"),
            ("y", "b.proto", "package a;\nrpc F(M) returns (N);"),
            ("one", "b.py", "os.environ['SCHEMA'] = 'n'"),
            ("two", "z.sh", "tool ${SCHEMA}"),
        ]);
        for key in ["a.M", "SCHEMA"] {
            assert!(rows.iter().any(|f| f.kind == "contract"
                && attr(f, "resource_key") == key
                && f.status == "candidate"));
        }
    }

    #[test]
    fn instructions_are_not_executions_and_negative_probes_reopen() {
        let doc=("doc","a.md","## Steps\n```bash\npython3 driver.py package\n```\n```cpp\nA value must be invalid.\n```\n");
        let src = (
            "tools",
            "sub/driver.py",
            "if __name__ == '__main__':\n    parser.add_parser('package')",
        );
        let a = observe(&[doc, src]);
        assert!(a.iter().any(|r| r.kind == "contract"
            && attr(r, "scope") == "documented-step-candidate-only"
            && r.status == "candidate"));
        assert!(!a.iter().any(|r| attr(r, "resource_kind") == "requirement"));
    }
    #[test]
    fn qualified_import_preserves_owner_sources() {
        let rows = observe(&[
            (
                "a",
                "api/base.cj",
                "package demo.codec\npublic class Chunk {}",
            ),
            ("b", "bin/app.cj", "package tiny\nimport demo.codec.Chunk"),
        ]);
        assert!(rows.iter().any(|r| r.kind == "contract"
            && r.status == "candidate"
            && attr(r, "scope") == "qualified-import-and-public-declaration"
            && !attr(r, "offer_member").is_empty()));
    }
    #[test]
    fn declarations_in_opposite_branches_stay_separate() {
        let rows=observe(&[("one","a.cmake","if(FLAG)\nadd_executable(tool f.cc)\nelse()\nadd_custom_target(copy COMMAND tool)\nendif()")]);
        assert!(rows
            .iter()
            .any(|f| f.kind == "contract" && f.status == "excluded"));
    }

    #[test]
    fn ordered_search_has_a_guarded_origin_not_a_selected_binary() {
        let mut rows = Vec::new();
        let f = File {
            repo: "caller".into(),
            path: "test.cmake".into(),
            ..File::default()
        };
        scan(
            &f,
            r#"find_program(X NAMES a b HINTS bin)
add_custom_target(launch COMMAND ${X} --run)
unset(X)
add_custom_target(next COMMAND ${X} --run)"#,
            &mut rows,
        );
        let found: Vec<_> = rows
            .iter()
            .filter(|r| attr(r, "role") == "indirect-command")
            .collect();
        assert_eq!(found.len(), 2);
        assert!(found
            .iter()
            .all(|r| r.evidence.len() == 2 && r.status == "candidate"));
        assert!(rows
            .iter()
            .any(|r| attr(r, "name_ordinal") == "1" && attr(r, "selection") == "unknown"));
    }
}
