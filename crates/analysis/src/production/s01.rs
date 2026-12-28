//! S01 dependency declarations in a sealed tree. Supports literal npm manifests,
//! npm v2/v3 package locations and stable numeric version constraints. A lock
//! describes the selected package, never a Git commit or evidence of execution.
//! Missing lock records fall back to captured node_modules, not a registry.

pub mod targets;
pub mod actions;
pub mod validation;
pub mod incremental;
pub mod pipeline;

use crate::workspace::frozen::{Frozen, Item};
use serde::de::{self, Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Source {
    pub path: String,
    pub bytes: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub section: &'static str,
    pub name: String,
    pub constraint: String,
    pub source: Source,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub source: Source,
    pub name: Option<String>,
    pub version: Option<String>,
    /// Raw JSON preserved with conditions, arrays, subpath keys and nulls.
    /// A package's private flag restricts publication, not local imports.
    pub exports: Option<(Source, String)>,
    pub main: Option<String>,
    pub private: bool,
    pub requests: Vec<Request>,
    pub integrity: Option<String>,
    pub resolved: Option<String>,
    pub link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Locked,
    Installed,
    Ambiguous,
    Unbound,
    NoMatch,
    Conflict,
    Unsupported,
    Incomplete,
}

#[derive(Debug)]
pub struct Resolution {
    pub importer: String,
    pub request: Request,
    pub state: State,
    /// Physical directory keys, nearest first, including negative lookups.
    pub searched: Vec<String>,
    /// All examined evidence, including stale lock entries and shadowing.
    pub evidence: Vec<Source>,
    /// Candidate locations only. Only Locked / Installed have a selection.
    pub candidates: Vec<String>,
    /// Exact selected version from the matching lock or installed manifest.
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    UnsupportedLock,
    BadManifest,
    BadLock,
    Unreadable,
}

pub struct Scan<'a> {
    pub frozen: &'a Frozen,
    /// Keyed by directory relative to this mount. The root has key "".
    pub modules: BTreeMap<String, Package>,
    /// Lock root -> physical package directory -> original package record.
    pub locks: BTreeMap<String, BTreeMap<String, Package>>,
    pub gaps: BTreeMap<Vec<u8>, Gap>,
    pub resolutions: Vec<Resolution>,
}

// Deserialize borrowed tokens rather than searching for a repeated version
// string. Duplicate keys must not silently replace a request or a lock slot.
struct Object<'a>(BTreeMap<String, &'a RawValue>);

impl<'de> Deserialize<'de> for Object<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Object<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("object with unique keys")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entries = BTreeMap::new();
                while let Some((name, token)) = map.next_entry::<String, &'de RawValue>()? {
                    if entries.insert(name, token).is_some() {
                        return Err(de::Error::custom("duplicate field"));
                    }
                }
                Ok(Object(entries))
            }
        }
        d.deserialize_map(Fields)
    }
}

impl Object<'_> {
    fn optional<T: de::DeserializeOwned>(&self, name: &str) -> Result<Option<T>, serde_json::Error> {
        self.0.get(name).map(|raw| serde_json::from_str(raw.get())).transpose()
    }
}

fn join(base: &str, part: &str) -> String {
    if base.is_empty() { part.into() } else { format!("{base}/{part}") }
}

fn safe(path: &str) -> bool {
    !path.contains('\\') && !path.chars().any(char::is_control)
        && path.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

fn module_name(name: &str) -> bool {
    safe(name) && match name.split_once('/') {
        None => !name.starts_with('@'),
        Some((scope, leaf)) => scope.starts_with('@') && scope.len() > 1 && !leaf.contains('/'),
    }
}

struct File<'a> {
    path: &'a str,
    bytes: &'a [u8],
}

