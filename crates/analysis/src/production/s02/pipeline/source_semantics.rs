//! Release-local static lookup over replayed syntax. No implicit module paths,
//! installation search, generated declarations or cross-slot name matching.
//! Only top-level functions in the closed subset below can be selected.
//! This view never issues a scope certificate or asserts execution.
use crate::workspace::{capture::File, sync::Failure, sync_language::{Symbol, SymbolRole}};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub functions: BTreeMap<Nat, Function>,
    pub calls: BTreeMap<Nat, Call>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Function {
    pub file: Nat,
    pub parameters: Vec<Option<String>>,
    pub result: Option<String>,
    pub exported: bool,
    /// Zero-based formal whose value reaches the sole explicit return.
    /// None also covers recursion with no grounded return.
    pub returns_parameter: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Call {
    pub owner: Option<Nat>,
    pub reference: Nat,
    pub target: Option<Nat>,
    pub candidates: BTreeSet<Nat>,
    pub reason: Option<String>,
    /// Actuals in formal order. Only resolved calls can carry transfers.
    pub arguments: Vec<Argument>,
    pub returned: bool,
    pub previous_site: Option<Nat>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Argument {
    pub start: usize,
    pub end: usize,
    pub parameter: Option<usize>,
}

#[derive(Clone, Copy)]
struct Token<'a> { text: &'a str, start: usize, end: usize }

fn lex(text: &str) -> Option<Vec<Token<'_>>> {
    if text.len() > 2 * 1024 * 1024 { return None; }
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut at = 0;
    while let Some(&ch) = bytes.get(at) {
        let start = at;
        at += 1;
        match ch {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'/' if bytes.get(at) == Some(&b'/') => {
                while bytes.get(at).is_some_and(|b| !matches!(*b, b'\r' | b'\n')) {
                    if bytes[at..].starts_with(&[0xe2, 0x80, 0xa8])
                        || bytes[at..].starts_with(&[0xe2, 0x80, 0xa9]) { return None; }
                    at += 1;
                }
                continue;
            }
            b'/' if bytes.get(at) == Some(&b'*') => {
                let rest = text.get(at + 1..)?;
                let end = rest.find("*/")?;
                if rest[..end].contains("/*") { return None; }
                at += end + 3;
                continue;
            }
            b'\'' | b'"' => {
                while *bytes.get(at)? != ch {
                    if matches!(bytes[at], b'\\' | b'\r' | b'\n' | b'$') { return None; }
                    at += 1;
                }
                at += 1;
            }
            b'_' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => {
                while bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
                    at += 1;
                }
            }
            b'(' | b')' | b'{' | b'}' | b',' | b':' | b';' | b'.' => {}
            _ => return None,
        }
        if at - start > 1024 || result.len() >= 131_072 { return None; }
        result.push(Token { text: text.get(start..at)?, start, end: at });
    }
    Some(result)
}

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<Token<'a>>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str { self.tokens.get(self.i).map_or("", |t| t.text) }
    fn next(&mut self) -> Option<Token<'a>> {
        let t = *self.tokens.get(self.i)?;
        self.i += 1;
        Some(t)
    }
    fn take(&mut self, word: &str) -> bool {
        if self.peek() != word { return false; }
        self.i += 1;
        true
    }
    fn word(&mut self) -> Option<Token<'a>> {
        let t = self.next()?;
        let first = *t.text.as_bytes().first()?;
        (first.is_ascii_alphabetic() || first == b'_').then_some(t)
    }
    fn dotted(&mut self) -> Option<String> {
        let mut name = self.word()?.text.to_owned();
        while self.take(".") {
            name.push('.');
            name.push_str(self.word()?.text);
            if name.len() > 1024 { return None; }
        }
        Some(name)
    }
    fn boundary(&mut self) -> Option<()> {
        if self.take(";") || self.peek().is_empty() || self.peek() == "}" { return Some(()); }
        self.text[self.tokens[self.i - 1].end..self.tokens[self.i].start]
            .contains(['\r', '\n']).then_some(())
    }
    fn annotation(&mut self) -> Option<Option<String>> {
        if self.take(":") { Some(Some(self.word()?.text.to_owned())) } else { Some(None) }
    }
}

