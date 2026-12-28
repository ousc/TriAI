//! Cold intake. Only Entry values cross the repository-list boundary.
//! Deliver observations, never certificates, executable commands or assumed
//! build actions. Scope indices identify entries in this particular round.
use super::{
    discovery::{self, Missing, Role},
    frozen::{self, Entry, Frozen, Item},
};
use crate::{
    contract::{Language, Report},
    git::repository,
    grammar::{self, Tool},
    production::{registry::{self, Identity, Trigger}, s01::{self, targets}},
    symbols::Key,
};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::{Nat, identity_key};

// Limit reverse fanout independently from discovery's source/occurrence
// limits. Abort before delivery rather than silently truncate a target.
const MAX_ADDED: usize = 524_288;
const MAX_EDGES: usize = 4_194_304;

pub struct Host<'a> {
    pub git: &'a repository::Registry,
    pub plugins: &'a registry::Registry,
    pub syntax: Option<&'a Tool>,
    /// Recheck the live workspace grant during long-running collection.
    pub authorized: &'a dyn Fn() -> bool,
}

#[derive(Debug)]
pub enum Error<E> { Empty, Revoked, Limit, Delivery(E) }

#[derive(Debug)]
pub enum Gap {
    Discovery(Range<usize>, Missing),
    Packages(s01::Gap),
    Dependency(usize, s01::State),
    Template(targets::Error),
    NoActions,
    NoGrammar,
    Grammar(grammar::Error),
    Diagnostic(Range<usize>),
    NoSemantics,
    UnsupportedContext,
    Blocked(Identity, registry::Error),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Unit {
    pub declaration: Vec<u8>,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum KeyAt {
    Path(Vec<u8>),
    Object([u8; 32]),
    Unit(Unit),
    Role(Role),
    Package(String),
    Declaration(Vec<u8>),
    Reference(Vec<u8>),
    Call,
    Template,
}

pub struct Added {
    pub path: Vec<u8>,
    pub span: Range<usize>,
    pub key: KeyAt,
    pub trigger: Trigger,
}

/// All file-local ordinals in a Report are relative to its own path. A
/// consumer must additionally retain the mount and chosen target. Multiple
/// paths to a target are alternatives and their guards are kept in templates.
#[derive(Default)]
pub struct Batch {
    pub roots: BTreeSet<Vec<u8>>,
    pub units: BTreeMap<Vec<u8>, BTreeSet<Unit>>,
    pub templates: BTreeMap<String, targets::Targets>,
    pub dependencies: Vec<s01::Resolution>,
    pub grammar: Option<String>,
    pub syntax: BTreeMap<Vec<u8>, Report>,
    pub gaps: BTreeMap<Vec<u8>, Vec<Gap>>,
    pub added: Vec<Added>,
    pub reverse: BTreeMap<KeyAt, Vec<usize>>,
    pub subscribers: BTreeMap<Identity, Vec<usize>>,
}

pub struct Round {
    pub frozen: Vec<Frozen>,
    pub batches: Vec<Batch>,
}

fn language(path: &[u8]) -> &'static str {
    let name = path.rsplit(|b| *b == b'/').next().unwrap_or_default();
    match name {
        b"CMakeLists.txt" => "cmake",
        b"package.json" | b"package-lock.json" => "npm",
        _ if name.ends_with(b".ets") => "arkts",
        _ if name.ends_with(b".cj") => "cangjie",
        _ if name.ends_with(b".c") => "c",
        _ if name.ends_with(b".cpp") || name.ends_with(b".cc") => "cpp",
        _ => "unknown",
    }
}

impl Batch {
    fn gap(&mut self, path: &[u8], gap: Gap) {
        self.gaps.entry(path.to_vec()).or_default().push(gap);
    }

    fn add(&mut self, path: &[u8], span: Range<usize>, key: KeyAt, input: &str) {
        let index = if input.starts_with("s01.") { "s01.scope" } else { "workspace.source" };
        let trigger = Trigger { input: input.into(), index: index.into() };
        let ordinal = self.added.len();
        self.reverse.entry(key.clone()).or_default().push(ordinal);
        self.added.push(Added { path: path.to_vec(), span, key, trigger });
    }

