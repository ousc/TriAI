//! AR02 static boundary adapters. A declared target is not a configured
//! build, a logical component, or proof of delivery. R05 alone loses the
//! declaration site and install intent (two builds can use identical inputs).
//! Read source commands, their guards, source lookups including misses, and
//! overlapping owner buckets. Replay from the same immutable file inventory.
use super::{Evidence, Fact, File, digest};
use std::collections::{BTreeMap, BTreeSet};

pub const VERSION: &str = "ar02/static-boundaries/1";
#[derive(Debug, Clone, Default)]
pub struct Command {
    pub name: String,
    pub args: Vec<String>,
    pub start: usize,
    pub end: usize,
    pub condition: String,
    guards: Vec<(usize, usize)>,
    spans: Vec<(usize, usize)>,
    deferred: bool,
}
#[derive(Default)]
struct Frame {
    tests: Vec<String>,
    otherwise: bool,
    marks: Vec<(usize, usize)>,
    deferred: bool,
}
fn bracket(bytes: &[u8], i: usize) -> Option<(usize, usize, usize)> {
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let mut p = i + 1;
    while bytes.get(p) == Some(&b'=') {
        p += 1
    }
    if bytes.get(p) != Some(&b'[') {
        return None;
    }
    let n = p - i + 1;
    let mut end = p + 1;
    while end < bytes.len() {
        if bytes[end] == b']'
            && bytes.get(end + n - 1) == Some(&b']')
            && bytes[end + 1..end + n - 1].iter().all(|&b| b == b'=')
        {
            return Some((p + 1, end, end + n));
        }
        end += 1;
    }
    Some((p + 1, end, end))
}
fn skip(data: &[u8], p: &mut usize) {
    loop {
        while data.get(*p).is_some_and(u8::is_ascii_whitespace) {
            *p += 1
        }
        if data.get(*p) != Some(&b'#') {
            return;
        }
        if let Some((_, _, e)) = bracket(data, *p + 1) {
            *p = e
        } else {
            while *p < data.len() && data[*p] != b'\n' {
                *p += 1
            }
        }
    }
}
/// Lex only top-level invocations. Comments, quoted/bracket arguments and
/// nested parentheses never create commands. No configure-time code runs.
pub fn cmake(text: &str) -> Vec<Command> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut out = vec![];
    let mut frames: Vec<Frame> = vec![];
    while i < b.len() {
        skip(b, &mut i);
        let start = i;
        while b
            .get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            i += 1
        }
        if i == start {
            break;
        }
        let name = text[start..i].to_ascii_lowercase();
        skip(b, &mut i);
        if b.get(i) != Some(&b'(') {
            break;
        }
        i += 1;
        let mut cmd = Command {
            name,
            start,
            ..Default::default()
        };
        let mut depth = 1;
        while i < b.len() {
            skip(b, &mut i);
            if i >= b.len() {
                break;
            }
            let lo = i;
            let (a, z) = if let Some((a, z, next)) = bracket(b, i) {
                i = next;
                (a, z)
            } else if b[i] == b'"' {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' && i + 1 < b.len() {
                        2
                    } else {
                        1
                    };
                }
                if i == b.len() {
                    break;
                }
                i += 1;
                (lo + 1, i - 1)
            } else if b[i] == b')' || b[i] == b'(' {
                if b[i] == b')' {
                    depth -= 1
                } else {
                    depth += 1
                }
                i += 1;
                if depth == 0 {
                    break;
                }
                (lo, i)
            } else {
                while i < b.len()
                    && !b[i].is_ascii_whitespace()
                    && !matches!(b[i], b'(' | b')' | b'#')
                {
                    i += if b[i] == b'\\' && i + 1 < b.len() {
                        2
                    } else {
                        1
                    };
                }
                (lo, i)
            };
            cmd.args.push(text[a..z].into());
            cmd.spans.push((lo, i));
        }
        if depth != 0 {
            break;
        }
        cmd.end = i;
        let kind = cmd.name.as_str();
        let mark = (start, i);
        match kind {
            "if" | "function" | "macro" | "foreach" | "while" | "block" => {
                if frames.len() >= 64 {
                    break;
                }
                let deferred = kind != "if";
                let expr = if deferred {
                    text[start..i].into()
                } else {
                    cmd.args.join(" ")
                };
                frames.push(Frame {
                    tests: vec![expr],
                    marks: vec![mark],
                    deferred,
                    ..Default::default()
                });
            }
            "elseif" | "else" => {
                let Some(frame) = frames.last_mut() else {
                    break;
                };
                if frame.otherwise || frame.marks.len() >= 64 {
                    break;
                }
                frame.marks.push(mark);
                if kind == "else" {
                    frame.otherwise = true
                } else {
                    frame.tests.push(cmd.args.join(" "))
                }
            }
            "endif" | "endfunction" | "endmacro" | "endforeach" | "endwhile" | "endblock" => {
                if frames.pop().is_none() {
                    break;
                }
            }
            _ => {}
        }
        let mut parts = vec![];
        for f in &frames {
            cmd.deferred |= f.deferred;
            cmd.guards.extend_from_slice(&f.marks);
            for (j, t) in f.tests.iter().enumerate() {
                parts.push(if f.otherwise || j + 1 < f.tests.len() {
                    format!("!({t})")
                } else {
                    format!("({t})")
                });
            }
        }
        cmd.condition = parts.join(" && ");
        out.push(cmd);
    }
    out
}
fn dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}
fn relative(root: &str, path: &str) -> Option<String> {
    let path = path
        .strip_prefix("${CMAKE_CURRENT_SOURCE_DIR}/")
        .or_else(|| path.strip_prefix("${CMAKE_CURRENT_LIST_DIR}/"))
        .unwrap_or(path);
    if path.starts_with('/') || path.contains(['$', '\\', ':', ';', '*', '?']) || path.is_empty() {
        return None;
    }
    let mut parts = root
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
fn fact(ev: &Evidence, kind: &str, subject: &str, object: &str) -> Fact {
    Fact {
        stage: "AR02".into(),
        repo: ev.file.repo.clone(),
        kind: kind.into(),
        subject: subject.into(),
        object: object.into(),
        status: "declared".into(),
        evidence: vec![ev.clone()],
        attrs: BTreeMap::from([
            ("rule".into(), VERSION.into()),
            ("root".into(), dir(&ev.file.path).into()),
        ]),
        ..Default::default()
    }
}
fn open(f: &mut Fact, reason: &str) {
    f.status = "unknown".into();
    f.gap = reason.into();
}
fn tag(f: &mut Fact, key: &str, value: &str) {
    f.attrs.insert(key.into(), value.into());
}
fn component(ev: &Evidence, kind: &str, name: &str, condition: &str) -> Fact {
    let id = format!(
        "{}:{}",
        kind,
        digest(&(
            &ev.file.repo,
            &ev.file.path,
            &ev.file.config,
            ev.start,
            name,
            kind,
            condition
        ))
    );
    let mut f = fact(ev, "component", &id, name);
    f.condition = condition.into();
    tag(&mut f, "kind", kind);
    tag(&mut f, "target", name);
    f
}
fn literal(s: &str) -> bool {
    !s.is_empty() && !s.contains(['$', ';', '\\', '\n', '\r'])
}
fn follow(base: &Fact, kind: &str, obj: &str) -> Fact {
    let mut f = base.clone();
    f.kind = kind.into();
    f.object = obj.into();
    f
}
fn field<'a>(a: &'a [String], key: &str) -> Option<&'a str> {
    a.windows(2).find(|w| w[0] == key).map(|w| w[1].as_str())
}
fn compile(file: &File, s: &str, out: &mut Vec<Fact>) {
    let cmds = cmake(s);
    let lines = s.match_indices('\n').map(|(i, _)| i).collect::<Vec<_>>();
    let ev = |a: usize, b: usize| Evidence {
        file: file.clone(),
        start: a,
        end: b,
        line: 1 + lines.partition_point(|i| *i < a),
        text: s[a..b].into(),
    };
    let mut vars: BTreeMap<&str, Vec<(String, usize, usize)>> = BTreeMap::new();
    let mut ids: BTreeMap<&str, Vec<(&str, String)>> = BTreeMap::new();
    for c in &cmds {
        let Some(label) = c.args.first().map(String::as_str) else {
            continue;
        };
        let a = &c.args;
        let op = c.name.as_str();
        let scope = c.condition.as_str();
        if matches!(op, "set" | "unset" | "list" | "option") {
            let var = if op == "list" {
                a.get(1).map_or("", String::as_str)
            } else {
                label
            };
            vars.remove(var);
            if op == "set"
                && scope.is_empty()
                && !a
                    .iter()
                    .any(|s| matches!(s.as_str(), "CACHE" | "PARENT_SCOPE"))
                && a.len() < 512
            {
                let values = a[1..]
                    .iter()
                    .zip(&c.spans[1..])
                    .map(|(v, &(lo, hi))| (v.clone(), lo, hi))
                    .collect();
                vars.insert(var, values);
            }
            continue;
        }
        let kind = match op {
            "project" => "project",
            "add_library" => "library",
            "add_executable" => "executable",
            "add_custom_target" => "custom",
            "target_sources"
            | "add_dependencies"
            | "target_link_libraries"
            | "install"
            | "export"
            | "add_custom_command"
            | "configure_file"
            | "add_subdirectory" => "",
            _ => continue,
        };
        let whole = if c.end - c.start <= 1536 {
            ev(c.start, c.end)
        } else {
            ev(c.start, c.spans[0].1)
        };
        let base = |target: &str| {
            let mut f = component(&whole, kind, target, scope);
            tag(&mut f, "command", op);
            f.evidence.extend(c.guards.iter().map(|&(a, b)| ev(a, b)));
            if c.deferred || !literal(target) {
                open(&mut f, "unevaluated expansion or deferred invocation")
            }
            if kind.is_empty() {
                f.subject = target.into();
                if let Some(choices) = ids.get(target) {
                    let applicable = choices
                        .iter()
                        .filter(|(test, _)| {
                            test.is_empty()
                                || *test == scope
                                || scope
                                    .strip_prefix(*test)
                                    .is_some_and(|x| x.starts_with(" && "))
                        })
                        .collect::<Vec<_>>();
                    if let [(_, id)] = applicable.as_slice() {
                        f.subject = id.clone();
                        tag(&mut f, "binding", "same-declaration-scope")
                    }
                }
            }
            f
        };
        let item = |f: &Fact, relation: &str, value: &str, n: usize| {
            let mut x = follow(f, relation, value);
            if whole.end < c.end
                && let Some(&(a, b)) = c.spans.get(n)
            {
                x.evidence.push(ev(a, b))
            }
            x
        };
        if matches!(op, "install" | "export") {
            let targets = label == "TARGETS";
            let start = if targets || matches!(label, "FILES" | "PROGRAMS" | "DIRECTORY" | "EXPORT")
            {
                1
            } else {
                continue;
            };
            for (i, v) in a.iter().enumerate().skip(start) {
                if matches!(
                    v.as_str(),
                    "DESTINATION"
                        | "EXPORT"
                        | "INCLUDES"
                        | "COMPONENT"
                        | "CONFIGURATIONS"
                        | "LIBRARY"
                        | "RUNTIME"
                        | "ARCHIVE"
                        | "PUBLIC_HEADER"
                        | "PRIVATE_HEADER"
                        | "OBJECTS"
                        | "FILE_SET"
                        | "FRAMEWORK"
                        | "RESOURCE"
                        | "BUNDLE"
                        | "NAMESPACE"
                        | "FILE"
                        | "OPTIONAL"
                        | "PERMISSIONS"
                        | "RENAME"
                        | "EXCLUDE_FROM_ALL"
                        | "NAMELINK_ONLY"
                        | "NAMELINK_SKIP"
                        | "RUNTIME_DEPENDENCIES"
                ) {
                    break;
                }
                let mut x = item(&base(v), op, v, i);
                tag(&mut x, "mode", label);
                for (k, key) in [
                    ("DESTINATION", "destination"),
                    ("COMPONENT", "component"),
                    ("EXPORT", "export"),
                ] {
                    if let Some(value) = field(a, k) {
                        tag(&mut x, key, value)
                    }
                }
                if !targets {
                    x.subject = v.clone();
                    x.attrs.remove("binding");
                }
                out.push(x)
            }
            continue;
        }
        if op == "add_subdirectory" {
            let mut x = follow(&base(label), "subdirectory", label);
            if let Some(p) = relative(dir(&file.path), label) {
                x.object = p;
            } else {
                open(&mut x, "unbound subdirectory")
            }
            out.push(x);
            continue;
        }
        if matches!(op, "add_custom_command" | "configure_file") {
            let target = if op == "configure_file" {
                a.get(1).map(String::as_str)
            } else {
                field(a, "TARGET").or_else(|| field(a, "OUTPUT"))
            };
            if let Some(target) = target {
                let mut row = follow(&base(target), "generate", target);
                if op == "configure_file" {
                    tag(&mut row, "input", label)
                } else if label == "TARGET" {
                    row.kind = "target-action".into()
                }
                out.push(row)
            }
            continue;
        }
        let mut f = base(label);
        if !kind.is_empty() {
            if a.get(1).is_some_and(|v| v == "ALIAS") {
                if let Some(alias) = a.get(2) {
                    out.push(item(&f, "alias", alias, 2))
                }
                continue;
            }
            if a.iter().skip(1).take(2).any(|v| v == "IMPORTED") {
                tag(&mut f, "kind", "imported");
                out.push(f);
                continue;
            }
            if let Some(mode) = a.get(1).filter(|v| {
                matches!(
                    v.as_str(),
                    "STATIC" | "SHARED" | "MODULE" | "OBJECT" | "INTERFACE"
                )
            }) {
                tag(&mut f, "mode", mode);
            }
            if literal(label) && !c.deferred && kind != "project" {
                ids.entry(label)
                    .or_default()
                    .push((scope, f.subject.clone()));
            }
            out.push(f.clone());
            if matches!(kind, "project" | "custom") {
                continue;
            }
        }
        let mut visibility = "implicit";
        for (i, word) in a.iter().enumerate().skip(1) {
            match word.as_str() {
                "PRIVATE" | "PUBLIC" | "INTERFACE" if kind.is_empty() => {
                    visibility = word;
                    continue;
                }
                "STATIC" | "MODULE" | "SHARED" | "OBJECT" | "INTERFACE" | "EXCLUDE_FROM_ALL"
                | "WIN32" | "MACOSX_BUNDLE"
                    if !kind.is_empty() =>
                {
                    continue;
                }
                "FILE_SET" => {
                    let mut x = item(&f, "member-expression", word, i);
                    open(&mut x, "file-set expansion required");
                    out.push(x);
                    break;
                }
                _ => {}
            }
            if matches!(op, "target_link_libraries" | "add_dependencies") {
                if matches!(word.as_str(), "debug" | "optimized" | "general") {
                    continue;
                }
                let mut x = item(
                    &f,
                    if op == "add_dependencies" {
                        "order"
                    } else {
                        "link"
                    },
                    word,
                    i,
                );
                tag(&mut x, "visibility", visibility);
                if !literal(word) {
                    open(&mut x, "unevaluated dependency")
                }
                if matches!(a[i - 1].as_str(), "debug" | "optimized") {
                    tag(&mut x, "configuration", &a[i - 1])
                }
                out.push(x);
                continue;
            }
            let expanded = word
                .strip_prefix("${")
                .and_then(|v| v.strip_suffix('}'))
                .and_then(|v| vars.get(v));
            let single = [(word.clone(), c.spans[i].0, c.spans[i].1)];
            let values = expanded.map_or(single.as_slice(), Vec::as_slice);
            for (v, left, right) in values {
                let mut x = item(&f, "member", v, i);
                if expanded.is_some() {
                    x.evidence.push(ev(*left, *right));
                    x.status = "candidate".into();
                    x.gap = "assignment visibility requires configuration".into();
                }
                if let Some(other) = v
                    .strip_prefix("$<TARGET_OBJECTS:")
                    .and_then(|v| v.strip_suffix('>'))
                {
                    x.kind = "object-input".into();
                    x.object = other.into();
                    if !literal(other) {
                        open(&mut x, "dynamic object expression")
                    }
                } else if let Some(path) = relative(dir(&file.path), v) {
                    x.object = path;
                    tag(
                        &mut x,
                        "role",
                        if visibility == "INTERFACE" {
                            "interface"
                        } else {
                            "source"
                        },
                    );
                    tag(&mut x, "visibility", visibility);
                    if kind.is_empty() && x.subject == label {
                        open(&mut x, "unbound target declaration")
                    }
                } else {
                    x.kind = "member-expression".into();
                    open(&mut x, "unresolved source expansion")
                }
                out.push(x);
            }
        }
    }
}

