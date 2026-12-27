//! Atomic membership queries over one committed, checked physical partition.
//! A stale or interrupted physical read is an error even if the corresponding
//! table happens to be empty in the replayed package.
use super::Native;
use crate::catalog::{Error as StoreError, schema, snapshot::Snapshot};
use lbug::{Connection, Value};
use std::time::Instant;
use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{EvidenceVerifier, Nat, Row},
    plan::Plan,
    session::Grant,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Catalog(#[from] StoreError),
    #[error("invalid embedded plan: {0}")]
    Plan(String),
    #[error("query evaluation failed: {0:?}")]
    Evaluation(EvalError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    ExactTuple(&'static str),
    Interpreter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub release: String,
    pub atom: Row,
    pub route: Route,
    pub member: bool,
}

pub struct Reader<'a> {
    connection: Connection<'a>,
    snapshot: Snapshot,
    grant: &'a Grant,
    plan: Plan,
}

impl<V: EvidenceVerifier + Send + Sync> Native<V> {
    /// Snapshot restores the pinned release, reads Fact and Keyed in bulk,
    /// and verifies the exact ordered rows, domain and source bindings.
    pub fn reader<'a>(
        &'a self,
        grant: &'a Grant,
        id: &str,
        rules: &str,
        expires: Instant,
    ) -> Result<Reader<'a>, Error> {
        let snapshot = self.snapshot(grant, id, rules, expires)?;
        let connection = Connection::new(&self.db).map_err(StoreError::from)?;
        Ok(Reader {
            connection,
            snapshot,
            grant,
            plan: Plan::embedded().map_err(Error::Plan)?,
        })
    }
}

// Only these disjoint alternatives are provably a single full tuple lookup.
// Every other branch (including R03's parent and content projections) needs
// the original relation semantics.
fn exact(name: &str, args: &[Nat]) -> Option<(&'static str, Vec<Nat>)> {
    let [x, y, z] = args else { return None };
    match name {
        "R03" if *y == Nat::from(1) => Some(("treeOf", vec![x.clone(), z.clone()])),
        "R76" if *z == Nat::from(0) => Some(("pending", vec![x.clone(), y.clone()])),
        "R76" if *z == Nat::from(2) => Some(("failedTask", vec![x.clone(), y.clone()])),
        _ => None,
    }
}

fn lookup(c: &Connection<'_>, release: &str, row: &Row) -> Result<bool, StoreError> {
    let sql = if schema::signature(&row.0)?.first_unique {
        "MATCH (f:Keyed) WHERE f.rev=$rev AND f.pred=$pred AND f.args=$args RETURN f.args"
    } else {
        "MATCH (f:Fact) WHERE f.rev=$rev AND f.pred=$pred AND f.args=$args RETURN f.args"
    };
    let mut stmt = c.prepare(sql)?;
    let encoded = schema::encode(row)?;
    let result = c.execute(
        &mut stmt,
        vec![
            ("rev", Value::String(release.into())),
            ("pred", Value::String(row.0.clone())),
            ("args", Value::String(encoded.clone())),
        ],
    )?;
    let mut hit = false;
    for item in result {
        let fields = item.map_err(lbug::Error::from)?;
        if hit || !matches!(fields.as_slice(),[Value::String(value)] if *value==encoded) {
            return Err(StoreError::ReplayMismatch);
        }
        hit = true;
    }
    Ok(hit)
}

