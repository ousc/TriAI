//! Isolated, read-only replay. The trusted plan and the patch stream must
//! come from independent inputs. No publication or producer callbacks here.
use super::chain::Plan;
use triai_core::{
    incremental::{Patch, Projection},
    package::{Allocation, History, Package},
};

/// A frozen candidate includes its provenance and recorded allocation frame.
/// Patch membership is replayed from the preceding result, never from the
/// candidate's claimed rows.
pub struct Step {
    pub patch: Patch,
    pub frozen: Package,
    pub allocation: Allocation,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// Zero-based within the submitted replay plan. For a `prefix.*`
    /// field this is instead the index in the retained committed chain.
    pub position: usize,
    pub field: &'static str,
}

impl Mismatch {
    pub fn code(&self) -> &'static str {
        "REPLAY_MISMATCH"
    }
}

impl Plan {
    /// Supply the same trusted prefix used in Plan::build. The first patch
    /// starts from an empty projection for genesis or from the prefix package.
    pub fn replay(
        &self,
        mut prefix: History,
        parent: Option<&Package>,
        steps: impl IntoIterator<Item = Step>,
    ) -> Result<Vec<Allocation>, Mismatch> {
        if prefix.head() != parent.map(|p| p.release.as_str()) {
            return Err(Mismatch {
                position: 0,
                field: "prefix",
            });
        }
        let mut db = match parent {
            Some(p) => Projection::new(p.ids.clone(), p.rows.clone()),
            None => Projection::new(vec![0.into(), 1.into()], vec![]),
        }
        .map_err(|_| Mismatch {
            position: 0,
            field: "prefix",
        })?;
        let mut records = Vec::new();
        let mut steps = steps.into_iter();
        for (position, entry) in self.entries().iter().enumerate() {
            let fail = |field| Mismatch { position, field };
            let step = steps.next().ok_or_else(|| fail("missing"))?;
            let expected = &entry.package;
            let actual = &step.frozen;
            macro_rules! check {
                ($($key:ident),+) => {$(
                    if expected.$key!=actual.$key {return Err(fail(stringify!($key)));}
                )+};
            }
            check!(
                schema, release, parent, ids, rows, sources, dictionary, objects, approvals
            );
            db = db.apply(step.patch).map_err(|_| fail("patch"))?.0;
            if db.ids() != expected.ids {
                return Err(fail("patch.ids"));
            }
            if db.rows() != expected.rows {
                return Err(fail("patch.rows"));
            }
            let imported = prefix.accept(&entry.raw).map_err(|_| fail("history"))?;
            if &imported != expected {
                return Err(fail("package"));
            }
            if prefix.allocations().last() != Some(&step.allocation) {
                return Err(fail("allocation"));
            }
            records.push(step.allocation);
        }
        if steps.next().is_some() {
            return Err(Mismatch {
                position: records.len(),
                field: "extra",
            });
        }
        Ok(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{archive::Archive, restore::chain::Commit};
    use triai_core::package::ObjectId;

    #[tokio::test]
    async fn first_middle_mismatch_survives_identical_final_state() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path()).unwrap();
        let obj = archive.put(b"x").await.unwrap();
        let mut log = Vec::new();
        for (id, parent) in [("a", None), ("b", Some("a")), ("c", Some("b"))] {
            let mut data = serde_json::json!({"schema":"triai/1","release":id,"parent":parent,
                "ids":[0,1,2,3,4,256],"dictionary":[[256,"decl","[\"d\"]"]],
                "rows":[],"sources":[],"objects":[["x","eA=="]],"approvals":[]});
            if id == "b" {
                data["rows"] = serde_json::json!([["typeDecl", [256]]]);
                data["sources"] = serde_json::json!([[["typeDecl", [256]], "x", 0, 1, "fixture"]]);
            }
            log.push(Commit {
                release: id.into(),
                rules: "v".into(),
                package: archive
                    .put(&serde_json::to_vec(&data).unwrap())
                    .await
                    .unwrap(),
                objects: [(ObjectId::Name("x".into()), obj.clone())].into(),
            });
        }
        let plan = Plan::build(&archive, History::default(), &log[0], &log[1..], "v", "c")
            .await
            .unwrap();
        let steps = || {
            let mut history = History::default();
            let mut prior = Vec::new();
            plan.entries()
                .iter()
                .map(|e| {
                    let frozen = history.accept(&e.raw).unwrap();
                    let patch = Patch {
                        ids: frozen.ids.clone(),
                        remove: std::mem::take(&mut prior),
                        insert: frozen.rows.clone(),
                    };
                    prior = frozen.rows.clone();
                    Step {
                        patch,
                        frozen,
                        allocation: history.allocations().last().unwrap().clone(),
                    }
                })
                .collect::<Vec<_>>()
        };
        for field in [
            "patch.rows",
            "objects",
            "dictionary",
            "sources",
            "allocation",
            "ids",
            "approvals",
            "rows",
        ] {
            let mut input = steps();
            let b = &mut input[1];
            match field {
                "patch.rows" => b.patch.insert.clear(),
                "objects" => b.frozen.objects.clear(),
                "dictionary" => b.frozen.dictionary.clear(),
                "sources" => b.frozen.sources.clear(),
                "allocation" => b.allocation.release.clear(),
                "ids" => b.frozen.ids.clear(),
                "approvals" => {
                    let x = ObjectId::Name("x".into());
                    b.frozen
                        .approvals
                        .push((256.into(), x.clone(), x.clone(), x));
                }
                _ => b.frozen.rows.clear(),
            }
            let err = plan.replay(History::default(), None, input).unwrap_err();
            assert_eq!(err, Mismatch { position: 1, field });
            assert_eq!(err.code(), "REPLAY_MISMATCH");
        }
        let checked = plan.replay(History::default(), None, steps()).unwrap();
        assert_eq!(checked.len(), 3);
        assert_eq!(checked[2].release, "c");
    }
}
