//! Replay the internal consistency of a pinned sync inventory. Trust in Git
//! membership still comes from capture and the approved package digest.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::{Nat, ObjectId, Package, Row, Source, identity_key},
    workspace::{Snapshot, snapshot::Publication},
};

fn digest(bytes: &[u8]) -> String {
    identity_key(&[format!("{:x}", Sha256::digest(bytes))])
}

fn path_tag(key: &str) -> Option<(String, Option<String>)> {
    let [tag]: [String; 1] = serde_json::from_str(key).ok()?;
    let (slot, path): (Option<String>, Vec<u8>) = serde_json::from_str(&tag).ok()?;
    if identity_key(&[&tag]) != key
        || serde_json::to_string(&(&slot, &path)).ok()? != tag
        || path.split(|&b| b == b'/').any(|part| {
            part.is_empty() || part == b"." || part == b".." || part.contains(&0)
                || part.eq_ignore_ascii_case(b".git")
        })
    {
        return None;
    }
    Some((tag, slot))
}

fn row(name: &str, fields: &[&Nat]) -> Row {
    (name.to_owned(), fields.iter().copied().cloned().collect())
}

fn structural(name: &str) -> bool {
    matches!(name, "validTarget" | "targetUnit" | "buildPath" | "memberOf" | "fileIn")
}

fn replay(p: &Package, anchor: &Source, raw: &[u8], allowed: impl Fn(&str) -> bool) -> Option<()> {
    let ((_, fields), manifest, _, _, origin) = anchor;
    let [target] = fields.as_slice() else { return None };
    let ObjectId::Number(id) = manifest else { return None };
    let record: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let publication: Publication = serde_json::from_value(record.get("publication")?.clone()).ok()?;
    let snapshot = Snapshot::restore(raw, &publication).ok()?;
    if publication.release != p.release || !publication.runs.is_empty()
        || publication.review_manifest != "empty/1" || !snapshot.root().changes.is_empty()
        || snapshot.inputs().dependencies.keys().any(|slot| {
            snapshot.dependency(slot).is_none_or(|rev| !rev.changes.is_empty())
        })
    {
        return None;
    }

    let mut keys = BTreeMap::new();
    let mut ids = BTreeMap::new();
    for (n, kind, key) in &p.dictionary {
        let k = (kind.as_str(), key.as_str());
        if keys.insert(n, k).is_some() || ids.insert(k, n).is_some() {
            return None;
        }
    }
    let objects: BTreeMap<_, _> = p.objects.iter().map(|(k, v)| (k, v.as_slice())).collect();
    if objects.len() != p.objects.len() || objects.get(manifest).copied()? != raw
        || keys.get(id)? != &("manifest", digest(raw).as_str())
        || keys.get(target)? != &("target", identity_key(&[&publication.target.fingerprint]).as_str())
    {
        return None;
    }
    let mut paths = BTreeSet::new();
    let mut blobs = BTreeMap::new();
    let mut expected = BTreeSet::from([anchor.0.clone()]);
    for r @ (name, args) in &p.rows {
        if name != "fileIn" {
            continue;
        }
        let [tree, file, path, blob] = args.as_slice() else { return None };
        let &("path", key) = keys.get(path)? else { return None };
        let (tag, slot) = path_tag(key)?;
        let revision = match slot {
            Some(slot) => snapshot.dependency(&slot)?,
            None => snapshot.root(),
        };
        let unit = *ids.get(&("unit", key))?;
        let body = *objects.get(&ObjectId::Number(blob.clone()))?;
        let blob_key = blobs.entry(blob).or_insert_with(|| digest(body));
        let file_key = identity_key(&[tag.as_str(), blob_key.as_str()]);
        if !paths.insert(path) || !allowed(&tag)
            || keys.get(tree)? != &("tree", identity_key(&[&revision.tree]).as_str())
            || keys.get(blob)? != &("blob", blob_key.as_str())
            || keys.get(file)? != &("file", file_key.as_str())
        {
            return None;
        }
        expected.extend([
            r.clone(),
            row("targetUnit", &[target, unit]),
            row("memberOf", &[unit, file]),
            row("buildPath", &[unit, file, path]),
        ]);
    }

    // Every structural witness must cover the exact same full manifest.
    // byteSize instead covers a whole blob, once even for shared content.
    for (r, object, lo, hi, producer) in &p.sources {
        if structural(&r.0) {
            if producer != origin || object != manifest || lo != &anchor.2 || hi != &anchor.3
                || !expected.remove(r)
            {
                return None;
            }
        } else if r.0 == "byteSize" {
            let [blob, len] = r.1.as_slice() else { return None };
            if blobs.remove(blob).is_none() || object != &ObjectId::Number(blob.clone())
                || *lo != Nat::from(0) || hi != len || *len != Nat::from(objects.get(object)?.len() as u64)
                || (producer != origin && *producer != identity_key(&["triai.git.byte-size", "1"]))
            {
                return None;
            }
        } else if producer == origin {
            return None;
        }
    }
    (!paths.is_empty() && expected.is_empty() && blobs.is_empty()).then_some(())
}

