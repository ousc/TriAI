//! S09. Slice direct Node ESM fetch calls in an immutable, side-effect-free
//! request-construction subset. A host selects the unshadowed builtins and
//! supplies the matching deployment snapshot; never read the local process.
//! Results describe construction, not dispatch, successful I/O or R32 rows.
use super::observation::Id;
use serde::de::{self, MapAccess, Visitor};
use serde::Deserializer;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, ops::Range};

pub mod express;
pub mod gateway;
pub mod agent;
pub mod verify;
pub mod pipeline;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error { Invalid, Digest, Limit, Unsupported }
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy)]
pub struct Input {
    pub deployment: Id,
    pub source: Id,
    pub environment: Id,
}

/// Unknown keys in a partial capture differ from confirmed absence (null).
/// Keep defaults conditional on absence, including when the value is empty.
#[derive(Debug, Clone)]
pub struct Read {
    pub key: String,
    pub span: Range<usize>,
    pub fallback: Option<String>,
    pub encodings: u8,
}

#[derive(Debug, Clone)]
pub enum Piece {
    Literal(String),
    Environment(Read),
}

#[derive(Debug, Clone, Default)]
pub struct Expr {
    pub parts: Vec<Piece>,
    /// Only the transitive const definitions referenced by this expression.
    pub definitions: Vec<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct Guard {
    pub key: String,
    pub equals: bool,
    pub value: String,
    pub span: Range<usize>,
    pub definitions: Vec<Range<usize>>,
}

#[derive(Debug)]
pub struct Value {
    pub expression: Expr,
    /// None preserves a symbolic expression instead of inventing a value.
    pub resolved: Option<String>,
}

#[derive(Debug)]
pub struct Address {
    pub origin: String,
    pub path: String,
    /// Ordered raw pairs; distinguish "?k" from "?k=" and keep duplicates.
    pub parameters: Vec<(String, Option<String>)>,
}

#[derive(Debug)]
pub struct Request {
    pub input: Input,
    pub send: Range<usize>,
    pub guards: Vec<Guard>,
    /// Method as constructed, before Fetch normalization.
    pub method: Value,
    pub url: Value,
    pub address: Option<Address>,
    pub body: Option<Value>,
}

type Environment = BTreeMap<String, Option<String>>;
struct Snapshot;
impl<'de> Visitor<'de> for Snapshot {
    type Value = Environment;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a partial environment object with unique keys")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> std::result::Result<Environment, M::Error> {
        let mut entries = Environment::new();
        while let Some((k, v)) = map.next_entry::<String, Option<String>>()? {
            if entries.insert(k, v).is_some() { return Err(de::Error::custom("duplicate key")); }
        }
        Ok(entries)
    }
}

/// Both arguments are the original, independently pinned bytes. No command,
/// expression, URL or module in them is executed.
pub fn extract(input: Input, source: &[u8], environment: &[u8]) -> Result<Vec<Request>> {
    if source.len() > 1024*1024 || environment.len() > 1024*1024 { return Err(Error::Limit); }
    if Id::from(Sha256::digest(source)) != input.source
        || Id::from(Sha256::digest(environment)) != input.environment
    { return Err(Error::Digest); }
    let mut de = serde_json::Deserializer::from_slice(environment);
    let env = de.deserialize_map(Snapshot).map_err(|_| Error::Invalid)?;
    de.end().map_err(|_| Error::Invalid)?;
    let mut p = Parser {
        input, env, raw: std::str::from_utf8(source).map_err(|_| Error::Invalid)?,
        at: 0, left: 8*1024*1024, bindings: BTreeMap::new(), guards: vec![], requests: vec![],
    };
    p.block(0)?;
    Ok(p.requests)
}

struct Parser<'a> {
    raw: &'a str,
    at: usize,
    input: Input,
    env: Environment,
    left: usize,
    bindings: BTreeMap<&'a str, Expr>,
    guards: Vec<Guard>,
    requests: Vec<Request>,
}

