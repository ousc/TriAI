//! Discovery over the frozen path inventory. Findings are declarations and
//! candidates, never proof of a source being compiled or of a rule running.
use super::frozen::{Frozen, Item};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Role {
    Build, Package, Interface, Protocol, Documentation, Migration, Generator, Source,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Occurrence {
    pub role: Role,
    pub span: Range<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Missing {
    Link, Submodule, UnsupportedLanguage, Encoding, Limit, BuildSyntax,
    Condition, Generation, DynamicInput, MissingInput,
}

#[derive(Debug)]
pub struct Gap<'a> {
    pub path: &'a [u8],
    pub span: Range<usize>,
    pub reason: Missing,
}

#[derive(Debug)]
pub struct File {
    pub sha256: [u8; 32],
    pub size: usize,
    pub occurrences: Arc<[Occurrence]>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Target<'a> {
    pub declaration: &'a [u8],
    pub start: usize,
    pub end: usize,
    pub name: Arc<str>,
}

/// Paths are relative to exactly one Frozen (including its mount, revision,
/// mirror identity and failure map). Do not union bare paths across mounts.
pub struct Discovery<'a> {
    pub frozen: &'a Frozen,
    pub files: BTreeMap<&'a [u8], File>,
    pub roots: BTreeSet<&'a [u8]>,
    pub targets: BTreeMap<Vec<u8>, BTreeSet<Target<'a>>>,
    pub gaps: Vec<Gap<'a>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Format {
    Cmake, Cargo, Cjpm, Package, Build, Generator, Source, Interface,
    Protocol, Document, Sql, Unknown,
}

fn format(path: &[u8]) -> Format {
    let name = path.rsplit(|b| *b == b'/').next().unwrap_or_default();
    match name {
        b"CMakeLists.txt" => Format::Cmake,
        b"Cargo.toml" => Format::Cargo,
        b"cjpm.toml" => Format::Cjpm,
        b"package.json" | b"oh-package.json5" | b"go.mod" | b"pyproject.toml"
            | b"pom.xml" => Format::Package,
        b"Makefile" | b"BUILD.gn" | b"BUILD" | b"BUILD.bazel" | b"build.gradle"
            | b"build.gradle.kts" | b"build-profile.json5" | b"hvigorfile.ts" => Format::Build,
        b"build.rs" | b"configure" | b"autogen.sh" => Format::Generator,
        b"README" | b"CHANGELOG" => Format::Document,
        _ if name.ends_with(b".d.ts") || name.ends_with(b".d.ets") => Format::Interface,
        _ => match name.rsplit(|b| *b == b'.').next().filter(|ext| ext.len() < name.len()).unwrap_or_default() {
            b"proto" | b"thrift" | b"avsc" | b"fbs" | b"wsdl" => Format::Protocol,
            b"idl" | b"aidl" | b"h" | b"hpp" | b"hxx" => Format::Interface,
            b"md" | b"mdx" | b"rst" | b"adoc" => Format::Document,
            b"sql" => Format::Sql,
            b"cj" | b"ets" | b"ts" | b"tsx" | b"js" | b"rs" | b"c" | b"cc"
                | b"cpp" | b"java" | b"kt" | b"py" | b"go" => Format::Source,
            _ => Format::Unknown,
        },
    }
}

#[derive(Default)]
struct Syntax {
    occurrences: Vec<Occurrence>,
    refs: Vec<(Range<usize>, Arc<str>, String)>,
    gaps: Vec<(Range<usize>, Missing)>,
}

impl Syntax {
    fn mark(&mut self, role: Role, span: Range<usize>) {
        self.occurrences.push(Occurrence { role, span });
    }

