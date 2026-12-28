//! A private candidate built outside the publication lock. The manifest is
//! written last. Its existence never marks a release as published.
use super::{Error, Result, identity::IdentityFrame, schema, sources::Sources};
use crate::archive::{Archive, ObjectRef};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::incremental::{Patch, Projection};
use triai_core::package::{self, EvidenceVerifier, History, ObjectId, Package};

type Ref = (String, u64);
// Versioned, ordered JSON tuple: format, revision, rules, exact package,
// logical patch, identity frame, approval records and object references.
type Manifest = (
    String,
    String,
    String,
    Ref,
    Ref,
    Ref,
    Ref,
    Vec<(ObjectId, Ref)>,
);

fn wire(object: &ObjectRef) -> Ref {
    (object.key.as_str().into(), object.size)
}

fn reference((key, size): Ref) -> Result<ObjectRef> {
    Ok(ObjectRef {
        key: key.parse()?,
        size,
    })
}

#[derive(Debug)]
pub struct Staged {
    pub(super) dependencies: Vec<ObjectRef>,
    pub(super) rules: String,
    pub(super) package: Package,
    pub(super) identity: IdentityFrame,
    pub(super) sources: Sources,
    pub(super) objects: BTreeMap<ObjectId, ObjectRef>,
    pub(super) manifest: ObjectRef,
}

impl Staged {
    pub fn references(&self) -> impl Iterator<Item = &ObjectRef> {
        std::iter::once(&self.manifest)
            .chain(&self.dependencies)
            .chain(self.objects.values())
    }
    pub fn manifest(&self) -> &ObjectRef {
        &self.manifest
    }
    pub fn package(&self) -> &Package {
        &self.package
    }
}

/// Borrow an immutable prefix. Validation cannot assign identities or
/// publish a release, even if a later sync fails.
pub struct Base<'a> {
    pub history: &'a History,
    pub parent: Option<&'a Package>,
    pub rules: &'a str,
    pub verifier: &'a dyn EvidenceVerifier,
}

struct Checked {
    package: Package,
    identity: IdentityFrame,
    sources: Sources,
    patch: Vec<u8>,
    approvals: Vec<u8>,
}

fn json_error(e: serde_json::Error) -> Error {
    Error::Storage(Box::new(e))
}

impl Base<'_> {
    fn check(&mut self, input: &[u8]) -> Result<Checked> {
        if self.rules.is_empty() {
            return Err(Error::RulesChanged);
        }
        if self.parent.map(|p| p.release.as_str()) != self.history.head() {
            return Err(package::Error::StaleParent.into());
        }
        // Validate the unmodified input before calculating any set difference.
        let package = self.history.preview(input, Some(self.verifier))?;
        let identity = IdentityFrame::candidate(&package, self.history)?;
        let sources = Sources::checked(&package.rows, &package.sources)?;
        for row in &package.rows {
            schema::encode(row)?;
        }
        let old: BTreeSet<_> = self.parent.into_iter().flat_map(|p| &p.rows).collect();
        let new: BTreeSet<_> = sources.facts().collect();
        let deleted: Vec<_> = old.difference(&new).copied().collect();
        let inserted: Vec<_> = new.difference(&old).copied().collect();
        let patch = serde_json::to_vec(&(&package.ids, deleted, inserted)).map_err(json_error)?;
        let approvals = serde_json::to_vec(&package.approvals).map_err(json_error)?;
        Ok(Checked {
            package,
            identity,
            sources,
            patch,
            approvals,
        })
    }

    fn finish(
        self,
        data: Checked,
        objects: BTreeMap<ObjectId, ObjectRef>,
        manifest: ObjectRef,
        dependencies: Vec<ObjectRef>,
    ) -> Staged {
        Staged {
            dependencies,
            rules: self.rules.into(),
            package: data.package,
            identity: data.identity,
            sources: data.sources,
            objects,
            manifest,
        }
    }
}

pub async fn stage(archive: &Archive, base: Base<'_>, input: &[u8]) -> Result<Staged> {
    stage_with_patch(archive, base, input, None).await
}