fn name_byte(b: u8) -> bool { b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') }

impl Expr {
    fn text(value: &str) -> Self {
        Self { parts: vec![Piece::Literal(value.to_owned())], definitions: vec![] }
    }
    fn cost(&self) -> usize {
        self.definitions.len()*16 + self.parts.iter().map(|p| 96 + match p {
            Piece::Literal(s) => s.len(),
            Piece::Environment(r) => r.key.len() + r.fallback.as_ref().map_or(0, String::len),
        }).sum::<usize>()
    }
    fn append(&mut self, rhs: Self) {
        self.parts.extend(rhs.parts);
        self.definitions.extend(rhs.definitions);
    }
}

fn component(s: &str) -> String {
    const HEX: &[u8;16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

/// Preserve literal request components only. Never infer a service from a
/// relative URL, an unresolved host or a URL requiring browser repairs.
fn address(url: &str) -> Option<Address> {
    if url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') { return None; }
    let url = url.split('#').next()?;
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let stop = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..stop];
    if authority.is_empty() || !authority.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b)) {
        return None;
    }
    if let Some((host, port)) = authority.split_once(':') {
        if host.is_empty() || port.parse::<u16>().is_err() { return None; }
    }
    let suffix = &rest[stop..];
    let (path, query) = suffix.split_once('?').unwrap_or((suffix, ""));
    let parameters = query.split('&').filter(|p| !p.is_empty()).map(|pair| {
        match pair.split_once('=') {
            Some((k,v)) => (k.to_owned(), Some(v.to_owned())),
            None => (pair.to_owned(), None),
        }
    }).collect();
    Some(Address {
        origin: url[..url.len()-suffix.len()].to_owned(),
        path: if path.is_empty() { "/".into() } else { path.into() }, parameters,
    })
}

