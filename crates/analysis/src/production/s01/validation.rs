//! S01 validation for one platform and CMake root. The host supplies an
//! independently pinned inventory, not an inventory derived from this trace.
//! The result can block admission; it cannot itself issue a certificate.
use super::{
    File, Object, Resolution, Source, State, actions::{self, Action, Build, Input, Kind, Target},
    join, matches_version, safe, scan, targets::{Guard, Targets, Visibility},
};
use crate::{production::observation::Id, workspace::{capture::Capture, frozen::Frozen}};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// A resolver's assertion about a single package request. The slot name
/// belongs to this snapshot. An arbitrary revision string is never enough.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Binding {
    pub request: Source,
    pub location: String,
    pub slot: Option<String>,
    pub commit: String,
    pub directory: String,
    /// Mount-relative literal package entry point and captured content.
    pub export: String,
    pub digest: Id,
}

#[derive(serde::Serialize)]
pub struct Domain {
    pub snapshot: String,
    pub report: Id,
    pub cmake: String,
    pub platform: String,
    pub flags: BTreeMap<String, bool>,
    /// None = open enumeration. An empty map does not mean "accept all".
    pub inventory: Option<BTreeMap<u64, Id>>,
    pub bindings: Vec<Binding>,
    pub unresolved: Vec<Source>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    OpenEnumeration,
    Inventory(Vec<u8>),
    Dynamic(Source),
    Unresolved(Source, State),
    Binding(Source),
    Revision(Source),
    Export(Source),
    Configuration(String),
    MissingAction(u64),
    MissingProduct(Target, Source),
    ConflictingAction(u64),
    MissingInput(Target, String, Source),
    MissingLink(Target, String, Source),
    Visibility(Target, String, Source),
    UnexpectedRead(u64, String),
}

#[derive(Debug)]
pub struct Review {
    build: Build,
    selected: Vec<Binding>,
    issues: Vec<Issue>,
    pub(super) reads: super::incremental::Reads,
}

impl Review {
    pub fn complete(&self) -> bool { self.issues.is_empty() }
    pub fn issues(&self) -> &[Issue] { &self.issues }
    pub fn selected(&self) -> &[Binding] { &self.selected }
    pub fn build(&self) -> &Build { &self.build }
}

/// Stable identity of an enumerated invocation, including input order,
/// executable digest, target, platform, exit status and outputs.
pub fn action_id(action: &Action) -> Result<Id, actions::Error> {
    let bytes = serde_json::to_vec(&("s01-action/1", action)).map_err(|_| actions::Error::Syntax)?;
    Ok(Sha256::digest(bytes).into())
}

fn entry(package: &super::Package) -> Option<String> {
    match &package.exports {
        None => Some(package.main.clone().unwrap_or_else(|| "index.js".into())),
        Some((_, raw)) => {
            if let Ok(literal) = serde_json::from_str::<String>(raw) {
                return Some(literal);
            }
            // Do not guess which conditional export the runtime chose.
            let fields: Object<'_> = serde_json::from_str(raw).ok()?;
            if fields.0.keys().any(|k| !k.starts_with('.')) { return None; }
            fields.optional::<String>(".").ok().flatten()
        }
    }
}

fn validate_binding(workspace: &Capture, r: &Resolution, b: &Binding) -> Result<(), Issue> {
    let at = &r.request.source;
    let revision = match &b.slot {
        None => workspace.snapshot().root(),
        Some(slot) => workspace.snapshot().dependency(slot)
            .ok_or_else(|| Issue::Revision(at.clone()))?,
    };
    if revision.commit != b.commit {
        return Err(Issue::Revision(at.clone()));
    }
    if r.candidates.as_slice() != std::slice::from_ref(&b.location)
        || (b.slot.is_none() && b.location != b.directory)
        || (!b.directory.is_empty() && !safe(&b.directory))
    {
        return Err(Issue::Binding(at.clone()));
    }
    let path = join(&b.directory, "package.json");
    let slot = b.slot.as_deref();
    let bytes = workspace.source(slot, path.as_bytes()).ok_or_else(|| Issue::Export(at.clone()))?;
    let file = File { path: &path, bytes };
    let package = serde_json::from_slice::<&RawValue>(bytes)
        .and_then(|raw| file.package(raw)).map_err(|_| Issue::Export(at.clone()))?;
    let version = package.version.as_deref().ok_or_else(|| Issue::Binding(at.clone()))?;
    if package.name.as_ref() != Some(&r.request.name)
        || r.version.as_deref() != Some(version)
        || matches_version(&r.request.constraint, version) != Some(true)
    {
        return Err(Issue::Binding(at.clone()));
    }
    let export = entry(&package).ok_or_else(|| Issue::Export(at.clone()))?;
    if package.exports.is_some() && !export.starts_with("./") {
        return Err(Issue::Export(at.clone()));
    }
    let local = export.strip_prefix("./").unwrap_or(&export);
    if !safe(local) || local.contains(['*', '?', '#', '%', ':'])
        || local.split('/').any(|part| part == "node_modules")
        || join(&b.directory, local) != b.export
        || workspace.source(slot, b.export.as_bytes()).map(|data| Id::from(Sha256::digest(data)))
            != Some(b.digest)
    {
        return Err(Issue::Export(at.clone()));
    }
    Ok(())
}

