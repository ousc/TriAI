//! Source-bound S01 proposals for blocked custom commands. Only symbolic
//! paths cross this boundary. Commands and directory probes never execute.
use super::{commands, expand, identifier, safe, Error, Frozen, Item};
use crate::production::proposal::{self, Answer, Slice};
use std::collections::{BTreeMap, BTreeSet};

pub enum Request<'a> {
    Resolved,
    CollectToolchain,
    Propose(Task<'a>),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Witness {
    pub toolchain: [u8; 32],
    pub declaration: super::Source,
    pub output: String,
    pub bindings: BTreeMap<String, String>,
    pub branch: BTreeMap<String, bool>,
}

pub struct Task<'a> {
    toolchain: [u8; 32],
    declaration: super::Source,
    slices: Vec<Slice<'a>>,
    names: BTreeSet<String>,
    flags: BTreeMap<String, bool>,
    template: String,
    definitions: BTreeMap<String, String>,
    limits: BTreeMap<String, BTreeSet<String>>,
}

fn split(expr: &str) -> Option<(&str, &str)> {
    let (key, tail) = expr.strip_prefix("${")?.split_once('}')?;
    if !identifier(key) || !tail.starts_with('/') || !literal(&tail[1..]) { return None; }
    Some((key, tail))
}

fn literal(path: &str) -> bool {
    path.len() <= 2048 && safe(path)
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-./".contains(&b))
}