/// Only for the exhaustive Package::verify_evidence callback. No per-row
/// result is an independent attestation. The unique validTarget callback
/// checks the entire set so a shared blob is hashed once per package.
pub(super) fn verify(
    p: &Package,
    s: &Source,
    excerpt: &[u8],
    allowed: impl Fn(&str) -> bool,
) -> bool {
    if s.4 != identity_key(&["inventory", "1"]) || s.2 != Nat::from(0)
        || s.3 != Nat::from(excerpt.len() as u64)
    {
        return false;
    }
    if s.0.0 == "validTarget" {
        return replay(p, s, excerpt, allowed).is_some();
    }
    // publish::prepare orders sources by row. Missing anchors must never
    // turn isolated path claims or inventory byte sizes into valid facts.
    (structural(&s.0.0) || s.0.0 == "byteSize")
        && p.sources.binary_search_by(|item| item.0.0.as_str().cmp("validTarget"))
            .is_ok_and(|index| p.sources[index].4 == s.4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::repository::{Registry, tests::Fixture},
        workspace::{
            capture::File,
            sync::{Mode, Plan},
            sync_build::{Builder, FileSizeVerifier, FileSizes},
        },
    };
    use triai_core::{
        package::History,
        workspace::{Inputs, Mount, Selection},
    };

    fn package() -> Package {
        let repo = Fixture::new();
        std::fs::write(repo.0.join("two"), b"content").unwrap();
        repo.git(&["add", "two"]);
        repo.git(&["commit", "-q", "-m", "shared content"]);
        let mut registry = Registry::default();
        registry.grant("app", &repo.0).unwrap();
        let snapshot = Inputs {
            workspace: "w".into(),
            root: Mount { repository: "app".into(), selection: Selection::Branch("main".into()) },
            dependencies: BTreeMap::new(),
            configuration: b"debug".to_vec(),
            coverage: b"src".to_vec(),
            producer: "git".into(),
        }.resolve(|m| registry.resolve(m).ok()).unwrap();
        let plan = Plan {
            id: "track".into(),
            snapshot,
            mode: Mode::Initial,
            generation: 1,
            previous: None,
        };
        let files = ["one", "two"].map(|path| File {
            slot: None,
            path: path.as_bytes().to_vec(),
        });
        Builder::new(FileSizes::new(files.to_vec()))
            .build(&plan, &registry, &History::default(), "a", &|| false).unwrap()
    }

    #[test]
    fn shared_content_never_transfers_path_authority() {
        let p = package();
        p.verify_evidence(&FileSizeVerifier).unwrap();
        assert_eq!(p.rows.iter().filter(|r| r.0 == "byteSize").count(), 1);
        assert_eq!(p.rows.iter().filter(|r| r.0 == "fileIn").count(), 2);
        let anchor = p.sources.iter().find(|s| s.0.0 == "validTarget").unwrap();
        let raw = &p.objects.iter().find(|(id, _)| id == &anchor.1).unwrap().1;
        let tag = serde_json::to_string(&(None::<String>, b"one")).unwrap();
        assert!(!verify(&p, anchor, raw, |path| path == tag));
        let mut swapped = p.clone();
        let mut files = swapped.dictionary.iter_mut().filter(|e| e.1 == "file");
        std::mem::swap(&mut files.next().unwrap().2, &mut files.next().unwrap().2);
        assert!(swapped.verify_evidence(&FileSizeVerifier).is_err());
    }

    #[test]
    fn missing_relations_and_wrong_manifest_binding_fail_closed() {
        let p = package();
        for table in ["validTarget", "fileIn", "memberOf", "targetUnit", "buildPath", "byteSize"] {
            let mut partial = p.clone();
            partial.sources.retain(|s| s.0.0 != table);
            partial.rows.retain(|r| r.0 != table);
            assert!(partial.verify_evidence(&FileSizeVerifier).is_err(), "{table}");
        }
        let mut changed = p.clone();
        changed.release = "b".into();
        assert!(changed.verify_evidence(&FileSizeVerifier).is_err());
        let mut partial = p;
        partial.sources.iter_mut().find(|s| s.0.0 == "memberOf").unwrap().3 = Nat::from(1);
        assert!(partial.verify_evidence(&FileSizeVerifier).is_err());
    }
}