fn packages(review: &mut Review, workspace: &Capture, discovery: &super::Scan<'_>, domain: &Domain) {
    for path in discovery.gaps.keys() {
        review.issues.push(Issue::Inventory(path.clone()));
    }
    let mut bindings = BTreeMap::new();
    for b in &domain.bindings {
        let key = (b.request.path.clone(), b.request.bytes.start, b.request.bytes.end);
        bindings.entry(key).or_insert_with(Vec::new).push(b);
    }
    for r in &discovery.resolutions {
        let at = &r.request.source;
        let matches = bindings.remove(&(at.path.clone(), at.bytes.start, at.bytes.end)).unwrap_or_default();
        if !matches!(r.state, State::Locked | State::Installed) {
            review.issues.push(Issue::Unresolved(at.clone(), r.state));
            continue;
        }
        let [binding] = matches.as_slice() else {
            review.issues.push(Issue::Binding(at.clone()));
            continue;
        };
        match validate_binding(workspace, r, binding) {
            Ok(()) => review.selected.push((*binding).clone()),
            Err(issue) => review.issues.push(issue),
        }
    }
    for extra in bindings.into_values().flatten() {
        review.issues.push(Issue::Binding(extra.request.clone()));
    }
}

fn assigned(guards: &[Guard], domain: &Domain, issues: &mut Vec<Issue>) -> bool {
    let mut active = true;
    for guard in guards {
        if domain.flags.get(&guard.option) != Some(&guard.required) {
            issues.push(Issue::Dynamic(guard.source.clone()));
            active = false;
        }
    }
    active
}

fn primary(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, suffix)| matches!(suffix,
        "c" | "C" | "cc" | "cpp" | "cxx" | "m" | "mm" | "s" | "S" | "rs" | "cj" | "ets"))
}

