//! Default Express 5 application and Router registrations in one ESM entry.
//! Only named handlers with inspectable terminal/next behavior are accepted.
//! A label or a URL spelling is never sufficient to infer dispatch.
use super::{BTreeMap, Digest, Error, Id, Input, Parser, Range, Result, Sha256};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
struct Package { name: String, version: String }

#[derive(Debug)]
pub struct Service {
    pub deployment: Id,
    pub source: Id,
    pub manifest: Id,
    pub version: String,
    pub listen: Range<usize>,
    pub port: u16,
    root: String,
    routers: BTreeMap<String, Vec<Layer>>,
    callbacks: BTreeMap<String, Callback>,
}

#[derive(Debug)]
pub struct Layer {
    pub registration: Range<usize>,
    /// None is a prefix middleware layer, not a wildcard HTTP verb.
    pub method: Option<String>,
    pub pattern: String,
    pub chain: Vec<String>,
}

#[derive(Debug)]
struct Callback {
    definition: Range<usize>,
    guard: Option<Gate>,
    effect: Effect,
}

#[derive(Debug)]
struct Gate {
    span: Range<usize>,
    header: String,
    equal: bool,
    expected: String,
    terminal: Effect,
}

#[derive(Debug)]
enum Effect { Next, End(u16), Redirect(u16, String) }

/// The host supplies the actual path as received by Express, excluding the
/// query, and the original middleware-visible headers. Missing observations
/// must not be interpreted as absent headers.
pub struct Incoming<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a BTreeMap<String, String>,
    pub headers_complete: bool,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dimension<'a> { Method, Path, Header(&'a str) }

