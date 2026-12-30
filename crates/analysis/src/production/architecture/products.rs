//! AR06. Installation rules alone cannot answer whether a file survives a
//! later removal. Replay the ordered writes of one static recipe at a time.
//! Recipe evidence is never upgraded to a configured or observed build.
//! Invalidate an entire recipe (including empty directory reads) when its
//! source changes, and rejoin AR02 components on every frozen projection.
//! USTAR is read as bytes, without extracting, resolving links or executing.
use super::{digest, Evidence, Fact, File};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const VERSION: &str = "ar06/recipe/1";
const LIMIT: usize = 16384;

fn fact(e: Evidence, kind: &str, subject: &str, object: &str, action: &str, facet: &str) -> Fact {
    let mut f = Fact {
        stage: "AR06".into(),
        kind: kind.into(),
        subject: subject.into(),
        object: object.into(),
        status: "candidate".into(),
        condition: e.file.config.clone(),
        repo: e.file.repo.clone(),
        gap: "static recipe; action execution and output inventory not observed".into(),
        evidence: vec![e],
        ..Fact::default()
    };
    for (k, v) in [("adapter", VERSION), ("action", action), ("facet", facet)] {
        f.attrs.insert(k.into(), v.into());
    }
    f
}
fn base(s: &str) -> &str {
    s.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}
fn join(a: &str, b: &str) -> String {
    if a.is_empty() || a == "." {
        b.to_string()
    } else {
        format!("{}/{}", a.trim_end_matches('/'), b)
    }
}
fn path(s: &str) -> &str {
    s.trim_start_matches("./").trim_end_matches('/')
}
fn inside<'a>(root: &str, name: &'a str) -> Option<&'a str> {
    if root == "." {
        return Some(name);
    }
    if name == root {
        Some("")
    } else {
        name.strip_prefix(root)?.strip_prefix('/')
    }
}
fn opaque(s: &str) -> bool {
    s.is_empty()
        || s.contains(['$', '*', '?', '{', '}', '[', ']', '|', ';', '&', '`', '\\'])
        || s.split('/').any(|x| x == "..")
}

/// Split literal command arguments. Balanced nested expressions remain opaque.
fn split(s: &str, comma: bool) -> Vec<String> {
    let mut args = Vec::new();
    let mut quote = None;
    let mut depth = 0usize;
    let mut word = String::new();
    for ch in s.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None
            } else {
                word.push(ch)
            }
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch)
        } else if ch == '#' {
            break;
        } else if depth == 0 && (if comma { ch == ',' } else { ch.is_whitespace() }) {
            if !word.trim().is_empty() {
                args.push(word.trim().to_string());
            }
            word.clear()
        } else {
            if ch == '(' {
                depth += 1
            }
            if ch == ')' {
                depth = depth.saturating_sub(1)
            }
            word.push(ch)
        }
    }
    if !word.trim().is_empty() {
        args.push(word.trim().to_string())
    }
    args
}

