//! Only host-attested explicit clauses enter the contract projection.
//! A finite test report alone never certifies closure of the input domain.
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clause {
    document: Nat,
    fragment: Nat,
    subject: Nat,
    kind: Nat,
    clause: Nat,
    role: Nat,
    formula: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    report: Nat,
    build: Nat,
    clause: Nat,
    method: Nat,
    domain: Nat,
    verdict: Nat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cases {
    old: Nat,
    new: Nat,
    /// Each list contains (admitted input, allowed outputs).
    before: Vec<(Nat, Vec<Nat>)>,
    after: Vec<(Nat, Vec<Nat>)>,
}

/// Implemented by the trusted importer. Authentication must bind the release,
/// producer and exact bytes, including any source span or coverage assertion.
pub trait Authority {
    fn explicit(&self, base: &Package, producer: &str, record: &[u8], original: &[u8]) -> bool;
    fn report(&self, base: &Package, producer: &str, report: &[u8]) -> bool;
    fn complete(&self, base: &Package, producer: &str, cases: &[u8], proof: &[u8]) -> bool;
}

pub struct Import<'a> {
    pub base: &'a Package,
    pub producer: &'a str,
    pub authority: &'a dyn Authority,
}

impl Import<'_> {
    fn read(&self, id: &ObjectId) -> Result<&[u8], Error> {
        if self.producer.trim().is_empty() {
            return Err(Error::BadSource);
        }
        self.base
            .objects
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, bytes)| bytes.as_slice())
            .filter(|bytes| !bytes.is_empty())
            .ok_or(Error::BadSource)
    }

    fn fact(&self, name: &str, args: Vec<Nat>, id: &ObjectId, len: usize) -> Source {
        (
            (name.into(), args),
            id.clone(),
            0.into(),
            Nat::from(len as u64),
            self.producer.into(),
        )
    }

    pub fn clause(&self, id: &ObjectId) -> Result<Vec<Source>, Error> {
        let bytes = self.read(id)?;
        let c: Clause = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
        let location = (
            "rangeAtDoc".to_owned(),
            vec![c.fragment.clone(), c.document.clone()],
        );
        if c.kind > Nat::from(1) || !self.base.rows.contains(&location) {
            return Err(Error::BadPackage);
        }
        let mut result = Vec::new();
        for (row, object, lo, hi, _) in &self.base.sources {
            if *row != location || object == id {
                continue;
            }
            let start = usize::try_from(&lo.0).map_err(|_| Error::BadSource)?;
            let end = usize::try_from(&hi.0).map_err(|_| Error::BadSource)?;
            let original = self.read(object)?.get(start..end).ok_or(Error::BadSource)?;
            if original.is_empty()
                || !self
                    .authority
                    .explicit(self.base, self.producer, bytes, original)
            {
                continue;
            }
            result.push((
                (
                    "clauseSpan".into(),
                    vec![c.clause.clone(), c.fragment.clone()],
                ),
                object.clone(),
                lo.clone(),
                hi.clone(),
                self.producer.into(),
            ));
        }
        if result.is_empty() {
            return Err(Error::BadSource);
        }
        for (name, args) in [
            ("annotates", vec![c.fragment, c.subject.clone(), c.kind]),
            (
                "contractRow",
                vec![c.document, c.clause.clone(), c.role, c.formula],
            ),
            ("subjectOf", vec![c.clause.clone(), c.subject]),
            ("normative", vec![c.clause]),
        ] {
            result.push(self.fact(name, args, id, bytes.len()));
        }
        Ok(result)
    }

    pub fn verification(
        &self,
        id: &ObjectId,
        build: &Nat,
        clause: &Nat,
        domain: &Nat,
    ) -> Result<Source, Error> {
        let bytes = self.read(id)?;
        let r: Report = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
        if r.build != *build
            || r.clause != *clause
            || r.domain != *domain
            || !self.authority.report(self.base, self.producer, bytes)
        {
            return Err(Error::BadSource);
        }
        Ok(self.fact(
            "verification",
            vec![r.report, r.build, r.clause, r.method, r.domain, r.verdict],
            id,
            bytes.len(),
        ))
    }

    /// Load both sides together. Require the caller to remove previously
    /// certified rows before importing the replacement finite relation.
    pub fn cases(&self, id: &ObjectId, proof: Option<&ObjectId>) -> Result<Vec<Source>, Error> {
        let bytes = self.read(id)?;
        let cases: Cases = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
        if cases.old == cases.new
            || self.base.rows.iter().any(|(name, args)| {
                matches!(name.as_str(), "preCase" | "postCase" | "completeDomain")
                    && args
                        .iter()
                        .take(if name == "completeDomain" { 2 } else { 1 })
                        .any(|id| *id == cases.old || *id == cases.new)
            })
        {
            return Err(Error::BadPackage);
        }
        let mut rows = BTreeSet::new();
        for (contract, table) in [(&cases.old, cases.before), (&cases.new, cases.after)] {
            for (input, outputs) in table {
                if !rows.insert(self.fact(
                    "preCase",
                    vec![contract.clone(), input.clone()],
                    id,
                    bytes.len(),
                )) {
                    return Err(Error::BadPackage);
                }
                for output in outputs {
                    rows.insert(self.fact(
                        "postCase",
                        vec![contract.clone(), input.clone(), output],
                        id,
                        bytes.len(),
                    ));
                }
            }
        }
        if let Some(cert) = proof {
            let record = self.read(cert)?;
            if cert == id
                || !self
                    .authority
                    .complete(self.base, self.producer, bytes, record)
            {
                return Err(Error::BadSource);
            }
            rows.insert(self.fact(
                "completeDomain",
                vec![cases.old, cases.new],
                cert,
                record.len(),
            ));
        }
        Ok(rows.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::{interpreter::Evaluator, plan::Plan};
    const CASES: &[u8] = br#"{"old":1,"new":2,"before":[[0,[0]]],"after":[[0,[0,1]]]}"#;
    const SAME: &[u8] = br#"{"old":1,"new":2,"before":[[0,[0]]],"after":[[0,[0]]]}"#;
    struct Host;
    impl Authority for Host {
        fn explicit(&self, _: &Package, _: &str, _: &[u8], original: &[u8]) -> bool {
            original == b"MUST"
        }
        fn report(&self, _: &Package, _: &str, bytes: &[u8]) -> bool {
            bytes.starts_with(br#"{"report":3,"#)
        }
        fn complete(&self, _: &Package, _: &str, cases: &[u8], proof: &[u8]) -> bool {
            (cases == CASES && proof == b"all") || (cases == SAME && proof == b"equal")
        }
    }
    fn key(name: &str) -> ObjectId {
        ObjectId::Name(name.into())
    }
    fn values(args: &[u64]) -> Vec<Nat> {
        args.iter().copied().map(Nat::from).collect()
    }
    fn package() -> Package {
        let mut p = Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        p.objects=vec![
            (key("doc"),b"# MUST".to_vec()),
            (key("spec"),br#"{"document":1,"fragment":2,"subject":3,"kind":0,"clause":1,"role":0,"formula":2}"#.to_vec()),
            (key("test"),br#"{"report":3,"build":2,"clause":1,"method":0,"domain":3,"verdict":1}"#.to_vec()),
            (key("cases"),CASES.to_vec()),(key("proof"),b"all".to_vec()),
        ];
        p.rows = vec![
            ("rangeAtDoc".into(), values(&[2, 1])),
            ("releaseNo".into(), values(&[0, 1])),
            ("docRange".into(), values(&[1, 1, 2])),
            ("taskInput".into(), values(&[0, 2])),
            ("candidateItem".into(), values(&[0, 1, 1])),
        ];
        p.sources.push((
            p.rows[0].clone(),
            key("doc"),
            2.into(),
            6.into(),
            "doc/1".into(),
        ));
        p
    }
    fn importer(p: &Package) -> Import<'_> {
        Import {
            base: p,
            producer: "contracts/1",
            authority: &Host,
        }
    }
    #[test]
    fn only_explicit_text_and_bound_reports_are_admitted() {
        let mut p = package();
        let import = importer(&p);
        let mut rows = p.rows.clone();
        rows.extend(
            import
                .clause(&key("spec"))
                .unwrap()
                .into_iter()
                .map(|s| s.0),
        );
        rows.push(
            import
                .verification(&key("test"), &2.into(), &1.into(), &3.into())
                .unwrap()
                .0,
        );
        assert_eq!(
            import.verification(&key("test"), &1.into(), &1.into(), &3.into()),
            Err(Error::BadSource)
        );
        let plan = Plan::embedded().unwrap();
        let ev = Evaluator::new(&plan, &p.ids, &rows, 500_000).unwrap();
        assert_eq!(ev.member("R60", &values(&[0, 2, 3, 1])), Ok(true));
        assert_eq!(ev.member("R38", &values(&[2, 3, 1])), Ok(false));
        assert_eq!(ev.member("R39", &values(&[3, 1, 1])), Ok(true));
        p.objects[0].1 = b"# NOTE".to_vec();
        assert_eq!(importer(&p).clause(&key("spec")), Err(Error::BadSource));
    }

    #[test]
    fn widening_is_a_witness_even_without_domain_closure() {
        let mut p = package();
        let plan = Plan::embedded().unwrap();
        for (proof, widen, compatible) in [
            (true, true, false),
            (false, true, false),
            (false, false, false),
            (true, false, true),
        ] {
            p.objects[3].1 = (if widen { CASES } else { SAME }).to_vec();
            p.objects[4].1 = if widen {
                b"all".to_vec()
            } else {
                b"equal".to_vec()
            };
            let rows: Vec<_> = importer(&p)
                .cases(&key("cases"), proof.then_some(&key("proof")))
                .unwrap()
                .into_iter()
                .map(|s| s.0)
                .collect();
            let ev = Evaluator::new(&plan, &p.ids, &rows, 100_000).unwrap();
            assert_eq!(ev.member("R41", &values(&[1, 2])), Ok(compatible));
            assert_eq!(ev.member("R72", &values(&[1, 2, 0])), Ok(widen));
        }
        p.objects[4].1 = b"all".to_vec();
        assert_eq!(
            importer(&p).cases(&key("cases"), Some(&key("proof"))),
            Err(Error::BadSource)
        );
    }
}
