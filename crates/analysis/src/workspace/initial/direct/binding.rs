//! Bind the closed api-slot profile to the same initial inventory that owns
//! the syntax captures. Git membership itself is checked by live capture.
use super::*;
use crate::workspace::{capture::File, sync_build::file_id, sync_language::file_key};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use triai_core::workspace::{Selection, Snapshot, snapshot::Publication};

fn key(kind: &str, part: &str) -> Key {
    (kind.into(), identity_key(&[part]))
}

fn content(kind: &str, bytes: &[u8]) -> Key {
    key(kind, &format!("{:x}", Sha256::digest(bytes)))
}

fn main_path(bytes: &[u8]) -> bool {
    let Ok(path) = std::str::from_utf8(bytes) else { return false };
    path.ends_with(".ets") && bytes.len() <= 4096 && path.split('/').count() <= 128
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..") && part.len() <= 255
                && !part.eq_ignore_ascii_case(".git")
                && !part.contains(['\\', ':', '\u{fffd}'])
                && !part.chars().any(char::is_control)
        })
}

fn size_matches(size: &Capture, source: &Capture) -> bool {
    let [fact] = size.facts.as_slice() else { return false };
    let [Value::Id(blob), Value::Scalar(length)] = fact.values.as_slice() else { return false };
    size.object == source.object && size.bytes == source.bytes && fact.name == "byteSize"
        && fact.span == (0..source.bytes.len()) && blob == &source.object
        && *length == Nat::from(source.bytes.len() as u64)
}

pub(super) fn bind<'a>(
    files: &[File],
    captures: &'a [Capture],
    publication: &Publication,
) -> Option<Pair<'a>> {
    // Discovery is ordered root first. Importer and exporter cannot share a
    // blob in this grammar, so each must have exactly one size witness.
    let [root, api] = files else { return None };
    let [app, lib, inventory @ ..] = captures else { return None };
    if root.slot.is_some() || !main_path(&root.path)
        || api.slot.as_deref() != Some("api") || api.path.as_slice() != b"api.ets"
        || inventory.len() != 3 || inventory.iter().any(|c| c.producer != "inventory" || c.version != "1")
        || publication.target.generation != 1 || !publication.runs.is_empty()
        || publication.review_manifest != "empty/1"
    {
        return None;
    }
    let spans = parse::parse(&app.bytes, &lib.bytes)?;
    let manifest = inventory.iter().find(|c| c.object.0 == "manifest")?;
    if manifest.object != content("manifest", &manifest.bytes) { return None; }
    let snapshot = Snapshot::restore(&manifest.bytes, publication).ok()?;
    let inputs = snapshot.inputs();
    let dependency = inputs.dependencies.get("api")?;
    let revision = snapshot.dependency("api")?;
    if inputs.dependencies.len() != 1 || inputs.root.repository == dependency.repository
        || !matches!(&inputs.root.selection, Selection::Commit(_))
        || !matches!(&dependency.selection, Selection::Commit(_))
        || !snapshot.root().changes.is_empty() || !revision.changes.is_empty()
        || inputs.producer != "triai-syntax" || inputs.coverage.as_slice() != b"tracked-languages/1"
        || app.version.len() != 64
        || !app.version.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || inputs.configuration != identity_key(&["api-slot/1", &app.version]).as_bytes()
    {
        return None;
    }
    let app_tag = file_id(root).ok()?;
    let lib_tag = file_id(api).ok()?;
    let target = key("target", &publication.target.fingerprint);
    let mut expected = BTreeSet::from([("validTarget", vec![target.clone()])]);
    for (source, tag, tree) in [
        (app, &app_tag, &snapshot.root().tree),
        (lib, &lib_tag, &revision.tree),
    ] {
        if source.producer != inputs.producer || source.version != app.version
            || source.object != content("blob", &source.bytes)
            || !inventory.iter().any(|size| size_matches(size, source))
        {
            return None;
        }
        let file = file_key(tag, &source.object.1);
        let unit = key("unit", tag);
        let path = key("path", tag);
        expected.extend([
            ("targetUnit", vec![target.clone(), unit.clone()]),
            ("memberOf", vec![unit.clone(), file.clone()]),
            ("buildPath", vec![unit, file.clone(), path.clone()]),
            ("fileIn", vec![key("tree", tree), file, path, source.object.clone()]),
        ]);
    }
    if manifest.facts.len() != expected.len() { return None; }
    for fact in &manifest.facts {
        if fact.span != (0..manifest.bytes.len()) || fact.values.len() > 4 { return None; }
        let ids = fact.values.iter().map(|value| match value {
            Value::Id(id) => Some(id.clone()),
            Value::Scalar(_) => None,
        }).collect::<Option<Vec<_>>>()?;
        if !expected.remove(&(fact.name.as_str(), ids)) { return None; }
    }
    Some(Pair { app, lib, app_tag, lib_tag, target, spans })
}
