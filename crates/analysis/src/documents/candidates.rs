//! A full group is computed from the frozen task ledger, never by listing
//! decisions. Signing a group does not imply every member has been decided.
use super::approvals::{Authority, Role, archived};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

#[derive(Clone)]
pub struct Scope {
    pub snapshot: Nat,
    pub fragment: Nat,
    pub claim: Nat,
}

pub struct Manifest {
    scope: Scope,
    producer: String,
    tasks: BTreeSet<Nat>,
    members: BTreeMap<Nat, Source>,
    finished: bool,
    bytes: Vec<u8>,
}

impl Scope {
    /// The scheduler supplies all expected tasks, including unfinished ones.
    /// Archive input, response and status identities with each task. Any
    /// changed byte or producer invalidates the external attestation.
    pub fn freeze(
        self,
        p: &Package,
        tasks: &BTreeSet<Nat>,
        producer: &str,
    ) -> Result<Manifest, Error> {
        let group = [
            self.snapshot.clone(),
            self.fragment.clone(),
            self.claim.clone(),
        ];
        if producer.trim().is_empty()
            || p.rows.iter().any(|(name, args)| {
                matches!(name.as_str(), "candidateAt" | "completeCandidates")
                    && args.starts_with(&group)
            })
        {
            return Err(Error::BadPackage);
        }
        let mut members = BTreeMap::new();
        let mut records = BTreeSet::new();
        let mut finished = !tasks.is_empty();
        let mut actual = BTreeSet::new();
        let current: BTreeSet<_> = p
            .rows
            .iter()
            .filter_map(|(name, args)| match args.as_slice() {
                [snapshot, task]
                    if snapshot == &self.snapshot
                        && matches!(name.as_str(), "pending" | "finished" | "failedTask") =>
                {
                    Some(task.clone())
                }
                _ => None,
            })
            .collect();
        for (name, args) in &p.rows {
            if name == "taskInput"
                && args.get(1) == Some(&self.fragment)
                && current.contains(&args[0])
            {
                actual.insert(args[0].clone());
            }
        }
        if &actual != tasks {
            return Err(Error::BadSource);
        }
        for task in tasks {
            let mut statuses = 0;
            for row in &p.rows {
                let (name, args) = row;
                let belongs = match (name.as_str(), args.as_slice()) {
                    ("taskInput", [t, f]) if t == task => {
                        if f != &self.fragment {
                            return Err(Error::BadSource);
                        }
                        true
                    }
                    ("candidateItem", [t, _, _]) => t == task,
                    ("finished" | "pending" | "failedTask", [s, t])
                        if s == &self.snapshot && t == task =>
                    {
                        statuses += 1;
                        finished &= name == "finished";
                        true
                    }
                    _ => false,
                };
                if !belongs {
                    continue;
                }
                let mut seen = false;
                for source in p.sources.iter().filter(|s| s.0 == *row) {
                    let raw = archived(p, &source.1)?;
                    if source.2 != Nat::from(0)
                        || source.3 != Nat::from(raw.len() as u64)
                        || source.4.trim().is_empty()
                    {
                        return Err(Error::BadSource);
                    }
                    records.insert((source, raw));
                    if !seen && name == "candidateItem" && args[2] == self.claim {
                        let mut entry = source.clone();
                        entry.0 = (
                            "candidateAt".to_owned(),
                            vec![
                                self.snapshot.clone(),
                                self.fragment.clone(),
                                self.claim.clone(),
                                args[1].clone(),
                            ],
                        );
                        if members.insert(args[1].clone(), entry).is_some() {
                            return Err(Error::BadPackage);
                        }
                    }
                    seen = true;
                }
                if !seen {
                    return Err(Error::BadSource);
                }
            }
            if statuses != 1 {
                return Err(Error::BadPackage);
            }
        }
        let bytes = serde_json::to_vec(&(
            "completeCandidates/1",
            &p.release,
            producer,
            group,
            tasks,
            records,
        ))
        .map_err(|_| Error::BadSource)?;
        Ok(Manifest {
            scope: self,
            tasks: tasks.clone(),
            producer: producer.into(),
            members,
            finished,
            bytes,
        })
    }
}

