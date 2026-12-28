//! Prepare a detached triai/1 package. This pass cannot advance History.
//! Local identity roles are explicit so a large scalar offset is never
//! accidentally translated as a dictionary reference.
use crate::contract::{Checked, Owner, owner};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use triai_core::package::{Error, History, Nat, ObjectId, Package, identity_key};

pub type Key = (String, String);
#[derive(Clone)]
pub enum Value {
    Id(Key),
    Scalar(Nat),
}
#[derive(Clone)]
pub struct Fact {
    pub name: String,
    pub values: Vec<Value>,
    pub span: Range<usize>,
}
pub struct Capture {
    pub object: Key,
    pub bytes: Vec<u8>,
    pub producer: String,
    pub version: String,
    pub facts: Vec<Fact>,
}

// Restricted to the three producer families accepted below. An identity
// column must never resolve via a numeric coincidence with another object.
fn scalar(table: &str, index: usize) -> bool {
    match table {
        "asOf" | "weights" => index > 0,
        "rangeAt" => index >= 2,
        "declKind" | "lexical" | "typeParameter" => index == 2,
        "childAt" | "expects" | "feature" | "formalAt" | "instanceArg" | "operand"
        | "parameterType" | "parentAt" | "scopeLink" | "syntaxChild" | "tokenRole" | "byteSize"
        | "callArity" | "formalArity" | "releaseNo" => index == 1,
        "fallsThrough" | "pureRole" => true,
        _ => false,
    }
}

impl Capture {
    /// Resolve source-local identities before joining other producers. Bind
    /// source and scope to the same analysis run as the checked spans.
    pub fn language(
        checked: &Checked,
        workspace: &str,
        target: &str,
        bytes: Vec<u8>,
        dictionary: &BTreeMap<Nat, Key>,
    ) -> Result<Self, Error> {
        let origin = checked.origin();
        if origin.workspace_fingerprint != workspace
            || origin.target != target
            || origin.digest != <[u8; 32]>::from(Sha256::digest(&bytes))
        {
            return Err(Error::BadSource);
        }
        let mut facts = Vec::new();
        for ((name, args), span) in &checked.report().facts {
            let mut values = Vec::new();
            for (i, n) in args.iter().enumerate() {
                values.push(if scalar(name, i) {
                    Value::Scalar(n.clone())
                } else {
                    Value::Id(dictionary.get(n).ok_or(Error::BadPackage)?.clone())
                });
            }
            facts.push(Fact {
                name: name.clone(),
                values,
                span: span.clone(),
            });
        }
        Ok(Self {
            object: (
                "blob".into(),
                identity_key(&[format!("{:x}", Sha256::digest(&bytes))]),
            ),
            bytes,
            producer: origin.producer.clone(),
            version: origin.version.clone(),
            facts,
        })
    }
}
/// The release coordinator supplies the approved producer list, not the adapter.
pub struct Policy {
    pub versions: BTreeMap<String, (String, Owner)>,
}

/// Runtime authority is restricted to reprojecting the independent host
/// manifest. Raw captures still cannot request Runtime through prepare().
pub fn prepare_with_runtime(
    history: &History,
    release: &str,
    policy: &Policy,
    captures: &[Capture],
    batch: &crate::runtime::release::Batch,
) -> Result<Package, Error> {
    let base = prepare(history, release, policy, captures)?;
    batch.attach(history, policy, &base)
}

/// Reopen a detached publication without collector or Git access. Only
/// advance the real history after the static package and the complete
/// runtime projection have been independently verified.
pub fn accept_with_runtime(
    history: &mut History,
    bytes: &[u8],
    policy: &Policy,
    grant: &crate::runtime::release::Grant,
    static_verifier: &dyn triai_core::package::EvidenceVerifier,
) -> Result<Package, Error> {
    let package = history.preview(bytes, None)?;
    let verified = crate::runtime::release::replay(history, policy, grant, &package, static_verifier)?;
    history.accept_verified(bytes, &verified)
}