#[derive(Debug)]
pub enum Visit<'a> {
    Compare { layer: &'a Layer, offset: usize, matched: bool },
    Mount { layer: &'a Layer, router: &'a str, consumed: Range<usize> },
    Return { router: &'a str, restored: usize },
    Gate { condition: Range<usize>, terminated: bool },
    Next { function: &'a str },
}

/// Status is the value selected by application code, prior to transport and
/// cache handling. This is a dispatch path, not a captured HTTP response.
#[derive(Debug)]
pub enum Outcome<'a> {
    Redirect { function: &'a str, definition: Range<usize>, status: u16, location: &'a str },
    Handler { function: &'a str, definition: Range<usize>, status: u16 },
    Reject { function: &'a str, definition: Range<usize>, status: u16 },
    Fallback { function: &'a str, definition: Range<usize>, status: u16 },
    /// No selected application callback. No synthetic 404 handler.
    Fallthrough,
}

#[derive(Debug)]
pub struct Dispatch<'a> {
    pub dimensions: BTreeSet<Dimension<'a>>,
    pub visits: Vec<Visit<'a>>,
    pub outcome: Outcome<'a>,
}

fn valid_path(path: &str, parameters: bool) -> bool {
    if path == "/" { return true; }
    path.strip_prefix('/').is_some_and(|p| p.split('/').all(|s| {
        if let Some(key) = s.strip_prefix(':') {
            return parameters && key.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        }
        !matches!(s, "" | "." | "..")
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
    }))
}

fn verb(s: &str) -> bool {
    matches!(s, "get" | "post" | "put" | "delete" | "patch" | "head" | "options")
}

fn header_key(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The package bytes must be the independently resolved dependency for the
/// imported module in this deployment. No search on the local Node path.
pub fn extract(deployment: Id, source: Id, raw: &[u8], manifest: Id, package: &[u8]) -> Result<Service> {
    if raw.len() > 1024*1024 || package.len() > 1024*1024 { return Err(Error::Limit); }
    if Id::from(Sha256::digest(raw)) != source || Id::from(Sha256::digest(package)) != manifest {
        return Err(Error::Digest);
    }
    let pkg: Package = serde_json::from_slice(package).map_err(|_| Error::Invalid)?;
    let numbers: Vec<_> = pkg.version.split('.').collect();
    if pkg.name != "express" || numbers.len() != 3 || numbers[0] != "5"
        || numbers.iter().any(|n| n.parse::<u32>().is_err() || !n.bytes().all(|b| b.is_ascii_digit()))
    { return Err(Error::Unsupported); }
    let mut p = Parser {
        raw: std::str::from_utf8(raw).map_err(|_| Error::Invalid)?,
        input: Input { deployment, source, environment: manifest },
        at: 0, left: 8*1024*1024, env: BTreeMap::new(), bindings: BTreeMap::new(),
        guards: vec![], requests: vec![],
    };
    p.need("import")?;
    let express = p.name()?;
    p.need("from")?;
    if p.literal()? != "express" { return Err(Error::Unsupported); }
    p.need(";")?;
    let mut names = BTreeSet::from([express]);
    let mut routers = BTreeMap::<String, Vec<Layer>>::new();
    let mut callbacks = BTreeMap::new();
    let mut required_functions = BTreeSet::new();
    let mut app = None;
    let mut started = None;
    loop {
        p.space()?;
        if p.rest().is_empty() { break; }
        p.charge(256)?;
        let start = p.at;
        if p.eat("function")? {
            let name = p.name()?;
            if !names.insert(name) { return Err(Error::Invalid); }
            callbacks.insert(name.to_owned(), callback(&mut p, start)?);
            continue;
        }
        if started.is_some() { return Err(Error::Unsupported); }
        if p.eat("const")? {
            let name = p.name()?;
            if !names.insert(name) { return Err(Error::Invalid); }
            p.need("=")?;
            if p.name()? != express { return Err(Error::Unsupported); }
            if p.eat(".")? { p.need("Router")?; }
            else if app.replace(name).is_some() { return Err(Error::Unsupported); }
            p.need("(")?;
            p.need(")")?;
            p.need(";")?;
            routers.insert(name.to_owned(), vec![]);
            continue;
        }
        let receiver = p.name()?;
        if !routers.contains_key(receiver) { return Err(Error::Invalid); }
        p.need(".")?;
        let op = p.name()?;
        p.need("(")?;
        if op == "listen" {
            if app != Some(receiver) { return Err(Error::Unsupported); }
            let port = decimal(&mut p)?;
            if port == 0 { return Err(Error::Unsupported); }
            p.need(")")?;
            p.need(";")?;
            started = Some((start..p.at, port));
            continue;
        }
        if op != "use" && !verb(op) { return Err(Error::Unsupported); }
        let method = (op != "use").then(|| op.to_ascii_uppercase());
        p.space()?;
        let pattern = if p.rest().starts_with(['"', '\'']) {
            let path = p.literal()?;
            p.need(",")?;
            if !valid_path(&path, method.is_some()) { return Err(Error::Unsupported); }
            path
        } else if method.is_none() { "/".into() } else { return Err(Error::Invalid) };
        let mut chain = vec![];
        loop {
            let name = p.name()?;
            if routers.contains_key(name) && (method.is_some() || Some(name) == app) {
                return Err(Error::Unsupported);
            }
            // Function declarations are hoisted; router consts are not.
            if !routers.contains_key(name) { required_functions.insert(name); }
            chain.push(name.to_owned());
            if !p.eat(",")? { break; }
        }
        p.need(")")?;
        p.need(";")?;
        routers.get_mut(receiver).ok_or(Error::Invalid)?.push(Layer {
            registration: start..p.at, method, pattern, chain,
        });
    }
    let (listen, port) = started.ok_or(Error::Invalid)?;
    let root = app.ok_or(Error::Invalid)?.to_owned();
    if required_functions.iter().any(|&name| !callbacks.contains_key(name)) { return Err(Error::Invalid); }
    Ok(Service { deployment, source, manifest, version: pkg.version, listen, port, root, routers, callbacks })
}

fn decimal(p: &mut Parser<'_>) -> Result<u16> {
    p.space()?;
    let len = p.rest().bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 || p.rest().starts_with('0') { return Err(Error::Invalid); }
    let n = p.rest()[..len].parse().map_err(|_| Error::Invalid)?;
    p.at += len;
    Ok(n)
}

fn response(p: &mut Parser<'_>, res: &str) -> Result<Effect> {
    if p.name()? != res { return Err(Error::Unsupported); }
    p.need(".")?;
    if p.eat("redirect")? {
        p.need("(")?;
        p.space()?;
        let status = if p.rest().as_bytes().first().is_some_and(u8::is_ascii_digit) {
            let code = decimal(p)?;
            p.need(",")?;
            if !matches!(code, 301 | 302 | 303 | 307 | 308) { return Err(Error::Unsupported); }
            code
        } else { 302 };
        let location = p.literal()?;
        if !valid_path(&location, false) { return Err(Error::Unsupported); }
        p.need(")")?;
        p.need(";")?;
        return Ok(Effect::Redirect(status, location));
    }
    let status = if p.eat("status")? {
        p.need("(")?;
        let n = decimal(p)?;
        if !(200..=599).contains(&n) { return Err(Error::Unsupported); }
        p.need(")")?;
        p.need(".")?;
        n
    } else { 200 };
    if !p.eat("send")? { p.need("end")?; }
    p.need("(")?;
    if !p.eat(")")? {
        p.literal()?;
        p.need(")")?;
    }
    p.need(";")?;
    Ok(Effect::End(status))
}

fn returned(p: &mut Parser<'_>) -> Result<bool> {
    if !p.eat("return")? { return Ok(false); }
    let start = p.at;
    p.space()?;
    // A line terminator even inside a comment ends the return statement.
    if p.raw[start..p.at].contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return Err(Error::Unsupported);
    }
    Ok(true)
}

fn callback(p: &mut Parser<'_>, start: usize) -> Result<Callback> {
    p.need("(")?;
    let req = p.name()?;
    p.need(",")?;
    let res = p.name()?;
    let next = if p.eat(",")? { Some(p.name()?) } else { None };
    if req == res || next == Some(req) || next == Some(res) { return Err(Error::Invalid); }
    p.need(")")?;
    p.need("{")?;
    p.space()?;
    let check = p.at;
    let guard = if p.eat("if")? {
        p.need("(")?;
        if p.name()? != req { return Err(Error::Unsupported); }
        p.need(".")?;
        if !p.eat("get")? { p.need("header")?; }
        p.need("(")?;
        let header = p.literal()?.to_ascii_lowercase();
        if !header_key(&header) || matches!(header.as_str(), "referer" | "referrer") {
            return Err(Error::Unsupported);
        }
        p.need(")")?;
        let equal = if p.eat("===")? { true } else { p.need("!==")?; false };
        let expected = p.literal()?;
        p.need(")")?;
        let braced = p.eat("{")?;
        if !returned(p)? { return Err(Error::Unsupported); }
        let terminal = response(p, res)?;
        if matches!(terminal, Effect::End(0..=399)) { return Err(Error::Unsupported); }
        if braced { p.need("}")?; }
        Some(Gate { span: check..p.at, header, equal, expected, terminal })
    } else { None };
    returned(p)?;
    let effect = if let Some(name) = next {
        if p.name()? != name { return Err(Error::Unsupported); }
        p.need("(")?;
        p.need(")")?;
        p.need(";")?;
        Effect::Next
    } else {
        response(p, res)?
    };
    p.need("}")?;
    Ok(Callback { definition: start..p.at, guard, effect })
}

impl Layer {
    /// Literal prefix mounts end at a segment boundary. A route consumes the
    /// full suffix, with Express defaults for case and a final slash.
    fn matches(&self, path: &str) -> Option<usize> {
        if self.method.is_none() {
            if self.pattern == "/" { return Some(0); }
            let n = self.pattern.len();
            if !path.get(..n)?.eq_ignore_ascii_case(&self.pattern)
                || !(path.len() == n || path[n..].starts_with('/'))
            { return None; }
            return Some(n);
        }
        let suffix = path.strip_suffix('/').unwrap_or(path);
        if self.pattern == "/" { return suffix.is_empty().then_some(path.len()); }
        let mut actual = suffix.split('/');
        for expected in self.pattern.split('/') {
            let value = actual.next()?;
            if expected.starts_with(':') {
                if value.is_empty() { return None; }
            } else if !value.eq_ignore_ascii_case(expected) { return None; }
        }
        actual.next().is_none().then_some(path.len())
    }
}

impl Service {
    pub fn root(&self) -> &str { &self.root }

    pub fn layers(&self, name: &str) -> Option<&[Layer]> {
        self.routers.get(name).map(Vec::as_slice)
    }

    pub fn dispatch<'a>(&'a self, request: &Incoming<'_>) -> Result<Dispatch<'a>> {
        if request.path.len() > 8192 || request.method.len() > 16 { return Err(Error::Limit); }
        if !verb(&request.method.to_ascii_lowercase()) || request.method.bytes().any(|c| !c.is_ascii_uppercase())
            || !request.path.starts_with('/') || request.path.contains("//")
            || !valid_path(request.path.strip_suffix('/').filter(|s| !s.is_empty()).unwrap_or(request.path), false)
            || request.headers.keys().any(|s| !header_key(s))
        { return Err(Error::Unsupported); }
        let mut result = Dispatch { dimensions: BTreeSet::new(), visits: vec![], outcome: Outcome::Fallthrough };
        let mut budget = 8*1024*1024;
        self.walk(&self.root, request, 0, 0, &mut budget, &mut result)?;
        Ok(result)
    }

    fn walk<'a>(&'a self, router: &'a str, request: &Incoming<'_>, offset: usize, depth: usize,
        left: &mut usize, result: &mut Dispatch<'a>) -> Result<bool> {
        if depth > 32 { return Err(Error::Limit); }
        let path = &request.path[offset..];
        for layer in self.layers(router).ok_or(Error::Invalid)? {
            *left = left.checked_sub(128 + layer.pattern.len() + path.len()).ok_or(Error::Limit)?;
            if layer.pattern != "/" || layer.method.is_some() { result.dimensions.insert(Dimension::Path); }
            let consumed = layer.matches(path);
            let matched = consumed.is_some() && layer.method.as_ref().is_none_or(|method| {
                result.dimensions.insert(Dimension::Method);
                method == request.method || (method == "GET" && request.method == "HEAD")
            });
            result.visits.push(Visit::Compare { layer, offset, matched });
            if !matched { continue; }
            for name in &layer.chain {
                *left = left.checked_sub(256 + name.len()).ok_or(Error::Limit)?;
                if self.routers.contains_key(name) {
                    let end = offset + consumed.ok_or(Error::Invalid)?;
                    result.visits.push(Visit::Mount { layer, router: name, consumed: offset..end });
                    if self.walk(name, request, end, depth+1, left, result)? { return Ok(true); }
                    result.visits.push(Visit::Return { router: name, restored: offset });
                    continue;
                }
                let cb = self.callbacks.get(name).ok_or(Error::Invalid)?;
                let definition = cb.definition.clone();
                if let Some(g) = &cb.guard {
                    *left = left.checked_sub(g.header.len() + g.expected.len()).ok_or(Error::Limit)?;
                    result.dimensions.insert(Dimension::Header(&g.header));
                    let actual = request.headers.get(&g.header);
                    if actual.is_none() && !request.headers_complete { return Err(Error::Unsupported); }
                    let terminated = (actual == Some(&g.expected)) == g.equal;
                    result.visits.push(Visit::Gate { condition: g.span.clone(), terminated });
                    if terminated {
                        result.outcome = match &g.terminal {
                            Effect::End(status) => Outcome::Reject { function: name, definition, status: *status },
                            Effect::Redirect(status, location) => Outcome::Redirect {
                                function: name, definition, status: *status, location,
                            },
                            Effect::Next => return Err(Error::Invalid),
                        };
                        return Ok(true);
                    }
                }
                match &cb.effect {
                    Effect::Next => result.visits.push(Visit::Next { function: name }),
                    Effect::Redirect(status, location) => {
                        result.outcome = Outcome::Redirect {
                            function: name, definition, status: *status, location,
                        };
                        return Ok(true);
                    }
                    Effect::End(status) => {
                        let status = *status;
                        result.outcome = if layer.method.is_some() {
                            Outcome::Handler { function: name, definition, status }
                        } else if matches!(status, 401 | 403) {
                            Outcome::Reject { function: name, definition, status }
                        } else {
                            Outcome::Fallback { function: name, definition, status }
                        };
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}
