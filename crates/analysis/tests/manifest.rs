use std::collections::{BTreeMap, BTreeSet};
use triai_analysis::workspace::manifest::{Manifest, Prepared};
use triai_core::workspace::{Error, Mount, Revision, Selection};

fn sample() -> Manifest {
    Manifest {
        toolchain: "compiler@1".into(),
        options: [
            ("target".into(), "host".into()),
            ("debug".into(), "1".into()),
        ]
        .into(),
        arguments: vec!["-Ione".into(), "-Itwo".into(), "-Ione".into()],
        external: [("sdk".into(), "sdk-digest".into())].into(),
        producer: "parser@1".into(),
        requested: ["src".into(), "sdk".into()].into(),
        covered: ["src".into(), "sdk".into()].into(),
    }
}

fn prepare(m: &Manifest) -> Result<Prepared, Error> {
    m.prepare(
        "workspace".into(),
        Mount {
            repository: "repo".into(),
            selection: Selection::Branch("main".into()),
        },
        BTreeMap::new(),
    )
}

fn fingerprint(p: Prepared) -> String {
    p.inputs
        .resolve(|_| {
            Some(Revision {
                commit: "a".repeat(40),
                tree: "b".repeat(40),
                parents: vec![],
                changes: BTreeMap::new(),
            })
        })
        .unwrap()
        .fingerprint()
}

#[test]
fn unordered_options_have_one_encoding_but_argument_order_matters() {
    let expected = prepare(&sample()).unwrap();
    let mut reordered = sample();
    reordered.options = reordered.options.into_iter().rev().collect();
    let same = prepare(&reordered).unwrap();
    assert_eq!(expected, same);
    assert_eq!(
        std::str::from_utf8(&expected.inputs.configuration).unwrap(),
        r#"["triai-build/1","compiler@1",{"debug":"1","target":"host"},["-Ione","-Itwo","-Ione"],{"sdk":"sdk-digest"}]"#
    );
    let hash = fingerprint(expected);
    assert_eq!(hash, fingerprint(same));
    for change in [
        |m: &mut Manifest| m.arguments.swap(0, 1),
        |m: &mut Manifest| m.arguments.truncate(2),
        |m: &mut Manifest| m.producer.push('2'),
        |m: &mut Manifest| m.toolchain.push('2'),
        |m: &mut Manifest| m.external.get_mut("sdk").unwrap().push('2'),
        |m: &mut Manifest| m.options.get_mut("debug").unwrap().push('0'),
        |m: &mut Manifest| m.covered.clear(),
    ] {
        let mut changed = sample();
        change(&mut changed);
        assert_ne!(hash, fingerprint(prepare(&changed).unwrap()));
    }
}

#[test]
fn missing_and_out_of_scope_coverage_are_explicit() {
    let mut manifest = sample();
    assert!(prepare(&manifest).unwrap().uncovered.is_empty());
    manifest.covered.remove("sdk");
    assert_eq!(
        prepare(&manifest).unwrap().uncovered,
        BTreeSet::from([String::from("sdk")])
    );
    manifest.covered.clear();
    assert_eq!(prepare(&manifest).unwrap().uncovered, manifest.requested);
    manifest.covered.insert("unknown".into());
    assert_eq!(prepare(&manifest), Err(Error::InvalidManifest));
    manifest.covered.clear();
    manifest.requested.remove("sdk");
    assert_eq!(prepare(&manifest), Err(Error::InvalidManifest));
    manifest.requested.clear();
    manifest.external.clear();
    assert_eq!(prepare(&manifest), Err(Error::InvalidManifest));
}