pub(super) async fn stage_with_patch(
    archive: &Archive,
    mut base: Base<'_>,
    input: &[u8],
    submitted: Option<Patch>,
) -> Result<Staged> {
    // Check the full package and provenance before interpreting the submitted
    // patch. Persist only the canonical delta derived from the source sets.
    let checked = base.check(input)?;
    if let Some(patch) = submitted {
        let parent = base.parent.ok_or(package::Error::StaleParent)?;
        let previous = Projection::new(parent.ids.clone(), parent.rows.clone())?;
        let (applied, _) = previous.apply(patch)?;
        if applied.ids() != checked.package.ids || applied.rows() != checked.package.rows {
            return Err(Error::ReplayMismatch);
        }
    }
    let mut objects = BTreeMap::new();
    for (id, original) in &checked.package.objects {
        objects.insert(id.clone(), archive.put(original).await?);
    }
    let raw = archive.put(input).await?;
    let patch = archive.put(&checked.patch).await?;
    let identity = archive.put(checked.identity.encode()?.as_bytes()).await?;
    let approvals = archive.put(&checked.approvals).await?;
    let record: Manifest = (
        "triai/manifest/1".into(),
        checked.package.release.clone(),
        base.rules.into(),
        wire(&raw),
        wire(&patch),
        wire(&identity),
        wire(&approvals),
        objects
            .iter()
            .map(|(key, value)| (key.clone(), wire(value)))
            .collect(),
    );
    let bytes = serde_json::to_vec(&record).map_err(json_error)?;
    let manifest = archive.put(&bytes).await?;
    Ok(base.finish(
        checked,
        objects,
        manifest,
        vec![raw, patch, identity, approvals],
    ))
}