struct Link { from: String, name: String }
struct Site {
    owner: Option<Nat>,
    end: usize,
    arguments: Vec<Option<String>>,
    shadow: bool,
    values: Vec<Argument>,
    returned: bool,
}

#[derive(Default)]
struct Unit {
    package: Option<String>,
    imported_bytes: usize,
    imports: BTreeMap<String, Link>,
    exports: BTreeMap<String, Link>,
    names: BTreeMap<String, Vec<Nat>>,
    functions: BTreeMap<Nat, Function>,
    sites: BTreeMap<usize, Site>,
}

fn import(p: &mut Parser<'_>, unit: &mut Unit, cj: bool, export: bool) -> Option<()> {
    if cj {
        let path = p.dotted()?;
        let (from, name) = path.rsplit_once('.')?;
        let alias = if p.take("as") { p.word()?.text } else { name };
        unit.imports.insert(alias.into(), Link { from: from.into(), name: name.into() })
            .is_none().then_some(())?;
    } else {
        p.take("{").then_some(())?;
        let mut pairs = Vec::new();
        loop {
            let name = p.word()?.text;
            let alias = if p.take("as") { p.word()?.text } else { name };
            pairs.push((name, alias));
            if !p.take(",") || p.peek() == "}" { break; }
        }
        (p.take("}") && p.take("from")).then_some(())?;
        let token = p.next()?.text;
        (token.starts_with(['\'', '"']) && token.len() > 2).then_some(())?;
        let from = &token[1..token.len()-1];
        let table = if export { &mut unit.exports } else { &mut unit.imports };
        unit.imported_bytes += from.len() * pairs.len();
        if unit.imported_bytes > 2 * 1024 * 1024 { return None; }
        for (name, alias) in pairs {
            table.insert(alias.into(), Link { from: from.into(), name: name.into() })
                .is_none().then_some(())?;
        }
    }
    p.boundary()
}

type Params = BTreeMap<String, (usize, Option<String>)>;

fn argument(token: &str, params: &Params, cj: bool) -> Option<Option<String>> {
    if let Some((_, ty)) = params.get(token) { return Some(ty.clone()); }
    let ty = match token {
        "true" | "false" => if cj { "Bool" } else { "boolean" },
        s if s.starts_with('"') || (!cj && s.starts_with('\'')) => if cj { "String" } else { "string" },
        s if s.bytes().all(|b| b.is_ascii_digit()) => {
            if cj { return Some(None); }
            "number"
        }
        _ => return None,
    };
    Some(Some(ty.into()))
}