fn check_actions(review: &mut Review, targets: &Targets, domain: &Domain) -> Result<(), actions::Error> {
    let mut sources = BTreeSet::new();
    let mut linked = BTreeMap::<Target, Vec<(u64, BTreeSet<String>)>>::new();
    if let Some(expected) = &domain.inventory {
        for order in expected.keys() {
            if !review.build.actions.contains_key(order) {
                review.issues.push(Issue::MissingAction(*order));
            }
        }
    } else {
        review.issues.push(Issue::OpenEnumeration);
    }
    for (&order, action) in &review.build.actions {
        let id = action_id(action)?;
        if action.exit != 0 || action.platform != domain.platform
            || domain.inventory.as_ref().is_some_and(|map| map.get(&order) != Some(&id))
            || (action.kind != Kind::Generate && !targets.inputs.contains_key(&action.target))
        {
            review.issues.push(Issue::ConflictingAction(order));
            continue;
        }
        let target = Target { platform: action.platform.clone(), name: action.target.clone() };
        let mut reads = BTreeSet::new();
        for input in &action.inputs {
            if action.kind == Kind::Link {
                if let Input::Generated { order: producer, .. } = input {
                    let step = &review.build.actions[producer];
                    if step.kind == Kind::Link { reads.insert(step.target.clone()); }
                }
                continue;
            }
            if action.kind != Kind::Compile { continue; }
            let path = match input {
                Input::Source { slot: None, path, .. } => path,
                Input::Generated { artifact, .. } => &artifact.path,
                Input::Source { slot: Some(_), .. } | Input::External { .. } => continue,
            };
            if !primary(path) { continue; }
            if !targets.inputs[&action.target].get(path).is_some_and(|paths| {
                paths.iter().any(|p| p.visibility != Visibility::Interface)
            }) {
                review.issues.push(Issue::UnexpectedRead(order, path.clone()));
            }
            sources.insert((target.clone(), path.clone()));
        }
        if action.kind == Kind::Link {
            // A private dependency's public requirements may be read by this
            // linker. They still must not become exports of this target.
            let mut permitted = BTreeSet::new();
            for edge in targets.links.get(&target.name).into_iter().flatten() {
                if edge.visibility == Visibility::Interface { continue; }
                let dependency = Target { name: edge.name.clone(), platform: target.platform.clone() };
                permitted.insert(edge.name.clone());
                permitted.extend(review.build.public_dependencies(&dependency).into_iter().map(|t| t.name));
            }
            for child in &reads {
                if !permitted.contains(child) {
                    review.issues.push(Issue::UnexpectedRead(order, child.clone()));
                }
            }
            linked.entry(target).or_default().push((order, reads));
        }
    }
    for (name, definitions) in &targets.definitions {
        let target = Target { platform: domain.platform.clone(), name: name.clone() };
        for definition in definitions {
            if assigned(&definition.guards, domain, &mut review.issues)
                && definition.requires_product && !linked.contains_key(&target)
            {
                review.issues.push(Issue::MissingProduct(target.clone(), definition.source.clone()));
            }
        }
    }
    for (name, inputs) in &targets.inputs {
        let target = Target { platform: domain.platform.clone(), name: name.clone() };
        for (path, alternatives) in inputs {
            for route in alternatives {
                if !assigned(&route.guards, domain, &mut review.issues) { continue; }
                if route.visibility != Visibility::Interface && primary(path)
                    && !sources.contains(&(target.clone(), path.clone()))
                {
                    review.issues.push(Issue::MissingInput(target.clone(), path.clone(), route.origin[0].clone()));
                }
            }
        }
    }
    for (owner, links) in &targets.links {
        let target = Target { platform: domain.platform.clone(), name: owner.clone() };
        for link in links {
            if !assigned(&link.guards, domain, &mut review.issues) { continue; }
            let via = link.origin[0].clone();
            let child = Target { platform: domain.platform.clone(), name: link.name.clone() };
            let exported = review.build.exports.get(&target)
                .is_some_and(|edges| edges.contains_key(&child));
            if exported != (link.visibility != Visibility::Private) {
                review.issues.push(Issue::Visibility(target.clone(), link.name.clone(), via.clone()));
            }
            if link.visibility != Visibility::Interface {
                match linked.get(&target) {
                    None => review.issues.push(Issue::MissingLink(target.clone(), link.name.clone(), via)),
                    Some(links) => for (order, reads) in links {
                        if !reads.contains(&link.name) {
                            review.issues.push(Issue::ConflictingAction(*order));
                        }
                    },
                }
            }
        }
    }
    for (owner, link) in &review.build.unresolved {
        review.issues.push(Issue::MissingLink(owner.clone(), link.name.clone(), link.origin[0].clone()));
    }
    Ok(())
}

pub fn verify(
    workspace: &Capture,
    frozen: &Frozen,
    raw: &[u8],
    objects: &BTreeMap<Id, Vec<u8>>,
    domain: &Domain,
) -> Result<Review, actions::Error> {
    if domain.snapshot != workspace.snapshot().fingerprint() {
        return Err(actions::Error::Snapshot);
    }
    let (build, targets) = actions::inspect(workspace, frozen, raw, domain.report, objects)?;
    let mut review = Review {
        build, selected: Vec::new(), issues: Vec::new(), reads: Default::default(),
    };
    if !frozen.failures.is_empty() || !frozen.entry.scope.contains(b"".as_slice())
        || frozen.content_id().is_none()
    {
        review.issues.push(Issue::OpenEnumeration);
    }
    if targets.declaration != domain.cmake || targets.flags != domain.flags {
        review.issues.push(Issue::Configuration(targets.declaration.clone()));
    }
    review.issues.extend(domain.unresolved.iter().cloned().map(Issue::Dynamic));
    let discovery = scan(frozen);
    packages(&mut review, workspace, &discovery, domain);
    check_actions(&mut review, &targets, domain)?;
    review.reads = super::incremental::record(&review, &discovery, &targets, &domain.platform)?;
    Ok(review)
}
