//! Convert the in-process, replay-checked initial build into a private
//! identifier index. A call's enclosing expression is never a search span.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_analysis::workspace::initial::Initial;
use triai_core::{
    package::{Nat, ObjectId, identity_key},
    workspace::Snapshot,
};
use triai_search::chunks::{Kind, Span};

const INVALID: &str = "INVALID_INVENTORY";

#[derive(Serialize)]
struct Policy<'a> {
    workspace: &'a str,
    replay: bool,
    approved: BTreeMap<&'a str, String>,
    text_search: Vec<Selection<'a>>,
}

#[derive(Serialize)]
struct Selection<'a> {
    release: &'a str,
    build: &'a str,
    spans: Vec<Span>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vector_manifest: Option<&'a str>,
}

// Carry the same host grant into staging, including when no searchable
// identifiers were selected. Never recover it from a repository or profile.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct PreparedPolicy {
    bytes: Vec<u8>,
    pub(super) model: Option<String>,
}

impl std::ops::Deref for PreparedPolicy {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.bytes }
}

fn model_pin() -> Result<Option<String>, &'static str> {
    // The per-store model staging transport only exists on Linux. A bundled
    // model must instead be bound by a trusted native installer. Never infer
    // its permission from a runtime environment variable on other hosts.
    #[cfg(not(target_os = "linux"))]
    if std::env::var_os("TRIAI_LOCAL_MODEL_SHA256").is_some() {
        return Err("STORE_MODEL");
    }
    #[cfg(target_os = "linux")]
    if let Some(value) = std::env::var_os("TRIAI_LOCAL_MODEL_SHA256") {
        let pin = value.into_string().map_err(|_| "STORE_MODEL")?;
        if pin.len() != 64 || !pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err("STORE_MODEL");
        }
        return Ok(Some(pin));
    }
    Ok(None)
}

fn identifier(text: &str, arkts: bool) -> bool {
    let start = |c: char| c == '_' || (arkts && c == '$') || c.is_alphabetic();
    let mut chars = text.chars();
    chars.next().is_some_and(start) && chars.all(|c| start(c) || c.is_numeric())
}

// The expected profile comes from the launcher's opt-in. Never recover the
// choice from the archive or from a matching dependency name.
fn grammar_pin(configuration: &[u8], api_slot: bool) -> Option<String> {
    let expected = if api_slot { "api-slot/1" } else { "default" };
    let [_, grammar]: [String; 2] = serde_json::from_slice(configuration).ok()?;
    if grammar.len() != 64 || !grammar.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || configuration != identity_key(&[expected, &grammar]).as_bytes()
    {
        return None;
    }
    Some(grammar)
}