impl<'a> Task<'a> {
    pub fn visible(&self) -> &[Slice<'a>] { &self.slices }
    pub fn variables(&self) -> &BTreeSet<String> { &self.names }
    pub fn branch(&self) -> &BTreeMap<String, bool> { &self.flags }

    /// The answer selects one expression. Recompute its concrete witness
    /// from host-supplied finite inputs, without taking values from the model.
    pub fn evaluate(&self, answer: &[u8], bindings: BTreeMap<String, String>,
        flags: &BTreeMap<String, bool>) -> Option<Witness>
    {
        let p = proposal::parse("S01", &self.slices, answer).ok()?;
        let Answer::Candidate { operator, arguments, conditions } = p.answer() else { return None };
        if operator != "path" || !conditions.is_empty() || arguments.len() != 3
            || !bindings.keys().eq(self.names.iter())
            || self.flags.iter().any(|(key, required)| flags.get(key) != Some(required))
            || bindings.iter().any(|(key, value)| !self.limits.get(key).is_some_and(|s| s.contains(value)))
        { return None; }
        // Three separate slices: variable name, suffix and complete output.
        for (i, span) in arguments.iter().enumerate() {
            if span.slice != i || p.resolve(*span).ok()? != self.slices[i].bytes { return None; }
        }
        let (mut key, suffix) = split(&self.template)?;
        let mut path = suffix.to_owned();
        for _ in 0..=32 {
            let value = self.definitions.get(key).or_else(|| bindings.get(key))?;
            if literal(value) {
                path.insert_str(0, value);
                return literal(&path).then(|| Witness {
                    toolchain: self.toolchain, declaration: self.declaration.clone(),
                    output: path, bindings: bindings.clone(), branch: self.flags.clone(),
                });
            }
            let (parent, part) = split(value)?;
            path.insert_str(0, part);
            if path.len() > 2048 { return None; }
            key = parent;
        }
        None
    }
}

/// An unsupported script can expose a single blocked OUTPUT and only its
/// transitive inputs. Branch-local assignments outside this path are ignored.
/// A later merge of ambiguous definitions is outside this subset.
pub fn prepare<'a>(
    frozen: &'a Frozen, file: &str, flags: &BTreeMap<String, bool>,
    toolchain: Option<[u8; 32]>, limits: &BTreeMap<String, BTreeSet<String>>,
) -> Result<Request<'a>, Error> {
    let blocked = match expand(frozen, file, flags) {
        Ok(_) => return Ok(Request::Resolved),
        Err(Error::Unsupported(s) | Error::UnknownVariable(s)) => s,
        Err(e) => return Err(e),
    };
    let Some(toolchain) = toolchain else { return Ok(Request::CollectToolchain) };
    let Some(Item::File { bytes, .. }) = frozen.files.get(file.as_bytes()) else {
        return Err(Error::Missing);
    };
    let code = commands(file, std::str::from_utf8(bytes).map_err(|_| Error::Encoding)?)?;
    let fail = || Error::Unsupported(blocked.clone());
    let index = code.iter().position(|c| c.at.bytes.start <= blocked.bytes.start
        && blocked.bytes.end <= c.at.bytes.end).ok_or_else(fail)?;
    let command = &code[index];
    if command.name != "add_custom_command" || command.args.len() < 4
        || command.args[0].value != "OUTPUT" || command.args[2].value != "COMMAND"
    { return Err(fail()); }
    let output = &command.args[1];
    let (root, tail) = split(&output.value).ok_or_else(fail)?;
    let origin = &output.origin[0].bytes;
    let start = origin.start + usize::from(bytes[origin.start] == b'"');
    let end = start + output.value.len();
    let mut slices = Vec::new();
    let mut expose = |range: std::ops::Range<usize>| {
        slices.push(Slice { start: range.start as u64, bytes: &bytes[range] });
    };
    expose(start + 2..start + 2 + root.len());
    expose(end - tail.len() + 1..end);
    expose(start..end);
    // Expose only the generator identity, never unrelated command arguments.
    expose(command.args[3].origin[0].bytes.clone());
    let mut guards = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut definitions = BTreeMap::new();
    let mut bounded = BTreeMap::new();
    let mut wanted = Some(root);
    let mut directory = None;
    let mut opposite = false;
    let mut skip = 0usize;
    let mut merged = false;
    for c in code[..index].iter().rev() {
        match c.name.as_str() {
            "endif" => { skip += 1; merged = true; continue; }
            "if" if skip > 0 => { skip -= 1; continue; }
            _ if skip > 0 => continue,
            "else" if !opposite => { opposite = true; continue; }
            "if" => {
                let [flag] = c.args.as_slice() else { return Err(fail()) };
                let required = !opposite;
                if !identifier(&flag.value) || flags.get(&flag.value).is_some_and(|b| *b != required)
                    || guards.insert(flag.value.clone(), required).is_some_and(|b| b != required)
                { return Err(fail()); }
                opposite = false;
                expose(c.at.bytes.clone());
            }
            "elseif" | "function" | "endfunction" | "macro" | "endmacro" => return Err(fail()),
            "set" | "find_path" if wanted.is_some() && c.args.first().map(|a| a.value.as_str()) == wanted => {
                if merged || opposite || definitions.len() >= 32 { return Err(fail()); }
                expose(c.at.bytes.clone());
                if c.name == "find_path" { directory = wanted.take(); continue; }
                let [key, value] = c.args.as_slice() else { return Err(fail()) };
                if definitions.insert(key.value.clone(), value.value.clone()).is_some() {
                    return Err(fail());
                }
                wanted = if literal(&value.value) { None } else {
                    Some(split(&value.value).ok_or_else(fail)?.0)
                };
            }
            _ => {}
        }
    }
    if opposite || skip != 0 || slices.len() > 64 { return Err(fail()); }
    if let Some(key) = wanted.or(directory) {
        if definitions.contains_key(key) { return Err(fail()); }
        let values = limits.get(key).ok_or_else(fail)?;
        if values.is_empty() || values.len() > 128 || !values.iter().all(|s| literal(s)) {
            return Err(fail());
        }
        bounded.insert(key.to_owned(), values.clone());
        names.insert(key.to_owned());
    }
    Ok(Request::Propose(Task { toolchain, declaration: command.at.clone(), slices, names, definitions, flags: guards,
        template: output.value.clone(), limits: bounded }))
}
