//! S01: expand a literal CMake directory without executing build scripts.
//! A path is a conjunction. Paths for the same input form a disjunction.
//! Generator expressions, unknown commands and budget exhaustion fail closed.
use super::{Source, join, safe};
use crate::workspace::frozen::{Frozen, Item};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    pub option: String,
    pub required: bool,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility { Private, Public, Interface }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub guards: Vec<Guard>,
    pub origin: Vec<Source>,
    pub visibility: Visibility,
    /// Missing in this inventory does not exclude generation at build time.
    pub captured: bool,
}

#[derive(Default, Debug)]
pub struct Targets {
    /// Target -> mount-relative source -> alternative derivations.
    pub inputs: BTreeMap<String, BTreeMap<String, Vec<Path>>>,
    pub options: BTreeMap<String, Source>,
    /// Explicit CMake link scope is distinct from a source's visibility.
    pub links: BTreeMap<String, Vec<Link>>,
    pub definitions: BTreeMap<String, Vec<Definition>>,
    pub(super) declaration: String,
    pub(super) digest: [u8; 32],
    pub(super) flags: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub source: Source,
    pub guards: Vec<Guard>,
    pub requires_product: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub visibility: Visibility,
    pub guards: Vec<Guard>,
    pub origin: Vec<Source>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Missing,
    Encoding,
    Syntax(Source),
    Unsupported(Source),
    UnknownVariable(Source),
    InvalidTarget(Source),
    Limit,
}

#[derive(Clone, PartialEq, Eq)]
struct Word {
    value: String,
    origin: Vec<Source>,
}

struct Command {
    name: String,
    args: Vec<Word>,
    at: Source,
}

fn identifier(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
}

fn commands(path: &str, text: &str) -> Result<Vec<Command>, Error> {
    let bytes = text.as_bytes();
    let source = |start, end| Source { path: path.into(), bytes: start..end };
    let mut pos = 0;
    let mut result = Vec::new();
    let mut count = 0;
    let skip = |i: &mut usize| -> Result<(), Error> {
        loop {
            while bytes.get(*i).is_some_and(u8::is_ascii_whitespace) { *i += 1; }
            if bytes.get(*i) != Some(&b'#') { return Ok(()); }
            if bytes.get(*i + 1) == Some(&b'[') {
                return Err(Error::Unsupported(source(*i, *i + 2)));
            }
            while *i < bytes.len() && bytes[*i] != b'\n' { *i += 1; }
        }
    };
    loop {
        skip(&mut pos)?;
        if pos == bytes.len() { return Ok(result); }
        let start = pos;
        while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
            pos += 1;
        }
        let name = text[start..pos].to_ascii_lowercase();
        skip(&mut pos)?;
        if name.is_empty() || bytes.get(pos) != Some(&b'(') {
            return Err(Error::Syntax(source(start, bytes.len())));
        }
        pos += 1;
        let mut args = Vec::new();
        loop {
            skip(&mut pos)?;
            count += 1;
            if count > 16384 { return Err(Error::Limit); }
            if bytes.get(pos) == Some(&b')') { pos += 1; break; }
            let begin = pos;
            let quoted = bytes.get(pos) == Some(&b'"');
            if quoted { pos += 1; }
            let first = pos;
            while let Some(&b) = bytes.get(pos) {
                if quoted && b == b'"' || !quoted && (b.is_ascii_whitespace() || b == b')' || b == b'#') {
                    break;
                }
                if matches!(b, b'\\' | b'"' | b'[' | b']' | b'(' | 0) {
                    return Err(Error::Unsupported(source(begin, pos + 1)));
                }
                pos += 1;
            }
            if pos == bytes.len() || pos - first > 2048 {
                return Err(Error::Syntax(source(start, pos)));
            }
            let token = &text[first..pos];
            if quoted {
                pos += 1;
                if bytes.get(pos).is_some_and(|b| !b.is_ascii_whitespace() && *b != b')') {
                    return Err(Error::Unsupported(source(begin, pos)));
                }
            }
            args.push(Word { value: token.into(), origin: vec![source(begin, pos)] });
        }
        result.push(Command { name, args, at: source(start, pos) });
    }
}