fn selected(workspace: &str, initial: &Initial, api_slot: bool) -> Option<Vec<Span>> {
    let p = &initial.package;
    if p.schema != "triai/1" || p.release != initial.publication.release || p.parent.is_some() {
        return None;
    }
    let objects: BTreeMap<_, _> = p.objects.iter().map(|(k, bytes)| (k, bytes.as_slice())).collect();
    let keys: BTreeMap<_, _> = p.dictionary.iter().map(|(id, kind, key)| (id, (kind.as_str(), key.as_str()))).collect();
    if objects.len() != p.objects.len() || keys.len() != p.dictionary.len() {
        return None;
    }
    let mut manifests = p.sources.iter().filter(|s| s.0.0 == "validTarget");
    let (_, object, _, _, _) = manifests.next()?;
    if manifests.next().is_some() { return None }
    let snapshot = Snapshot::restore(objects.get(object)?, &initial.publication).ok()?;
    let inputs = snapshot.inputs();
    use triai_analysis::workspace::capture::{structural_coverage,structural_path};
    let structural = !api_slot && inputs.coverage == structural_coverage(&initial.files);
    if inputs.workspace != workspace || inputs.producer != "triai-syntax"
        || (!structural && inputs.coverage.as_slice() != b"tracked-languages/1") { return None }
    let grammar = grammar_pin(&inputs.configuration, api_slot)?;
    if api_slot {
        let [root, dep] = initial.files.as_slice() else { return None };
        let mount = inputs.dependencies.get("api")?;
        if inputs.dependencies.len() != 1 || mount.repository == inputs.root.repository
            || root.slot.is_some() || !root.path.ends_with(b".ets")
            || dep.slot.as_deref() != Some("api") || dep.path.as_slice() != b"api.ets"
        { return None; }
    }
    let producer = identity_key(&[&inputs.producer, &grammar]);
    let mut allowed = BTreeMap::new();
    for file in &initial.files {
        // Markdown belongs to the approved file inventory. It can provide
        // clause evidence, but it never grants parser or text-search spans.
        let syntax = if file.path.ends_with(b".ets") { Some(true) }
            else if file.path.ends_with(b".cj") { Some(false) }
            else if !api_slot && file.path.ends_with(b".md") { None }
            else if structural && structural_path(&file.path) { None }
            else { return None };
        let tag = serde_json::to_string(&(&file.slot, &file.path)).ok()?;
        if allowed.insert(tag, syntax).is_some() { return None }
    }
    let mut files = BTreeMap::new();
    let mut checked = BTreeSet::new();
    for (_, fields) in p.rows.iter().filter(|r| r.0 == "fileIn") {
        let [_, file, path, blob] = fields.as_slice() else { return None };
        let &("path", raw) = keys.get(path)? else { return None };
        let [tag]: [String; 1] = serde_json::from_str(raw).ok()?;
        let syntax = allowed.remove(&tag)?;
        let &("blob", blob_key) = keys.get(blob)? else { return None };
        if checked.insert(blob) {
            let bytes = objects.get(&ObjectId::Number(blob.clone()))?;
            if blob_key != identity_key(&[format!("{:x}", Sha256::digest(bytes))]) { return None }
        }
        if syntax.is_none() {
            let bytes = objects.get(&ObjectId::Number(blob.clone()))?;
            if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() { return None; }
        }
        let file_key = identity_key(&[tag.as_str(), blob_key]);
        if keys.get(file)? != &("file", file_key.as_str())
            || files.insert(file, (blob, tag, blob_key, syntax)).is_some() {
            return None;
        }
    }
    if !allowed.is_empty() || files.is_empty() { return None }

    let mut spans = Vec::new();
    let mut seen = BTreeSet::new();
    for (row, object, start, end, source) in p.sources.iter().filter(|s| s.0.0 == "rangeAt") {
        let [id, file, lo, hi] = row.1.as_slice() else { return None };
        if source != &producer || (start, end) != (lo, hi) || !seen.insert(id)
            || p.rows.binary_search(row).is_err() || p.ids.binary_search(id).is_err() {
            return None;
        }
        let (blob, tag, blob_key, Some(arkts)) = files.get(file)? else { return None };
        if !matches!(object, ObjectId::Number(n) if n == *blob) { return None }
        let &("occurrence", occurrence) = keys.get(id)? else { return None };
        // sync_language qualifies grammar-local file 1 by slot, path and
        // content. Check the precise role and both byte offsets, not spelling alone.
        let matches = |role: &str| {
            let local = identity_key(&["1", &lo.to_string(), &hi.to_string(), role, "0"]);
            occurrence == identity_key(&[tag.as_str(), *blob_key, local.as_str()])
        };
        if matches("call") { continue }
        if !matches("decl") && !matches("ref") { return None }
        let offset = |n: &Nat| usize::try_from(&n.0).ok();
        let (lo, hi) = (offset(lo)?, offset(hi)?);
        let text = std::str::from_utf8(objects.get(object)?.get(lo..hi)?).ok()?;
        if identifier(text, *arkts) {
            spans.push(Span {entity:id.clone(), kind:Kind::Symbol, object:object.clone(), lo, hi});
        }
    }
    // The closed subset has exactly two declarations, one reference and one
    // enclosing call expression. Only the three names may be searchable.
    if api_slot && (seen.len() != 4 || spans.len() != 3) { return None; }
    (seen.len() == p.rows.iter().filter(|r| r.0 == "rangeAt").count()).then_some(spans)
}

