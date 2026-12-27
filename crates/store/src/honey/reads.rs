//! Export only from the caller's already pinned publication.
use crate::catalog::{self, snapshot::Snapshot};
use triai_core::{
    honey::{self, Honey},
    package::Nat,
    session::Grant,
};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error(transparent)]
    Access(#[from] catalog::Error),
    #[error("honey projection failed: {0:?}")]
    Projection(honey::Error),
}

pub fn export(
    snapshot: &Snapshot,
    grant: &Grant,
    rule: &str,
    args: &[Nat],
    budget: usize,
) -> Result<Honey, ExportError> {
    let package = snapshot.package(grant)?;
    let result = honey::explain(package, rule, args, budget).map_err(ExportError::Projection)?;
    let revision = snapshot.lease().revision(grant)?;
    if revision.rules != result.projection().rules_sha256 {
        return Err(catalog::Error::RulesChanged.into());
    }
    if revision.id != result.projection().release {
        return Err(catalog::Error::ReplayMismatch.into());
    }
    Ok(result)
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::{
        archive::Archive,
        catalog::{Catalog, commit::Native},
    };
    use lbug::{Database, SystemConfig};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        path::Path,
        time::{Duration, Instant},
    };
    use triai_core::{
        honey::Projection,
        package::{Approval, EvidenceVerifier, Package, Source},
        session::Target,
    };

    const BUDGET: usize = 2_000_000;
    struct Capture;
    impl EvidenceVerifier for Capture {
        fn source(&self, _: &Package, s: &Source, bytes: &[u8]) -> bool {
            matches!(
                (s.4.as_str(), bytes),
                ("capture/1", b"\x00\xff") | ("audit/1", b"\xff")
            )
        }

        fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
            false
        }
    }

    fn open(path: &Path) -> Native<Capture> {
        let db = Database::new(
            path.join("capture.lbug"),
            SystemConfig::default()
                .max_num_threads(2)
                .max_db_size(1 << 34)
                .buffer_pool_size(128 << 20)
                .throw_on_wal_replay_failure(true),
        )
        .unwrap();
        Native::open(db, Archive::open(path.join("objects")).unwrap(), Capture).unwrap()
    }

    fn input(complete: bool) -> Vec<u8> {
        let mut rows = vec![json!(["coveredInstance", [258, 259]])];
        if complete {
            rows.push(json!(["fullCapture", [256, 257, 258, 260]]));
        }
        rows.push(json!(["fullCapture", [256, 257, 258, 261]]));
        rows.push(json!(["typeDecl", [264]]));
        let mut sources: Vec<_> = rows
            .iter()
            .map(|row| json!([row, "proof", 0, 2, "capture/1"]))
            .collect();
        sources.push(json!([rows[0], "proof", 1, 2, "audit/1"]));
        let dictionary: Vec<_> = (256..=264)
            .map(|id| json!([id, "capture", format!(r#"["{id}"]"#)]))
            .collect();
        let (release, parent) = if complete {
            ("r1", None)
        } else {
            ("r2", Some("r1"))
        };
        serde_json::to_vec(&json!({
            "schema":"triai/1","release":release,"parent":parent,
            "ids":[0,1,2,3,4,256,257,258,259,260,261,262,263,264],
            "dictionary":dictionary,"rows":rows,"sources":sources,
            "objects":[["proof","AP8="]],"approvals":[]
        }))
        .unwrap()
    }

    fn altered(original: &Honey, change: impl FnOnce(&mut Value)) -> Result<Honey, honey::Error> {
        let mut encoded: Value = serde_json::from_slice(&original.encode()?).unwrap();
        change(&mut encoded["projection"]);
        let projection: Projection =
            serde_json::from_slice(&serde_json::to_vec(&encoded["projection"]).unwrap()).unwrap();
        encoded["sha256"] = json!(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&projection).unwrap())
        ));
        Honey::decode(&serde_json::to_vec(&encoded).unwrap())
    }

    #[test]
    fn r65_pinned_complete_and_missing_capture() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("objects")).unwrap();
        let rules = format!(
            "{:x}",
            Sha256::digest(include_bytes!("../../../../tools/rules/plan.json"))
        );
        let target = |generation: u64| Target {
            generation,
            fingerprint: generation.to_string(),
        };
        let expiry = || Instant::now() + Duration::from_secs(90);
        let q = [256, 257, 258, 260, 0].map(Nat::from);
        let mut store = open(dir.path());
        let grant = store.connect("capture".into()).unwrap();
        store.observe(target(1)).unwrap();
        store.init(&grant, &input(true), target(1), &rules).unwrap();
        let first = store.snapshot(&grant, "r1", &rules, expiry()).unwrap();
        store.observe(target(2)).unwrap();
        let staged = store
            .stage(&grant, &input(false), target(2), &rules)
            .unwrap();
        store.publish(&grant, staged).unwrap();
        let second = store.snapshot(&grant, "r2", &rules, expiry()).unwrap();
        let proof = export(&first, &grant, "R65", &q, BUDGET).unwrap();
        assert_eq!(proof.replay(BUDGET), Ok(true));
        let p = proof.projection();
        assert_eq!(p.release, "r1");
        assert_eq!(
            p.tables,
            [
                "captured",
                "coveredInstance",
                "eventKey",
                "eventRow",
                "fullCapture"
            ]
        );
        assert_eq!(p.rows.len(), 3);
        assert_eq!(p.sources.len(), 4);
        assert_eq!(p.objects.len(), 1);
        assert_eq!(p.ids.last(), Some(&Nat::from(264)));
        assert!(p.dictionary.iter().all(|item| item.0 != Nat::from(264)));
        assert_eq!(
            export(&second, &grant, "R65", &q, BUDGET)
                .unwrap()
                .replay(BUDGET),
            Ok(false)
        );
        let trusted = first.package(&grant).unwrap();
        use crate::honey::verify::{verify, Error as VerifyError, Mismatch};
        let wire = proof.encode().unwrap();
        assert!(verify(&first, &grant, "R65", &q, &wire, BUDGET).unwrap());
        assert!(matches!(verify(&second, &grant, "R65", &q, &wire, BUDGET), Err(VerifyError::Mismatch(Mismatch::Release))));
        assert!(matches!(verify(&first, &grant, "R66", &q, &wire, BUDGET), Err(VerifyError::Mismatch(Mismatch::Rule))));
        assert!(matches!(verify(&first, &grant, "R65", &q[..4], &wire, BUDGET), Err(VerifyError::Mismatch(Mismatch::Arguments))));
        assert!(matches!(verify(&first, &grant, "R65", &q, &wire, 0), Err(VerifyError::Evaluation(_))));
        assert_eq!(proof.verify_against(trusted, "R65", &q, BUDGET), Ok(true));
        assert!(
            altered(&proof, |p| {
                p["tables"].as_array_mut().unwrap().remove(0);
            })
            .is_err()
        );
        let less = altered(&proof, |p| {
            let omitted = p["rows"].as_array_mut().unwrap().remove(2);
            p["sources"]
                .as_array_mut()
                .unwrap()
                .retain(|s| s[0] != omitted);
        })
        .unwrap();
        let one_source = altered(&proof, |p| {
            p["sources"]
                .as_array_mut()
                .unwrap()
                .retain(|s| s[4] != "audit/1");
        })
        .unwrap();
        let forged = altered(&proof, |p| p["sources"][0][4] = json!("another/2")).unwrap();
        for (changed, discrepancy) in [(less, Mismatch::Rows), (one_source, Mismatch::Sources), (forged, Mismatch::Sources)] {
            assert!(matches!(verify(&first, &grant, "R65", &q, &changed.encode().unwrap(), BUDGET),
                Err(VerifyError::Mismatch(reason)) if reason == discrepancy));
            assert_eq!(
                changed.verify_against(trusted, "R65", &q, BUDGET),
                Err(honey::Error::ReplayMismatch)
            );
        }
        store.revoke(&grant).unwrap();
        assert!(matches!(verify(&first, &grant, "R65", &q, &wire, BUDGET), Err(VerifyError::Access(catalog::Error::Denied))));
        assert!(matches!(
            export(&first, &grant, "R65", &q, BUDGET),
            Err(ExportError::Access(catalog::Error::Denied))
        ));
        drop(store);
        let store = open(dir.path());
        let grant = store.connect("capture".into()).unwrap();
        for (release, member) in [("r1", true), ("r2", false)] {
            let snap = store.snapshot(&grant, release, &rules, expiry()).unwrap();
            assert_eq!(
                export(&snap, &grant, "R65", &q, BUDGET)
                    .unwrap()
                    .replay(BUDGET),
                Ok(member)
            );
        }
    }
}
