//! Detached base rows. Keep the sync producer's blob, path and file keys.
//! The temporary capture sources are replaced by joint reports before admission.
use super::{Error, Request};
use crate::{
    contract::Owner,
    production::s01::{actions::Target, scan, targets::{self, Visibility}, validation::Review},
    publish::{self, Capture, Fact, Key, Policy, Value},
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{History, Package, identity_key},
    workspace::{Mount, Revision, Snapshot},
};

fn key(role: &str, parts: &[&str]) -> Value {
    Value::Id((role.into(), identity_key(parts)))
}

fn number(n: usize) -> Value { Value::Scalar((n as u64).into()) }

fn flag(value: bool) -> Value { key("flag-value", &[if value { "true" } else { "false" }]) }

fn revision(repo: &str, commit: &str) -> Value { key("revision", &[repo, commit]) }

fn row(name: &str, values: Vec<Value>, len: usize) -> Fact {
    Fact { name: name.into(), values, span: 0..len }
}

fn mount<'a>(s: &'a Snapshot, slot: Option<&str>) -> Result<(&'a Mount, &'a Revision), Error> {
    match slot {
        None => Ok((&s.inputs().root, s.root())),
        Some(slot) => Ok((
            s.inputs().dependencies.get(slot).ok_or(Error::Binding)?,
            s.dependency(slot).ok_or(Error::Binding)?,
        )),
    }
}

fn blob(bytes: &[u8]) -> Key {
    ("blob".into(), identity_key(&[format!("{:x}", Sha256::digest(bytes))]))
}

fn tag(slot: Option<&str>, path: &[u8]) -> Result<String, Error> {
    serde_json::to_string(&(slot, path)).map_err(|_| Error::Encoding)
}

fn file_id(tag: &str, bytes: &[u8]) -> Value {
    key("file", &[tag, &blob(bytes).1])
}

fn inventory(
    req: &Request<'_>, files: BTreeSet<(Option<String>, Vec<u8>)>,
    ranges: &BTreeSet<(String, usize, usize)>, captures: &mut Vec<Capture>,
) -> Result<(), Error> {
    let ws = &req.workspace.capture;
    for (slot, path) in files {
        let slot = slot.as_deref();
        let (_, rev) = mount(ws.snapshot(), slot)?;
        let bytes = ws.source(slot, &path).ok_or(Error::Binding)?;
        let tag = tag(slot, &path)?;
        let id = file_id(&tag, bytes);
        let object = blob(bytes);
        let facts = vec![
            row("fileIn", vec![key("tree", &[&rev.tree]), id.clone(),
                key("path", &[&tag]), Value::Id(object.clone())], bytes.len()),
            row("byteSize", vec![Value::Id(object.clone()), number(bytes.len())], bytes.len()),
        ];
        captures.push(Capture {
            object: object.clone(), bytes: bytes.to_vec(), facts,
            producer: "s01/build".into(), version: "1".into(),
        });
        if slot.is_some() { continue; }
        let mut anchors = Vec::new();
        for (name, lo, hi) in ranges {
            if name.as_bytes() != path { continue; }
            let pos = key("position", &[&tag, &object.1, &lo.to_string(), &hi.to_string()]);
            anchors.push(Fact {
                name: "rangeAt".into(), values: vec![pos, id.clone(), number(*lo), number(*hi)],
                span: *lo..*hi,
            });
        }
        if !anchors.is_empty() {
            captures.push(Capture {
                object, bytes: bytes.to_vec(), facts: anchors,
                producer: "s01/syntax".into(), version: "1".into(),
            });
        }
    }
    Ok(())
}

