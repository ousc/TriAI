//! Event identities come from the release dictionary. The build manifest owns
//! snapshotBuild and the document adapter owns expectsEffect. Neither can be
//! inferred from an observation.
use super::{Error, EventIndex, EventKey, Kind, Nat, Report, Row};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    object: Nat,
    effect: Nat,
    value: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    stage: Nat,
    key: Nat,
    observations: Vec<Observation>,
}

struct Instance {
    build: Nat,
    deployment: Nat,
    // Run -> event category -> observed event IDs. Keep this independent
    // of the list of captured IDs submitted with a coverage request.
    runs: BTreeMap<Nat, BTreeMap<Nat, BTreeSet<Nat>>>,
}

/// One release's event dictionary. Preserve all contributing reports even
/// when multiple producers forward the same captured bytes.
#[derive(Default)]
pub struct Events {
    index: EventIndex,
    by_id: BTreeMap<Nat, EventKey>,
    ids: BTreeMap<EventKey, Nat>,
    instances: BTreeMap<Nat, Instance>,
}

impl Events {
    pub fn key(&self, id: &Nat) -> Option<&EventKey> {
        self.by_id.get(id)
    }

    pub fn sources(&self, id: &Nat) -> &[Report] {
        self.key(id).map_or(&[], |k| self.index.sources(k))
    }

    /// Check for contradictions, never infer completeness from the event
    /// dictionary. A silent instance still needs the independent attestation.
    pub(super) fn consistent_window(
        &self,
        instance: &Nat,
        run: &Nat,
        category: &Nat,
        source: &Report,
        captured: &BTreeSet<&Nat>,
    ) -> bool {
        let Some(known) = self.instances.get(instance) else { return true };
        known.build == source.header().build
            && known.deployment == source.header().deployment
            && known.runs.get(run).is_some_and(|categories| {
                categories.get(category).is_none_or(|events| {
                    events.iter().all(|id| captured.contains(id))
                })
            })
    }

    /// Return the rows backed by this report for source attribution. The
    /// release builder deduplicates rows after recording each source.
    pub fn insert(&mut self, id: Nat, report: Report) -> Result<Vec<Row>, Error> {
        let Kind::Event(key) = report.header().kind.clone() else {
            return Err(Error::WrongKind);
        };
        let event: Event =
            serde_json::from_slice(report.excerpt()).map_err(|e| Error::Decode(e.to_string()))?;
        let build = report.header().build.clone();
        let deployment = report.header().deployment.clone();
        if self.by_id.get(&id).is_some_and(|old| old != &key)
            || self.ids.get(&key).is_some_and(|old| old != &id)
            || self
                .instances
                .get(&key.instance)
                .is_some_and(|old| old.build != build || old.deployment != deployment)
        {
            return Err(Error::ConflictingEvent(key));
        }
        // Only commit identity associations after all fallible checks.
        self.index.insert(report)?;
        let instance = self.instances.entry(key.instance.clone()).or_insert_with(|| Instance {
            build: build.clone(),
            deployment,
            runs: BTreeMap::new(),
        });
        instance.runs.entry(key.run.clone()).or_default()
            .entry(event.key.clone()).or_default().insert(id.clone());
        self.by_id.insert(id.clone(), key.clone());
        self.ids.insert(key.clone(), id.clone());
        let mut rows = BTreeSet::from([
            (
                "eventRow".into(),
                vec![
                    key.run,
                    id.clone(),
                    key.attempt,
                    key.instance.clone(),
                    event.stage,
                ],
            ),
            ("eventKey".into(), vec![id.clone(), event.key]),
            ("instanceBuild".into(), vec![key.instance.clone(), build]),
        ]);
        for obs in event.observations {
            rows.insert((
                "observation".into(),
                vec![
                    id.clone(),
                    key.instance.clone(),
                    obs.object,
                    obs.effect,
                    obs.value,
                ],
            ));
        }
        Ok(rows.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Owner, owner};
    use crate::runtime::fixture::check;
    use serde_json::json;

    fn capture(attempt: u64, build: u64) -> Report {
        let bytes = json!({"stage":2, "key":1, "observations":[
            {"object":0,"effect":1,"value":2}
        ]})
        .to_string()
        .into_bytes();
        let h = json!({"producer":"capture", "version":"1", "build":build,
            "deployment":1, "lo":0, "hi":bytes.len(),
            "kind":{"event":{"run":1,"instance":2,"attempt":attempt,"sequence":3}}});
        Report::decode(h.to_string().as_bytes(), bytes.into()).unwrap()
    }

    #[test]
    fn retries_keep_identity_and_reused_instances_cannot_change_build() {
        let mut events = Events::default();
        let first = events.insert(0.into(), capture(0, 1)).unwrap();
        assert_eq!(events.insert(0.into(), capture(0, 1)).unwrap(), first);
        assert_eq!(events.sources(&0.into()).len(), 1);
        for (id, attempt, build) in [(0, 1, 1), (1, 0, 1), (1, 1, 2)] {
            assert!(matches!(
                events.insert(Nat::from(id), capture(attempt, build)),
                Err(Error::ConflictingEvent(_))
            ));
        }
        assert!(events.key(&1.into()).is_none());
        events.insert(1.into(), capture(1, 1)).unwrap();
        assert_ne!(events.key(&0.into()), events.key(&1.into()));
        assert_eq!(events.key(&0.into()).unwrap().attempt, Nat::from(0));
        assert_eq!(events.key(&1.into()).unwrap().attempt, Nat::from(1));
    }

    #[test]
    fn observed_effect_requires_an_applicable_claim_and_the_same_build() {
        let base = Events::default().insert(1.into(), capture(0, 1)).unwrap();
        assert!(
            base.iter()
                .all(|(name, _)| owner(name) == Some(Owner::Runtime))
        );
        assert!(base.contains(&(
            "observation".into(),
            vec![1.into(), 2.into(), 0.into(), 1.into(), 2.into()]
        )));
        assert!(base.contains(&("eventKey".into(), vec![1.into(), 1.into()])));
        assert_eq!(owner("snapshotBuild"), Some(Owner::Build));
        assert_eq!(owner("expectsEffect"), Some(Owner::Documents));
        check(&base, "R34", &[1, 0, 2], true);
        check(&base, "R34", &[1, 0, 1], false);
        check(&base, "R40", &[1, 0, 1], true);
        check(&base, "R40", &[1, 1, 1], false);
        for (build, effect, expected) in [(1, 1, true), (2, 1, false), (1, 0, false)] {
            let mut rows = base.clone();
            rows.extend([
                ("snapshotBuild".into(), vec![0.into(), Nat::from(build)]),
                (
                    "expectsEffect".into(),
                    vec![1.into(), 0.into(), Nat::from(effect)],
                ),
                ("asOf".into(), vec![0.into(), 1.into(), 1.into()]),
                (
                    "envelope".into(),
                    vec![2.into(), 0.into(), 2.into(), 0.into(), 2.into()],
                ),
                ("statement".into(), vec![2.into(), 1.into(), 1.into()]),
                ("scopeOf".into(), vec![2.into(), 0.into()]),
                ("enabledIn".into(), vec![0.into(), 0.into()]),
            ]);
            check(&rows, "R59", &[0, 1, 1], expected);
        }
    }
}