impl<'a> Parser<'a> {
    fn charge(&mut self, n: usize) -> Result<()> {
        self.left = self.left.checked_sub(n).ok_or(Error::Limit)?;
        Ok(())
    }
    fn rest(&self) -> &'a str { &self.raw[self.at..] }
    fn space(&mut self) -> Result<()> {
        loop {
            self.at = self.raw.len() - self.rest().trim_start_matches([' ', '\n', '\t', '\r']).len();
            if self.rest().starts_with("//") {
                self.at += self.rest().find(['\r','\n','\u{2028}','\u{2029}']).unwrap_or(self.rest().len());
            } else if self.rest().starts_with("/*") {
                self.at += 2;
                self.at += self.rest().find("*/").ok_or(Error::Invalid)? + 2;
            } else { return Ok(()); }
        }
    }
    fn eat(&mut self, s: &str) -> Result<bool> {
        self.space()?;
        if !self.rest().starts_with(s) { return Ok(false); }
        if s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && self.rest().as_bytes().get(s.len()).is_some_and(|&b| name_byte(b))
        { return Ok(false); }
        self.at += s.len();
        Ok(true)
    }
    fn need(&mut self, s: &str) -> Result<()> {
        if self.eat(s)? { Ok(()) } else { Err(Error::Unsupported) }
    }
    fn name(&mut self) -> Result<&'a str> {
        self.space()?;
        let start = self.at;
        if self.rest().as_bytes().first().is_some_and(u8::is_ascii_digit) { return Err(Error::Invalid); }
        self.at += self.rest().bytes().take_while(|&b| name_byte(b)).count();
        if self.at == start { return Err(Error::Invalid); }
        Ok(&self.raw[start..self.at])
    }
    fn literal(&mut self) -> Result<String> {
        self.space()?;
        let quote = self.rest().chars().next().ok_or(Error::Invalid)?;
        if !matches!(quote, '"' | '\'') { return Err(Error::Unsupported); }
        self.at += 1;
        let end = self.rest().find([quote, '\\', '\r', '\n']).ok_or(Error::Invalid)?;
        let value = &self.rest()[..end];
        self.at += end;
        if !self.rest().starts_with(quote) { return Err(Error::Unsupported); }
        self.at += 1;
        Ok(value.to_owned())
    }
    fn atom(&mut self, depth: usize) -> Result<Expr> {
        if depth > 32 { return Err(Error::Limit); }
        self.charge(128)?;
        self.space()?;
        let start = self.at;
        if self.eat("(")? {
            let expr = self.expr(depth+1)?;
            self.need(")")?;
            return Ok(expr);
        }
        if self.rest().starts_with(['"', '\'']) { return Ok(Expr::text(&self.literal()?)); }
        if self.eat("`")? {
            // Even a single interpolation converts undefined to a string.
            let mut value = Expr::text("");
            loop {
                let end = self.rest().find(['`', '$', '\\', '\r']).ok_or(Error::Invalid)?;
                if end != 0 { value.append(Expr::text(&self.rest()[..end])); }
                self.at += end;
                if self.rest().starts_with('`') { self.at += 1; break; }
                if !self.rest().starts_with("${") { return Err(Error::Unsupported); }
                self.at += 2;
                value.append(self.expr(depth+1)?);
                self.need("}")?;
            }
            return Ok(value);
        }
        if self.eat("encodeURIComponent")? {
            self.need("(")?;
            let mut e = self.expr(depth+1)?;
            self.need(")")?;
            self.charge(e.cost()*3)?;
            for part in &mut e.parts {
                match part {
                    Piece::Literal(s) => *s = component(s),
                    Piece::Environment(r) => {
                        if r.encodings >= 8 { return Err(Error::Limit); }
                        r.encodings += 1;
                    }
                }
            }
            return Ok(e);
        }
        if self.eat("process")? {
            self.need(".")?;
            self.need("env")?;
            self.need(".")?;
            let key = self.name()?.to_owned();
            let read = Read { key, span: start..self.at, fallback: None, encodings: 0 };
            return Ok(Expr { parts: vec![Piece::Environment(read)], definitions: vec![] });
        }
        let key = self.name()?;
        let cost = self.bindings.get(key).ok_or(Error::Unsupported)?.cost();
        self.charge(cost)?;
        Ok(self.bindings[key].clone())
    }
    fn expr(&mut self, depth: usize) -> Result<Expr> {
        let mut e = self.atom(depth)?;
        while self.eat("+")? { e.append(self.atom(depth)?); }
        if self.eat("??")? {
            let [Piece::Environment(read)] = e.parts.as_mut_slice() else { return Err(Error::Unsupported) };
            if read.fallback.is_some() || read.encodings != 0 { return Err(Error::Unsupported); }
            read.fallback = Some(self.literal()?);
        }
        Ok(e)
    }

    fn guard(&mut self) -> Result<Guard> {
        self.need("(")?;
        let start = self.at;
        let expression = self.atom(0)?;
        let [Piece::Environment(r)] = expression.parts.as_slice() else { return Err(Error::Unsupported) };
        if r.encodings != 0 || r.fallback.is_some() { return Err(Error::Unsupported); }
        let equals = if self.eat("===")? { true } else { self.need("!==")?; false };
        let value = self.literal()?;
        self.need(")")?;
        Ok(Guard { key: r.key.clone(), equals, value, span: start..self.at,
            definitions: expression.definitions })
    }

    fn possible(&self) -> bool {
        self.guards.iter().all(|g| {
            if let Some(entry) = self.env.get(&g.key) {
                (entry.as_ref() == Some(&g.value)) == g.equals
            } else if g.equals {
                self.guards.iter().all(|other| {
                    other.key != g.key || (other.value == g.value) == other.equals
                })
            } else { true }
        })
    }

    fn resolve(&mut self, expression: Expr) -> Result<Value> {
        let mut rendered = String::new();
        let mut complete = true;
        for part in &expression.parts {
            match part {
                Piece::Literal(value) => {
                    self.charge(value.len())?;
                    rendered.push_str(value);
                }
                Piece::Environment(read) => {
                    let selected = match self.env.get(&read.key) {
                        Some(value) => value.as_ref().or(read.fallback.as_ref()),
                        None => self.guards.iter().find(|g| g.key == read.key && g.equals).map(|g| &g.value),
                    };
                    let Some(value) = selected else { complete = false; continue };
                    if value.len() > self.left { return Err(Error::Limit); }
                    let mut value = value.clone();
                    self.charge(value.len())?;
                    for _ in 0..read.encodings {
                        self.charge(value.len()*3)?;
                        value = component(&value);
                    }
                    rendered.push_str(&value);
                }
            }
        }
        Ok(Value { expression, resolved: complete.then_some(rendered) })
    }

    fn send(&mut self, start: usize) -> Result<()> {
        self.need("fetch")?;
        self.need("(")?;
        let url = self.expr(0)?;
        let mut method = None;
        let mut body = None;
        if self.eat(",")? {
            self.need("{")?;
            while !self.eat("}")? {
                let key = self.name()?;
                let field = match key {
                    "method" => &mut method,
                    "body" => &mut body,
                    _ => return Err(Error::Unsupported),
                };
                if field.is_some() { return Err(Error::Invalid); }
                self.space()?;
                if self.eat(":")? {
                    *field = Some(self.expr(0)?);
                } else {
                    let value = self.bindings.get(key).ok_or(Error::Unsupported)?;
                    let cost = value.cost();
                    self.charge(cost)?;
                    *field = Some(self.bindings[key].clone());
                }
                if !self.eat(",")? { self.need("}")?; break; }
            }
        }
        self.need(")")?;
        let send = start..self.at;
        self.need(";")?;
        if !self.possible() { return Ok(()); }
        let cost = self.guards.iter().map(|g| 96 + g.key.len() + g.value.len()
            + 16*g.definitions.len()).sum::<usize>();
        self.charge(cost+512)?;
        let method = self.resolve(method.unwrap_or_else(|| Expr::text("GET")))?;
        let body = body.map(|expr| self.resolve(expr)).transpose()?;
        let url = self.resolve(url)?;
        if let Some(s) = &url.resolved {
            if s.bytes().filter(|&b| b == b'&').count() > 4096 { return Err(Error::Limit); }
        }
        let address = url.resolved.as_deref().and_then(address);
        self.requests.push(Request { input: self.input, send, guards: self.guards.clone(),
            method, url, address, body });
        Ok(())
    }

    fn block(&mut self, depth: usize) -> Result<()> {
        if depth > 32 { return Err(Error::Limit); }
        let mut locals = Vec::new();
        loop {
            self.space()?;
            if depth == 0 && self.rest().is_empty() { break; }
            if depth != 0 && self.eat("}")? { break; }
            let start = self.at;
            if self.eat("const")? {
                let key = self.name()?;
                if matches!(key, "fetch" | "process" | "encodeURIComponent" | "await" | "if" | "else" | "const")
                    || self.bindings.contains_key(key)
                { return Err(Error::Unsupported); }
                self.need("=")?;
                let mut value = self.expr(0)?;
                self.need(";")?;
                value.definitions.push(start..self.at);
                self.bindings.insert(key, value);
                locals.push(key);
            } else if self.eat("if")? {
                let mut guard = self.guard()?;
                self.need("{")?;
                self.guards.push(guard.clone());
                self.block(depth+1)?;
                self.guards.pop();
                if self.eat("else")? {
                    self.need("{")?;
                    guard.equals = !guard.equals;
                    self.guards.push(guard);
                    self.block(depth+1)?;
                    self.guards.pop();
                }
            } else {
                self.eat("await")?;
                self.space()?;
                self.send(self.at)?;
            }
        }
        for key in locals { self.bindings.remove(key); }
        Ok(())
    }
}