struct Recipe<'a> {
    file: &'a File,
    text: &'a str,
    start: usize,
    end: usize,
    line: usize,
    scope: String,
    facet: &'a str,
}
impl Recipe<'_> {
    fn action(&self, action: &str, source: &str, dest: &str) -> Fact {
        let e = Evidence {
            file: self.file.clone(),
            start: self.start,
            end: self.end,
            line: self.line,
            text: self.text[self.start..self.end].into(),
        };
        let mut f = fact(e, "product_action", source, dest, action, self.facet);
        f.attrs.insert("scope".into(), self.scope.clone());
        f.condition = format!("{} | {}", self.file.config, self.scope);
        if opaque(source) || opaque(dest) {
            f.attrs.insert("symbolic".into(), "true".into());
        }
        f
    }
    fn install(&self, args: &[String], out: &mut Vec<Fact>) {
        let Some(mode) = args.first() else { return };
        if !matches!(
            mode.as_str(),
            "TARGETS"
                | "FILES"
                | "PROGRAMS"
                | "DIRECTORY"
                | "EXPORT"
                | "IMPORTED_RUNTIME_ARTIFACTS"
        ) {
            return;
        }
        let stop = args
            .iter()
            .position(|a| {
                matches!(
                    a.as_str(),
                    "DESTINATION"
                        | "RUNTIME"
                        | "LIBRARY"
                        | "ARCHIVE"
                        | "EXPORT"
                        | "BUNDLE"
                        | "FRAMEWORK"
                        | "OBJECTS"
                        | "OPTIONAL"
                        | "PERMISSIONS"
                        | "COMPONENT"
                        | "CONFIGURATIONS"
                        | "FILE_SET"
                        | "TYPE"
                        | "PUBLIC_HEADER"
                        | "PRIVATE_HEADER"
                        | "INCLUDES"
                        | "NAMELINK_ONLY"
                        | "NAMELINK_SKIP"
                        | "EXCLUDE_FROM_ALL"
                        | "RENAME"
                ) && a != mode
            })
            .unwrap_or(args.len());
        let mut dests: Vec<_> = args
            .windows(2)
            .enumerate()
            .filter(|(_, v)| v[0] == "DESTINATION")
            .map(|(i, v)| (i, v[1].as_str()))
            .collect();
        if dests.is_empty() {
            dests.push((0, "<default install directory>"))
        }
        let rename = args
            .windows(2)
            .find(|v| v[0] == "RENAME")
            .map(|v| v[1].as_str());
        let mut remaining = 1024;
        for source in args.iter().skip(1).take(stop.saturating_sub(1)) {
            for &(i, dest) in &dests {
                if remaining == 0 {
                    let mut f = self.action("truncated", source, dest);
                    f.status = "unknown".into();
                    f.gap = "installation fan-out budget".into();
                    out.push(f);
                    return;
                }
                remaining -= 1;
                let mut f = self.action("install", source, dest);
                f.attrs.insert("install_kind".into(), mode.clone());
                if i > 0
                    && matches!(
                        args[i - 1].as_str(),
                        "RUNTIME" | "LIBRARY" | "ARCHIVE" | "PUBLIC_HEADER" | "FILE_SET"
                    )
                {
                    f.attrs.insert("artifact_kind".into(), args[i - 1].clone());
                }
                if args.len() > stop {
                    let options = args[stop..].join(" ");
                    f.attrs.insert("options".into(), options.clone());
                    f.condition.push_str(&format!(" | {options}"));
                }
                if mode == "DIRECTORY" {
                    f.gap = "directory enumeration and filter results not observed".into();
                } else if matches!(mode.as_str(), "FILES" | "PROGRAMS") {
                    f.attrs.insert(
                        "member".into(),
                        join(dest, rename.unwrap_or_else(|| base(source))),
                    );
                }
                out.push(f);
            }
        }
    }
    fn parse(&self, out: &mut Vec<Fact>) {
        let statement = self.text[self.start..self.end].replace("\\\n", "");
        let s = statement.trim().trim_start_matches("$ ");
        if let Some((cmd, rest)) = s.split_once('(') {
            let cmd = cmd.trim();
            if let Some((args, _)) = rest.rsplit_once(')') {
                if cmd.eq_ignore_ascii_case("install") {
                    return self.install(&split(args, false), out);
                }
                if cmd.eq_ignore_ascii_case("file") {
                    let a = split(args, false);
                    if let Some(op) = a.first() {
                        match op.as_str() {
                            "COPY_FILE" | "RENAME" if a.len() >= 3 => out.push(self.action(
                                if op == "RENAME" { "move" } else { "copy" },
                                &a[1],
                                &a[2],
                            )),
                            "REMOVE" | "REMOVE_RECURSE" => {
                                for name in &a[1..] {
                                    out.push(self.action("delete", name, name))
                                }
                            }
                            "COPY" | "INSTALL" => {
                                if let Some(i) = a.iter().position(|s| s == "DESTINATION") {
                                    if let Some(dir) = a.get(i + 1) {
                                        for name in &a[1..i] {
                                            out.push(self.action(
                                                "copy",
                                                name,
                                                &join(dir, base(name)),
                                            ))
                                        }
                                    }
                                }
                            }
                            "ARCHIVE_CREATE" => {
                                if let Some(dest) = a.windows(2).find(|a| a[0] == "OUTPUT") {
                                    if let Some(i) = a.iter().position(|s| s == "PATHS") {
                                        for name in a[i + 1..].iter().take_while(|s| {
                                            !matches!(
                                                s.as_str(),
                                                "FORMAT"
                                                    | "COMPRESSION"
                                                    | "COMPRESSION_LEVEL"
                                                    | "MTIME"
                                                    | "VERBOSE"
                                            )
                                        }) {
                                            out.push(self.action("pack", name, &dest[1]))
                                        }
                                    }
                                }
                            }
                            _ => (),
                        }
                    }
                    return;
                }
                let op = match cmd.rsplit_once('=').map_or(cmd, |(_, s)| s.trim()) {
                    "shutil.copy" | "shutil.copy2" | "shutil.copyfile" => "copy",
                    "shutil.copytree" => "tree",
                    "os.rename" | "os.replace" | "shutil.move" => "move",
                    "os.remove" | "os.unlink" | "shutil.rmtree" => "delete",
                    "os.symlink" => "symlink",
                    "shutil.make_archive" => "archive",
                    _ => "",
                };
                if !op.is_empty() {
                    let a = split(args, true);
                    if let Some(src) = a.first() {
                        let mut f = if op == "delete" {
                            self.action(op, src, src)
                        } else if op == "archive" {
                            self.action(
                                "pack",
                                a.get(2)
                                    .map_or(".", String::as_str)
                                    .trim_start_matches("root_dir="),
                                src,
                            )
                        } else if let Some(dst) = a.get(1) {
                            self.action(op, src, dst)
                        } else {
                            return;
                        };
                        f.attrs.insert("syntax".into(), "python".into());
                        if args.chars().filter(|c| matches!(c, '\'' | '"')).count()
                            < if op == "delete" { 2 } else { 4 }
                            || args.contains('(')
                        {
                            f.attrs.insert("symbolic".into(), "true".into());
                        }
                        out.push(f);
                    }
                    return;
                }
            }
        }
        let words = split(s.strip_suffix(';').unwrap_or(s), false);
        let Some((cmd, rest)) = words.split_first() else {
            return;
        };
        let args: Vec<&str> = rest
            .iter()
            .map(String::as_str)
            .take_while(|w| !matches!(*w, "&&" | "||" | "|" | ";"))
            .collect();
        let fields: Vec<_> = args
            .iter()
            .copied()
            .filter(|a| !a.starts_with('-'))
            .collect();
        match cmd.as_str() {
            "cp" | "mv" | "install" | "ln" if fields.len() >= 2 => {
                let dest = fields[fields.len() - 1];
                let op = match cmd.as_str() {
                    "cp" if args.iter().any(|s| {
                        *s == "--recursive"
                            || *s == "--archive"
                            || s.starts_with('-')
                                && !s.starts_with("--")
                                && s.contains(['r', 'R', 'a'])
                    }) =>
                    {
                        "tree"
                    }
                    "mv" => "move",
                    "ln" if args.iter().any(|s| s.starts_with('-') && s.contains('s')) => "symlink",
                    "ln" => "hardlink",
                    "install" => "install_file",
                    _ => "copy",
                };
                if cmd == "install" && args.contains(&"-d") {
                    return;
                }
                let from = if cmd == "install" {
                    fields.len() - 2
                } else {
                    0
                };
                for src in &fields[from..fields.len() - 1] {
                    let dst = if dest == "." || dest.ends_with('/') || fields.len() - from > 2 {
                        join(dest, base(src))
                    } else {
                        dest.into()
                    };
                    out.push(self.action(op, src, &dst))
                }
            }
            "rm" | "unlink" => {
                for name in fields {
                    out.push(self.action("delete", name, name))
                }
            }
            "strip" | "chmod" | "codesign" if !fields.is_empty() => {
                let dst = fields[fields.len() - 1];
                out.push(self.action(cmd, dst, dst))
            }
            "zip" if fields.len() >= 2 => {
                for input in &fields[1..] {
                    out.push(self.action("pack", input, fields[0]))
                }
            }
            "tar" if !args.is_empty() => {
                let creates = args.iter().enumerate().any(|(i, x)| {
                    *x == "--create"
                        || ((i == 0 || x.starts_with('-'))
                            && !x.starts_with("--")
                            && x.contains('c')
                            && !x.contains('/'))
                });
                if !creates {
                    return;
                }
                let mut dest = None;
                let mut prefix = "";
                let mut i = 0;
                let mut names = vec![];
                while let Some(&a) = args.get(i) {
                    if let Some(p) = a.strip_prefix("--file=") {
                        dest = Some(p)
                    } else if a == "--file" || ((i == 0 || a.starts_with('-')) && a.ends_with('f'))
                    {
                        i += 1;
                        dest = args.get(i).copied()
                    } else if matches!(a, "-C" | "--directory") {
                        i += 1;
                        prefix = args.get(i).copied().unwrap_or("")
                    } else if i > 0 && !a.starts_with('-') {
                        names.push(join(prefix, a))
                    }
                    i += 1
                }
                if let Some(dst) = dest {
                    for name in names {
                        out.push(self.action("pack", name.trim_end_matches("/."), dst))
                    }
                }
            }
            _ => (),
        }
    }
}

