//! Offline explain for a closed relation application.
//!
//! A digest detects corruption, not who supplied the rows or whether an entire
//! negative premise was omitted. For completeness compare against an independently
//! validated release. Producer authentication remains the responsibility of
//! [crate::package::EvidenceVerifier] at import.
use crate::{
    interpreter::{EvalError, Evaluator},
    package::{Approval, Identity, Nat, ObjectId, Package, Row, Source},
    plan::Plan,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    sync::LazyLock,
};

const SCHEMA: &str = "triai/1";
const FORMAT: &str = "triai-honey/1";
static PLAN: LazyLock<Result<Plan, String>> = LazyLock::new(Plan::embedded);
static RULES: LazyLock<String> = LazyLock::new(|| {
    let bytes = include_bytes!("../../../tools/rules/plan.json");
    format!("{:x}", Sha256::digest(bytes))
});

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    AccessDenied,
    BadEncoding,
    BadSource,
    WrongRules,
    Corrupt,
    ReplayMismatch,
    Evaluation(EvalError),
}

impl From<EvalError> for Error {
    fn from(e: EvalError) -> Self {
        Self::Evaluation(e)
    }
}

/// All rows of every input table, including rows outside the matching proof.
/// `tables` declares even those inputs that have zero rows in this release.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    pub schema: String,
    pub rules_sha256: String,
    pub release: String,
    pub rule: String,
    pub args: Vec<Nat>,
    pub ids: Vec<Nat>,
    pub tables: Vec<String>,
    pub rows: Vec<Row>,
    pub sources: Vec<Source>,
    /// Standard padded base64 without text conversion of the underlying bytes.
    pub objects: Vec<(ObjectId, String)>,
    pub approvals: Vec<Approval>,
    pub dictionary: Vec<Identity>,
    pub member: bool,
    /// R80 evidence IDs for R62, paired with the query's fragment via quotedAt.
    pub quotes: Vec<Nat>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Honey {
    format: String,
    projection: Projection,
    sha256: String,
}

fn plan() -> Result<&'static Plan, Error> {
    PLAN.as_ref().map_err(|_| Error::WrongRules)
}

fn reads(rule: &str, args: &[Nat]) -> Result<&'static [String], Error> {
    let p = plan()?;
    if p.arity(rule) != Some(args.len()) {
        return Err(EvalError::InvalidRule.into());
    }
    Ok(&p.rule(rule).ok_or(EvalError::InvalidRule)?.reads)
}

fn task(row: &Row) -> Option<&Nat> {
    match (row.0.as_str(), row.1.as_slice()) {
        ("taskInput" | "candidateItem", [id, ..])
        | ("pending" | "finished" | "failedTask", [_, id]) => Some(id),
        _ => None,
    }
}

fn required_objects(
    rows: &[Row],
    sources: &[Source],
    approvals: &[Approval],
) -> BTreeSet<ObjectId> {
    let mut keys = BTreeSet::new();
    for (name, args) in rows {
        match (name.as_str(), args.as_slice()) {
            ("byteSize", [id, _]) | ("fileIn", [_, _, _, id]) => {
                keys.insert(ObjectId::Number(id.clone()));
            }
            _ => {}
        }
    }
    keys.extend(sources.iter().map(|src| src.1.clone()));
    for (_, input, response, decision) in approvals {
        keys.extend([input.clone(), response.clone(), decision.clone()]);
    }
    keys
}

impl Projection {
    fn digest(&self) -> Result<String, Error> {
        let mut sha = Sha256::new();
        serde_json::to_writer(&mut sha, self).map_err(|_| Error::BadEncoding)?;
        Ok(format!("{:x}", sha.finalize()))
    }

    fn validate(&self) -> Result<(), Error> {
        if self.schema != SCHEMA
            || self.rules_sha256 != *RULES
            || self.tables != reads(&self.rule, &self.args)?
        {
            return Err(Error::WrongRules);
        }
        if self.release.is_empty()
            || !self.sources.windows(2).all(|w| w[0] <= w[1])
            || !self.approvals.windows(2).all(|w| w[0] <= w[1])
            || !self.dictionary.windows(2).all(|w| w[0] < w[1])
            || !self.objects.windows(2).all(|w| w[0].0 < w[1].0)
            || !self.ids.windows(2).all(|w| w[0] < w[1])
            || !(0..=4).all(|n| self.ids.binary_search(&Nat::from(n)).is_ok())
            || !self.rows.windows(2).all(|w| w[0] < w[1])
            || self.rows.iter().any(|r| !self.tables.contains(&r.0))
        {
            return Err(Error::Corrupt);
        }
        let mut objects = BTreeMap::new();
        for (id, data) in &self.objects {
            let bytes = STANDARD.decode(data).map_err(|_| Error::BadSource)?;
            if objects.insert(id, bytes).is_some() {
                return Err(Error::BadSource);
            }
        }
        let required = required_objects(&self.rows, &self.sources, &self.approvals);
        if !objects.keys().copied().eq(required.iter()) {
            return Err(Error::BadSource);
        }
        let mut covered = BTreeSet::new();
        for (row, id, lo, hi, producer) in &self.sources {
            let len = objects.get(id).ok_or(Error::BadSource)?.len();
            if producer.trim().is_empty()
                || self.rows.binary_search(row).is_err()
                || lo > hi
                || hi.0 > len.into()
            {
                return Err(Error::BadSource);
            }
            covered.insert(row);
        }
        if covered.len() != self.rows.len() {
            return Err(Error::BadSource);
        }
        for (name, args) in &self.rows {
            if let ("byteSize", [id, size]) = (name.as_str(), args.as_slice()) {
                let raw = objects
                    .get(&ObjectId::Number(id.clone()))
                    .ok_or(Error::BadSource)?;
                if size.0 != raw.len().into() {
                    return Err(Error::BadSource);
                }
            }
        }
        Ok(())
    }

