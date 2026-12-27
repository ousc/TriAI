//! Import an external declaration for one document revision. The workspace
//! supplies releaseNo/asOf and the evidence owner supplies envelope. Keep
//! those joins in R55/R63 so an absent version never becomes a negative fact.
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    document: Nat,
    ranges: Vec<(Nat, Nat)>,
    /// (evidence, older document) for each explicit replacement.
    replaces: Vec<(Nat, Nat)>,
}

/// Input objects are already archived by the host. The certificate verifier
/// must authenticate issuer, scope, revision and the exact declaration bytes.
/// A missing certificate yields no completeRanges fact.
pub trait CoverageVerifier {
    fn covers(
        &self,
        base: &Package,
        document: &Nat,
        producer: &str,
        declaration: &[u8],
        certificate: &[u8],
    ) -> bool;
}

fn archived<'a>(base: &'a Package, id: &ObjectId) -> Result<&'a [u8], Error> {
    base.objects
        .iter()
        .find(|(key, _)| key == id)
        .map(|(_, bytes)| bytes.as_slice())
        .filter(|bytes| !bytes.is_empty())
        .ok_or(Error::BadSource)
}

/// Return a source for each fact. Call once per revision on the staged
/// package after allocating identities, before finalizing the active domain.
/// Reject an existing range group so a stale certificate can never survive
/// an addition or deletion. The caller replaces the group as a unit.
pub fn import(
    base: &Package,
    document: &Nat,
    producer: &str,
    object: &ObjectId,
    coverage: Option<(&ObjectId, &dyn CoverageVerifier)>,
) -> Result<Vec<Source>, Error> {
    let bytes = archived(base, object)?;
    let declaration: Declaration = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
    let is_document = |id: &Nat| {
        base.dictionary
            .iter()
            .any(|(key, kind, _)| key == id && kind == "document")
    };
    if producer.trim().is_empty() || declaration.document != *document || !is_document(document) {
        return Err(Error::BadSource);
    }
    if base.rows.iter().any(|(name, args)| match name.as_str() {
        "docRange" | "completeRanges" => args.first() == Some(document),
        "replacement" => args.get(1) == Some(document),
        _ => false,
    }) {
        return Err(Error::BadPackage);
    }
    let mut sources = BTreeSet::new();
    let mut emit = |table: &str, args: Vec<Nat>, id: &ObjectId, len: usize| {
        sources.insert((
            (table.to_owned(), args),
            id.clone(),
            0.into(),
            Nat::from(len as u64),
            producer.to_owned(),
        ));
    };
    for (lo, hi) in declaration.ranges {
        if lo > hi {
            return Err(Error::BadPackage);
        }
        emit(
            "docRange",
            vec![document.clone(), lo, hi],
            object,
            bytes.len(),
        );
    }
    for (ev, older) in declaration.replaces {
        if !is_document(&older)
            || !base.sources.iter().any(|(row, _, _, _, _)| {
                row.0 == "envelope"
                    && row.1.first() == Some(&ev)
                    && row.1.len() == 5
                    && base.rows.binary_search(row).is_ok()
            })
        {
            return Err(Error::BadSource);
        }
        if older != *document {
            emit(
                "replacement",
                vec![ev, document.clone(), older],
                object,
                bytes.len(),
            );
        }
    }
    if let Some((id, verifier)) = coverage {
        let certificate = archived(base, id)?;
        if id == object || !verifier.covers(base, document, producer, bytes, certificate) {
            return Err(Error::BadSource);
        }
        emit(
            "completeRanges",
            vec![document.clone()],
            id,
            certificate.len(),
        );
    }
    Ok(sources.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{interpreter::Evaluator, plan::Plan};

    const DECLARATION: &[u8] = br#"{"document":2,"ranges":[[1,2]],"replaces":[[1,3],[1,2]]}"#;

    struct Issuer;
    impl CoverageVerifier for Issuer {
        fn covers(
            &self,
            base: &Package,
            doc: &Nat,
            producer: &str,
            bytes: &[u8],
            cert: &[u8],
        ) -> bool {
            base.release == "r"
                && doc == &Nat::from(2)
                && producer == "policy/1"
                && bytes == DECLARATION
                && cert == b"complete for r"
        }
    }

    fn key(name: &str) -> ObjectId {
        ObjectId::Name(name.into())
    }

    fn nums(args: &[u64]) -> Vec<Nat> {
        args.iter().copied().map(Nat::from).collect()
    }

    // Compact ids/rows projection to exercise the real predicates without
    // a production workspace, signing infrastructure or a database.
    fn base(valid: u64, known: u64, version: Option<u64>) -> Package {
        let mut rows = vec![
            ("asOf".to_string(), nums(&[0, valid, known])),
            ("envelope".to_string(), nums(&[1, 1, 3, 1, 2])),
        ];
        if let Some(v) = version {
            rows.push(("releaseNo".to_string(), nums(&[0, v])));
        }
        Package {
            schema: "triai/1".into(),
            release: "r".into(),
            parent: None,
            ids: nums(&[0, 1, 2, 3, 4]),
            dictionary: vec![
                (2.into(), "document".into(), r#"["new"]"#.into()),
                (3.into(), "document".into(), r#"["old"]"#.into()),
            ],
            objects: vec![
                (key("policy"), DECLARATION.to_vec()),
                (key("proof"), b"complete for r".to_vec()),
                (key("context"), b"time".to_vec()),
            ],
            sources: rows
                .iter()
                .map(|row| {
                    (
                        row.clone(),
                        key("context"),
                        0.into(),
                        4.into(),
                        "host/1".into(),
                    )
                })
                .collect(),
            approvals: vec![],
            rows,
        }
    }

    fn answers(mut p: Package, complete: bool) -> ([bool; 3], bool) {
        let cert = key("proof");
        let issuer: &dyn CoverageVerifier = &Issuer;
        let sources = import(
            &p,
            &2.into(),
            "policy/1",
            &key("policy"),
            complete.then_some((&cert, issuer)),
        )
        .unwrap();
        for (row, id, ..) in sources {
            assert_eq!(
                id,
                key(if row.0 == "completeRanges" {
                    "proof"
                } else {
                    "policy"
                })
            );
            p.rows.push(row);
        }
        p.rows.sort();
        let plan = Plan::embedded().unwrap();
        let ev = Evaluator::new(&plan, &p.ids, &p.rows, 2_000_000).unwrap();
        assert!(!ev.member("R63", &nums(&[0, 2, 2])).unwrap());
        let states = [0, 1, 2].map(|state| ev.member("R55", &nums(&[2, 0, state])).unwrap());
        (states, ev.member("R63", &nums(&[0, 2, 3])).unwrap())
    }

    #[test]
    fn boundaries_require_coverage_and_a_known_release() {
        assert_eq!(
            answers(base(1, 1, Some(1)), false),
            ([false, true, false], true)
        );
        assert_eq!(
            answers(base(1, 1, Some(2)), false),
            ([false, false, true], false)
        );
        assert_eq!(
            answers(base(1, 1, Some(2)), true),
            ([true, false, false], false)
        );
        assert_eq!(
            answers(base(1, 1, None), true),
            ([false, false, true], false)
        );
    }

    #[test]
    fn replacement_requires_explicit_visible_evidence_in_both_windows() {
        for (valid, known) in [(0, 1), (3, 1), (1, 0), (1, 2)] {
            assert_eq!(
                answers(base(valid, known, Some(1)), false),
                ([false, true, false], false)
            );
        }
        let mut p = base(2, 1, Some(1));
        p.objects[0].1 = br#"{"document":2,"ranges":[[1,2]],"replaces":[]}"#.to_vec();
        assert_eq!(answers(p, false), ([false, true, false], false));
    }

    #[test]
    fn stale_scope_missing_source_and_untrusted_coverage_fail_closed() {
        let mut p = base(1, 1, Some(1));
        let cert = key("proof");
        let read = |p: &Package| {
            import(
                p,
                &2.into(),
                "policy/1",
                &key("policy"),
                Some((&cert, &Issuer)),
            )
        };
        p.objects[1].1 = b"forged".to_vec();
        assert_eq!(read(&p), Err(Error::BadSource));
        p.objects[1].1 = b"complete for r".to_vec();
        p.objects[0].1 = br#"{"document":2,"ranges":[],"replaces":[]}"#.to_vec();
        assert_eq!(read(&p), Err(Error::BadSource));
        p.objects[0].1 = DECLARATION.to_vec();
        p.sources.clear();
        assert_eq!(read(&p), Err(Error::BadSource));
        p.rows.push(("completeRanges".into(), nums(&[2])));
        assert_eq!(read(&p), Err(Error::BadPackage));
    }
}