/// Additional adapters may emit the same product_action records for an ordered
/// stream. Scope is a path condition and a namespace barrier, not proof of execution.
pub fn scan(file: &File, text: &str, out: &mut Vec<Fact>) {
    let name = base(&file.path).to_ascii_lowercase();
    let doc = name.ends_with(".md") || name.ends_with(".rst") || name.ends_with(".markdown");
    if name == "cmakelists.txt" || name.ends_with(".cmake") || name.ends_with(".cmake.in") {
        let mut cursor = 0;
        let mut line = 1;
        for command in super::components::cmake(text) {
            if !matches!(command.name.as_str(), "install" | "file")
                || command.end - command.start > LIMIT
            {
                continue;
            }
            line += text[cursor..command.start]
                .bytes()
                .filter(|b| *b == 10)
                .count();
            cursor = command.start;
            let r = Recipe {
                file,
                text,
                start: command.start,
                end: command.end,
                line,
                scope: command.condition,
                facet: "static",
            };
            if command.name == "install" {
                r.install(&command.args, out)
            } else {
                r.parse(out)
            }
        }
        return;
    }
    let py = name.ends_with(".py");
    if !doc && !py && !name.ends_with(".sh") && !name.ends_with(".bash") && !text.starts_with("#!")
    {
        return;
    }
    let mut cursor = 0;
    let mut region = String::new();
    let mut blocks = Vec::<(usize, String)>::new();
    let mut fenced = false;
    let mut scope = String::new();
    let mut line_no = 0;
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(raw) = lines.next() {
        line_no += 1;
        let line = line_no;
        let start = cursor;
        cursor += raw.len();
        let s = raw.trim();
        if doc && (s.starts_with("```") || s.starts_with("~~~")) {
            fenced = !fenced;
            region = format!("example line {line}");
            blocks.clear();
            continue;
        }
        if doc && !fenced && !s.starts_with("$ ") {
            continue;
        }
        if s.is_empty() || s.starts_with('#') || s.len() > LIMIT {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if py {
            while blocks.last().is_some_and(|(n, _)| *n >= indent) {
                blocks.pop();
            }
            if s.ends_with(':') {
                if blocks.len() < 64 {
                    blocks.push((indent, format!("line {line} {s}")))
                }
                continue;
            }
        } else {
            if s.starts_with("if ")
                || s.starts_with("for ")
                || s.starts_with("while ")
                || s.starts_with("case ")
            {
                if blocks.len() < 64 {
                    blocks.push((line, format!("line {line} {s}")))
                }
                continue;
            }
            if matches!(s, "fi" | "done" | "esac") {
                blocks.pop();
                continue;
            }
            if s == "else" || s.starts_with("elif ") {
                if let Some(b) = blocks.last_mut() {
                    b.1 = format!("line {line} {s}")
                }
                continue;
            }
            if s.ends_with("() {")
                || s.starts_with("function ")
                || s.starts_with("cd ")
                || s.starts_with("pushd ")
                || s == "popd"
                || s == "}"
            {
                region = format!("line {line} {s}");
                continue;
            }
        }
        let n = s.split([' ', '\t', '(']).next().unwrap_or("");
        if !matches!(
            n,
            "cp" | "mv"
                | "rm"
                | "unlink"
                | "install"
                | "ln"
                | "chmod"
                | "strip"
                | "codesign"
                | "tar"
                | "zip"
                | "$"
                | "file"
        ) && !s.contains("shutil.")
            && !s.contains("os.")
        {
            continue;
        }
        scope.clear();
        scope.push_str(&region);
        for (_, part) in &blocks {
            scope.push_str(" / ");
            scope.push_str(part)
        }
        while cursor - start < LIMIT
            && (text[start..cursor].trim_end().ends_with('\\')
                || (py
                    && text[start..cursor].matches('(').count()
                        > text[start..cursor].matches(')').count()))
        {
            let Some(next) = lines.next() else { break };
            cursor += next.len();
            line_no += 1
        }
        if cursor - start > LIMIT {
            continue;
        }
        let r = Recipe {
            file,
            text,
            start,
            end: cursor,
            line,
            scope: scope.clone(),
            facet: if doc { "document" } else { "static" },
        };
        // Avoid slicing a multi-byte final character when a continuation ends at EOF.
        let end = if text.as_bytes()[cursor - 1] == 10 {
            cursor - 1
        } else {
            cursor
        };
        Recipe { end, ..r }.parse(out)
    }
}
fn attr<'a>(f: &'a Fact, k: &str) -> &'a str {
    f.attrs.get(k).map(String::as_str).unwrap_or("")
}