/// A package declaration establishes lexical containment only. Namespace
/// reopening, macro substitutions and package-root lookup remain candidates.
fn lexical(file: &File, s: &str, out: &mut Vec<Fact>) {
    let ext = file.path.rsplit('.').next().unwrap_or("");
    let (word, kind) = match ext {
        "cj" | "go" | "java" | "kt" | "scala" | "proto" => ("package", "package"),
        "cpp" | "cc" | "cxx" | "h" | "hpp" | "cs" => ("namespace", "namespace"),
        "rs" => ("mod", "module"),
        _ => return,
    };
    let mut comment = false;
    let mut start = 0;
    for line in s.split_inclusive('\n').take(180) {
        if start > 8192 {
            break;
        }
        let mut text = line.trim_start();
        let off = start;
        start += line.len();
        loop {
            if comment {
                if let Some((_, rest)) = text.split_once("*/") {
                    comment = false;
                    text = rest.trim_start();
                } else {
                    text = "";
                    break;
                }
            }
            if let Some(rest) = text.strip_prefix("/*") {
                comment = true;
                text = rest;
                continue;
            }
            break;
        }
        if text.is_empty() || text.starts_with("//") || text.starts_with('#') {
            continue;
        }
        let Some(body) = text
            .strip_prefix(word)
            .or_else(|| text.strip_prefix("pub ").and_then(|s| s.strip_prefix(word)))
        else {
            if kind == "package" {
                break;
            }
            continue;
        };
        if !body.starts_with(char::is_whitespace) {
            continue;
        }
        let name = body
            .trim_start()
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '_' | ':'))
            .next()
            .unwrap_or("");
        if name.is_empty() || name.len() > 255 {
            continue;
        }
        let a = off + line.len() - text.len();
        let e = Evidence::at(
            file,
            s,
            a,
            a + text.len() - body.trim_start().len() + name.len(),
        );
        let mut row = fact(&e, "member", "", &file.path);
        row.subject = format!(
            "{kind}:{}",
            digest(&(&file.repo, &file.config, dir(&file.path), kind, name))
        );
        tag(&mut row, "role", kind);
        tag(&mut row, "target", name);
        if kind != "package" {
            row.status = "candidate".into();
            row.gap = "lexical boundary only; scope and configuration unresolved".into();
        }
        out.push(row);
        break;
    }
}
pub fn scan(file: &File, source: &str, out: &mut Vec<Fact>) {
    let leaf = file.path.rsplit('/').next().unwrap_or("");
    if leaf == "CMakeLists.txt" || leaf.ends_with(".cmake") {
        compile(file, source, out);
        return;
    }
    lexical(file, source, out);
}
pub fn resolve(facts: &[Fact], out: &mut Vec<Fact>) {
    residual(facts, out);
    let mut scope = BTreeMap::new();
    let mut owners: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    for f in facts
        .iter()
        .filter(|f| f.stage == "AR02" && f.kind == "member")
    {
        let Some(e) = f.evidence.first() else {
            continue;
        };
        let role = f.attrs.get("role").map(String::as_str).unwrap_or("");
        if matches!(role, "package" | "namespace" | "module") {
            scope
                .entry((&f.subject, &e.file.commit))
                .and_modify(|v: &mut &Fact| {
                    if f < *v {
                        *v = f
                    }
                })
                .or_insert(f);
        } else if f.status == "declared" {
            owners
                .entry((
                    &f.repo,
                    &e.file.commit,
                    &e.file.config,
                    &f.object,
                    &f.condition,
                ))
                .or_default()
                .insert(&f.subject, f);
        }
    }
    for (_, f) in scope {
        let mut row = follow(f, "component", &f.attrs["target"]);
        tag(&mut row, "kind", &f.attrs["role"]);
        out.push(row);
    }
    for ((_, _, _, path, _), group) in owners {
        if group.len() < 2 {
            continue;
        }
        let mut row = follow(group.values().next().unwrap(), "shared", path);
        row.evidence = group
            .values()
            .flat_map(|f| f.evidence.iter().cloned())
            .collect();
        row.attrs.insert(
            "owners".into(),
            serde_json::to_string(&group.keys().collect::<Vec<_>>()).unwrap(),
        );
        tag(
            &mut row,
            "scope",
            "same declared condition; simultaneous compilation unproven",
        );
        out.push(row);
    }
}
pub fn inventory(facts: &[Fact], files: &[File], out: &mut Vec<Fact>) {
    let catalog = files
        .iter()
        .map(|f| (&f.repo, &f.commit, &f.config, &f.path))
        .collect::<BTreeSet<_>>();
    let mut used = BTreeSet::new();
    for x in facts
        .iter()
        .filter(|x| x.stage == "AR02" && x.kind == "member" && x.status == "declared")
    {
        let Some(e) = x.evidence.first() else {
            continue;
        };
        let key = (&x.repo, &e.file.commit, &e.file.config, &x.object);
        if catalog.contains(&key) {
            used.insert(key);
        } else {
            let mut row = follow(x, "missing-input", &x.object);
            open(
                &mut row,
                "not captured at this revision; generated or external source possible",
            );
            out.push(row)
        }
    }
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for key in catalog.difference(&used) {
        groups
            .entry((
                key.0,
                key.1,
                key.2,
                key.3.split_once('/').map_or("", |p| p.0),
            ))
            .or_default()
            .push(key.3);
    }
    for ((repo, rev, cfg, root), paths) in groups {
        for paths in paths.chunks(256) {
            let mut row = Fact {
                stage: "AR02".into(),
                kind: "unassigned".into(),
                repo: repo.clone(),
                subject: root.into(),
                object: paths.len().to_string(),
                status: "unknown".into(),
                gap: "no declared membership in scanned adapters".into(),
                ..Default::default()
            };
            tag(&mut row, "rule", VERSION);
            tag(&mut row, "revision", rev);
            tag(&mut row, "configuration", cfg);
            tag(&mut row, "paths", &serde_json::to_string(&paths).unwrap());
            out.push(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn build(text: &str) -> Vec<Fact> {
        let mut facts = vec![];
        let f = File {
            repo: "r".into(),
            path: "root/CMakeLists.txt".into(),
            ..Default::default()
        };
        scan(&f, text, &mut facts);
        let mut more = vec![];
        resolve(&facts, &mut more);
        facts.extend(more);
        for e in facts.iter().flat_map(|f| &f.evidence) {
            assert_eq!(e.text, text[e.start..e.end]);
            assert_eq!(e.line, text[..e.start].matches('\n').count() + 1);
        }
        facts
    }
    #[test]
    fn shared_inputs_and_separate_target_relationships() {
        let rows = build(
            "project(domain)\nadd_library(a STATIC x.cc)\nadd_executable(b x.cc)\nadd_dependencies(b a)\ntarget_link_libraries(b PRIVATE a)\ninstall(TARGETS b DESTINATION bin)",
        );
        let id = &rows
            .iter()
            .find(|r| r.kind == "component" && r.object == "b")
            .unwrap()
            .subject;
        assert!(
            rows.iter()
                .any(|f| f.kind == "shared" && f.object == "root/x.cc" && f.evidence.len() == 2)
        );
        for kind in ["order", "link", "install"] {
            assert!(rows.iter().any(|r| r.kind == kind && r.subject == *id));
        }
        assert!(!rows.iter().any(|f| f.status == "verified"));
    }
    #[test]
    fn conditions_and_deferred_commands() {
        let rows = build(
            "#[=[add_library(fake x.c)]=]\nif(A)\nadd_library(k ${CMAKE_CURRENT_SOURCE_DIR}/x.c)\nelseif(B)\nadd_library(k y.c)\nelse()\nadd_library(k z.c)\nendif()\nfunction(f)\nadd_library(p zz.c)\nendfunction()",
        );
        let members = rows
            .iter()
            .filter(|r| r.kind == "member" && r.status == "declared")
            .collect::<Vec<_>>();
        assert_eq!(members.len(), 3);
        assert_eq!(members[0].object, "root/x.c");
        assert_eq!(members[1].condition, "!(A) && (B)");
        assert_eq!(members[2].condition, "!(A) && !(B)");
        assert_ne!(members[0].subject, members[1].subject);
        assert!(
            rows.iter()
                .any(|f| f.object == "p" && f.status == "unknown")
        );
        assert!(
            !rows
                .iter()
                .any(|f| f.object == "fake" || f.kind == "shared")
        );
    }
    #[test]
    fn revisions_and_no_implicit_directory_ownership() {
        let f = File {
            repo: "r".into(),
            path: "code/unit.cj".into(),
            commit: "one".into(),
            ..Default::default()
        };
        let mut files = vec![f.clone()];
        files.push(File {
            path: "code/file.cc".into(),
            ..f.clone()
        });
        let mut facts = vec![];
        scan(&f, "/* package fake */\npackage api.core\n", &mut facts);
        assert_eq!(facts[0].attrs["target"], "api.core");
        let mut more = vec![];
        inventory(&facts, &files, &mut more);
        assert_eq!(more.len(), 1);
        assert_eq!(more[0].attrs["paths"], r#"["code/file.cc"]"#);
        files[0].commit = "two".into();
        more.clear();
        inventory(&facts, &files, &mut more);
        assert!(more.iter().any(|r| r.kind == "missing-input"));
    }
}

/// Stream only (target, file) pairs that have a common targetUnit/memberOf
/// witness. The native rule engine rechecks buildPath, validTarget and *all*
/// configuration flags. The package must already be admitted by the host.
/// Keep native IDs; joining a display name or path alone would fuse variants.
pub fn r05_members(
    base: &triai_core::package::Package,
    budget: usize,
) -> Result<
    BTreeSet<(triai_core::package::Nat, triai_core::package::Nat)>,
    triai_core::interpreter::EvalError,
> {
    use triai_core::{
        interpreter::{EvalError, Evaluator},
        plan::Plan,
    };
    let plan = Plan::embedded().map_err(|_| EvalError::InvalidRule)?;
    let evaluator = Evaluator::new(&plan, &base.ids, &base.rows, budget)?;
    let mut targets = BTreeMap::<_, BTreeSet<_>>::new();
    for (name, values) in &base.rows {
        if let ("targetUnit", [target, unit]) = (name.as_str(), values.as_slice()) {
            targets.entry(unit).or_default().insert(target);
        }
    }
    let mut checked = BTreeSet::new();
    let mut accepted = BTreeSet::new();
    for (name, values) in &base.rows {
        if let ("memberOf", [unit, file]) = (name.as_str(), values.as_slice()) {
            for &target in targets.get(unit).into_iter().flatten() {
                if checked.insert((target, file)) {
                    if checked.len() > budget {
                        return Err(EvalError::Budget);
                    }
                    if evaluator.member("R05", &[target.clone(), file.clone()])? {
                        accepted.insert((target.clone(), file.clone()));
                    }
                }
            }
        }
    }
    Ok(accepted)
}

// Input adapters preserve the two endpoint file occurrences as the first
// two witnesses. A bound use is a graph edge; interfaces and explicit
// package bindings are independent anchor votes only. In particular,
// potential calls and lexical namespace observations cannot close cycles.
fn residual(facts: &[Fact], out: &mut Vec<Fact>) {
    type Scope<'a> = (&'a str, &'a str, &'a str, &'a str);
    let mut partitions = BTreeMap::<Scope<'_>, Vec<&Fact>>::new();
    for f in facts.iter().filter(|f| {
        f.status == "verified"
            && matches!(
                f.kind.as_str(),
                "bound-use" | "export-match" | "package-binding"
            )
    }) {
        let [a, b, ..] = f.evidence.as_slice() else {
            continue;
        };
        if a.file.repo != b.file.repo
            || a.file.commit != b.file.commit
            || a.file.config != b.file.config
            || a.file.path != f.subject
            || b.file.path != f.object
            || a.file.repo != f.repo
        {
            continue;
        }
        partitions
            .entry((&f.repo, &a.file.commit, &a.file.config, &f.condition))
            .or_default()
            .push(f);
    }
    if partitions.is_empty() {
        return;
    }
    let mut fixed = BTreeMap::<Scope<'_>, BTreeMap<&str, Vec<&Fact>>>::new();
    for m in facts
        .iter()
        .filter(|m| m.kind == "member" && matches!(m.status.as_str(), "declared" | "verified"))
    {
        let Some(a) = m.evidence.first() else {
            continue;
        };
        let scope = (
            m.repo.as_str(),
            a.file.commit.as_str(),
            a.file.config.as_str(),
            m.condition.as_str(),
        );
        if partitions.contains_key(&scope) {
            fixed
                .entry(scope)
                .or_default()
                .entry(&m.object)
                .or_default()
                .push(m);
        }
    }
    for (scope, edges) in partitions {
        let anchors = fixed.remove(&scope).unwrap_or_default();
        let mut index = BTreeMap::new();
        for edge in &edges {
            for path in [&edge.subject, &edge.object] {
                if !anchors.contains_key(path.as_str()) {
                    let n = index.len();
                    index.entry(path.as_str()).or_insert(n);
                }
            }
        }
        let mut g = vec![vec![]; index.len()];
        let mut rev = g.clone();
        let mut incident = vec![Vec::new(); index.len()];
        for e in edges {
            match (index.get(e.subject.as_str()), index.get(e.object.as_str())) {
                (Some(&a), Some(&b)) if e.kind == "bound-use" => {
                    g[a].push(b);
                    rev[b].push(a);
                    incident[a].push(e);
                }
                (Some(&a), None) | (None, Some(&a)) => incident[a].push(e),
                _ => {}
            }
        }
        // Iterative Kosaraju keeps long header chains off the Rust stack.
        let mut seen = vec![false; g.len()];
        let mut order = vec![];
        for seed in 0..g.len() {
            if seen[seed] {
                continue;
            }
            let mut stack = vec![(seed, false)];
            while let Some((u, post)) = stack.pop() {
                if post {
                    order.push(u)
                } else if !std::mem::replace(&mut seen[u], true) {
                    stack.push((u, true));
                    stack.extend(g[u].iter().map(|&v| (v, false)));
                }
            }
        }
        let mut paths = vec![""; index.len()];
        for (&p, &id) in &index {
            paths[id] = p
        }
        while let Some(seed) = order.pop() {
            if !seen[seed] {
                continue;
            }
            let mut stack = vec![seed];
            let mut members = BTreeSet::new();
            while let Some(u) = stack.pop() {
                if !std::mem::replace(&mut seen[u], false) {
                    continue;
                }
                members.insert(paths[u]);
                stack.extend(&rev[u]);
            }
            let mut votes = BTreeMap::<&str, BTreeSet<&str>>::new();
            let mut proof = BTreeSet::new();
            for path in &members {
                for &e in &incident[index[path]] {
                    let other = if e.subject == *path {
                        e.object.as_str()
                    } else {
                        e.subject.as_str()
                    };
                    if let Some(rows) = anchors.get(other) {
                        for row in rows {
                            votes.entry(&e.kind).or_default().insert(&row.subject);
                            proof.extend(row.evidence.iter());
                        }
                    } else if e.kind != "bound-use" || !members.contains(other) {
                        continue;
                    }
                    proof.extend(e.evidence.iter());
                }
            }
            if proof.is_empty() {
                continue;
            }
            let choices = votes.values().flatten().copied().collect::<BTreeSet<_>>();
            let unique = votes.len() >= 2 && choices.len() == 1;
            let key = digest(&(scope.0, scope.2, scope.3, &members));
            let mut row = Fact {
                stage: "AR02".into(),
                kind: "residual".into(),
                subject: key,
                repo: scope.0.into(),
                condition: scope.3.into(),
                object: if unique {
                    choices.first().unwrap().to_string()
                } else {
                    String::new()
                },
                status: "candidate".into(),
                gap: if unique {
                    "inferred boundary only"
                } else if choices.len() > 1 {
                    "conflicting anchor votes"
                } else {
                    "insufficient independent signals"
                }
                .into(),
                evidence: proof.into_iter().cloned().collect(),
                ..Default::default()
            };
            tag(&mut row, "rule", VERSION);
            tag(&mut row, "paths", &serde_json::to_string(&members).unwrap());
            tag(&mut row, "signals", &serde_json::to_string(&votes).unwrap());
            out.push(row);
        }
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;
    #[test]
    fn r05_respects_configuration_and_budget() {
        use triai_core::package::{Nat, Package};
        let mut p = Package {
            schema: "triai/1".into(),
            release: "fixture".into(),
            parent: None,
            ids: (0..8).map(Nat::from).collect(),
            rows: vec![
                ("validTarget".into(), vec![2.into()]),
                ("targetUnit".into(), vec![2.into(), 3.into()]),
                ("memberOf".into(), vec![3.into(), 4.into()]),
                ("buildPath".into(), vec![3.into(), 4.into(), 5.into()]),
                ("requiresFlag".into(), vec![5.into(), 6.into(), 7.into()]),
            ],
            dictionary: vec![],
            sources: vec![],
            objects: vec![],
            approvals: vec![],
        };
        assert!(r05_members(&p, 0).is_err());
        assert!(r05_members(&p, 1_000_000).unwrap().is_empty());
        p.rows
            .push(("optionAt".into(), vec![2.into(), 6.into(), 7.into()]));
        assert_eq!(
            r05_members(&p, 1_000_000).unwrap(),
            BTreeSet::from([(2.into(), 4.into())])
        );
    }
    #[test]
    fn bound_cycles_need_two_independent_anchor_votes() {
        let at = |path: &str| {
            Evidence::at(
                &File {
                    repo: "r".into(),
                    path: path.into(),
                    commit: "v".into(),
                    config: "debug".into(),
                },
                "f",
                0,
                1,
            )
        };
        let edge = |source: &str, sink: &str, kind: &str| {
            let mut f = fact(&at(source), kind, source, sink);
            f.status = "verified".into();
            f.evidence.push(at(sink));
            f
        };
        let mut input = vec![
            fact(&at("declaration"), "member", "first", "lib"),
            edge("a", "b", "bound-use"),
            edge("b", "a", "bound-use"),
            edge("a", "lib", "bound-use"),
        ];
        let check = |facts: &[Fact]| {
            let mut out = vec![];
            resolve(facts, &mut out);
            out.retain(|row| row.kind == "residual");
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].status, "candidate");
            assert_eq!(out[0].attrs["paths"], r#"["a","b"]"#);
            out[0].object.clone()
        };
        assert_eq!(check(&input), "");
        input.push(edge("b", "lib", "export-match"));
        assert_eq!(check(&input), "first");
        input.push(fact(&at("other"), "member", "second", "lib"));
        assert_eq!(check(&input), "");
        input.reverse();
        assert_eq!(check(&input), "");
    }
}