    // Recognize plain and double-quoted literal arguments. Never expand
    // commands, environment references or script variables.
    fn cmake(&mut self, text: &str) {
        let mut arguments = 0usize;
        let mut offset = 0;
        while offset < text.len() {
            let rest = &text[offset..];
            let line = rest.split_once('\n').map_or(rest, |(s, _)| s);
            let start = offset + line.len() - line.trim_start().len();
            offset += line.len() + usize::from(line.len() < rest.len());
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                if line.trim_start().starts_with("#[") {
                    self.gaps.push((start..text.len(), Missing::BuildSyntax));
                    break;
                }
                continue;
            }
            let Some((cmd, _)) = line.trim_start().split_once('(') else {
                self.gaps.push((start..offset, Missing::BuildSyntax));
                continue;
            };
            let open = start + cmd.len() + 1;
            let Some(close) = text[open..].find(')').map(|n| open+n) else {
                self.gaps.push((start..text.len(), Missing::BuildSyntax));
                break;
            };
            let span = start..close+1;
            let body = &text[open..close];
            let tail = &text[close+1..];
            let suffix = tail.split_once('\n').map_or(tail, |(s, _)| s).trim();
            offset = close+1 + tail.find('\n').map_or(tail.len(), |n| n+1);
            if (!suffix.is_empty() && !suffix.starts_with('#')) || suffix.starts_with("#[")
                || body.contains(['(', '#', '[', ']', '\\']) {
                self.gaps.push((start..text.len(), Missing::BuildSyntax));
                break;
            }
            let Some(tokens) = arguments_of(body) else {
                self.gaps.push((start..text.len(), Missing::BuildSyntax));
                break;
            };
            let mut args = tokens.into_iter();
            match cmd.trim_end().to_ascii_lowercase().as_str() {
                "add_library" | "add_executable" | "target_sources" => {
                    let Some(name) = args.next().filter(|s| literal(s)) else {
                        self.gaps.push((span, Missing::DynamicInput));
                        continue;
                    };
                    let name: Arc<str> = Arc::from(name);
                    self.mark(Role::Build, span.clone());
                    for arg in args {
                        arguments += 1;
                        if arguments > 8192 {
                            self.gaps.push((start..text.len(), Missing::Limit));
                            return;
                        }
                        if matches!(arg, "PUBLIC" | "PRIVATE" | "INTERFACE" | "STATIC" | "OBJECT"
                            | "SHARED" | "MODULE" | "WIN32" | "EXCLUDE_FROM_ALL" | "MACOSX_BUNDLE") {
                            continue;
                        }
                        if !literal(arg) {
                            self.gaps.push((span.clone(), Missing::DynamicInput));
                            continue;
                        }
                        self.refs.push((span.clone(), name.clone(), arg.to_owned()));
                    }
                }
                "if" | "elseif" | "else" | "foreach" | "while" => self.gaps.push((span, Missing::Condition)),
                "add_custom_command" | "add_custom_target" | "configure_file" | "execute_process" => {
                    self.mark(Role::Generator, span.clone());
                    self.gaps.push((span, Missing::Generation));
                }
                "project" => self.mark(Role::Package, span),
                "endif" | "cmake_minimum_required" => {}
                _ => self.gaps.push((span, Missing::BuildSyntax)),
            }
        }
    }
}

fn arguments_of(mut rest: &str) -> Option<Vec<&str>> {
    let mut args = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if rest.is_empty() { return Some(args); }
        if args.len() == 8192 { return None; }
        if let Some(quoted) = rest.strip_prefix('"') {
            let (arg, suffix) = quoted.split_once('"')?;
            if suffix.as_bytes().first().is_some_and(|b| !b.is_ascii_whitespace()) {
                return None;
            }
            args.push(arg);
            rest = suffix;
        } else {
            let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
            let (arg, suffix) = rest.split_at(end);
            if arg.contains('"') { return None; }
            args.push(arg);
            rest = suffix;
        }
    }
}

fn literal(s: &str) -> bool {
    !s.is_empty() && !s.contains(['$', ';', ':', '*', '?', '\\', '"', '\'']) && !s.chars().any(char::is_control)
}