impl Manifest {
    pub fn members(&self) -> impl Iterator<Item = &Source> {
        self.members.values()
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The host archives the canonical manifest and authorizes its exact
    /// bytes. Never accept a reused certificate over a different task set.
    pub fn attest(
        &self,
        p: &Package,
        issuer: &str,
        id: &ObjectId,
        host: &dyn Authority,
    ) -> Result<Source, Error> {
        let record = archived(p, id)?;
        if !self.finished
            || issuer.trim().is_empty()
            || self.bytes != record
            || self
                .scope
                .clone()
                .freeze(p, &self.tasks, &self.producer)?
                .bytes
                != self.bytes
            || !host.authorized(p, Role::Issuer, issuer, id, record)
        {
            return Err(Error::BadSource);
        }
        let s = &self.scope;
        Ok((
            (
                "completeCandidates".into(),
                vec![s.snapshot.clone(), s.fragment.clone(), s.claim.clone()],
            ),
            id.clone(),
            0.into(),
            Nat::from(record.len() as u64),
            self.producer.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{interpreter::Evaluator, package::Row, plan::Plan};
    struct Host;
    impl Authority for Host {
        fn authorized(&self, _: &Package, role: Role, user: &str, _: &ObjectId, _: &[u8]) -> bool {
            role == Role::Issuer && user == "scheduler"
        }
    }
    fn row(name: &str, args: &[u64]) -> Row {
        (name.into(), args.iter().copied().map(Nat::from).collect())
    }
    fn scope() -> Scope {
        Scope {
            snapshot: 0.into(),
            fragment: 1.into(),
            claim: 2.into(),
        }
    }
    fn fixture() -> Package {
        let mut p=Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        p.rows = vec![
            row("rangeAtDoc", &[1, 3]),
            row("docRange", &[3, 0, 2]),
            row("releaseNo", &[0, 1]),
        ];
        for (task, item) in [(0, 3), (1, 4)] {
            for fact in [
                row("taskInput", &[task, 1]),
                row("candidateItem", &[task, item, 2]),
                row("finished", &[0, task]),
            ] {
                let key = ObjectId::Name(format!("{}-{task}", fact.0));
                p.objects.push((key.clone(), vec![1]));
                p.sources
                    .push((fact.clone(), key, 0.into(), 1.into(), "proposal/1".into()));
                p.rows.push(fact);
            }
        }
        p
    }
    #[test]
    fn one_refusal_does_not_hide_a_second_undecided_member() {
        let mut p = fixture();
        let tasks = BTreeSet::from([0.into(), 1.into()]);
        // Historical task 2 used the same paragraph in a different snapshot.
        p.rows
            .extend([row("taskInput", &[2, 1]), row("finished", &[1, 2])]);
        let manifest = scope().freeze(&p, &tasks, "review/1").unwrap();
        let cert = ObjectId::Name("cert".into());
        p.objects.push((cert.clone(), manifest.bytes().to_vec()));
        assert_eq!(
            manifest.attest(&p, "agent", &cert, &Host),
            Err(Error::BadSource)
        );
        let attested = manifest.attest(&p, "scheduler", &cert, &Host).unwrap();
        assert_eq!(manifest.members().count(), 2);
        p.rows.extend(manifest.members().map(|s| s.0.clone()));
        p.rows.push(attested.0);
        let plan = Plan::embedded().unwrap();
        for item in [3, 4] {
            p.rows.push(row("rejected", &[0, item]));
            let ev = Evaluator::new(&plan, &p.ids, &p.rows, 1_000_000).unwrap();
            assert_eq!(ev.member("R68", &row("", &[0, 3, 2]).1), Ok(true));
            assert_eq!(ev.member("R69", &row("", &[0, 1, 2]).1), Ok(item == 4));
        }
        p.rows.retain(|r| r.0 != "candidateAt");
        let ev = Evaluator::new(&plan, &p.ids, &p.rows, 1_000_000).unwrap();
        assert_eq!(ev.member("R69", &row("", &[0, 1, 2]).1), Ok(false));
        assert!(scope().freeze(&p, &tasks, "review/1").is_err());
    }
    #[test]
    fn changed_input_omitted_task_or_wrong_fragment_cannot_reuse_proof() {
        let mut p = fixture();
        let tasks = BTreeSet::from([0.into(), 1.into()]);
        assert!(
            scope()
                .freeze(&p, &BTreeSet::from([0.into()]), "review/1")
                .is_err()
        );
        let old = scope().freeze(&p, &tasks, "review/1").unwrap();
        let cert = ObjectId::Name("old".into());
        p.objects.push((cert.clone(), old.bytes().to_vec()));
        p.objects[0].1 = vec![2];
        assert_eq!(
            old.attest(&p, "scheduler", &cert, &Host),
            Err(Error::BadSource)
        );
        let current = scope().freeze(&p, &tasks, "review/1").unwrap();
        assert_eq!(
            current.attest(&p, "scheduler", &cert, &Host),
            Err(Error::BadSource)
        );
        for (name, args) in &mut p.rows {
            if name == "finished" && args[1] == Nat::from(1) {
                *name = "pending".into();
            }
        }
        for source in &mut p.sources {
            if source.0.0 == "finished" && source.0.1[1] == Nat::from(1) {
                source.0.0 = "pending".into();
            }
        }
        let pending = scope().freeze(&p, &tasks, "review/1").unwrap();
        let retry = ObjectId::Name("retry".into());
        p.objects.push((retry.clone(), pending.bytes().to_vec()));
        assert_eq!(pending.members().count(), 2);
        assert_eq!(
            pending.attest(&p, "scheduler", &retry, &Host),
            Err(Error::BadSource)
        );
        p.rows.iter_mut().find(|r| r.0 == "taskInput").unwrap().1[1] = 3.into();
        assert!(scope().freeze(&p, &tasks, "review/1").is_err());
    }
}