impl File<'_> {
    fn source(&self, raw: &RawValue) -> Source {
        // All RawValue references borrow from this same input byte slice.
        let start = raw.get().as_ptr() as usize - self.bytes.as_ptr() as usize;
        Source { path: self.path.into(), bytes: start..start + raw.get().len() }
    }

    fn package(&self, raw: &RawValue) -> Result<Package, serde_json::Error> {
        let fields: Object<'_> = serde_json::from_str(raw.get())?;
        let mut requests = Vec::new();
        for section in ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"] {
            let Some(deps) = fields.0.get(section) else { continue };
            let entries: Object<'_> = serde_json::from_str(deps.get())?;
            for (name, value) in entries.0 {
                requests.push(Request {
                    section, name, constraint: serde_json::from_str(value.get())?,
                    source: self.source(value),
                });
            }
        }
        requests.sort_by_key(|request| request.source.bytes.start);
        Ok(Package {
            source: self.source(raw),
            name: fields.optional("name")?,
            version: fields.optional("version")?,
            exports: fields.0.get("exports").map(|token| (self.source(token), token.get().into())),
            main: fields.optional("main")?,
            private: fields.optional("private")?.unwrap_or(false),
            requests,
            integrity: fields.optional("integrity")?,
            resolved: fields.optional("resolved")?,
            link: fields.optional("link")?.unwrap_or(false),
        })
    }

    fn lock(&self, root: &str) -> Result<BTreeMap<String, Package>, Gap> {
        let top: Object<'_> = serde_json::from_slice(self.bytes).map_err(|_| Gap::BadLock)?;
        if !matches!(top.optional::<u32>("lockfileVersion"), Ok(Some(2 | 3))) {
            return Err(Gap::UnsupportedLock);
        }
        let packages = top.0.get("packages").ok_or(Gap::BadLock)?;
        let locations: Object<'_> = serde_json::from_str(packages.get()).map_err(|_| Gap::BadLock)?;
        let mut entries = BTreeMap::new();
        for (location, value) in locations.0 {
            let dir = if location.is_empty() {
                root.into()
            } else if safe(&location) {
                join(root, &location)
            } else {
                return Err(Gap::BadLock);
            };
            entries.insert(dir, self.package(value).map_err(|_| Gap::BadLock)?);
        }
        if !entries.contains_key(root) { return Err(Gap::BadLock); }
        Ok(entries)
    }
}

// Numeric npm subset: partials, wildcards, caret, tilde and comparison sets.
// Reject unsupported ranges, tags, aliases and prereleases, never treat them
// as an unconstrained match.
fn numeric(text: &str) -> Option<([u64; 3], usize)> {
    let mut values = [0; 3];
    let mut count = 0;
    let mut wildcard = false;
    for (index, component) in text.split('.').enumerate() {
        if index >= 3 { return None; }
        if matches!(component, "*" | "x" | "X") {
            wildcard = true;
        } else {
            if wildcard || !component.bytes().all(|b| b.is_ascii_digit())
                || (component.len() > 1 && component.starts_with('0'))
            {
                return None;
            }
            values[index] = component.parse().ok()?;
            count += 1;
        }
    }
    Some((values, count))
}

fn matches_version(range: &str, version: &str) -> Option<bool> {
    let (actual, 3) = numeric(version)? else { return None };
    let mut matched = false;
    for branch in range.split("||") {
        if branch.trim().is_empty() { return None; }
        let mut ok = true;
        for term in branch.split_whitespace() {
            let op = [">=", "<=", ">", "<", "^", "~", "="].into_iter()
                .find(|prefix| term.starts_with(*prefix)).unwrap_or("");
            let (wanted, count) = numeric(&term[op.len()..])?;
            ok &= match op {
                "" | "=" => actual[..count] == wanted[..count],
                ">=" if count == 3 => actual >= wanted,
                "<=" if count == 3 => actual <= wanted,
                ">" if count == 3 => actual > wanted,
                "<" if count == 3 => actual < wanted,
                "^" | "~" if count > 0 => {
                    let keep = if op == "~" { count.min(2) } else {
                        wanted.iter().position(|v| *v != 0).map_or(count, |i| count.min(i + 1))
                    };
                    actual >= wanted && actual[..keep] == wanted[..keep]
                }
                _ => return None,
            };
        }
        matched |= ok;
    }
    Some(matched)
}