pub(super) fn prepare(
    req: &Request<'_>, review: &Review, history: &History, manifest: Vec<u8>,
    reserved: BTreeSet<Key>,
) -> Result<Package, Error> {
    let ws = &req.workspace.capture;
    let snapshot = ws.snapshot();
    let config = req.domain;
    let fingerprint = &config.snapshot;
    let workspace = key("workspace", &[fingerprint]);
    let mut facts = Vec::new();
    let mut add = |name: &str, values| facts.push(row(name, values, manifest.len()));
    for slot in std::iter::once(None).chain(snapshot.inputs().dependencies.keys().map(|s| Some(s.as_str()))) {
        let (m, r) = mount(snapshot, slot)?;
        if !r.changes.is_empty() { return Err(Error::Binding); }
        let selector = serde_json::to_string(&(slot, m)).map_err(|_| Error::Encoding)?;
        let id = revision(&m.repository, &r.commit);
        add("refAt", vec![workspace.clone(), key("selector", &[&selector]),
            key("repository", &[&m.repository]), id.clone()]);
        add("treeOf", vec![id.clone(), key("tree", &[&r.tree])]);
        for (i, parent) in r.parents.iter().enumerate() {
            add("parentAt", vec![id.clone(), number(i), revision(&m.repository, parent)]);
        }
    }
    let mut files = BTreeSet::new();
    let mut ranges = BTreeSet::new();
    let mut anchor = |source: &crate::production::s01::Source| {
        ranges.insert((source.path.clone(), source.bytes.start, source.bytes.end));
    };
    let targets = targets::expand(&req.workspace.root, &config.cmake, &config.flags)
        .map_err(Error::Declaration)?;
    files.insert((None, config.cmake.as_bytes().to_vec()));
    for definition in targets.definitions.values().flatten() { anchor(&definition.source); }
    let module = |location: &str| key("module", &[fingerprint, location]);
    let target = |name: &str| Target { name: name.into(), platform: config.platform.clone() };
    let packages = scan(&req.workspace.root);
    let root = req.root_module;
    if !root.is_empty() && !packages.modules.contains_key(root) { return Err(Error::Binding); }
    add("rootModule", vec![workspace.clone(), module(root)]);
    for resolution in &packages.resolutions {
        let src = &resolution.request.source;
        let b = review.selected().iter().find(|b| &b.request == src).ok_or(Error::Binding)?;
        let (dependency, rev) = mount(snapshot, b.slot.as_deref())?;
        let request = key("request", &[fingerprint, &src.path, &src.bytes.start.to_string(),
            &src.bytes.end.to_string(), &resolution.importer]);
        let owner = module(&resolution.importer);
        let child = module(&b.location);
        add("requires", vec![owner.clone(), request.clone(), child.clone()]);
        add("packageRepo", vec![child.clone(), key("repository", &[&dependency.repository])]);
        add("picked", vec![workspace.clone(), request, revision(&dependency.repository, &rev.commit)]);
        // Only an explicit module-to-target binding can transfer CMake
        // visibility. Same spelling or a matching package version is insufficient.
        if let (Some(from), Some(to)) = (req.module_targets.get(&resolution.importer),
            req.module_targets.get(&b.location))
        {
            if review.build().exports.get(&target(from)).is_some_and(|edges| edges.contains_key(&target(to))) {
                add("exposed", vec![owner, child]);
            }
        }
        files.insert((None, src.path.as_bytes().to_vec()));
        files.insert((b.slot.clone(), b.export.as_bytes().to_vec()));
        files.insert((b.slot.clone(), super::super::join(&b.directory, "package.json").into_bytes()));
        anchor(src);
        for evidence in &resolution.evidence {
            files.insert((None, evidence.path.as_bytes().to_vec()));
            anchor(evidence);
        }
    }
    for (group, units) in &review.build().units {
        let t = key("target", &[fingerprint, &group.target.platform, &group.target.name]);
        let declared = targets.inputs.get(&group.target.name).ok_or(Error::Binding)?;
        add("validTarget", vec![t.clone()]);
        for (option, &value) in &config.flags {
            add("optionAt", vec![t.clone(), key("option", &[option]), flag(value)]);
        }
        for unit in units {
            let u = key("unit", &[fingerprint, &group.target.name, &unit.order.to_string()]);
            add("targetUnit", vec![t.clone(), u.clone()]);
            for file in &unit.files {
                let slot = file.slot.as_deref();
                let bytes = ws.source(slot, &file.path).ok_or(Error::Binding)?;
                let tag = tag(slot, &file.path)?;
                let f = file_id(&tag, bytes);
                files.insert((file.slot.clone(), file.path.clone()));
                // Header and external reads still have inventory evidence.
                // No buildPath unless an actual target path witnessed the read.
                if slot.is_some() { continue; }
                let name = std::str::from_utf8(&file.path).map_err(|_| Error::Binding)?;
                let Some(routes) = declared.get(name) else { continue };
                for (i, route) in routes.iter().enumerate() {
                    if !route.captured || route.visibility == Visibility::Interface { continue; }
                    let path = key("build-path", &[fingerprint, &unit.order.to_string(), &tag, &i.to_string()]);
                    add("memberOf", vec![u.clone(), f.clone()]);
                    add("buildPath", vec![u.clone(), f.clone(), path.clone()]);
                    for guard in &route.guards {
                        anchor(&guard.source);
                        add("requiresFlag", vec![path.clone(), key("option", &[&guard.option]),
                            flag(guard.required)]);
                    }
                    for location in &route.origin { anchor(location); }
                }
            }
        }
    }
    let mut captures = vec![Capture {
        object: ("manifest".into(), identity_key(&[format!("{:x}", Sha256::digest(&manifest))])),
        bytes: manifest, producer: "s01/build".into(), version: "1".into(), facts,
    }];
    inventory(req, files, &ranges, &mut captures)?;
    let policy = Policy { versions: BTreeMap::from([
        ("s01/build".into(), ("1".into(), Owner::Build)),
        ("s01/syntax".into(), ("1".into(), Owner::Language)),
    ]) };
    publish::prepare_joint(history, &req.publication.release, &policy, &captures, reserved)
        .map_err(Error::Package)
}