/// A summary may constrain an ordinary release only after both the original
/// evidence and the proposed mapping replay. A rejected mapping leaves Head
/// untouched. The frozen package contains no executable behavior equations.
pub fn accept_with_summary(
    history: &mut History,
    bytes: &[u8],
    policy: &Policy,
    pins: &crate::composition::binding::Pins<'_>,
    mapping: &crate::composition::binding::Mapping<'_>,
    authority: &dyn crate::composition::binding::Authority,
    static_verifier: &dyn triai_core::package::EvidenceVerifier,
) -> Result<Package, Error> {
    let package = history.preview(bytes, None)?;
    let verified = crate::runtime::release::replay_with(
        history, policy, pins.runtime, &package, |base, runs| {
            if runs != mapping.certificate.program().publication().runs {
                return Err(Error::BadSource);
            }
            base.verify_evidence(static_verifier)
        },
    )?;
    mapping.validate(pins, policy, &package, authority)?;
    history.accept_verified(bytes, &verified)
}

pub fn prepare(
    history: &History,
    release: &str,
    policy: &Policy,
    captures: &[Capture],
) -> Result<Package, Error> {
    prepare_joint(history, release, policy, captures, BTreeSet::new())
}

/// Reserve every participating producer's identities in the same sorted
/// allocation. No rows or source certificates are granted by reservation.
pub(crate) fn prepare_joint(
    history: &History,
    release: &str,
    policy: &Policy,
    captures: &[Capture],
    mut keys: BTreeSet<Key>,
) -> Result<Package, Error> {
    if captures.is_empty() || release.trim().is_empty() {
        return Err(Error::BadPackage);
    }
    for c in captures {
        let Some((version, authority)) = policy.versions.get(&c.producer) else {
            return Err(Error::BadSource);
        };
        if c.version.trim().is_empty()
            || c.producer.trim().is_empty()
            || version != &c.version
            || !matches!(
                authority,
                Owner::Language | Owner::Build | Owner::Certificate
            )
        {
            return Err(Error::BadSource);
        }
        keys.insert(c.object.clone());
        for f in &c.facts {
            if owner(&f.name) != Some(*authority) || c.bytes.get(f.span.clone()).is_none() {
                return Err(Error::BadSource);
            }
            for (i, value) in f.values.iter().enumerate() {
                if matches!(value, Value::Scalar(_)) != scalar(&f.name, i) {
                    return Err(Error::BadPackage);
                }
                if let Value::Id(key) = value {
                    keys.insert(key.clone());
                }
            }
        }
    }
    let dictionary = history.allocate(keys)?;
    let ids: BTreeMap<_, _> = dictionary
        .iter()
        .map(|(v, k, s)| ((k.clone(), s.clone()), v.clone()))
        .collect();
    let mut objects = BTreeMap::new();
    let mut sources = BTreeSet::new();
    let mut domain: BTreeSet<_> = (0..=4)
        .map(Nat::from)
        .chain(ids.values().cloned())
        .collect();
    for c in captures {
        let object = ObjectId::Number(ids[&c.object].clone());
        if objects
            .insert(object.clone(), c.bytes.clone())
            .is_some_and(|b| b != c.bytes)
        {
            return Err(Error::BadSource);
        }
        for f in &c.facts {
            let values: Vec<_> = f
                .values
                .iter()
                .map(|v| match v {
                    Value::Id(key) => ids[key].clone(),
                    Value::Scalar(n) => n.clone(),
                })
                .collect();
            domain.extend(values.iter().cloned());
            sources.insert((
                (f.name.clone(), values),
                object.clone(),
                Nat::from(f.span.start as u64),
                Nat::from(f.span.end as u64),
                identity_key(&[&c.producer, &c.version]),
            ));
        }
    }
    let p = Package {
        schema: "triai/1".into(),
        release: release.into(),
        parent: history.head().map(str::to_owned),
        ids: domain.into_iter().collect(),
        rows: sources
            .iter()
            .map(|s| s.0.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        dictionary,
        objects: objects.into_iter().collect(),
        sources: sources.into_iter().collect(),
        approvals: vec![],
    };
    history.preview(
        &serde_json::to_vec(&p).map_err(|_| Error::BadPackage)?,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_ids_and_large_scalar_offsets_remain_distinct() {
        use crate::contract::{Analyzer, Input, Language, Report};
        use triai_core::workspace::{Inputs, Mount, Revision, Selection};
        struct Span;
        impl Analyzer for Span {
            fn analyze(&self, _: &Input<'_>) -> Report {
                Report {
                    facts: vec![(
                        (
                            "rangeAt".into(),
                            vec![1.into(), 2.into(), 256.into(), 257.into()],
                        ),
                        256..257,
                    )],
                    ..Report::default()
                }
            }
        }
        let w = Inputs {
            workspace: "test".into(),
            root: Mount {
                repository: "app".into(),
                selection: Selection::Branch("main".into()),
            },
            dependencies: BTreeMap::new(),
            configuration: b"debug".to_vec(),
            coverage: b"src".to_vec(),
            producer: "test".into(),
        }
        .resolve(|_| {
            Some(Revision {
                commit: "a".repeat(40),
                tree: "b".repeat(40),
                changes: BTreeMap::new(),
                parents: vec![],
            })
        })
        .unwrap();
        let map = BTreeMap::from([(1.into(), key("op")), (2.into(), key("file"))]);
        let bytes = vec![b'x'; 257];
        let policy = Policy {
            versions: [("syntax".into(), ("1".into(), Owner::Language))].into(),
        };
        for language in [Language::ArkTs, Language::Cangjie] {
            let checked = Input {
                workspace: &w,
                slot: None,
                target: "a",
                language,
                path: b"main",
                bytes: &bytes,
                producer: "syntax",
                version: "1",
            }
            .run(&Span)
            .unwrap();
            let capture = |raw| Capture::language(&checked, &w.fingerprint(), "a", raw, &map);
            assert!(capture(vec![b'y'; 257]).is_err());
            let p = prepare(
                &History::default(),
                "r",
                &policy,
                &[capture(bytes.clone()).unwrap()],
            )
            .unwrap();
            assert_eq!(p.rows[0].1[2..], [Nat::from(256), Nat::from(257)]);
            assert_ne!(p.rows[0].1[0], Nat::from(1));
            assert_eq!(p.objects[0].1, bytes);
        }
    }
    fn key(s: &str) -> Key {
        ("object".into(), identity_key(&[s]))
    }
    fn sample(s: &str) -> Capture {
        Capture {
            object: key(s),
            producer: "syntax".into(),
            version: "1".into(),
            bytes: b"func".to_vec(),
            facts: vec![Fact {
                name: "tokenRole".into(),
                values: vec![Value::Id(key("op")), Value::Scalar(3.into())],
                span: 0..4,
            }],
        }
    }
    #[test]
    fn merged_rows_survive_replay_and_preserve_all_origins() {
        let policy = Policy {
            versions: [
                ("syntax".into(), ("1".into(), Owner::Language)),
                ("build".into(), ("2".into(), Owner::Build)),
            ]
            .into(),
        };
        let mut history = History::default();
        let build = Capture {
            object: key("manifest"),
            producer: "build".into(),
            version: "2".into(),
            bytes: b"config".to_vec(),
            facts: vec![Fact {
                name: "byteSize".into(),
                values: vec![Value::Id(key("source")), Value::Scalar(4.into())],
                span: 0..6,
            }],
        };
        assert_eq!(
            prepare(&history, "first", &policy, std::slice::from_ref(&build)),
            Err(Error::BadSource)
        );
        let bytes = {
            let p = prepare(
                &history,
                "first",
                &policy,
                &[sample("source"), sample("report"), build],
            )
            .unwrap();
            assert!(history.head().is_none());
            serde_json::to_vec(&p).unwrap()
        };
        let p = history.accept(&bytes).unwrap();
        assert_eq!((p.rows.len(), p.sources.len(), p.objects.len()), (2, 3, 3));
        assert_eq!(p.sources.iter().filter(|s| s.0.0 == "tokenRole").count(), 2);
        let mut invalid = sample("source");
        invalid.version = "0".into();
        assert_eq!(
            prepare(&history, "next", &policy, std::slice::from_ref(&invalid)),
            Err(Error::BadSource)
        );
        invalid.version = "1".into();
        invalid.facts[0].span = 0..5;
        assert_eq!(
            prepare(&history, "next", &policy, std::slice::from_ref(&invalid)),
            Err(Error::BadSource)
        );
        invalid.facts[0].span = 0..4;
        invalid.facts[0].values.clear();
        assert!(prepare(&history, "next", &policy, &[invalid]).is_err());
        assert_eq!(history.head(), Some("first"));
    }
}