fn ancestors(mut dir: &str) -> Vec<&str> {
    let mut dirs = vec![dir];
    while !dir.is_empty() {
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
        dirs.push(dir);
    }
    dirs
}

impl Scan<'_> {
    fn resolve(
        &self,
        dir: &str,
        request: &Request,
        lock_only: Option<&str>,
        names: &BTreeMap<&str, Vec<&str>>,
    ) -> Resolution {
        let mut result = Resolution {
            importer: dir.into(),
            request: request.clone(), state: State::Unsupported, searched: Vec::new(),
            evidence: Vec::new(), candidates: Vec::new(), version: None,
        };
        if !module_name(&request.name) || matches_version(&request.constraint, "0.0.0").is_none()
            || request.section == "peerDependencies"
        {
            return result;
        }
        let dirs = ancestors(dir);
        for &root in &dirs {
            if lock_only.is_some_and(|bound| root != bound) { continue; }
            // npm ignores nested lock files inside installed dependencies.
            if root.split('/').any(|part| part == "node_modules") { continue; }
            if ["npm-shrinkwrap.json", "package-lock.json", "pnpm-lock.yaml", "yarn.lock"]
                .iter().any(|file| self.gaps.contains_key(join(root, file).as_bytes()))
            {
                return result;
            }
            let Some(entries) = self.locks.get(root) else { continue };
            let Some(importer) = entries.get(dir) else { continue };
            result.evidence.push(importer.source.clone());
            let Some(declaration) = importer.requests.iter()
                .find(|r| r.section == request.section && r.name == request.name)
            else { break };
            result.evidence.push(declaration.source.clone());
            if declaration.constraint != request.constraint {
                result.state = State::Conflict;
                return result;
            }
            for &base in dirs.iter().take_while(|d| d.len() >= root.len()) {
                if base.rsplit('/').next() == Some("node_modules") { continue; }
                let slot = join(&join(base, "node_modules"), &request.name);
                result.searched.push(slot.clone());
                let Some(package) = entries.get(&slot) else { continue };
                result.evidence.push(package.source.clone());
                let (location, target) = if package.link {
                    let Some(relative) = package.resolved.as_deref().filter(|s| safe(s)) else {
                        return result;
                    };
                    let location = join(root, relative);
                    let Some(target) = entries.get(&location) else {
                        result.state = State::Incomplete;
                        return result;
                    };
                    result.evidence.push(target.source.clone());
                    (location, target)
                } else {
                    (slot, package)
                };
                result.candidates.push(location);
                result.state = classify(request, target, State::Locked);
                if result.state == State::Locked {
                    result.version.clone_from(&target.version);
                }
                return result;
            }
            break;
        }
        // A nearer installed module shadows a parent even when incompatible.
        // Never skip an unreadable location to claim a farther binding.
        if lock_only.is_some() || !self.frozen.failures.is_empty()
            || !self.frozen.entry.scope.contains(b"".as_slice())
        {
            result.state = State::Incomplete;
            return result;
        }
        for base in dirs {
            if base.rsplit('/').next() == Some("node_modules") { continue; }
            let location = join(&join(base, "node_modules"), &request.name);
            result.searched.push(location.clone());
            if ancestors(&location).iter().any(|path| self.frozen.files.contains_key(path.as_bytes()))
                || self.gaps.contains_key(join(&location, "package.json").as_bytes())
            {
                result.state = State::Incomplete;
                return result;
            }
            if let Some(package) = self.modules.get(&location) {
                result.evidence.push(package.source.clone());
                result.candidates.push(location);
                result.state = classify(request, package, State::Installed);
                if result.state == State::Installed {
                    result.version.clone_from(&package.version);
                }
                return result;
            }
            let prefix = format!("{location}/").into_bytes();
            if self.frozen.files.range(prefix.clone()..).next()
                .is_some_and(|(path, _)| path.starts_with(&prefix))
            {
                result.state = State::Incomplete;
                return result;
            }
        }
        // A matching declaration elsewhere is useful for disambiguation but
        // cannot prove that the package manager linked it into this importer.
        let mut unknown = !self.gaps.is_empty();
        for &path in names.get(request.name.as_str()).into_iter().flatten() {
            let package = &self.modules[path];
            result.evidence.push(package.source.clone());
            match classify(request, package, State::Unbound) {
                State::Unbound => result.candidates.push(path.to_owned()),
                State::Unsupported => unknown = true,
                _ => {}
            }
        }
        result.state = match result.candidates.len() {
            0 | 1 if unknown => State::Incomplete,
            0 => State::NoMatch,
            1 => State::Unbound,
            _ => State::Ambiguous,
        };
        result
    }
}