    fn evaluate(&self, budget: usize) -> Result<(bool, Vec<Nat>), Error> {
        let ev = Evaluator::new(plan()?, &self.ids, &self.rows, budget)?;
        let member = ev.member(&self.rule, &self.args)?;
        let mut quotes = Vec::new();
        if self.rule == "R62" {
            let mut args = self.args.clone();
            for id in &self.ids {
                args.push(id.clone());
                if ev.member("R80", &args)? {
                    quotes.push(id.clone());
                }
                args.pop();
            }
        }
        Ok((member, quotes))
    }
}

/// Export only after authorizing access to all rows and raw objects in the
/// conservative read set. Filtering rows would change the meaning of negation.
pub fn explain(package: &Package, rule: &str, args: &[Nat], budget: usize) -> Result<Honey, Error> {
    project(package, rule, args, budget, None)
}

pub(crate) fn project(
    package: &Package,
    rule: &str,
    args: &[Nat],
    budget: usize,
    prior: Option<&Projection>,
) -> Result<Honey, Error> {
    let tables = reads(rule, args)?;
    let rows: Vec<_> = package
        .rows
        .iter()
        .filter(|row| tables.contains(&row.0))
        .cloned()
        .collect();
    let mut sources: Vec<_> = package
        .sources
        .iter()
        .filter(|src| tables.contains(&src.0.0))
        .cloned()
        .collect();
    let tasks: BTreeSet<_> = rows.iter().filter_map(task).collect();
    let mut approvals: Vec<_> = package
        .approvals
        .iter()
        .filter(|a| tasks.contains(&a.0))
        .cloned()
        .collect();
    let keys = required_objects(&rows, &sources, &approvals);
    let mut objects = BTreeMap::new();
    for (id, raw) in &package.objects {
        if keys.contains(id) && objects.insert(id, raw).is_some_and(|old| old != raw) {
            return Err(Error::BadSource);
        }
    }
    let used: BTreeSet<_> = rows.iter().flat_map(|r| &r.1).chain(args).collect();
    let mut dictionary: Vec<_> = package
        .dictionary
        .iter()
        .filter(|entry| used.contains(&entry.0))
        .cloned()
        .collect();
    sources.sort_unstable();
    approvals.sort_unstable();
    dictionary.sort_unstable();
    let mut projection = Projection {
        schema: package.schema.clone(),
        rules_sha256: RULES.clone(),
        release: package.release.clone(),
        rule: rule.to_owned(),
        args: args.to_vec(),
        ids: package.ids.clone(),
        tables: tables.to_vec(),
        rows,
        sources,
        objects: objects
            .into_iter()
            .map(|(id, raw)| (id.clone(), STANDARD.encode(raw)))
            .collect(),
        approvals,
        dictionary,
        member: false,
        quotes: Vec::new(),
    };
    projection.validate()?;
    if let Some(old) = prior {
        if old.ids != projection.ids
            || old.rows != projection.rows
            || old.rule != projection.rule
            || old.args != projection.args
            || old.rules_sha256 != projection.rules_sha256
            || old.tables != projection.tables
        {
            return Err(Error::ReplayMismatch);
        }
        projection.member = old.member;
        projection.quotes.clone_from(&old.quotes);
    } else {
        (projection.member, projection.quotes) = projection.evaluate(budget)?;
    }
    Ok(Honey {
        format: FORMAT.into(),
        sha256: projection.digest()?,
        projection,
    })
}

impl Honey {
    pub fn projection(&self) -> &Projection {
        &self.projection
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        serde_json::to_vec(self).map_err(|_| Error::BadEncoding)
    }

    /// Stream directly to a chunking or file writer without a second complete JSON buffer.
    pub fn write_to(&self, writer: impl Write) -> Result<(), serde_json::Error> {
        serde_json::to_writer(writer, self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(Error::BadEncoding);
        }
        let honey: Self = serde_json::from_slice(bytes).map_err(|_| Error::BadEncoding)?;
        honey.check()?;
        Ok(honey)
    }

    fn check(&self) -> Result<(), Error> {
        if self.format != FORMAT || self.projection.digest()? != self.sha256 {
            return Err(Error::Corrupt);
        }
        self.projection.validate()
    }

    /// Check self-consistency only. Even a successful replay cannot authenticate
    /// a caller's self-contained projection or establish source completeness.
    pub fn replay(&self, budget: usize) -> Result<bool, Error> {
        self.check()?;
        let (member, quotes) = self.projection.evaluate(budget)?;
        if member != self.projection.member || quotes != self.projection.quotes {
            return Err(Error::ReplayMismatch);
        }
        Ok(member)
    }

    /// Compare with a separately validated, pinned package and intended query.
    pub fn verify_against(
        &self,
        package: &Package,
        rule: &str,
        args: &[Nat],
        budget: usize,
    ) -> Result<bool, Error> {
        self.check()?;
        if self.projection.release != package.release
            || self.projection.rule != rule
            || self.projection.args != args
        {
            return Err(Error::ReplayMismatch);
        }
        let expected = explain(package, rule, args, budget)?;
        if self.projection != expected.projection {
            return Err(Error::ReplayMismatch);
        }
        Ok(expected.projection.member)
    }
}

pub mod source;
pub mod stream;