fn member(root: &Fact, entry: &str, instance: &str) -> Fact {
    let mut f = root.clone();
    f.kind = "product".into();
    f.subject = instance.into();
    f.object = entry.into();
    f.attrs.insert("root".into(), root.object.clone());
    f.attrs.insert("input".into(), root.subject.clone());
    f
}
type Components<'a> = BTreeMap<(&'a str, &'a str, &'a str, &'a str), Vec<&'a Fact>>;
type Bindings<'a> = BTreeMap<(&'a File, usize, &'a str), &'a Fact>;
fn resolve_install(root: &Fact, components: &Components, bindings: &Bindings, out: &mut Vec<Fact>) {
    let ev = &root.evidence[0];
    let id = digest(&("installation-tree", &ev.file, attr(root, "scope")));
    let mut f = member(root, root.attrs.get("member").unwrap_or(&root.subject), &id);
    f.attrs
        .insert("boundary".into(), "installation-tree".into());
    f.attrs.insert("origin".into(), root.subject.clone());
    if attr(root, "install_kind") == "TARGETS" {
        let key = (
            root.repo.as_str(),
            ev.file.commit.as_str(),
            ev.file.config.as_str(),
            root.subject.as_str(),
        );
        let binding = bindings.get(&(&ev.file, ev.start, &root.subject));
        if let Some(b) = binding {
            f.evidence.extend(b.evidence.iter().skip(1).cloned());
        }
        let matches = components.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        f.attrs
            .insert("component_candidates".into(), matches.len().to_string());
        match matches {
            [c] if !opaque(&root.subject)
                && binding.is_some_and(|b| b.subject == c.subject)
                && c.evidence[0].file.path == ev.file.path
                && c.evidence[0].start < ev.start =>
            {
                f.attrs.insert("component".into(), c.subject.clone());
                f.evidence.extend(c.evidence.iter().cloned());
                if !c.condition.is_empty() {
                    f.condition
                        .push_str(&format!(" | requires {}", c.condition))
                }
                f.gap="local target declaration; selected configuration, produced artifact and installation not observed".into()
            }
            _ => f.gap = "target visibility, uniqueness or configuration not established".into(),
        }
    }
    out.push(f)
}

#[derive(Clone)]
struct Generation<'a> {
    origin: String,
    chain: Vec<&'a Fact>,
    deleted: bool,
}
impl<'a> Generation<'a> {
    fn new(name: &str) -> Self {
        Self {
            origin: name.into(),
            chain: vec![],
            deleted: false,
        }
    }
    fn extend(mut self, event: &'a Fact, deleted: bool) -> Self {
        self.deleted = deleted;
        if self.chain.len() < 48 {
            self.chain.push(event)
        } else {
            self.origin.clear();
            self.chain.remove(0);
            self.chain.push(event)
        }
        self
    }
}

// Exact entry plus strictly bounded prefix, without testing every unrelated
// staging path for each write. No path on the host is dereferenced.
fn paths<'a, 'b>(
    writes: &'a BTreeMap<String, Generation<'b>>,
    src: &str,
) -> impl Iterator<Item = (&'a String, &'a Generation<'b>)> {
    let whole = src == ".";
    let prefix = if whole {
        String::new()
    } else {
        format!("{src}/")
    };
    let exact = if whole {
        None
    } else {
        writes.get_key_value(src)
    };
    exact.into_iter().chain(
        writes
            .range(prefix.clone()..)
            .take_while(move |(k, _)| k.starts_with(&prefix)),
    )
}