fn block(code: &[Command]) -> Result<(usize, usize), Error> {
    let mut stack = Vec::new();
    let mut alternative = None;
    for (i, cmd) in code.iter().enumerate() {
        match cmd.name.as_str() {
            "if" => stack.push("endif"),
            "function" => stack.push("endfunction"),
            "elseif" => return Err(Error::Unsupported(cmd.at.clone())),
            "else" if stack.len() == 1 => {
                if stack[0] != "endif" || !cmd.args.is_empty() || alternative.replace(i).is_some() {
                    return Err(Error::Syntax(cmd.at.clone()));
                }
            }
            "endif" | "endfunction" => {
                if stack.pop() != Some(cmd.name.as_str()) || !cmd.args.is_empty() {
                    return Err(Error::Syntax(cmd.at.clone()));
                }
                if stack.is_empty() { return Ok((alternative.unwrap_or(i), i)); }
            }
            _ => {}
        }
    }
    Err(Error::Syntax(code[0].at.clone()))
}

#[derive(Clone, Default)]
struct State {
    vars: BTreeMap<String, Vec<Word>>,
    guards: Vec<Guard>,
    targets: BTreeSet<String>,
    calls: Vec<Source>,
}

impl State {
    fn branch(&self, flags: &BTreeMap<String, bool>, guard: Guard) -> Option<Self> {
        if flags.get(&guard.option).is_some_and(|v| *v != guard.required)
            || self.guards.iter().any(|g| g.option == guard.option && g.required != guard.required)
        {
            return None;
        }
        let mut next = self.clone();
        next.guards.push(guard);
        Some(next)
    }

    fn expand(&self, word: &Word) -> Result<Vec<Word>, Error> {
        let source = || word.origin[0].clone();
        let Some((prefix, rest)) = word.value.split_once("${") else {
            if word.value.contains('$') { return Err(Error::Unsupported(source())); }
            return Ok(vec![word.clone()]);
        };
        let Some((name, suffix)) = rest.split_once('}') else { return Err(Error::Syntax(source())) };
        if !identifier(name) || prefix.contains('$') || suffix.contains('$') {
            return Err(Error::Unsupported(source()));
        }
        let values = self.vars.get(name).ok_or_else(|| Error::UnknownVariable(source()))?;
        if values.len() != 1 && (!prefix.is_empty() || !suffix.is_empty()) {
            return Err(Error::Unsupported(source()));
        }
        let mut expanded = Vec::new();
        for value in values {
            if value.origin.len() > 64 || prefix.len() + value.value.len() + suffix.len() > 2048 {
                return Err(Error::Limit);
            }
            let mut item = value.clone();
            item.origin.push(source());
            item.value = format!("{prefix}{}{suffix}", value.value);
            expanded.push(item);
        }
        Ok(expanded)
    }
}

fn conditions(cmd: &Command, state: &State) -> Result<Vec<Guard>, Error> {
    let mut args = cmd.args.iter();
    let mut guards = Vec::new();
    loop {
        let first = args.next().ok_or_else(|| Error::Syntax(cmd.at.clone()))?;
        let required = first.value != "NOT";
        let word = if required { first } else {
            args.next().ok_or_else(|| Error::Syntax(cmd.at.clone()))?
        };
        let values = state.expand(word)?;
        let [value] = values.as_slice() else { return Err(Error::Unsupported(cmd.at.clone())) };
        if !identifier(&value.value) || state.vars.contains_key(&value.value)
            || matches!(value.value.as_str(), "AND" | "OR" | "NOT" | "ON" | "OFF" | "TRUE" | "FALSE" | "0" | "1")
        {
            return Err(Error::Unsupported(word.origin[0].clone()));
        }
        guards.push(Guard { option: value.value.clone(), required, source: word.origin[0].clone() });
        match args.next() {
            None => return Ok(guards),
            Some(next) if next.value == "AND" => {}
            Some(next) => return Err(Error::Unsupported(next.origin[0].clone())),
        }
    }
}

struct Expansion<'a> {
    frozen: &'a Frozen,
    dir: &'a str,
    flags: &'a BTreeMap<String, bool>,
    functions: BTreeMap<String, &'a [Command]>,
    result: Targets,
    remaining: usize,
}