// All offsets refer to original bytes. Path-dependent work (notably relative
// source resolution) happens later, once per occurrence of these bytes.
fn parse(kind: Format, bytes: &[u8]) -> Syntax {
    let mut out = Syntax::default();
    let full = 0..bytes.len();
    match kind {
        Format::Cmake | Format::Cargo | Format::Cjpm | Format::Build => out.mark(Role::Build, full.clone()),
        Format::Generator => {
            out.mark(Role::Generator, full.clone());
            out.gaps.push((full.clone(), Missing::Generation));
        }
        Format::Package => out.mark(Role::Package, full.clone()),
        Format::Document => out.mark(Role::Documentation, full.clone()),
        Format::Protocol => out.mark(Role::Protocol, full.clone()),
        Format::Interface => out.mark(Role::Interface, full.clone()),
        Format::Source => out.mark(Role::Source, full.clone()),
        Format::Sql | Format::Unknown => {}
    }
    if bytes.len() > 2 * 1024 * 1024 || bytes.iter().filter(|b| **b == b'\n').take(32769).count() > 32768 {
        out.gaps.push((full, Missing::Limit));
        return out;
    }
    let Some(text) = std::str::from_utf8(bytes).ok().filter(|s| !s.contains('\0')) else {
        out.gaps.push((full, Missing::Encoding));
        return out;
    };
    if kind == Format::Cmake {
        out.cmake(text);
        return out;
    }
    // Other build systems and TOML implicit targets still need a resolver.
    if matches!(kind, Format::Cargo | Format::Cjpm | Format::Build | Format::Package) {
        out.gaps.push((full.clone(), Missing::BuildSyntax));
    }
    if matches!(kind, Format::Unknown | Format::Sql) {
        out.gaps.push((full, Missing::UnsupportedLanguage));
    }
    let mut offset = 0;
    let mut target = None;
    for line in text.split_inclusive('\n') {
        let start = offset + line.len() - line.trim_start().len();
        offset += line.len();
        let s = line.trim();
        let span = start..start+s.len();
        if s.is_empty() { continue; }
        let mut tokens = s.split_ascii_whitespace();
        let first = tokens.next().unwrap_or_default();
        let second = tokens.next().unwrap_or_default();
        if matches!(kind, Format::Cargo | Format::Cjpm) {
            if s.starts_with('[') {
                target = None;
                if matches!(s, "[package]" | "[workspace]") {
                    out.mark(Role::Package, span.clone());
                }
                if kind == Format::Cargo && matches!(s, "[lib]" | "[[bin]]" | "[[example]]" | "[[bench]]" | "[[test]]") {
                    target = Some((start, Arc::<str>::from(s)));
                }
            } else if let Some((key, val)) = s.split_once('=') {
                if key.trim() == "build" {
                    out.mark(Role::Generator, span.clone());
                    out.gaps.push((span, Missing::Generation));
                } else if key.trim() == "path" {
                    if let Some((begin, label)) = &target {
                        let val = val.trim();
                        let value = val.strip_prefix('"').and_then(|v| v.strip_suffix('"'))
                            .or_else(|| val.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')));
                        if let Some(path) = value.filter(|s| literal(s)) {
                            out.refs.push((*begin..span.end, label.clone(), path.to_owned()));
                        } else {
                            out.gaps.push((span, Missing::DynamicInput));
                        }
                    }
                }
            }
            continue;
        }
        if kind == Format::Document { continue; }
        if first == "package" && !second.is_empty() {
            out.mark(Role::Package, span.clone());
        }
        if first == "interface" || (matches!(first, "public" | "export") && second == "interface") {
            out.mark(Role::Interface, span.clone());
        }
        if matches!(first, "message" | "service") && !second.is_empty()
            || matches!(first, "openapi:" | "asyncapi:") {
            out.mark(Role::Protocol, span.clone());
        }
        if ["create", "alter", "drop"].iter().any(|k| first.eq_ignore_ascii_case(k))
            && ["table", "index", "view", "schema"].iter().any(|k| second.eq_ignore_ascii_case(k)) {
            out.mark(Role::Migration, span.clone());
        }
        if first == "//go:generate" || first == "protoc" || first.starts_with("include!(") {
            out.mark(Role::Generator, span.clone());
            out.gaps.push((span.clone(), Missing::Generation));
        }
        if first.starts_with("#if") || first.starts_with("#[cfg") {
            out.gaps.push((span, Missing::Condition));
        }
    }
    out
}

fn directory(path: &[u8]) -> &[u8] {
    path.iter().rposition(|b| *b == b'/').map_or(&[], |n| &path[..n])
}

fn resolve(parent: &[u8], source: &str) -> Option<Vec<u8>> {
    if source.starts_with('/') || source.len() > 4096 { return None; }
    let mut path = parent.to_vec();
    for part in source.split('/') {
        match part {
            "" => return None,
            "." => {}
            ".." => {
                if path.is_empty() { return None; }
                path.truncate(directory(&path).len());
            }
            name => {
                if !path.is_empty() { path.push(b'/'); }
                path.extend_from_slice(name.as_bytes());
            }
        }
    }
    Some(path)
}

/// Frozen files form a recursively enumerated inventory. Keep even unreadable
/// scopes visible through discovery.frozen.failures. A link is never followed.
pub fn discover(frozen: &Frozen) -> Discovery<'_> {
    let mut result = Discovery {
        frozen,
        files: BTreeMap::new(),
        roots: BTreeSet::new(),
        targets: BTreeMap::new(),
        gaps: Vec::new(),
    };
    let mut cache = BTreeMap::new();
    let mut budget = 128 * 1024 * 1024usize;
    let mut findings = 262144usize;
    for (path, item) in &frozen.files {
        let path = path.as_slice();
        let bytes = match item {
            Item::File { bytes, .. } => bytes,
            Item::Symlink(_) | Item::Submodule { .. } => {
                let reason = if matches!(item, Item::Symlink(_)) { Missing::Link } else { Missing::Submodule };
                result.gaps.push(Gap { path, span: 0..0, reason });
                continue;
            }
        };
        let sha256: [u8; 32] = Sha256::digest(bytes).into();
        let file = result.files.entry(path).or_insert_with(|| File {
            sha256, size: bytes.len(), occurrences: Arc::from([]),
        });
        let kind = format(path);
        let parent = directory(path);
        if matches!(kind, Format::Cmake | Format::Cargo | Format::Cjpm | Format::Package | Format::Build) {
            result.roots.insert(parent);
        }
        let Some(remainder) = budget.checked_sub(bytes.len()) else {
            result.gaps.push(Gap { path, span: 0..bytes.len(), reason: Missing::Limit });
            continue;
        };
        budget = remainder;
        if findings == 0 {
            result.gaps.push(Gap { path, span: 0..bytes.len(), reason: Missing::Limit });
            continue;
        }
        let (occurrences, refs, gaps) = cache.entry((kind, sha256)).or_insert_with(|| {
            let syntax = parse(kind, bytes);
            (Arc::<[Occurrence]>::from(syntax.occurrences), syntax.refs, syntax.gaps)
        });
        let Some(left) = findings.checked_sub(occurrences.len() + refs.len() + gaps.len()) else {
            findings = 0;
            result.gaps.push(Gap { path, span: 0..bytes.len(), reason: Missing::Limit });
            continue;
        };
        findings = left;
        file.occurrences = occurrences.clone();
        for (span, reason) in gaps.iter() {
            result.gaps.push(Gap { path, span: span.clone(), reason: *reason });
        }
        for (span, name, source) in refs.iter() {
            let Some(key) = resolve(parent, source)
                .filter(|p| matches!(frozen.files.get(p.as_slice()), Some(Item::File { .. }))) else {
                result.gaps.push(Gap { path, span: span.clone(), reason: Missing::MissingInput });
                continue;
            };
            result.targets.entry(key).or_default().insert(Target {
                declaration: path, start: span.start, end: span.end, name: name.clone(),
            });
        }
    }
    result
}