fn classify(request: &Request, package: &Package, selected: State) -> State {
    if package.link || package.name.as_ref().is_some_and(|name| name != &request.name) {
        return State::Conflict;
    }
    match package.version.as_deref().and_then(|v| matches_version(&request.constraint, v)) {
        Some(true) => selected,
        Some(false) => State::Conflict,
        None => State::Unsupported,
    }
}

/// Enumerate all nested manifests from one immutable recursive path inventory.
/// There is no filesystem fallback, package installation or script evaluation.
pub fn scan(frozen: &Frozen) -> Scan<'_> {
    let mut scan = Scan {
        frozen, modules: BTreeMap::new(), locks: BTreeMap::new(),
        gaps: BTreeMap::new(), resolutions: Vec::new(),
    };
    for (path, item) in &frozen.files {
        let name = path.rsplit(|b| *b == b'/').next().unwrap_or_default();
        match name {
            b"package.json" | b"package-lock.json" => {}
            b"pnpm-lock.yaml" | b"yarn.lock" | b"npm-shrinkwrap.json" => {
                scan.gaps.insert(path.clone(), Gap::UnsupportedLock);
                continue;
            }
            _ => continue,
        }
        let (Ok(text), Item::File { bytes, .. }) = (std::str::from_utf8(path), item) else {
            scan.gaps.insert(path.clone(), Gap::Unreadable);
            continue;
        };
        let root = text.rsplit_once('/').map_or("", |(dir, _)| dir);
        let file = File { path: text, bytes };
        if name == b"package.json" {
            match serde_json::from_slice::<&RawValue>(bytes).and_then(|raw| file.package(raw)) {
                Ok(package) => { scan.modules.insert(root.into(), package); }
                Err(_) => { scan.gaps.insert(path.clone(), Gap::BadManifest); }
            }
        } else {
            match file.lock(root) {
                Ok(entries) => { scan.locks.insert(root.into(), entries); }
                Err(reason) => { scan.gaps.insert(path.clone(), reason); }
            }
        }
    }
    let mut names: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (dir, module) in &scan.modules {
        if let Some(name) = &module.name {
            names.entry(name).or_default().push(dir);
        }
    }
    for (dir, module) in &scan.modules {
        for request in &module.requests {
            let resolution = scan.resolve(dir, request, None, &names);
            scan.resolutions.push(resolution);
        }
    }
    // Transitive packages often exist only in the lock. Keep those requests
    // tied to their own lock and never mistake them for source declarations.
    for (root, entries) in &scan.locks {
        for (dir, module) in entries {
            if scan.modules.contains_key(dir) || module.link { continue; }
            for request in &module.requests {
                let resolution = scan.resolve(dir, request, Some(root), &names);
                scan.resolutions.push(resolution);
            }
        }
    }
    scan
}