impl<'a> Expansion<'a> {
    fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.remaining = self.remaining.checked_sub(n).ok_or(Error::Limit)?;
        Ok(())
    }

    fn run(&mut self, mut code: &'a [Command], mut states: Vec<State>, depth: usize)
        -> Result<Vec<State>, Error>
    {
        if depth > 32 { return Err(Error::Limit); }
        while let Some(cmd) = code.first() {
            if states.is_empty() { break; }
            self.charge(states.len())?;
            if cmd.name == "function" {
                let (_, end) = block(code)?;
                let Some(name) = cmd.args.first() else { return Err(Error::Syntax(cmd.at.clone())) };
                if depth != 0 || !cmd.args.iter().all(|arg| identifier(&arg.value))
                    || self.functions.insert(name.value.to_ascii_lowercase(), &code[..end]).is_some()
                {
                    return Err(Error::Unsupported(cmd.at.clone()));
                }
                code = &code[end + 1..];
                continue;
            }
            let mut next = Vec::new();
            if cmd.name == "if" {
                let (alt, end) = block(code)?;
                for state in states {
                    let tests = conditions(cmd, &state)?;
                    let mut yes = Some(state);
                    let mut no = Vec::new();
                    // !(A AND B) = !A OR (A AND !B). Reject contradictions
                    // before evaluating any commands in the corresponding arm.
                    for test in tests {
                        let Some(current) = yes.take() else { break };
                        self.charge(1 + current.guards.len() + current.targets.len()
                            + current.vars.values().map(|v| 1 + v.len()).sum::<usize>())?;
                        let opposite = Guard { required: !test.required, ..test.clone() };
                        no.extend(current.branch(self.flags, opposite));
                        yes = current.branch(self.flags, test);
                    }
                    next.extend(self.run(&code[1..alt], yes.into_iter().collect(), depth + 1)?);
                    if alt == end { next.extend(no); }
                    else { next.extend(self.run(&code[alt + 1..end], no, depth + 1)?); }
                }
                code = &code[end + 1..];
            } else {
                for mut state in states {
                    let mut args = Vec::new();
                    for word in &cmd.args {
                        let expanded = state.expand(word)?;
                        for item in expanded {
                            // Normalize list elements before REMOVE_ITEM, not
                            // only once the eventual target consumes the list.
                            for part in item.value.split(';') {
                                self.charge(1 + item.origin.len())?;
                                args.push(Word { value: part.into(), origin: item.origin.clone() });
                            }
                        }
                    }
                    if let Some(&body) = self.functions.get(&cmd.name) {
                        let params = &body[0].args[1..];
                        if args.len() < params.len() { return Err(Error::Syntax(cmd.at.clone())); }
                        let inherited = state.vars.clone();
                        for (param, value) in params.iter().zip(&args) {
                            state.vars.insert(param.value.clone(), vec![value.clone()]);
                        }
                        state.vars.insert("ARGN".into(), args[params.len()..].to_vec());
                        state.calls.push(cmd.at.clone());
                        for mut done in self.run(&body[1..], vec![state], depth + 1)? {
                            self.charge(inherited.values().map(|v| 1 + v.len()).sum())?;
                            done.vars.clone_from(&inherited);
                            done.calls.pop();
                            next.push(done);
                        }
                    } else {
                        self.apply(cmd, &mut state, &args)?;
                        next.push(state);
                    }
                }
                code = &code[1..];
            }
            states = next;
        }
        Ok(states)
    }

    fn apply(&mut self, cmd: &Command, state: &mut State, args: &[Word]) -> Result<(), Error> {
        if matches!(cmd.name.as_str(), "project" | "cmake_minimum_required") { return Ok(()); }
        let Some(first) = args.first() else { return Err(Error::Syntax(cmd.at.clone())) };
        let name = &first.value;
        match cmd.name.as_str() {
            "option" if identifier(name) => {
                self.result.options.insert(name.clone(), first.origin[0].clone());
            }
            "set" if identifier(name) => {
                if args.iter().skip(1).any(|w| matches!(w.value.as_str(), "PARENT_SCOPE" | "CACHE")) {
                    return Err(Error::Unsupported(cmd.at.clone()));
                }
                state.vars.insert(name.clone(), args[1..].to_vec());
            }
            "list" if args.len() >= 2 && identifier(&args[1].value) => {
                let list = state.vars.entry(args[1].value.clone()).or_default();
                let items = &args[2..];
                match name.as_str() {
                    "APPEND" => list.extend_from_slice(items),
                    "PREPEND" => { list.splice(0..0, items.iter().cloned()); }
                    "REMOVE_ITEM" => list.retain(|v| !items.iter().any(|item| item.value == v.value)),
                    _ => return Err(Error::Unsupported(cmd.at.clone())),
                }
            }
            "add_library" | "add_executable" | "target_sources" => {
                self.sources(cmd, state, name, &args[1..])?;
            }
            "target_link_libraries" => {
                if !state.targets.contains(name) { return Err(Error::InvalidTarget(cmd.at.clone())); }
                let mut scope = None;
                for item in &args[1..] {
                    match item.value.as_str() {
                        "PUBLIC" => scope = Some(Visibility::Public),
                        "PRIVATE" => scope = Some(Visibility::Private),
                        "INTERFACE" => scope = Some(Visibility::Interface),
                        "debug" | "optimized" | "general" => return Err(Error::Unsupported(cmd.at.clone())),
                        _ => {
                            let visibility = scope.ok_or_else(|| Error::Unsupported(cmd.at.clone()))?;
                            self.charge(1 + item.origin.len() + state.guards.len() + state.calls.len())?;
                            let mut origin = state.calls.clone();
                            origin.push(cmd.at.clone());
                            origin.extend_from_slice(&item.origin);
                            self.result.links.entry(name.clone()).or_default().push(Link {
                                name: item.value.clone(), visibility, guards: state.guards.clone(), origin,
                            });
                        }
                    }
                }
            }
            _ => return Err(Error::Unsupported(cmd.at.clone())),
        }
        Ok(())
    }

    fn sources(&mut self, cmd: &Command, state: &mut State, name: &str, items: &[Word]) -> Result<(), Error> {
        let append = cmd.name == "target_sources";
        let valid = if append { state.targets.contains(name) } else { state.targets.insert(name.into()) };
        if !valid || !safe(name) || name.contains('/') {
            return Err(Error::InvalidTarget(cmd.at.clone()));
        }
        if !append {
            self.charge(1 + state.guards.len())?;
            let requires_product = cmd.name != "add_library"
                || !items.first().is_some_and(|w| matches!(w.value.as_str(), "INTERFACE" | "OBJECT"));
            self.result.definitions.entry(name.into()).or_default().push(Definition {
                source: cmd.at.clone(), guards: state.guards.clone(), requires_product,
            });
        }
        let mut visibility = (!append).then_some(Visibility::Private);
        self.result.inputs.entry(name.into()).or_default();
        for item in items {
            match item.value.as_str() {
                "STATIC" | "SHARED" | "MODULE" | "OBJECT" | "WIN32" | "EXCLUDE_FROM_ALL"
                    | "MACOSX_BUNDLE" if !append => continue,
                "PRIVATE" if append => { visibility = Some(Visibility::Private); continue; }
                "PUBLIC" if append => { visibility = Some(Visibility::Public); continue; }
                "INTERFACE" if append => { visibility = Some(Visibility::Interface); continue; }
                // Sources supplied in add_library(name INTERFACE ...) are
                // private to that target, unlike target_sources INTERFACE.
                "INTERFACE" if cmd.name == "add_library" => continue,
                "ALIAS" | "IMPORTED" | "FILE_SET" | "BEFORE" => {
                    return Err(Error::Unsupported(item.origin[0].clone()));
                }
                _ => {}
            }
            let visibility = visibility.ok_or_else(|| Error::Syntax(cmd.at.clone()))?;
            for input in item.value.split(';') {
                self.charge(1 + state.guards.len() + state.calls.len() + item.origin.len())?;
                let path = input.strip_prefix("./").unwrap_or(input);
                if !safe(path) || path.contains(':') { return Err(Error::Unsupported(item.origin[0].clone())); }
                let path = join(self.dir, path);
                let captured = matches!(self.frozen.files.get(path.as_bytes()), Some(Item::File { .. }));
                let mut origin = state.calls.clone();
                origin.push(cmd.at.clone());
                origin.extend_from_slice(&item.origin);
                let proof = Path { guards: state.guards.clone(), origin, visibility, captured };
                let paths = self.result.inputs.entry(name.into()).or_default().entry(path).or_default();
                if !paths.contains(&proof) { paths.push(proof); }
            }
        }
        Ok(())
    }
}

pub fn expand(frozen: &Frozen, path: &str, flags: &BTreeMap<String, bool>) -> Result<Targets, Error> {
    let Some(Item::File { bytes, .. }) = frozen.files.get(path.as_bytes()) else {
        return Err(Error::Missing);
    };
    if bytes.len() > 1024 * 1024 || path.len() > 1024 { return Err(Error::Limit); }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
    let code = commands(path, text)?;
    let mut expansion = Expansion {
        frozen, dir: path.rsplit_once('/').map_or("", |(base, _)| base), flags,
        functions: BTreeMap::new(), result: Targets::default(), remaining: 32_768,
    };
    expansion.run(&code, vec![State::default()], 0)?;
    expansion.result.declaration = path.into();
    expansion.result.digest = Sha256::digest(bytes).into();
    expansion.result.flags.clone_from(flags);
    Ok(expansion.result)
}
pub mod script;