fn replay(actions: &[&Fact], out: &mut Vec<Fact>) {
    let mut writes = BTreeMap::<String, Generation>::new();
    let mut expanded = 0;
    for &a in actions {
        let src = path(&a.subject);
        let dst = path(&a.object);
        let op = attr(a, "action");
        // Under the directory interpretation of recursive copy, later
        // ordinary copies into its destination populate distinct children.
        // This is conditional: shell paths might not resolve at execution.
        let nested;
        let dst = if matches!(op, "copy" | "move" | "tree")
            && !a.attrs.contains_key("syntax")
            && writes
                .get(dst)
                .is_some_and(|g| !g.deleted && g.chain.iter().any(|e| attr(e, "action") == "tree"))
        {
            nested = join(dst, base(src));
            nested.as_str()
        } else {
            dst
        };
        if src.is_empty() || dst.is_empty() {
            continue;
        }
        if expanded >= LIMIT {
            let mut limit = a.clone();
            limit.kind = "product_gap".into();
            limit.status = "unknown".into();
            limit.gap = "recipe expansion budget".into();
            out.push(limit);
            break;
        }
        match op {
            "pack" => {
                let instance = digest(&("pack", &a.evidence[0], dst));
                let mut count = 0;
                for (k, generation) in paths(&writes, src) {
                    if expanded >= LIMIT {
                        let mut gap = a.clone();
                        gap.kind = "product_gap".into();
                        gap.status = "unknown".into();
                        gap.gap = "archive expansion budget".into();
                        out.push(gap);
                        return;
                    }
                    let mut f = member(a, k, &instance);
                    f.attrs.insert("boundary".into(), "pack-input".into());
                    f.attrs.insert("origin".into(), generation.origin.clone());
                    if let Some(directory) = writes.get(src).filter(|g| {
                        !g.deleted && g.chain.iter().any(|e| attr(e, "action") == "tree")
                    }) {
                        f.condition
                            .push_str(" | recursive copy resolves to a directory");
                        if k != src {
                            if let Some(e) =
                                directory.chain.iter().find(|e| attr(e, "action") == "tree")
                            {
                                f.evidence.extend(e.evidence.iter().cloned());
                            }
                        }
                    }
                    f.attrs.insert(
                        "lineage".into(),
                        generation
                            .chain
                            .iter()
                            .map(|x| attr(x, "action"))
                            .collect::<Vec<_>>()
                            .join(" -> "),
                    );
                    f.evidence.extend(
                        generation
                            .chain
                            .iter()
                            .flat_map(|x| x.evidence.iter().cloned()),
                    );
                    if generation.origin.is_empty()
                        || generation
                            .chain
                            .iter()
                            .any(|r| r.attrs.contains_key("symbolic"))
                        || a.attrs.contains_key("symbolic")
                    {
                        f.status = "unknown".into();
                        f.gap = "symbolic action or incomplete path lineage".into()
                    } else if generation.deleted && generation.chain.len() > 1 {
                        f.status = "excluded".into();
                        f.gap="prior static generation removed in this recipe; unrelated writes and actual archive unknown".into()
                    }
                    out.push(f);
                    count += 1;
                    expanded += 1;
                }
                if count == 0 || !writes.contains_key(src) {
                    let mut f = member(a, src, &instance);
                    f.attrs.insert("boundary".into(), "pack-input".into());
                    f.attrs.insert("inventory".into(), "open".into());
                    f.gap="input listed; directory contents, filters and actual archive not available".into();
                    out.push(f)
                }
            }
            "delete" => {
                let mut keys: Vec<_> = paths(&writes, dst).map(|(k, _)| k.clone()).collect();
                if keys.is_empty() {
                    keys.push(dst.into())
                }
                for k in keys {
                    let old = writes.remove(&k).unwrap_or_else(|| Generation::new(&k));
                    writes.insert(k, old.extend(a, true));
                    expanded += 1
                }
            }
            "copy" | "tree" | "move" | "install_file" | "symlink" | "hardlink" | "strip"
            | "chmod" | "codesign" => {
                let mut entries: Vec<_> = paths(&writes, src)
                    .filter(|(_, g)| !g.deleted && !matches!(op, "symlink" | "hardlink"))
                    .map(|(k, g)| (k.clone(), g.clone()))
                    .collect();
                if entries.is_empty() {
                    entries.push((src.into(), Generation::new(src)))
                }
                for (k, g) in entries {
                    let tail = inside(src, &k).unwrap();
                    let name = if tail.is_empty() {
                        dst.into()
                    } else {
                        join(dst, tail)
                    };
                    if op == "move" && name != k {
                        writes.insert(k, g.clone().extend(a, true));
                    }
                    writes.insert(name, g.extend(a, false));
                    expanded += 1
                }
            }
            _ => (),
        }
    }
}

