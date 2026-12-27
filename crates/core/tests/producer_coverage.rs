//! Independent scan receipts, supplied to EvidenceVerifier outside the package.
//! No candidate, declaration, hit or event is needed for a complete empty scan.
use serde::Deserialize;
use triai_core::package::{
    Approval, Error, EvidenceVerifier, History, Nat, ObjectId, Package, Row, Source, identity_key,
};

fn row(table: &str, values: &[u64]) -> Row {
    (
        table.into(),
        values.iter().copied().map(Nat::from).collect(),
    )
}

// Issuance ledger for the two input manifests. Target order is significant.
const ISSUED: [(&str, &[u64]); 8] = [
    ("completeScope", &[256, 257]),
    ("completeDomain", &[258, 259]),
    ("closedGroup", &[260, 261]),
    ("fullCapture", &[259, 262, 263, 264]),
    ("completeRanges", &[265]),
    ("completeDocRefs", &[259, 266]),
    ("completeOccurrenceMap", &[267]),
    ("completeCandidates", &[259, 266, 268]),
];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    manifest: String,
    input: String,
    table: String,
    target: Vec<u64>,
    inspected: u64,
    hits: u64,
}
struct Ledger;

impl EvidenceVerifier for Ledger {
    fn source(&self, p: &Package, src: &Source, bytes: &[u8]) -> bool {
        let Ok(report) = serde_json::from_slice::<Receipt>(bytes) else {
            return false;
        };
        let expected = match p.release.as_str() {
            "before" => "source-v1",
            "after" => "source-v2",
            _ => return false,
        };
        src.4 == "trusted-scan/1"
            && report.manifest == p.release
            && report.input == expected
            && report.inspected == 12
            && report.hits == 0
            && ISSUED.contains(&(report.table.as_str(), report.target.as_slice()))
            && src.0 == row(&report.table, &report.target)
    }
    fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
        false
    }
}

fn package(release: &str, input: &str) -> Package {
    // Frozen export, independent of the ledger above.
    let mut rows = vec![
        row("closedGroup", &[260, 261]),
        row("completeCandidates", &[259, 266, 268]),
        row("completeDocRefs", &[259, 266]),
        row("completeDomain", &[258, 259]),
        row("completeOccurrenceMap", &[267]),
        row("completeRanges", &[265]),
        row("completeScope", &[256, 257]),
        row("fullCapture", &[259, 262, 263, 264]),
    ];
    rows.sort();
    let mut objects = vec![];
    let mut sources = vec![];
    for fact in &rows {
        let id = ObjectId::Name(format!("{release}/{}", fact.0));
        let bytes = serde_json::to_vec(&serde_json::json!({
            "manifest":release,"input":input,"table":fact.0,"target":fact.1,
            "inspected":12,"hits":0
        }))
        .unwrap();
        sources.push((
            fact.clone(),
            id.clone(),
            0.into(),
            Nat::from(bytes.len() as u64),
            "trusted-scan/1".into(),
        ));
        objects.push((id, bytes));
    }
    Package {
        schema: "triai/1".into(),
        release: release.into(),
        parent: (release == "after").then(|| "before".into()),
        ids: (0..=4).chain(256..=268).map(Nat::from).collect(),
        dictionary: (256..=268)
            .map(|i| {
                (
                    Nat::from(i),
                    "scope-key".into(),
                    identity_key(&["scope-key", &i.to_string()]),
                )
            })
            .collect(),
        rows,
        sources,
        objects,
        approvals: vec![],
    }
}

#[test]
fn independent_reports_cover_all_eight_empty_scans_and_require_reissuance() {
    let mut history = History::default();
    let before = package("before", "source-v1");
    let original = history
        .accept_verified(&serde_json::to_vec(&before).unwrap(), &Ledger)
        .unwrap();
    assert_eq!(original.rows.len(), 8);
    let stale = package("after", "source-v1");
    assert_eq!(
        history.accept_verified(&serde_json::to_vec(&stale).unwrap(), &Ledger),
        Err(Error::BadSource)
    );
    assert_eq!(history.head(), Some("before"));
    let new = package("after", "source-v2");
    history
        .accept_verified(&serde_json::to_vec(&new).unwrap(), &Ledger)
        .unwrap();
    original.verify_evidence(&Ledger).unwrap();
}

#[test]
fn partial_scan_unsigned_empty_set_and_wrong_subject_each_fail_for_every_kind() {
    for i in 0..8 {
        for (field, bad) in [
            ("inspected", serde_json::json!(11)),
            ("manifest", serde_json::json!("other")),
            ("target", serde_json::json!([256])),
            ("input", serde_json::json!("source-v2")),
        ] {
            let mut p = package("before", "source-v1");
            let mut receipt: serde_json::Value = serde_json::from_slice(&p.objects[i].1).unwrap();
            receipt[field] = bad;
            let bytes = serde_json::to_vec(&receipt).unwrap();
            p.sources[i].3 = Nat::from(bytes.len() as u64);
            p.objects[i].1 = bytes;
            assert_eq!(
                p.verify_evidence(&Ledger),
                Err(Error::BadSource),
                "{} {field}",
                p.rows[i].0
            );
        }
        let mut unsigned = package("before", "source-v1");
        unsigned.sources[i].4 = "candidate-generator/1".into();
        assert_eq!(unsigned.verify_evidence(&Ledger), Err(Error::BadSource));
        let mut absent = package("before", "source-v1");
        absent.sources.remove(i);
        assert_eq!(absent.verify_evidence(&Ledger), Err(Error::BadSource));
    }
}