    fn parse(&mut self, host: &Host<'_>, path: &[u8], bytes: &[u8], lang: Language) {
        // A syntax probe does not provide a compiler's type or binding proof.
        self.gap(path, Gap::NoSemantics);
        let Some(tool) = host.syntax else { self.gap(path, Gap::NoGrammar); return };
        let mut keys = BTreeMap::new();
        let result = tool.replay(lang, bytes, 1.into(), |key| {
            let id = Nat::from(keys.len() as u64 + 256);
            keys.insert(id.clone(), key);
            id
        }, host.authorized);
        let report = match result {
            Ok(r) => r,
            Err(e) => { self.gap(path, Gap::Grammar(e)); return; }
        };
        for d in &report.diagnostics {
            self.gap(path, Gap::Diagnostic(d.span.clone()));
        }
        for ((relation, args), span) in &report.facts {
            if relation != "rangeAt" { continue; }
            let Some(Key::Occurrence(key)) = args.first().and_then(|id| keys.get(id)) else { continue };
            let matches = |role: &str| identity_key(&["1", &span.start.to_string(),
                &span.end.to_string(), role, "0"]) == *key;
            let raw = &bytes[span.clone()];
            if matches("decl") {
                self.add(path, span.clone(), KeyAt::Declaration(raw.to_vec()), "declaration");
            } else if matches("ref") {
                self.add(path, span.clone(), KeyAt::Reference(raw.to_vec()), "reference");
            } else if matches("call") {
                self.add(path, span.clone(), KeyAt::Call, "call_site");
            }
        }
        self.syntax.insert(path.to_vec(), report);
    }

