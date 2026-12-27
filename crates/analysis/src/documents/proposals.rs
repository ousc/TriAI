//! Freeze a proposal batch. Host-owned allocation and review remain separate:
//! no response can emit published, rejected, normative or a coverage certificate.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use triai_core::package::{Error, Nat, ObjectId, Source, identity_key};

#[derive(Serialize)]
pub struct Request {
    pub fragment: Nat,
    pub fragment_bytes: Vec<u8>,
    pub model_version: String,
    pub prompt: Vec<u8>,
    pub tools: Vec<u8>,
    /// Frozen category IDs and their definitions in strictly increasing ID order.
    pub categories: Vec<(Nat, String)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    claim: Nat,
    label: Nat,
}

#[derive(Clone, Copy)]
pub enum State {
    Pending,
    Finished,
    Failed,
}

impl State {
    fn table(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Finished => "finished",
            Self::Failed => "failedTask",
        }
    }
}

pub struct Attempt {
    /// Immutable host-assigned attempt key. Two attempts may return identical bytes.
    pub key: String,
    pub response: Vec<u8>,
}

pub struct Frozen {
    pub task: Nat,
    pub input: ObjectId,
    pub responses: Vec<(String, ObjectId, Vec<Nat>)>,
    pub objects: Vec<(ObjectId, Vec<u8>)>,
    pub sources: Vec<Source>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Request {
    fn encoded(&self) -> Result<Vec<u8>, Error> {
        if self.fragment_bytes.is_empty()
            || self.model_version.trim().is_empty()
            || self.prompt.is_empty()
            || self.categories.windows(2).any(|p| p[0].0 >= p[1].0)
            || self
                .categories
                .iter()
                .any(|(_, name)| name.trim().is_empty())
        {
            return Err(Error::BadSource);
        }
        serde_json::to_vec(self).map_err(|_| Error::BadSource)
    }

    pub fn task_key(&self) -> Result<String, Error> {
        Ok(identity_key(&["proposal/1", &digest(&self.encoded()?)]))
    }

    /// Identity preflight for History::allocate. The host can union this set
    /// with the other producers before assigning IDs in canonical order.
    pub fn keys(&self, attempts: &[Attempt]) -> Result<BTreeSet<(String, String)>, Error> {
        let mut keys = BTreeSet::new();
        let mut next = 255u64;
        self.freeze(&0.into(), State::Pending, attempts, |kind, key| {
            keys.insert((kind.to_owned(), key.to_owned()));
            next = next.checked_add(1)?;
            Some(next.into())
        })?;
        Ok(keys)
    }

    /// Resolve only against the host's staged dictionary. An unknown key aborts
    /// the batch; this function never allocates IDs or advances the release.
    pub fn freeze(
        &self,
        snapshot: &Nat,
        state: State,
        attempts: &[Attempt],
        mut resolve: impl FnMut(&str, &str) -> Option<Nat>,
    ) -> Result<Frozen, Error> {
        let bytes = self.encoded()?;
        let task_key = self.task_key()?;
        let task = resolve("task", &task_key).ok_or(Error::BadPackage)?;
        let input = ObjectId::Name(digest(&bytes));
        let mut sources = BTreeSet::new();
        let mut emit = |table: &str, args: Vec<Nat>, object: &ObjectId, length: usize| {
            sources.insert((
                (table.to_owned(), args),
                object.clone(),
                0.into(),
                Nat::from(length as u64),
                "proposal/1".to_owned(),
            ));
        };
        emit(
            "taskInput",
            vec![task.clone(), self.fragment.clone()],
            &input,
            bytes.len(),
        );
        for (label, _) in &self.categories {
            emit(
                "category",
                vec![snapshot.clone(), label.clone()],
                &input,
                bytes.len(),
            );
        }
        let mut objects = vec![(input.clone(), bytes)];
        let mut responses = Vec::new();
        let mut keys = BTreeSet::new();
        let mut items = BTreeSet::new();
        for attempt in attempts {
            if attempt.key.trim().is_empty() || !keys.insert(&attempt.key) {
                return Err(Error::BadPackage);
            }
            let hash = digest(&attempt.response);
            let object = ObjectId::Name(hash.clone());
            let candidates: Vec<Proposal> =
                serde_json::from_slice(&attempt.response).map_err(|_| Error::BadSource)?;
            let mut ids = Vec::new();
            for (index, candidate) in candidates.into_iter().enumerate() {
                if self
                    .categories
                    .binary_search_by(|(id, _)| id.cmp(&candidate.label))
                    .is_err()
                {
                    return Err(Error::BadSource);
                }
                let key =
                    identity_key(&[task_key.as_str(), &attempt.key, &hash, &index.to_string()]);
                let item = resolve("item", &key).ok_or(Error::BadPackage)?;
                if !items.insert(item.clone()) || item == task {
                    return Err(Error::BadPackage);
                }
                emit(
                    "candidateItem",
                    vec![task.clone(), item.clone(), candidate.claim],
                    &object,
                    attempt.response.len(),
                );
                emit(
                    "tagAt",
                    vec![item.clone(), candidate.label],
                    &object,
                    attempt.response.len(),
                );
                ids.push(item);
            }
            objects.push((object.clone(), attempt.response.clone()));
            responses.push((attempt.key.clone(), object, ids));
        }
        // The host status and the attempt manifest are not assertions by the model.
        let manifest = serde_json::to_vec(&(snapshot, &task, &input, state.table(), &responses))
            .map_err(|_| Error::BadSource)?;
        let status = ObjectId::Name(digest(&manifest));
        emit(
            state.table(),
            vec![snapshot.clone(), task.clone()],
            &status,
            manifest.len(),
        );
        objects.push((status, manifest));
        objects.sort();
        objects.dedup();
        Ok(Frozen {
            task,
            input,
            responses,
            objects,
            sources: sources.into_iter().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{
        interpreter::Evaluator,
        package::{Row, validate_base},
        plan::Plan,
    };

    fn request() -> Request {
        Request {
            fragment: 1.into(),
            fragment_bytes: b"open".to_vec(),
            model_version: "model/2".into(),
            prompt: b"label".to_vec(),
            tools: b"[]".to_vec(),
            categories: vec![(2.into(), "API".into())],
        }
    }

    fn freeze(state: State) -> Frozen {
        let attempts = [
            Attempt {
                key: "a".into(),
                response: br#"[{"claim":1,"label":2}]"#.to_vec(),
            },
            Attempt {
                key: "b".into(),
                response: br#"[{"claim":2,"label":2}]"#.to_vec(),
            },
        ];
        let keys = request().keys(&attempts).unwrap();
        assert_eq!(keys.len(), 3);
        let mut next = 2u64;
        request()
            .freeze(&0.into(), state, &attempts, |kind, key| {
                assert!(keys.contains(&(kind.to_owned(), key.to_owned())));
                if kind == "task" {
                    Some(1.into())
                } else {
                    next += 1;
                    Some(next.into())
                }
            })
            .unwrap()
    }

    #[test]
    fn distinct_attempts_and_frozen_context() {
        let batch = freeze(State::Finished);
        assert_eq!(batch.responses.len(), 2);
        assert_ne!(batch.responses[0].1, batch.responses[1].1);
        assert_ne!(batch.responses[0].2, batch.responses[1].2);
        assert_eq!(batch.sources.iter().filter(|s| s.0.0 == "tagAt").count(), 2);
        assert!(!batch.sources.iter().any(|s| s.0.0 == "published"));
        let mut other = request();
        other.prompt.push(b'?');
        assert_ne!(request().task_key().unwrap(), other.task_key().unwrap());
        let bad = Attempt {
            key: "m".into(),
            response: br#"[{"claim":1,"label":2,"published":true}]"#.to_vec(),
        };
        assert!(
            request()
                .freeze(&0.into(), State::Finished, &[bad], |_, _| Some(1.into()))
                .is_err()
        );
    }

    #[test]
    fn task_states_and_conflicting_manifest() {
        let ids: Vec<_> = (0..=4).map(Nat::from).collect();
        let plan = Plan::embedded().unwrap();
        for (state, published, want) in [
            (State::Pending, false, 0u64),
            (State::Finished, false, 1),
            (State::Failed, false, 2),
            (State::Finished, true, 3),
        ] {
            let mut rows: Vec<Row> = freeze(state).sources.into_iter().map(|s| s.0).collect();
            if published {
                rows.push(("published".into(), vec![0.into(), 3.into()]));
            }
            let ev = Evaluator::new(&plan, &ids, &rows, 100_000).unwrap();
            for n in 0..=3 {
                assert_eq!(
                    ev.member("R76", &[0.into(), 1.into(), n.into()]),
                    Ok(n == want)
                );
            }
            assert_eq!(ev.member("R77", &[0.into(), 1.into()]), Ok(false));
            rows.push((
                (if want == 0 { "finished" } else { "pending" }).into(),
                vec![0.into(), 1.into()],
            ));
            assert_eq!(validate_base(&ids, &rows), Err(Error::InvalidBase));
        }
    }
}