impl Reader<'_> {
    /// Each entry records its actual execution route. Never return a prefix
    /// after a failed lookup, exhausted budget or revoked lease.
    pub fn batch(&self, atoms: &[Row], budget: usize) -> Result<Vec<Answer>, Error> {
        let p = self.snapshot.package(self.grant)?;
        let direct = atoms
            .iter()
            .filter(|(name, args)| exact(name, args).is_some())
            .count();
        let remaining = budget
            .checked_sub(direct)
            .ok_or(Error::Evaluation(EvalError::Budget))?;
        let eval =
            Evaluator::new(&self.plan, &p.ids, &p.rows, remaining).map_err(Error::Evaluation)?;
        let mut answers = Vec::with_capacity(atoms.len());
        for atom @ (name, args) in atoms {
            self.snapshot.lease().revision(self.grant)?;
            if self.plan.arity(name) != Some(args.len()) {
                return Err(Error::Evaluation(EvalError::InvalidRule));
            }
            let (route, member) = if let Some((table, values)) = exact(name, args) {
                let row = (table.to_owned(), values);
                let hit = lookup(&self.connection, &p.release, &row)?;
                if hit != p.rows.binary_search(&row).is_ok() {
                    return Err(StoreError::ReplayMismatch.into());
                }
                (Route::ExactTuple(table), hit)
            } else {
                (
                    Route::Interpreter,
                    eval.member(name, args).map_err(Error::Evaluation)?,
                )
            };
            answers.push(Answer {
                release: p.release.clone(),
                atom: atom.clone(),
                route,
                member,
            });
        }
        self.snapshot.lease().revision(self.grant)?;
        Ok(answers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{archive::Archive, catalog::Catalog};
    use lbug::{Database, SystemConfig};
    use std::{collections::BTreeSet, path::Path, time::Duration};
    use triai_core::{
        package::{Approval, ObjectId, Package, Source, identity_key},
        session::Target,
    };

    const BUDGET: usize = 100_000_000;

    struct Fixture;
    impl EvidenceVerifier for Fixture {
        fn source(&self, _: &Package, s: &Source, bytes: &[u8]) -> bool {
            s.4 == "fixture" && bytes == b"x"
        }
        fn approval(&self, _: &Package, _: &Approval, _: &[u8], _: &[u8], _: &[u8]) -> bool {
            false
        }
    }

    fn open(dir: &Path) -> Native<Fixture> {
        let db = Database::new(
            dir.join("query.lbug"),
            SystemConfig::default()
                .buffer_pool_size(128 << 20)
                .max_db_size(1 << 34)
                .max_num_threads(2)
                .throw_on_wal_replay_failure(true),
        )
        .unwrap();
        Native::open(db, Archive::open(dir.join("bytes")).unwrap(), Fixture).unwrap()
    }
    fn expires() -> Instant {
        Instant::now() + Duration::from_secs(300)
    }

    // One immutable fixture with three dictionary IDs and scalar codes 0..4.
    // Numeric IDs intentionally coincide in different argument roles.
    fn facts() -> Vec<Row> {
        serde_json::from_str(r#"[
        ["refAt",[256,256,256,256]],["treeOf",[256,256]],["requires",[256,256,256]],
        ["packageRepo",[256,256]],["picked",[256,256,256]],["fileIn",[256,256,256,256]],
        ["byteSize",[256,1]],["rangeAt",[256,256,0,1]],["targetUnit",[256,256]],
        ["memberOf",[256,256]],["buildPath",[256,256,256]],["validTarget",[256]],
        ["lexical",[256,256,0]],["scopeFile",[256,256]],["scopeLink",[256,0,257]],
        ["bodyScope",[256,256]],["syntaxChild",[256,2,257]],["syntaxChild",[256,4,258]],
        ["enclosing",[256,257]],["tokenRole",[256,3]],["childAt",[256,0,258]],["branchArm",[256,257]],
        ["annotation",[256,256]],["annotation",[257,257]],["protocolTag",[256,256,0]],
        ["protocolTag",[257,256,1]],["descriptor",[256,256,256,256,256]],
        ["endpointSpec",[256,256,256,256,256]],["endpointSpec",[257,256,256,256,256]],
        ["inDeployment",[256,256]],["route",[256,256,256,257,256]],["gateValue",[256,256,1]],
        ["emits",[256,256]],["accepts",[257,256]],["recordBody",[256,256]],["fieldSlot",[256,1,256]],
        ["sendsField",[256,256,256]],["fieldMapping",[256,257,256,257]],["readsField",[257,257]],
        ["foreignSig",[256,256,256,256,256]],["loaded",[256,256,256]],
        ["exportSig",[256,256,256,256,256]],["debugOrigin",[256,256,257]],
        ["eventRow",[256,256,0,256,0]],["eventRow",[256,257,0,256,2]],
        ["parentInput",[257,256,0,256]],["closedGroup",[257,256]],["observation",[257,256,256,1,1]],
        ["coveredInstance",[256,256]],["captured",[257,257]],["eventKey",[257,256]],
        ["snapshotBuild",[257,256]],["instanceBuild",[256,256]],["expectsEffect",[256,256,1]],
        ["rangeAtDoc",[256,256]],["annotates",[256,257,0]],["contractRow",[256,256,0,256]],
        ["subjectOf",[256,256]],["verification",[256,256,256,256,256,1]],
        ["preCase",[256,256]],["preCase",[257,257]],["completeDomain",[256,256]],
        ["asOf",[256,0,0]],["asOf",[257,1,1]],["envelope",[256,1,2,1,2]],
        ["envelope",[257,1,2,1,2]],["scopeOf",[256,256]],["scopeOf",[257,256]],
        ["enabledIn",[257,256]],["statement",[256,256,1]],["statement",[257,257,0]],
        ["decisionObject",[256,256]],["adopted",[256,256]],["reasonStatement",[256,256,256,256,1]],
        ["directQuote",[256,256]],["quotedAt",[256,256]],["dependsOn",[256,257]],
        ["considered",[256,257]],["arguesAgainst",[256,256,256,257]],
        ["baseline",[256,256]],["proposed",[256,257]],["manifestAt",[256,256]],["manifestAt",[257,257]],
        ["weights",[256,1,1,1,2]],["judgement",[256,256,256,257,257,1]],
        ["declKind",[256,256,1]],["declKind",[257,257,1]],["feature",[256,0,256]],
        ["feature",[256,1,257]],["feature",[257,0,256]],["feature",[257,1,257]],
        ["queryStep",[256,256]],["probe",[256,0,256]],["tracks",[256,256]],
        ["releaseNo",[257,1]],["docRange",[256,0,2]],["replacement",[256,256,257]],
        ["mappingRecord",[256,256,256,1]],["mappingRecord",[256,256,257,1]],
        ["mappingRecord",[257,256,257,0]],["clauseSpan",[256,256]],["normative",[256]],
        ["category",[257,256]],["taskInput",[256,256]],["candidateItem",[256,256,256]],
        ["candidateAt",[257,256,256,256]],["published",[257,256]],["tagAt",[256,256]],
        ["candidateItem",[256,257,257]],["candidateAt",[257,256,257,257]],
        ["rejected",[257,257]],["completeCandidates",[257,256,257]],["pending",[257,258]]
        ]"#).unwrap()
    }
    fn probes() -> Vec<Row> {
        serde_json::from_str(
            r#"[
        ["R01",[256,256,256]],["R02",[256,256,256,256]],["R03",[256,1,256]],
        ["R04",[256,256]],["R05",[256,256]],["R07",[256,256,256]],["R08",[256,256,257]],
        ["R12",[256,256,256]],["R13",[256,256,257]],["R14",[256,257,256]],
        ["R20",[256,256,3]],["R21",[256,256,0,258]],["R22",[256,256,257]],
        ["R29",[256,256,0]],["R30",[256,256,1]],["R31",[256,256,257]],
        ["R32",[257,256,1]],["R33",[256,257,256]],["R34",[257,1,256]],["R35",[256,257]],
        ["R36",[256,257]],["R37",[256,256,0]],["R38",[256,257,256]],["R39",[256,256,1]],
        ["R40",[257,256,1]],["R41",[256,256]],["R42",[257,256,256,1]],["R43",[257,256]],
        ["R44",[256,256]],["R46",[257,256,1]],["R48",[256,256,257]],["R49",[256,256,257,1]],
        ["R50",[256,256,257]],["R51",[256,256,1]],["R52",[256,256]],["R54",[256,256,256]],
        ["R55",[256,257,1]],["R58",[257,256,256]],["R59",[257,256,257]],["R60",[257,256,256,256]],
        ["R61",[257,256,256,256]],["R62",[257,256,256,256,256,256]],["R63",[257,256,257]],
        ["R64",[256,256,256]],["R65",[257,256,256,256,1]],["R66",[257,256]],
        ["R67",[257,256,257,256]],["R68",[257,257,257]],["R69",[257,256,257]],
        ["R72",[257,256,257]],["R73",[257,256,257]],["R74",[257,256,256,256]],
        ["R76",[257,258,0]],["R77",[257,258]],["R79",[257,256,256,256,1]],
        ["R80",[257,256,256,256,256,256,256]]
        ]"#,
        )
        .unwrap()
    }

    fn package(id: &str, parent: Option<&str>, mut rows: Vec<Row>) -> Package {
        rows.sort();
        let object = ObjectId::Number(256.into());
        let sources = rows
            .iter()
            .map(|row| {
                (
                    row.clone(),
                    object.clone(),
                    0.into(),
                    1.into(),
                    "fixture".into(),
                )
            })
            .collect();
        Package {
            schema: "triai/1".into(),
            release: id.into(),
            parent: parent.map(str::to_owned),
            ids: (0..=4).chain(256..=258).map(Nat::from).collect(),
            dictionary: (256..=258)
                .map(|x| {
                    (
                        Nat::from(x),
                        "fixture".into(),
                        identity_key(&[x.to_string()]),
                    )
                })
                .collect(),
            rows,
            sources,
            objects: vec![(object, b"x".to_vec())],
            approvals: vec![],
        }
    }

    fn publish(db: &Native<Fixture>, grant: &Grant, p: &Package, generation: u64) {
        let target = Target {
            generation,
            fingerprint: p.release.clone(),
        };
        db.observe(target.clone()).unwrap();
        let input = serde_json::to_vec(p).unwrap();
        let candidate = db.stage(grant, &input, target, "rules").unwrap();
        db.publish(grant, candidate).unwrap();
    }

    // R77 is checked before publication. Project one task-state predicate at
    // a time so every reference evaluator still has a valid base. Each R76
    // branch depends on exactly one such predicate plus the unchanged item
    // and publication tables. The union therefore gives all R76 witnesses.
    fn staged_r77(db: &Native<Fixture>, p: &Package) -> BTreeSet<Row> {
        let states = ["pending", "finished", "failedTask"];
        let plan = Plan::embedded().unwrap();
        let mut witnesses = std::collections::BTreeMap::<Vec<Nat>, BTreeSet<Nat>>::new();
        for state in states {
            let rows: Vec<_> = p.rows.iter()
                .filter(|(name, _)| !states.contains(&name.as_str()) || name == state)
                .cloned().collect();
            let evaluator = Evaluator::new(&plan, &p.ids, &rows, BUDGET).unwrap();
            for (_, key) in rows.iter().filter(|(name, _)| name == state) {
                for code in &p.ids {
                    let mut args = key.clone();
                    args.push(code.clone());
                    if evaluator.member("R76", &args).unwrap() {
                        witnesses.entry(key.clone()).or_default().insert(code.clone());
                    }
                }
            }
        }
        let expected: BTreeSet<Row> = witnesses.iter()
            .filter(|(_, codes)| codes.len() > 1)
            .map(|(key, _)| ("R77".to_owned(), key.clone())).collect();

        // Production packages include states 0..3. On this domain, two
        // different task predicates imply two distinct states: finished
        // contributes exactly one of 1 and 3. Never commit the candidate.
        assert!((0..=3).all(|code| p.ids.contains(&Nat::from(code))));
        let c = Connection::new(&db.db).unwrap();
        c.query("BEGIN TRANSACTION").unwrap();
        schema::native::append(&c, &p.release, &p.rows).unwrap();
        let mut statement = c.prepare(
            "MATCH (x:Fact), (y:Fact) WHERE x.rev=$rev AND y.rev=x.rev AND x.args=y.args \
             AND x.pred IN ['pending','finished','failedTask'] \
             AND y.pred IN ['pending','finished','failedTask'] AND x.pred <> y.pred \
             RETURN DISTINCT x.args",
        ).unwrap();
        let mut actual = BTreeSet::new();
        for row in c.execute(&mut statement, vec![("rev", Value::String(p.release.clone()))]).unwrap() {
            let fields = row.unwrap();
            let [Value::String(key)] = fields.as_slice() else { panic!("bad R77 key") };
            // Fact.args uses the canonical two-column task key encoding.
            let (_, pair) = schema::decode("pending", key).unwrap();
            assert!(actual.insert(("R77".to_owned(), pair)));
        }
        c.query("ROLLBACK").unwrap();
        assert!(schema::native::read(&c, &p.release).unwrap().is_empty());
        assert_eq!(actual, expected);
        eprintln!("R77 staging={} route=Fact-self-join R76={witnesses:?} reference={expected:?} actual={actual:?} rollback=true", p.release);
        actual
    }

    fn compare(reader: &Reader<'_>, reference: &Package) -> BTreeSet<Row> {
        let plan = Plan::embedded().unwrap();
        let expected = Evaluator::new(&plan, &reference.ids, &reference.rows, BUDGET).unwrap();
        let atoms = probes();
        assert_eq!(
            atoms.iter().map(|a| &a.0).collect::<BTreeSet<_>>().len(),
            56
        );
        let results = reader.batch(&atoms, BUDGET).unwrap();
        assert_eq!(results.len(), atoms.len());
        let mut hits = BTreeSet::new();
        for (answer, atom) in results.iter().zip(&atoms) {
            assert_eq!(answer.release, reference.release);
            assert_eq!(&answer.atom, atom);
            let route = match atom.0.as_str() {
                "R03" => Route::ExactTuple("treeOf"),
                "R76" => Route::ExactTuple("pending"),
                _ => Route::Interpreter,
            };
            assert_eq!(answer.route, route);
            let member = expected.member(&atom.0, &atom.1).unwrap();
            assert_eq!(answer.member, member, "{answer:?}");
            // R77's positive case is a publication error, never a readable state.
            assert_eq!(
                member,
                reference.release == "a" && atom.0 != "R77",
                "{answer:?}"
            );
            eprintln!("query comparison {answer:?} expected={member}");
            if answer.member {
                hits.insert(atom.clone());
            }
        }
        hits
    }

    fn compare_partitions(db: &Native<Fixture>, old: &Reader<'_>, new: &Reader<'_>, a: &Package, b: &Package) {
        let mut hits = compare(old, a);
        assert_eq!(hits.len(), 55);
        assert!(compare(new, b).is_empty());
        // Different snapshot or task must not join. The committed 'a'
        // partition also contains pending(257,258) and must remain separate.
        let mut rows: Vec<Row> = serde_json::from_str(
            r#"[["finished",[257,258]],["failedTask",[256,258]],["pending",[257,256]]]"#,
        ).unwrap();
        assert!(staged_r77(db, &package("isolated", Some("b"), rows.clone())).is_empty());
        rows.push(("pending".into(), vec![257.into(), 258.into()]));
        let staged = staged_r77(db, &package("conflict", Some("b"), rows));
        assert_eq!(staged.len(), 1);
        hits.extend(staged);
        assert_eq!(hits, probes().into_iter().collect());
        eprintln!("09.02 published_hits=55 staged_hits=1 published_misses=56");
    }

    #[test]
    fn ordinary_membership_is_pinned_through_publication_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bytes")).unwrap();
        let a = package("a", None, facts());
        let b = package("b", Some("a"), vec![]);
        {
            let db = open(dir.path());
            let grant = db.connect("query".into()).unwrap();
            publish(&db, &grant, &a, 1);
            let old = db.reader(&grant, "a", "rules", expires()).unwrap();
            publish(&db, &grant, &b, 2);
            compare_partitions(&db, &old, &db.reader(&grant, "b", "rules", expires()).unwrap(), &a, &b);
            db.revoke(&grant).unwrap();
            assert!(matches!(
                old.batch(&probes(), BUDGET),
                Err(Error::Catalog(StoreError::Denied))
            ));
        }
        let db = open(dir.path());
        let grant = db.connect("query".into()).unwrap();
        let old = db.reader(&grant, "a", "rules", expires()).unwrap();
        compare_partitions(&db, &old, &db.reader(&grant, "b", "rules", expires()).unwrap(), &a, &b);
        let conn = Connection::new(&db.db).unwrap();
        conn.query("MATCH (f:Fact) WHERE f.pred='pending' DELETE f")
            .unwrap();
        assert!(matches!(
            old.batch(&probes(), BUDGET),
            Err(Error::Catalog(StoreError::ReplayMismatch))
        ));
        assert!(db.reader(&grant, "a", "rules", expires()).is_err());
    }

    #[test]
    fn conflicting_task_pair_is_rejected_before_r77_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bytes")).unwrap();
        let db = open(dir.path());
        let grant = db.connect("query".into()).unwrap();
        let rows = vec![
            ("pending".into(), vec![257.into(), 258.into()]),
            ("finished".into(), vec![257.into(), 258.into()]),
        ];
        let raw = serde_json::to_vec(&package("conflict", None, rows)).unwrap();
        let target = Target {
            generation: 1,
            fingerprint: "conflict".into(),
        };
        db.observe(target.clone()).unwrap();
        let err = db.stage(&grant, &raw, target, "rules").err().unwrap();
        assert_eq!(err.code(), "INVALID_BASE");
        assert_eq!(db.current(&grant).unwrap(), None);
    }

    #[test]
    fn r77_conflict_witnesses_are_rejected_by_both_backends_without_replacing_head() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bytes")).unwrap();
        let db = open(dir.path());
        let grant = db.connect("query".into()).unwrap();
        let plan = Plan::embedded().unwrap();
        let key = vec![257.into(), 258.into()];
        let conflict = ("R77".to_owned(), key.clone());
        let states = [
            ("pending", Route::ExactTuple("pending")),
            ("finished", Route::Interpreter),
            ("failedTask", Route::ExactTuple("failedTask")),
        ];
        let mut parent = None;
        let mut generation = 0;
        for (code, (name, route)) in states.iter().copied().enumerate() {
            // Each side of an R77 witness must itself be a valid R76 hit
            // for this exact snapshot and task, with no published results.
            let single = package(name, parent, vec![(name.to_owned(), key.clone())]);
            generation += 1;
            publish(&db, &grant, &single, generation);
            parent = Some(name);
            let pinned = db.reader(&grant, name, "rules", expires()).unwrap();
            let state = (
                "R76".to_owned(),
                vec![257.into(), 258.into(), (code as u64).into()],
            );
            let atoms = [state, conflict.clone()];
            let reference = Evaluator::new(&plan, &single.ids, &single.rows, BUDGET).unwrap();
            let before = pinned.batch(&atoms, BUDGET).unwrap();
            assert_eq!(before.len(), 2);
            for (i, answer) in before.iter().enumerate() {
                assert_eq!(answer.release, name);
                assert_eq!(answer.atom, atoms[i]);
                assert_eq!(answer.route, if i == 0 { route } else { Route::Interpreter });
                assert_eq!(answer.member, i == 0);
                assert_eq!(reference.member(&atoms[i].0, &atoms[i].1), Ok(answer.member));
            }
            for &(other, _) in &states[..code] {
                let id = format!("{other}-{name}");
                let mut rows = single.rows.clone();
                rows.push((other.to_owned(), key.clone()));
                let invalid = package(&id, parent, rows);
                assert_eq!(staged_r77(&db, &invalid), BTreeSet::from([conflict.clone()]));
                // No evaluator or database reader may be constructed over
                // the conflicting pair. Neither refusal is an empty result.
                assert!(matches!(
                    Evaluator::new(&plan, &invalid.ids, &invalid.rows, BUDGET),
                    Err(EvalError::InvalidBase)
                ));
                generation += 1;
                let target = Target {
                    generation,
                    fingerprint: id.clone(),
                };
                db.observe(target.clone()).unwrap();
                let raw = serde_json::to_vec(&invalid).unwrap();
                let error = db.stage(&grant, &raw, target, "rules").err().unwrap();
                assert_eq!(error.code(), "INVALID_BASE");
                assert_eq!(db.current(&grant).unwrap().as_deref(), parent);
                assert!(matches!(
                    db.reader(&grant, &id, "rules", expires()),
                    Err(Error::Catalog(StoreError::NoRelease))
                ));
                assert_eq!(pinned.batch(&atoms, BUDGET).unwrap(), before);
                eprintln!(
                    "R77 {key:?} candidate={id} reference=INVALID_BASE backend=INVALID_BASE head={name}"
                );
            }
        }
    }
}