    fn template(&mut self, tree: &Frozen, path: &[u8], size: usize) {
        self.gap(path, Gap::NoActions);
        let Ok(name) = std::str::from_utf8(path) else {
            self.gap(path, Gap::Template(targets::Error::Encoding));
            return;
        };
        // Empty flags leave conditions symbolic. Do not infer a platform,
        // compiler invocation or configuration from a template alone.
        let targets = match targets::expand(tree, name, &BTreeMap::new()) {
            Ok(t) => t,
            Err(e) => { self.gap(path, Gap::Template(e)); return; }
        };
        for (target, inputs) in &targets.inputs {
            for source in inputs.keys() {
                if matches!(tree.files.get(source.as_bytes()), Some(Item::File { .. })) {
                    self.units.entry(source.as_bytes().to_vec()).or_default().insert(Unit {
                        declaration: path.to_vec(), name: target.clone(),
                    });
                } else {
                    self.gap(source.as_bytes(), Gap::UnsupportedContext);
                }
            }
        }
        self.templates.insert(name.into(), targets);
        self.add(path, 0..size, KeyAt::Template, "s01.templates");
    }
}

fn collect<E>(host: &Host<'_>, tree: &Frozen) -> Result<Batch, Error<E>> {
    let found = discovery::discover(tree);
    let mut batch = Batch {
        grammar: host.syntax.map(|tool| tool.digest().to_owned()),
        roots: found.roots.iter().map(|p| p.to_vec()).collect(),
        ..Batch::default()
    };
    for (path, targets) in found.targets {
        for t in targets {
            batch.units.entry(path.clone()).or_default().insert(Unit {
                declaration: t.declaration.to_vec(), name: t.name.to_string(),
            });
        }
    }
    let mut limited = BTreeSet::new();
    for gap in found.gaps {
        if gap.reason == Missing::Limit { limited.insert(gap.path); }
        batch.gap(gap.path, Gap::Discovery(gap.span, gap.reason));
    }
    if !(host.authorized)() { return Err(Error::Revoked); }
    // S01 resolves the full package scope jointly. Dropping only the large
    // lock would incorrectly allow installed-package fallback.
    if limited.iter().any(|path| language(path) == "npm") {
        for path in found.files.keys().filter(|p| language(p) == "npm") {
            batch.gap(path, Gap::UnsupportedContext);
        }
    } else {
        let packages = s01::scan(tree);
        if packages.resolutions.len() > MAX_ADDED { return Err(Error::Limit); }
        for (path, gap) in packages.gaps { batch.gap(&path, Gap::Packages(gap)); }
        for r in packages.resolutions {
            let src = &r.request.source;
            batch.add(src.path.as_bytes(), src.bytes.clone(), KeyAt::Package(r.request.name.clone()), "s01.requests");
            if !matches!(r.state, s01::State::Locked | s01::State::Installed) {
                batch.gap(src.path.as_bytes(), Gap::Dependency(batch.dependencies.len(), r.state));
            }
            batch.dependencies.push(r);
        }
    }
    for (&path, file) in &found.files {
        if batch.added.len() >= MAX_ADDED { return Err(Error::Limit); }
        if !(host.authorized)() { return Err(Error::Revoked); }
        let Some(Item::File { bytes, .. }) = tree.files.get(path) else { continue };
        batch.add(path, 0..file.size, KeyAt::Object(file.sha256), "file");
        for occ in file.occurrences.iter() {
            batch.add(path, occ.span.clone(), KeyAt::Role(occ.role), "occurrence");
        }
        if limited.contains(path) { continue; }
        match language(path) {
            "cmake" => batch.template(tree, path, file.size),
            "cangjie" => batch.parse(host, path, bytes, Language::Cangjie),
            "arkts" => batch.parse(host, path, bytes, Language::ArkTs),
            _ if file.occurrences.iter().any(|o| matches!(o.role, Role::Source | Role::Build)) =>
                batch.gap(path, Gap::UnsupportedContext),
            _ => {}
        }
    }
    if batch.added.len() > MAX_ADDED { return Err(Error::Limit); }
    let mut remaining = MAX_EDGES;
    let mut blocked = Vec::new();
    for (i, item) in batch.added.iter().enumerate() {
        let fanout = batch.units.get(&item.path).map_or(0, BTreeSet::len);
        remaining = remaining.checked_sub(fanout + 2).ok_or(Error::Limit)?;
        batch.reverse.entry(KeyAt::Path(item.path.clone())).or_default().push(i);
        for unit in batch.units.get(&item.path).into_iter().flatten() {
            batch.reverse.entry(KeyAt::Unit(unit.clone())).or_default().push(i);
        }
        let environment = registry::Target { language: language(&item.path).into(),
            conditions: BTreeSet::new(), capabilities: BTreeSet::new() };
        for (plugin, result) in host.plugins.subscribers(&item.trigger, &environment) {
            remaining = remaining.checked_sub(1).ok_or(Error::Limit)?;
            match result {
                Ok(_) => batch.subscribers.entry(plugin).or_default().push(i),
                Err(e) => blocked.push((item.path.clone(), Gap::Blocked(plugin, e))),
            }
        }
    }
    for (path, gap) in blocked { batch.gap(&path, gap); }
    Ok(batch)
}

/// Deliver a staged delta to each enabled subscriber once per mount. The
/// receiver queues work only. A failed round cannot be admitted as a release.
pub fn start<E>(
    host: &Host<'_>, entries: &[Entry],
    mut receive: impl FnMut(Identity, usize, &Frozen, &Batch, &[usize]) -> Result<(), E>,
) -> Result<Round, Error<E>> {
    if entries.is_empty() { return Err(Error::Empty); }
    if !(host.authorized)() { return Err(Error::Revoked); }
    let frozen = frozen::freeze(host.git, entries);
    let mut batches = Vec::new();
    for tree in &frozen {
        if !(host.authorized)() { return Err(Error::Revoked); }
        batches.push(collect(host, tree)?);
    }
    for (slot, (tree, batch)) in frozen.iter().zip(&batches).enumerate() {
        for (plugin, ordinals) in &batch.subscribers {
            if !(host.authorized)() { return Err(Error::Revoked); }
            receive(*plugin, slot, tree, batch, ordinals).map_err(Error::Delivery)?;
        }
    }
    if !(host.authorized)() { return Err(Error::Revoked); }
    Ok(Round { frozen, batches })
}