pub fn resolve(facts: &[Fact], out: &mut Vec<Fact>) {
    let mut components = Components::new();
    let mut bindings = Bindings::new();
    let mut actions = BTreeMap::<(&File, &str), Vec<&Fact>>::new();
    for f in facts {
        let Some(e) = f.evidence.first() else {
            continue;
        };
        if f.stage == "AR02"
            && f.kind == "component"
            && matches!(attr(f, "kind"), "library" | "custom" | "executable")
        {
            components
                .entry((&f.repo, &e.file.commit, &e.file.config, &f.object))
                .or_default()
                .push(f)
        } else if f.stage == "AR02"
            && f.kind == "install"
            && attr(f, "binding") == "same-declaration-scope"
        {
            bindings.insert((&e.file, e.start, &f.object), f);
        } else if f.stage == "AR06" && f.kind == "product_action" {
            actions
                .entry((&e.file, attr(f, "scope")))
                .or_default()
                .push(f)
        }
    }
    for mut group in actions.into_values() {
        group.sort_by_key(|x| x.evidence[0].start);
        for a in &group {
            if matches!(attr(a, "action"), "install" | "install_file") {
                resolve_install(a, &components, &bindings, out)
            }
        }
        if group.iter().any(|a| attr(a, "action") == "pack") {
            replay(&group, out)
        }
    }
}

