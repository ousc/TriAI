//! R65 consumes positive samples and a separately issued completeness record.
//! A window owns one current projection. Replace its rows on every revision.
use super::{Error, Nat, Report, Row, certificate, events::Events};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Window {
    snapshot: Nat,
    run: Nat,
    scope: Nat,
    key: Nat,
    revision: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    window: Window,
    instances: Vec<Nat>,
    captured: Vec<Nat>,
    dropped: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attestation {
    producer: String,
    version: String,
    inventory: Inventory,
    complete: bool,
}

#[derive(Deserialize)]
struct Category {
    key: Nat,
}

fn unique(ids: &[Nat]) -> Result<BTreeSet<&Nat>, Error> {
    let set: BTreeSet<_> = ids.iter().collect();
    if set.len() != ids.len() {
        return Err(Error::Invalid("duplicate capture identifier"));
    }
    Ok(set)
}

#[derive(Default, Debug)]
pub struct Capture {
    runtime: Vec<Row>,
    certificate: Option<Row>,
}

impl Capture {
    pub fn runtime(&self) -> &[Row] {
        &self.runtime
    }
    pub fn certificate(&self) -> Option<&Row> {
        self.certificate.as_ref()
    }

    /// Invalidate before reading any replacement. A rejected update cannot
    /// leave a stale negative answer available for replay.
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }

    /// The caller authenticates the runtime producer at import. The supplied
    /// verifier checks the independent issuer against the frozen host policy.
    pub fn replace(
        &mut self,
        events: &Events,
        source: &Report,
        proof: Option<&Report>,
        authorize: impl FnOnce(&Report) -> bool,
    ) -> Result<(), Error> {
        self.invalidate();
        let input: Inventory = source.declaration()?;
        let w = &input.window;
        let instances = unique(&input.instances)?;
        if instances.is_empty() {
            return Err(Error::Invalid("empty capture scope"));
        }
        let captured = unique(&input.captured)?;
        let mut runtime = Vec::new();
        for &inst in &instances {
            runtime.push((
                "coveredInstance".into(),
                vec![w.scope.clone(), inst.clone()],
            ));
        }
        for &id in &captured {
            let key = events
                .key(id)
                .ok_or(Error::Invalid("missing captured event"))?;
            let report = events
                .sources(id)
                .first()
                .ok_or(Error::Invalid("missing event source"))?;
            let category: Category = serde_json::from_slice(report.excerpt())
                .map_err(|e| Error::Decode(e.to_string()))?;
            if key.run != w.run
                || !instances.contains(&key.instance)
                || category.key != w.key
                || report.header().deployment != source.header().deployment
                || report.header().build != source.header().build
            {
                return Err(Error::Invalid("event outside capture window"));
            }
            runtime.push(("captured".into(), vec![w.snapshot.clone(), id.clone()]));
        }
        if let Some(proof) = proof {
            let att: Attestation = certificate(source, proof, authorize)?;
            let declared = att.inventory;
            if att.producer != source.header().producer || att.version != source.header().version {
                return Err(Error::Invalid("wrong capture producer"));
            }
            if att.complete
                && declared.window == *w
                && input.dropped == 0.into()
                && declared.dropped == 0.into()
                && unique(&declared.instances)? == instances
                && unique(&declared.captured)? == captured
                && instances.iter().all(|inst| {
                    events.consistent_window(inst, &w.run, &w.key, source, &captured)
                })
            {
                self.certificate = Some((
                    "fullCapture".into(),
                    vec![
                        w.snapshot.clone(),
                        w.run.clone(),
                        w.scope.clone(),
                        w.key.clone(),
                    ],
                ));
            }
        }
        self.runtime = runtime;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::fixture::{check, declaration, report};
    use serde_json::{Value, json};

    fn inventory() -> Value {
        json!({"window":{"snapshot":1,"run":0,"scope":2,"key":1,"revision":1},
               "instances":[0,1],"captured":[],"dropped":0})
    }

    fn issue(producer: &str, data: &Value) -> Report {
        report(
            "auditor",
            json!("coverage"),
            json!({
                "producer":producer,"version":"1","inventory":data,"complete":true
            }),
        )
    }

    fn state(capture: &Capture, base: &[Row], expected: u64) {
        let mut rows = base.to_vec();
        rows.extend_from_slice(capture.runtime());
        rows.extend(capture.certificate().cloned());
        for s in 0..=2 {
            check(&rows, "R65", &[1, 0, 2, 1, s], s == expected);
        }
    }

    #[test]
    fn independent_coverage_is_revoked_on_replacement() {
        let events = Events::default();
        let source = declaration(inventory());
        let proof = issue("fixture", &inventory());
        let mut c = Capture::default();
        c.replace(&events, &source, None, |_| true).unwrap();
        state(&c, &[], 2);
        for field in ["snapshot", "run", "scope", "key", "revision"] {
            c.replace(&events, &source, Some(&proof), |p| {
                p.header().producer == "auditor"
            })
            .unwrap();
            state(&c, &[], 0);
            let mut stale = inventory();
            stale["window"][field] = json!(3);
            c.replace(&events, &source, Some(&issue("fixture", &stale)), |_| true)
                .unwrap();
            state(&c, &[], 2);
        }
        for field in ["dropped", "instances", "captured"] {
            let mut bad = inventory();
            bad[field] = match field {
                "dropped" => json!(1),
                "instances" => json!([1]),
                _ => json!([2]),
            };
            c.replace(&events, &source, Some(&issue("fixture", &bad)), |_| true)
                .unwrap();
            state(&c, &[], 2);
        }
        c.replace(&events, &source, Some(&proof), |_| true).unwrap();
        assert!(
            c.replace(&events, &source, Some(&proof), |_| false)
                .is_err()
        );
        state(&c, &[], 2);
        assert!(
            c.replace(
                &events,
                &source,
                Some(&issue("other", &inventory())),
                |_| true
            )
            .is_err()
        );
        let mut empty = inventory();
        empty["instances"] = json!([]);
        assert!(
            c.replace(&events, &declaration(empty), Some(&proof), |_| true)
                .is_err()
        );
        state(&c, &[], 2);
    }

    #[test]
    fn packet_loss_preserves_hits_but_cannot_prove_absence() {
        let mut events = Events::default();
        let event = report(
            "fixture",
            json!({"event":{"run":0,"instance":1,"attempt":0,"sequence":7}}),
            json!({"key":1,"stage":0,"observations":[]}),
        );
        let rows = events.insert(2.into(), event).unwrap();
        let mut c = Capture::default();
        let mut data = inventory();
        data["dropped"] = json!(1);
        let proof = issue("fixture", &inventory());
        c.replace(&events, &declaration(data.clone()), Some(&proof), |_| true)
            .unwrap();
        state(&c, &rows, 2);
        data["captured"] = json!([2]);
        c.replace(
            &events,
            &declaration(data.clone()),
            Some(&issue("fixture", &data)),
            |_| true,
        )
        .unwrap();
        assert!(c.certificate().is_none());
        state(&c, &rows, 1);
        data["dropped"] = json!(0);
        c.replace(
            &events,
            &declaration(data.clone()),
            Some(&issue("fixture", &data)),
            |_| true,
        )
        .unwrap();
        assert!(c.certificate().is_some());
        state(&c, &rows, 1);
        data["window"]["key"] = json!(2);
        assert!(
            c.replace(&events, &declaration(data), None, |_| true)
                .is_err()
        );
        state(&c, &rows, 2);
    }
}