/// Reopen with a trusted manifest reference, rederive all supplemental records,
/// and compare originals, including input, response and decision objects.
pub async fn restore(
    archive: &Archive,
    mut base: Base<'_>,
    manifest: &ObjectRef,
) -> Result<Staged> {
    let bytes = archive.read(manifest).await?;
    let (format, release, rules, raw, patch, identity, approvals, refs): Manifest =
        serde_json::from_slice(&bytes).map_err(|_| Error::ReplayMismatch)?;
    if format != "triai/manifest/1" || rules != base.rules {
        return Err(Error::ReplayMismatch);
    }
    let raw = reference(raw)?;
    let patch = reference(patch)?;
    let identity = reference(identity)?;
    let approvals = reference(approvals)?;
    let input = archive.read(&raw).await?;
    let checked = base.check(&input)?;
    if checked.package.release != release || !refs.windows(2).all(|w| w[0].0 < w[1].0) {
        return Err(Error::ReplayMismatch);
    }
    archive.verify(&patch, &checked.patch).await?;
    archive
        .verify(&identity, checked.identity.encode()?.as_bytes())
        .await?;
    archive.verify(&approvals, &checked.approvals).await?;
    let objects = refs
        .into_iter()
        .map(|(id, r)| Ok((id, reference(r)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let originals: BTreeMap<_, _> = checked
        .package
        .objects
        .iter()
        .map(|(id, data)| (id, data))
        .collect();
    if !originals.keys().copied().eq(objects.keys()) {
        return Err(Error::ReplayMismatch);
    }
    for (id, data) in originals {
        archive.verify(&objects[id], data).await?;
    }
    Ok(base.finish(
        checked,
        objects,
        manifest.clone(),
        vec![raw, patch, identity, approvals],
    ))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use triai_core::package::{Approval, Source};

    pub struct TrustedFixture;
    impl EvidenceVerifier for TrustedFixture {
        fn source(&self, _: &Package, s: &Source, excerpt: &[u8]) -> bool {
            s.4 == "compiler/1" && excerpt == b"a"
        }
        fn approval(&self, _: &Package, _: &Approval, i: &[u8], r: &[u8], d: &[u8]) -> bool {
            i == b"a" && r == b"b" && d == b"c"
        }
    }

    pub fn base() -> Base<'static> {
        static EMPTY: std::sync::LazyLock<History> = std::sync::LazyLock::new(History::default);
        Base {
            history: &EMPTY,
            parent: None,
            rules: "rules",
            verifier: &TrustedFixture,
        }
    }

    pub fn fixture() -> Value {
        json!({
            "schema":"triai/1","release":"a","parent":null,"ids":[0,1,2,3,4,256,257],
            "dictionary":[[256,"symbol","[\"a\"]"],[257,"symbol","[\"b\"]"]],
            "rows":[["typeDecl",[256]]],
            "objects":[["original","YQ=="],["response","Yg=="],["decision","Yw=="]],
            "sources":[[["typeDecl",[256]],"original",0,1,"compiler/1"]],
            "approvals":[[256,"original","response","decision"]]
        })
    }

    #[tokio::test]
    async fn interrupted_barriers_never_return_a_partial_candidate() {
        use crate::archive::SyncFault;
        let witness = tempfile::tempdir().unwrap();
        let input = serde_json::to_vec(&fixture()).unwrap();
        let good = stage(&Archive::open(witness.path()).unwrap(), base(), &input).await.unwrap();
        // Original, response, decision, raw package, patch, identities,
        // approval ledger and final manifest.
        assert_eq!(good.references().count(), 8);
        for object in good.references() {
            for fault in [SyncFault::File, SyncFault::Directory] {
                let dir = tempfile::tempdir().unwrap();
                let mut archive = Archive::open(dir.path()).unwrap();
                archive.inject_failure(&object.key, fault);
                let err = stage(&archive, base(), &input).await.unwrap_err();
                assert!(matches!(err, Error::Storage(_)), "{object:?} {fault:?}");
                assert!(base().history.head().is_none());
                assert_eq!(dir.path().join(object.key.as_str()).exists(), matches!(fault, SyncFault::Directory));
                let expected_manifest = matches!(fault, SyncFault::Directory) && object == good.manifest();
                assert_eq!(dir.path().join(good.manifest().key.as_str()).exists(), expected_manifest);
                drop(archive);
                let reopened = Archive::open(dir.path()).unwrap();
                let retry = stage(&reopened, base(), &input).await.unwrap();
                assert_eq!(retry.manifest(), good.manifest());
                let verified = restore(&reopened, base(), retry.manifest()).await.unwrap();
                assert_eq!(verified.package(), good.package());
            }
        }
    }

    #[tokio::test]
    async fn reopen_manifest_and_reject_missing_decision() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let input = serde_json::to_vec_pretty(&fixture()).unwrap();
        let candidate = stage(&archive, base(), &input).await.unwrap();
        let key = candidate.manifest().clone();
        drop(candidate);
        let reopened = Archive::open(dir.path()).unwrap();
        let checked = restore(&reopened, base(), &key).await.unwrap();
        assert_eq!(checked.package(), &Package::parse(&input).unwrap());
        let decision = &checked.objects[&ObjectId::Name("decision".into())];
        std::fs::remove_file(dir.path().join(decision.key.as_str())).unwrap();
        assert!(restore(&reopened, base(), &key).await.is_err());
    }

    #[tokio::test]
    async fn validation_precedes_writes_and_preserves_contradictions() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let mut p = fixture();
        p["rows"] = json!([["finished", [256, 257]], ["pending", [256, 257]]]);
        p["sources"] = json!([
            [["finished", [256, 257]], "original", 0, 1, "compiler/1"],
            [["pending", [256, 257]], "original", 0, 1, "compiler/1"]
        ]);
        for (code, flag) in [
            ("INVALID_BASE", 0),
            ("BAD_SOURCE", 1),
            ("BAD_SOURCE", 2),
            ("BAD_PACKAGE", 3),
        ] {
            match flag {
                1 => p["approvals"][0][3] = json!("absent"),
                2 => p["objects"] = json!([]),
                3 => p["ids"] = json!([0, 1]),
                _ => {}
            }
            let err = stage(&archive, base(), &serde_json::to_vec(&p).unwrap())
                .await
                .unwrap_err();
            assert_eq!(err.code(), code);
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