fn field(b: &[u8]) -> &[u8] {
    b.split(|x| *x == 0).next().unwrap_or_default()
}
fn oct(b: &[u8]) -> Option<usize> {
    usize::from_str_radix(std::str::from_utf8(field(b)).ok()?.trim(), 8).ok()
}
fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(field(b)).into_owned()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// POSIX ustar members only. Never apply unparsed GNU extensions or PAX names.
/// Attribute evidence belongs to the header. Absence and delivery are not inferred.
pub fn scan_tar(file: &File, bytes: &[u8], out: &mut Vec<Fact>) {
    if bytes.get(257..263) != Some(b"ustar\0") {
        return;
    }
    let archive = format!("{:x}", Sha256::digest(bytes));
    let instance = digest(&(file, &archive));
    let mut offset = 0usize;
    let start = out.len();
    let mut gap = "missing end-of-archive records";
    while let Some(h) = bytes.get(offset..offset + 512) {
        if h.iter().all(|x| *x == 0) {
            if bytes.len() - offset >= 1024
                && bytes.len() % 512 == 0
                && bytes[offset..].iter().all(|x| *x == 0)
            {
                gap = ""
            }
            break;
        }
        if out.len() - start >= LIMIT {
            gap = "archive header budget";
            break;
        }
        let sum: usize = h
            .iter()
            .enumerate()
            .map(|(i, v)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    *v as usize
                }
            })
            .sum();
        if &h[257..265] != b"ustar\x0000" || oct(&h[148..156]) != Some(sum) {
            gap = "unsupported header or checksum mismatch";
            break;
        }
        let Some(size) = oct(&h[124..136]) else {
            gap = "invalid member length";
            break;
        };
        let Some(mode) = oct(&h[100..108]) else {
            gap = "invalid member permissions";
            break;
        };
        let Some(content) = bytes.get(offset + 512..offset + 512 + size) else {
            gap = "truncated archive member";
            break;
        };
        let kind = match h[156] {
            0 | b'0' => "regular",
            b'1' => "hardlink",
            b'2' => "symlink",
            b'5' => "directory",
            _ => {
                gap = "extension or special member";
                break;
            }
        };
        if kind != "regular" && size != 0 {
            gap = "non-regular member with payload";
            break;
        }
        let name = join(&text(&h[345..500]), &text(&h[..100]));
        let e = Evidence {
            file: file.clone(),
            start: offset + 257,
            end: offset + 262,
            line: 0,
            text: "ustar".into(),
        };
        let mut f = fact(e, "product", &instance, &name, "member", "archive");
        f.status = "verified".into();
        f.gap.clear();
        if let Ok(raw) = std::str::from_utf8(field(&h[..100])) {
            if !raw.is_empty() {
                f.evidence.insert(
                    0,
                    Evidence {
                        file: file.clone(),
                        start: offset,
                        end: offset + raw.len(),
                        line: 0,
                        text: raw.into(),
                    },
                );
            }
        }
        for (k, v) in [
            ("ordinal", (out.len() - start).to_string()),
            ("header_offset", offset.to_string()),
            ("header_bytes_hex", hex(h)),
            (
                "scope",
                "observed archive entry only; no unpack, producer or delivery attestation".into(),
            ),
            ("archive_sha256", archive.clone()),
            ("member_sha256", format!("{:x}", Sha256::digest(content))),
            ("raw_name", hex(field(&h[..100]))),
            ("raw_prefix", hex(field(&h[345..500]))),
            ("member_type", kind.into()),
            ("link_name", hex(field(&h[157..257]))),
            ("mode", format!("{mode:o}")),
            ("size", size.to_string()),
            ("root", file.path.clone()),
        ] {
            f.attrs.insert(k.into(), v);
        }
        out.push(f);
        offset += 512 + size.div_ceil(512) * 512;
    }
    for f in &mut out[start..] {
        f.attrs
            .insert("complete".into(), gap.is_empty().to_string());
        if !gap.is_empty() {
            f.attrs.insert("inventory_gap".into(), gap.into());
        }
    }
    if !gap.is_empty() {
        let end = (offset + 512).min(bytes.len());
        if offset < end {
            let e = Evidence {
                file: file.clone(),
                start: 257,
                end: 262,
                line: 0,
                text: "ustar".into(),
            };
            let mut f = fact(e, "product_gap", &instance, &file.path, "member", "archive");
            f.status = "unknown".into();
            f.attrs
                .insert("bad_header_offset".into(), offset.to_string());
            f.gap = gap.into();
            out.push(f)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn products(name: &str, s: &str) -> Vec<Fact> {
        let f = File {
            path: name.into(),
            repo: "test".into(),
            commit: "revision".into(),
            config: "target".into(),
        };
        let mut ops = vec![];
        scan(&f, s, &mut ops);
        for row in &ops {
            let e = &row.evidence[0];
            assert_eq!(e.text, s[e.start..e.end]);
        }
        let mut result = vec![];
        resolve(&ops, &mut result);
        result
    }
    #[test]
    fn overwritten_moved_deleted() {
        let p=products("x.sh","cp old stage/x\ncp fresh stage/x\nmv stage/x stage/y\nln -s ../elsewhere stage/ref\ntar -cf first.tar stage\nrm stage/y\ntar -cf second.tar stage\n");
        assert!(p.iter().any(|f| attr(f, "root") == "first.tar"
            && f.object == "stage/y"
            && attr(f, "origin") == "fresh"
            && f.status == "candidate"));
        assert!(p.iter().any(|f| attr(f, "root") == "second.tar"
            && f.object == "stage/y"
            && f.status == "excluded"));
        assert!(p
            .iter()
            .all(|f| attr(f, "origin") != "old" && f.status != "verified"));
    }
    #[test]
    fn isolation() {
        let p=products("x.py","if active:\n  shutil.copy2('src','folder/out')\nelse:\n  shutil.make_archive('dst','zip','folder')\n");
        assert_eq!(p.len(), 1);
        assert_eq!(attr(&p[0], "inventory"), "open");
        let p = products(
            "guide.md",
            "cp wrong a\n```sh\ncp right a\ntar -cf deliver a\n```\n",
        );
        assert_eq!(p.len(), 1);
        assert_eq!(attr(&p[0], "facet"), "document");
        assert_eq!(attr(&p[0], "origin"), "right");
    }
    #[test]
    fn guarded_install() {
        let p=products("x.cmake","if(TARGET_MODE)\ninstall(FILES input\n DESTINATION folder RENAME final COMPONENT extra OPTIONAL)\nendif()\n");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].object, "folder/final");
        assert!(p[0].condition.contains("TARGET_MODE") && p[0].condition.contains("extra"));
        assert_eq!(p[0].status, "candidate");
    }
    #[test]
    fn use_existing_scope_binding() {
        let file = File {
            path: "CMakeLists.txt".into(),
            ..File::default()
        };
        let text = "add_executable(tool src.c)\ninstall(TARGETS tool DESTINATION bin)\n";
        let mut facts = Vec::new();
        super::super::components::scan(&file, text, &mut facts);
        scan(&file, text, &mut facts);
        let mut output = vec![];
        resolve(&facts, &mut output);
        assert!(!attr(&output[0], "component").is_empty());
        facts.retain(|f| f.kind != "install");
        output.clear();
        resolve(&facts, &mut output);
        assert!(attr(&output[0], "component").is_empty());
    }
    #[test]
    fn recursive_copy_retains_individual_members() {
        let p=products("demo.sh","cp -R $HOME/input dist;\ncp notice dist;\ncp licence dist;\nchmod -R 750 dist\ntar --format=gnu -czvf x.tar.gz dist;\n");
        assert_eq!(p.len(), 3);
        assert!(p
            .iter()
            .all(|f| attr(f, "root") == "x.tar.gz" && f.condition.contains("directory")));
        assert!(p
            .iter()
            .any(|f| f.object == "dist/licence" && attr(f, "origin") == "licence"));
        let q = products(
            "example.sh",
            "cp -r a/b .;\ncp extra b;\nzip -qr demo.zip b;",
        );
        assert_eq!(q.len(), 2);
    }
    fn header() -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[..6].copy_from_slice(b"../ref");
        h[100..107].copy_from_slice(b"0000755");
        h[124..135].copy_from_slice(b"00000000000");
        h[156] = b'2';
        h[157..163].copy_from_slice(b"../out");
        h[257..265].copy_from_slice(b"ustar\x0000");
        let sum = h.iter().map(|v| *v as usize).sum::<usize>() + 256;
        h[148..154].copy_from_slice(format!("{sum:06o}").as_bytes());
        h
    }
    #[test]
    fn duplicate_unsafe_links_never_extracted() {
        let mut input = [header(), header(), vec![0; 1024]].concat();
        let mut p = vec![];
        scan_tar(&File::default(), &input, &mut p);
        assert_eq!(p.len(), 2);
        assert_ne!(p[0].id(), p[1].id());
        assert_eq!(attr(&p[1], "complete"), "true");
        assert_eq!(p[0].object, "../ref");
        input[512] ^= 1;
        p.clear();
        scan_tar(&File::default(), &input, &mut p);
        assert_eq!(attr(&p[0], "complete"), "false");
        assert_eq!(p[1].kind, "product_gap");
    }
}