// A complete, flat body is required: a local declaration, lambda, assignment,
// member access or an indirect call cannot be skipped during shadow analysis.
fn body(p: &mut Parser<'_>, unit: &mut Unit, cj: bool, owner: Option<&Nat>, params: &Params)
    -> Option<Option<usize>>
{
    p.take("{").then_some(())?;
    let mut returned_parameter = None;
    while !p.take("}") {
        let returned = p.take("return");
        let name = p.next()?;
        // A line break after return may terminate the statement in ArkTS.
        if returned && p.text[p.tokens[p.i - 2].end..name.start].contains(['\r', '\n']) {
            return None;
        }
        if p.take("(") {
            let mut arguments = Vec::new();
            let mut values = Vec::new();
            if !p.take(")") {
                loop {
                    let token = p.next()?;
                    arguments.push(argument(token.text, params, cj)?);
                    values.push(Argument { start: token.start, end: token.end,
                        parameter: params.get(token.text).map(|(i, _)| *i) });
                    if !p.take(",") { break; }
                }
                p.take(")").then_some(())?;
            }
            unit.sites.insert(name.start, Site {
                owner: owner.cloned(), end: p.tokens[p.i - 1].end,
                arguments, values, returned, shadow: params.contains_key(name.text),
            });
        } else {
            argument(name.text, params, cj)?;
            if returned { returned_parameter = params.get(name.text).map(|(i, _)| *i); }
        }
        p.boundary()?;
        if returned && p.peek() != "}" { return None; }
    }
    Some(returned_parameter)
}

fn parse(id: &Nat, cj: bool, text: &str, anchors: &BTreeMap<usize, &Symbol>) -> Option<Unit> {
    let mut p = Parser { text, tokens: lex(text)?, i: 0 };
    let mut unit = Unit::default();
    if cj && p.take("package") {
        unit.package = Some(p.dotted()?);
        p.boundary()?;
    }
    while !p.peek().is_empty() {
        if p.take(";") { continue; }
        if p.take("import") { import(&mut p, &mut unit, cj, false)?; continue; }
        let exported = p.take(if cj { "public" } else { "export" });
        if !cj && exported && p.peek() == "{" {
            import(&mut p, &mut unit, false, true)?;
            continue;
        }
        let main = cj && !exported && p.take("main");
        let owner = if main { None } else {
            p.take(if cj { "func" } else { "function" }).then_some(())?;
            let name = p.word()?;
            let anchor = *anchors.get(&name.start)?;
            if anchor.role != SymbolRole::Declaration || anchor.end != name.end { return None; }
            unit.names.entry(name.text.into()).or_default().push(anchor.occurrence.clone());
            Some(anchor.occurrence.clone())
        };
        p.take("(").then_some(())?;
        let mut params = Params::new();
        let mut parameters = Vec::new();
        if !p.take(")") {
            loop {
                let name = p.word()?.text;
                let ty = p.annotation()?;
                if ty.as_ref().is_some_and(|s| s.len() > 128) { return None; }
                if params.insert(name.into(), (parameters.len(), ty.clone())).is_some() { return None; }
                parameters.push(ty);
                if !p.take(",") { break; }
            }
            p.take(")").then_some(())?;
        }
        let result = p.annotation()?;
        let returns_parameter = body(&mut p, &mut unit, cj, owner.as_ref(), &params)?;
        if let Some(key) = owner {
            unit.functions.insert(key, Function { file: id.clone(), parameters, result, exported, returns_parameter });
        }
    }
    if unit.names.keys().any(|n| unit.imports.contains_key(n) || unit.exports.contains_key(n)) {
        return None;
    }
    Some(unit)
}

// Resolve repository-relative paths against the inventory only. A bare
// specifier needs a separately proven dependency map, never a slot guess.
fn relative(file: &File, spec: &str) -> Option<File> {
    if !spec.starts_with("./") && !spec.starts_with("../") { return None; }
    let mut parts: Vec<_> = std::str::from_utf8(&file.path).ok()?.split('/').collect();
    parts.pop()?;
    for part in spec.split('/') {
        match part {
            "." => {}
            ".." => { parts.pop()?; }
            "" => return None,
            s if s.contains(['\\', ':', '#', '?', '%']) => return None,
            s => parts.push(s),
        }
    }
    let last = spec.rsplit('/').next()?;
    if matches!(last, "." | "..") { return None; }
    let mut path = parts.join("/");
    if !last.ends_with(".ets") {
        if last.contains('.') { return None; }
        path.push_str(".ets");
    }
    Some(File { slot: file.slot.clone(), path: path.into_bytes() })
}

fn directory(file: &File) -> File {
    let cut = file.path.iter().rposition(|b| *b == b'/').unwrap_or(0);
    File { slot: file.slot.clone(), path: file.path[..cut].to_vec() }
}

type Package = (Option<String>, String);
#[derive(Default)]
struct Registry {
    paths: BTreeMap<File, Nat>,
    units: BTreeMap<Nat, Unit>,
    packages: BTreeMap<Package, BTreeSet<File>>,
    declarations: BTreeMap<(Package, String), Vec<Nat>>,
    incomplete: BTreeSet<File>,
}

impl Registry {
    fn ark<'a>(&'a self, file: &File, mut link: &'a Link) -> Option<&'a [Nat]> {
        let mut next = relative(file, &link.from)?;
        // Export cycles and long or unsupported routes remain unresolved.
        for _ in 0..32 {
            let (path, id) = self.paths.get_key_value(&next)?;
            let unit = self.units.get(id)?;
            if let Some(ids) = unit.names.get(&link.name) { return Some(ids); }
            link = unit.exports.get(&link.name)?;
            next = relative(path, &link.from)?;
        }
        None
    }

    fn scope<'a>(&'a self, file: &File, unit: &'a Unit, name: &str)
        -> Option<(&'a [Nat], bool)>
    {
        let import = unit.imports.get(name);
        if file.path.ends_with(b".ets") {
            if let Some(link) = import { return Some((self.ark(file, link)?, true)); }
            return Some((unit.names.get(name)?, false));
        }
        let here = directory(file);
        if self.incomplete.contains(&here) { return None; }
        if let Some(current) = &unit.package {
            let package = (file.slot.clone(), current.clone());
            if self.packages.get(&package)?.len() != 1 { return None; }
            if let Some(local) = self.declarations.get(&(package, name.to_owned())) {
                return import.is_none().then_some((local.as_slice(), false));
            }
        } else {
            // Without a package declaration no other source is implicitly joined.
            if let Some(local) = unit.names.get(name) { return Some((local, false)); }
        }
        let link = import?;
        let package = (file.slot.clone(), link.from.clone());
        let roots = self.packages.get(&package)?;
        if roots.len() != 1 || self.incomplete.contains(roots.first()?) { return None; }
        Some((self.declarations.get(&(package, link.name.clone()))?, true))
    }

    fn bind(&self, file: &File, symbol: &Symbol, start: usize, end: usize,
            functions: &BTreeMap<Nat, Function>) -> Call {
        let mut call = Call {
            owner: None, reference: symbol.occurrence.clone(), target: None,
            arguments: Vec::new(), returned: false, previous_site: None,
            candidates: BTreeSet::new(), reason: Some("unsupported-scope".into()),
        };
        let Some(unit) = self.units.get(&symbol.file) else { return call };
        let Some(site) = unit.sites.get(&start) else { return call };
        if start != symbol.start || site.end != end { return call; }
        call.owner = site.owner.clone();
        call.returned = site.returned;
        if site.shadow {
            call.reason = Some("shadowed".into());
            return call;
        }
        let Some((ids, public)) = self.scope(file, unit, &symbol.spelling) else {
            call.reason = Some("unresolved-binding".into());
            return call;
        };
        if ids.len() > 64 {
            call.reason = Some("candidate-limit".into());
            return call;
        }
        for id in ids {
            if functions.get(id).is_some_and(|f| !public || f.exported) {
                call.candidates.insert(id.clone());
            }
        }
        let reason = if call.candidates.is_empty() {
            "not-exported"
        } else if ids.len() != 1 {
            "ambiguous"
        } else if site.owner.is_none() {
            "unanchored-owner"
        } else if let Some(f) = functions.get(&ids[0]) {
            let cj = file.path.ends_with(b".cj");
            if f.parameters.len() != site.arguments.len() {
                "arity"
            } else if !f.parameters.iter().zip(&site.arguments).all(|(ty, value)| {
                let Some(ty) = ty.as_deref() else { return false };
                let basic = if cj {
                    matches!(ty, "Int8" | "Int16" | "Int32" | "Int64" | "UInt8" | "UInt16"
                        | "UInt32" | "UInt64" | "Float32" | "Float64" | "Bool")
                } else {
                    matches!(ty, "number" | "string" | "boolean")
                };
                basic && value.as_deref() == Some(ty)
            }) {
                "unverified-arguments"
            } else {
                call.target = call.candidates.pop_first();
                call.arguments = site.values.clone();
                call.reason = None;
                return call;
            }
        } else {
            "missing-declaration"
        };
        call.reason = Some(reason.into());
        call
    }
}

/// The caller must provide the exhaustive verified files and syntax symbols
/// for the same release. Incremental reuse must include negative lookups
/// (new files, aliases, overloads) in the same slot and language.
pub fn resolve(
    files: &BTreeMap<Nat, (&File, &[u8])>,
    symbols: &[Symbol],
    cancelled: &dyn Fn() -> bool,
) -> Result<Index, Failure> {
    let check = || if cancelled() { Err(Failure::Cancelled) } else { Ok(()) };
    check()?;
    let mut anchors = BTreeMap::<Nat, BTreeMap<usize, &Symbol>>::new();
    let mut used = BTreeSet::new();
    for symbol in symbols {
        check()?;
        let (_, bytes) = files.get(&symbol.file).ok_or(Failure::Invalid)?;
        if symbol.spelling.is_empty()
            || bytes.get(symbol.start..symbol.end) != Some(symbol.spelling.as_bytes())
            || !used.insert(&symbol.occurrence)
            || anchors.entry(symbol.file.clone()).or_default().insert(symbol.start, symbol).is_some()
        { return Err(Failure::Invalid); }
        if let SymbolRole::UnresolvedCall { site, start, end } = &symbol.role {
            if *start > symbol.start || *end < symbol.end || *end > bytes.len() || !used.insert(site) {
                return Err(Failure::Invalid);
            }
        }
    }
    let mut registry = Registry::default();
    let mut index = Index::default();
    let empty = BTreeMap::new();
    for (id, &(file, bytes)) in files {
        check()?;
        if registry.paths.insert(file.clone(), id.clone()).is_some() { return Err(Failure::Invalid); }
        let cj = file.path.ends_with(b".cj");
        if !cj && !file.path.ends_with(b".ets") { continue; }
        let parsed = std::str::from_utf8(bytes).ok().and_then(|text|
            parse(id, cj, text, anchors.get(id).unwrap_or(&empty)));
        let Some(mut unit) = parsed else {
            if cj { registry.incomplete.insert(directory(file)); }
            continue;
        };
        if let Some(name) = &unit.package {
            let package = (file.slot.clone(), name.clone());
            registry.packages.entry(package.clone()).or_default().insert(directory(file));
            for (key, ids) in &unit.names {
                registry.declarations.entry((package.clone(), key.clone())).or_default()
                    .extend(ids.iter().cloned());
            }
        }
        index.functions.append(&mut unit.functions);
        registry.units.insert(id.clone(), unit);
    }
    // Order by source position rather than occurrence allocation. Each
    // accepted body is a single straight-line block with at most one return.
    let mut ordered = BTreeMap::new();
    for symbol in symbols {
        check()?;
        if let SymbolRole::UnresolvedCall { site, start, end } = &symbol.role {
            let (file, _) = files.get(&symbol.file).ok_or(Failure::Invalid)?;
            let call = registry.bind(file, symbol, *start, *end, &index.functions);
            if let Some(owner) = &call.owner {
                ordered.insert((owner.clone(), *start), site.clone());
            }
            index.calls.insert(site.clone(), call);
        }
    }
    let mut last = BTreeMap::new();
    let mut callers = BTreeMap::<Nat, Vec<Nat>>::new();
    for ((owner, _), site) in ordered {
        check()?;
        let call = index.calls.get_mut(&site).ok_or(Failure::Invalid)?;
        call.previous_site = last.insert(owner, site.clone());
        if call.returned && let Some(target) = &call.target {
            callers.entry(target.clone()).or_default().push(site);
        }
    }
    // Each formal summary changes at most once. Match returns to the
    // originating call site, never to all callers' argument lists at once.
    let mut queue: Vec<_> = index.functions.iter().filter_map(|(id, f)|
        f.returns_parameter.map(|n| (id.clone(), n))).collect();
    while let Some((target, parameter)) = queue.pop() {
        check()?;
        for site in callers.remove(&target).unwrap_or_default() {
            let call = index.calls.get(&site).ok_or(Failure::Invalid)?;
            let Some(n) = call.arguments.get(parameter).and_then(|a| a.parameter) else { continue };
            let owner = call.owner.as_ref().ok_or(Failure::Invalid)?;
            let function = index.functions.get_mut(owner).ok_or(Failure::Invalid)?;
            if function.returns_parameter.is_some() || n >= function.parameters.len() {
                return Err(Failure::Invalid);
            }
            function.returns_parameter = Some(n);
            queue.push((owner.clone(), n));
        }
    }
    check()?;
    Ok(index)
}