pub(super) fn policy(workspace: &str, initial: &Initial, api_slot: bool) -> Result<(PreparedPolicy, usize), &'static str> {
    let spans = selected(workspace, initial, api_slot).ok_or(INVALID)?;
    let model = model_pin()?;
    // A signed bundle keeps assets in its protected resource directory.
    // Only the legacy private Linux installation stages a copy in the store.
    let installed = option_env!("TRIAI_INSTALLED_MODEL_SHA256");
    if installed.is_some_and(|pin|model.is_some() || pin.len()!=64 || pin.bytes().all(|b|b==b'0') ||
        !pin.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f'))){return Err("STORE_MODEL")}
    // Count only identifiers included in this release's search grant.
    let count = spans.len();
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, &initial.package).map_err(|_| INVALID)?;
    let release = initial.package.release.as_str();
    let policy = Policy {
        workspace, replay:false,
        approved: BTreeMap::from([(release, format!("{:x}", digest.finalize()))]),
        text_search: if spans.is_empty() { vec![] } else {
            vec![Selection {release, build:&initial.publication.target.fingerprint, spans,
                vector_manifest:installed.or(model.as_deref())}]
        },
    };
    let bytes = serde_json::to_vec(&policy).map_err(|_| INVALID)?;
    Ok((PreparedPolicy { bytes, model }, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_analysis::workspace::capture::File;
    use triai_core::{
        package::Package,
        workspace::{Inputs, Mount, Revision, Selection as Ref, Target, snapshot::Publication},
    };

    // Only the inventory and syntax fields consumed by this projection.
    fn fixture() -> Initial { fixture_named(b"sample.ets") }

    fn fixture_named(path: &[u8]) -> Initial {
        let inputs = Inputs {
            workspace: "w".into(),
            root: Mount { repository: "root".into(), selection: Ref::Commit("1".repeat(40)) },
            dependencies: BTreeMap::new(),
            configuration: identity_key(&["default", &"a".repeat(64)]).into_bytes(),
            producer: "triai-syntax".into(),
            coverage: b"tracked-languages/1".to_vec(),
        };
        let snapshot = inputs.resolve(|_| Some(Revision {
            commit: "1".repeat(40), tree: "2".repeat(40), parents: vec![], changes: BTreeMap::new(),
        })).unwrap();
        let publication = Publication {
            release: "first".into(), runs: BTreeSet::new(), review_manifest: "empty/1".into(),
            target: Target {generation: 1, fingerprint: snapshot.fingerprint()},
        };
        let manifest = snapshot.archive(&publication).unwrap();
        let file = File { slot: None, path: path.to_vec() };
        let tag = serde_json::to_string(&(&file.slot, &file.path)).unwrap();
        let bytes = b"resolve lookup(id)".to_vec();
        let blob = identity_key(&[format!("{:x}", Sha256::digest(&bytes))]);
        let anchor = ("validTarget".to_owned(), vec![260.into()]);
        let mut package = Package {
            schema: "triai/1".into(), release: publication.release.clone(), parent: None,
            ids: (256..265_u64).map(Nat::from).collect(),
            rows: vec![
                anchor.clone(),
                ("fileIn".into(), vec![256.into(), 257.into(), 258.into(), 259.into()]),
            ],
            dictionary: vec![
                (257.into(), "file".into(), identity_key(&[&tag, &blob])),
                (258.into(), "path".into(), identity_key(&[&tag])),
                (259.into(), "blob".into(), blob.clone()),
            ],
            sources: vec![(anchor, ObjectId::Number(261.into()), 0.into(),
                (manifest.len() as u64).into(), identity_key(&["inventory", "1"]))],
            objects: vec![(ObjectId::Number(261.into()), manifest), (ObjectId::Number(259.into()), bytes)],
            approvals: vec![],
        };
        for (n, role, lo, hi) in [(262_u64, "decl", 0_u64, 7_u64), (263, "ref", 8, 14), (264, "call", 8, 18)] {
            let local = identity_key(&["1", &lo.to_string(), &hi.to_string(), role, "0"]);
            package.dictionary.push((n.into(), "occurrence".into(), identity_key(&[&tag, &blob, &local])));
            let row = ("rangeAt".into(), vec![n.into(), 257.into(), lo.into(), hi.into()]);
            package.rows.push(row.clone());
            package.sources.push((row, ObjectId::Number(259.into()), lo.into(), hi.into(),
                identity_key(&["triai-syntax", &"a".repeat(64)])));
        }
        package.rows.sort();
        Initial {package, publication, files: vec![file]}
    }

    #[test]
    fn authority_and_canonical_profile_must_agree() {
        let pin = "a".repeat(64);
        for (label, enabled) in [("default", false), ("api-slot/1", true)] {
            let cfg = identity_key(&[label, &pin]);
            assert_eq!(grammar_pin(cfg.as_bytes(), enabled).as_ref(), Some(&pin));
            assert!(grammar_pin(cfg.as_bytes(), !enabled).is_none());
            assert!(grammar_pin(format!("{cfg} ").as_bytes(), enabled).is_none());
            for bad in ["", "pin", &"A".repeat(64)] {
                assert!(grammar_pin(identity_key(&[label, bad]).as_bytes(), enabled).is_none());
            }
        }
        assert_eq!(policy("w", &fixture(), true), Err(INVALID));
    }

    #[test]
    fn search_only_names_and_bind_the_exact_release() {
        let input = fixture();
        let (bytes, count) = policy("w", &input, false).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wire["replay"], false);
        let digest = Sha256::digest(serde_json::to_vec(&input.package).unwrap());
        assert_eq!(wire["approved"]["first"], format!("{digest:x}"));
        assert_eq!(count, 2);
        let selection = &wire["text_search"][0];
        assert_eq!(selection["release"], "first");
        assert_eq!(selection["build"], input.publication.target.fingerprint);
        assert_eq!(selection["spans"], serde_json::json!([
            {"kind":"symbol","entity":262,"object":259,"lo":0,"hi":7},
            {"kind":"symbol","entity":263,"object":259,"lo":8,"hi":14}
        ]));
        #[cfg(windows)]
        {
            assert_eq!(selection.get("vector_manifest").and_then(|p|p.as_str()),option_env!("TRIAI_INSTALLED_MODEL_SHA256"));
            assert!(bytes.model.is_none());
        }
    }

    #[test]
    fn reject_swapped_scope_or_evidence() {
        assert_eq!(policy("other", &fixture(), false), Err(INVALID));
        let mut denied = fixture();
        denied.files.clear();
        assert_eq!(policy("w", &denied, false), Err(INVALID));
        let mut missing = fixture();
        missing.package.sources.pop();
        assert_eq!(policy("w", &missing, false), Err(INVALID));
        let mut wrong = fixture();
        wrong.package.sources[1].4 = "other".into();
        assert_eq!(policy("w", &wrong, false), Err(INVALID));
        let mut changed = fixture();
        changed.package.objects[1].1[0] = b'd';
        assert_eq!(policy("w", &changed, false), Err(INVALID));
    }

    #[test]
    fn markdown_inventory_cannot_grant_syntax_spans() {
        let mut input = fixture_named(b"docs/chapter.md");
        // Even perfectly bound occurrence IDs cannot turn prose into syntax.
        assert_eq!(policy("w", &input, false), Err(INVALID));
        input.package.sources.retain(|s| s.0.0 != "rangeAt");
        input.package.rows.retain(|r| r.0 != "rangeAt");
        let (bytes, count) = policy("w", &input, false).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(count, 0);
        assert_eq!(wire["text_search"], serde_json::json!([]));
        assert_eq!(wire["replay"], false);
        let digest = Sha256::digest(serde_json::to_vec(&input.package).unwrap());
        assert_eq!(wire["approved"]["first"], format!("{digest:x}"));
        assert_eq!(policy("w", &input, true), Err(INVALID));
        input.package.objects[1].1[0] ^= 1;
        assert_eq!(policy("w", &input, false), Err(INVALID));
    }

    #[test]
    fn no_names_disables_text_and_never_enables_replay() {
        let mut input = fixture();
        input.package.sources.retain(|s| s.0.0 != "rangeAt");
        input.package.rows.retain(|r| r.0 != "rangeAt");
        let (bytes, count) = policy("w", &input, false).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(count, 0);
        assert_eq!(wire["text_search"], serde_json::json!([]));
        assert_eq!(wire["replay"], false);
        assert!(identifier("_名称2", false));
        assert!(identifier("$resolve", true));
        for text in ["", "9name", "foo()", "a.b", "a b", "/*name*/", "$name"] {
            assert!(!identifier(text, false));
        }
    }
}