/// CMake install(DIRECTORY ...) PATTERN against the *source* tree.
/// This is an open-world lookup: generated files, symbolic links and
/// configuration-specific additions need a frozen configured inventory.
fn matches_pattern(pattern: &str, name: &str) -> Option<bool> {
    if pattern.contains(['?', '[', ']', '/', '$', '\\']) || pattern.matches('*').count() > 1 {
        return None;
    }
    Some(if let Some((a, b)) = pattern.split_once('*') {
        name.len() >= a.len() + b.len() && name.starts_with(a) && name.ends_with(b)
    } else {
        name == pattern
    })
}
fn passes(args: &[String], relative: &str) -> Option<bool> {
    let mut include = !args.iter().any(|s| s == "FILES_MATCHING");
    for (n, a) in args.iter().enumerate() {
        if a == "REGEX" {
            return None;
        }
        if a != "PATTERN" {
            continue;
        }
        let pattern = args.get(n + 1)?;
        if args.get(n + 2).is_some_and(|s| s == "EXCLUDE") {
            for part in relative.split('/') {
                if matches_pattern(pattern, part)? {
                    return Some(false);
                }
            }
        } else if matches_pattern(pattern, base(relative))? {
            include = true
        }
    }
    Some(include)
}

pub fn inventory(facts: &[Fact], files: &[File], out: &mut Vec<Fact>) {
    let dirs: Vec<_> = facts
        .iter()
        .filter(|f| {
            f.stage == "AR06"
                && f.kind == "product"
                && attr(f, "install_kind") == "DIRECTORY"
                && attr(f, "facet") == "static"
        })
        .collect();
    if dirs.is_empty() {
        return;
    }
    let mut catalog = Vec::with_capacity(files.len());
    for file in files {
        catalog.push((&file.repo, &file.commit, &file.config, file.path.as_str()));
    }
    catalog.sort_unstable();
    let mut left = LIMIT;
    for root in dirs {
        let Some(ev) = root.evidence.first() else {
            continue;
        };
        let file = &ev.file;
        let name = attr(root, "input");
        if !file.path.to_ascii_lowercase().ends_with("cmakelists.txt") {
            continue;
        }
        let dir = file.path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let name = name
            .strip_prefix("${CMAKE_CURRENT_SOURCE_DIR}/")
            .unwrap_or(name);
        if opaque(name) || name.starts_with('/') || name.contains("://") {
            continue;
        }
        let prefix = join(dir, name.trim_start_matches("./").trim_end_matches('/'));
        let prefix = if prefix.is_empty() || prefix == "." {
            String::new()
        } else {
            format!("{}/", prefix.trim_end_matches('/'))
        };
        let dest = if name.ends_with('/') || name == "." {
            attr(root, "root").to_owned()
        } else {
            join(attr(root, "root"), base(name))
        };
        let command = super::components::cmake(&ev.text);
        let Some(cmd) = command.first() else { continue };
        let i = catalog
            .partition_point(|x| *x < (&file.repo, &file.commit, &file.config, prefix.as_str()));
        let mut seen = vec![];
        let mut kept = 0;
        let mut reason =
            "source enumeration only; configuration, generated files and execution unobserved";
        for &(repo, revision, config, entry) in &catalog[i..] {
            if (repo, revision, config) != (&file.repo, &file.commit, &file.config) {
                break;
            }
            let Some(relative) = entry.strip_prefix(&prefix) else {
                break;
            };
            if kept >= 512 || left == 0 || seen.len() >= LIMIT {
                reason = "source inventory budget reached";
                break;
            }
            seen.push(entry);
            match passes(&cmd.args, relative) {
                Some(false) => continue,
                None => {
                    reason = "pattern requires full build system evaluation";
                    break;
                }
                Some(true) => (),
            }
            let mut f = root.clone();
            f.object = join(&dest, relative);
            f.attrs.insert("origin".into(), entry.into());
            f.attrs.insert("inventory".into(), "source-only".into());
            f.gap =
                "source path passes literal directory filter; configured installation not observed"
                    .into();
            out.push(f);
            kept += 1;
            left -= 1;
        }
        let mut read = root.clone();
        read.kind = "product_read".into();
        read.object = prefix;
        read.attrs.insert("members_digest".into(), digest(&seen));
        read.attrs
            .insert("read_count".into(), seen.len().to_string());
        read.attrs.insert("selected_count".into(), kept.to_string());
        read.status = "unknown".into();
        read.gap = reason.into();
        out.push(read);
    }
}

#[test]
fn directory_selection() {
    let file = File {
        path: "build/CMakeLists.txt".into(),
        ..File::default()
    };
    let text="install(DIRECTORY inc/ DESTINATION api FILES_MATCHING PATTERN \"*.h\" PATTERN private EXCLUDE)";
    let mut actions = vec![];
    scan(&file, text, &mut actions);
    let mut roots = vec![];
    resolve(&actions, &mut roots);
    let files: Vec<_> = ["inc/a.h", "inc/private/b.h", "inc/ignore.md", "inc2/leak.h"]
        .iter()
        .map(|s| File {
            path: format!("build/{s}"),
            ..file.clone()
        })
        .collect();
    let mut products = vec![];
    inventory(&roots, &files, &mut products);
    assert_eq!(products.len(), 2);
    assert_eq!(products[0].object, "api/a.h");
    assert_eq!(attr(&products[1], "read_count"), "3");
    products.clear();
    inventory(&roots, &[], &mut products);
    assert_eq!(products.len(), 1);
    assert_eq!(attr(&products[0], "read_count"), "0");
}
