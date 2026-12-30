//! Re-bind proposals to both immutable fileIn endpoints. No prior decision,
//! excerpt, model confidence or name match is accepted as a verdict.
use super::*;
#[path = "joint_discovery.rs"]
mod discovery;
#[path = "guide.rs"]
mod guide;
pub use guide::{guide_source, GuideIndex, GUIDE_RULE};
#[path = "joint_review.rs"]
mod review;
pub use review::Review;
pub(super) const REVIEWED: &str = "source-inventory/12/";
type Files<'a> = BTreeMap<(Option<String>, String), (String, String, Vec<&'a str>)>;
type Reviewed = (Vec<clauses::Receipt>, Vec<Proposal>, Vec<clauses::Receipt>);
pub(super) const JOINT: &str = "source-inventory/11/";
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub slot: Option<String>,
    pub tree: String,
    pub path: String,
    pub blob: String,
    pub start: usize,
    pub end: usize,
}
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub kind: String,
    pub from: Endpoint,
    pub to: Endpoint,
}

type Skip = serde::de::IgnoredAny;
type Frozen = (Vec<clauses::Receipt>, Vec<Proposal>);
pub(super) fn replay(
    package: &Package,
    sites: &[Site],
    bytes: &[u8],
) -> Result<(ObjectId, Vec<u8>), Error> {
    let (prefix, _, _, _): (String, Skip, Skip, Skip) =
        serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
    if prefix == REVIEWED {
        let (_, _, _, (_, (receipts, inputs, answers))): (Skip, Skip, Skip, (Skip, Reviewed)) =
            serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
        return prepare(package, sites, Some(inputs), None, answers)?
            .encode(package, sites, receipts);
    }
    let (_, _, _, (_, (receipts, inputs))): (Skip, Skip, Skip, (Skip, Frozen)) =
        serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
    prepare(package, sites, Some(inputs), None, vec![])?.encode(package, sites, receipts)
}
/// Replace the entire proposal set, including withdrawals, only after checking
/// every endpoint. Caller publishes the resulting package under a new approval.
pub fn bind(package: &mut Package, inputs: Vec<Proposal>) -> Result<(), Error> {
    let sites = read(package)?;
    let pos = package
        .objects
        .iter()
        .position(|(k, _)| indexed(k))
        .ok_or(Error::BadSource)?;
    let (key, data) = &package.objects[pos];
    let receipts = match version(key) {
        Some(CHECKED) => {
            let (_, _, _, (_, r)): (Skip, Skip, Skip, (Skip, Vec<clauses::Receipt>)) =
                serde_json::from_slice(data).map_err(|_| Error::BadSource)?;
            r
        }
        Some(REVIEWED) => {
            let (_, _, _, (_, (r, _, _))): (Skip, Skip, Skip, (Skip, Reviewed)) =
                serde_json::from_slice(data).map_err(|_| Error::BadSource)?;
            r
        }
        Some(JOINT) => {
            let (_, _, _, (_, (r, _))): (Skip, Skip, Skip, (Skip, Frozen)) =
                serde_json::from_slice(data).map_err(|_| Error::BadSource)?;
            r
        }
        _ => return Err(Error::BadSource),
    };
    package.objects[pos] =
        prepare(package, &sites, Some(inputs), None, vec![])?.encode(package, &sites, receipts)?;
    package.objects.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(())
}
pub(super) struct Prepared {
    rows: Vec<Finding>,
    inputs: Vec<Proposal>,
    answers: Vec<clauses::Receipt>,
}
pub(super) fn prepare(
    package: &Package,
    sites: &[Site],
    inputs: Option<Vec<Proposal>>,
    agent: Option<&mut dyn clauses::Agent>,
    mut answers: Vec<clauses::Receipt>,
) -> Result<Prepared, Error> {
    let dict: BTreeMap<_, _> = package
        .dictionary
        .iter()
        .map(|(id, _, s)| (id, s))
        .collect();
    let objects: BTreeMap<_, _> = package.objects.iter().map(|(k, v)| (k, v)).collect();
    let mut files = BTreeMap::new();
    for (table, row) in &package.rows {
        if table != "fileIn" {
            continue;
        }
        let [tree, _, path, blob] = row.as_slice() else {
            return Err(Error::BadSource);
        };
        let decode = |v: &str| {
            serde_json::from_str::<[String; 1]>(v)
                .map(|[s]| s)
                .map_err(|_| Error::BadSource)
        };
        let tag = decode(dict.get(path).ok_or(Error::BadSource)?)?;
        let (slot, name): (Option<String>, Vec<u8>) =
            serde_json::from_str(&tag).map_err(|_| Error::BadSource)?;
        let raw = *objects
            .get(&ObjectId::Number(blob.clone()))
            .ok_or(Error::BadSource)?;
        let Ok(path) = String::from_utf8(name) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(raw) else {
            continue;
        };
        if files
            .insert(
                (slot, path),
                (
                    decode(dict.get(tree).ok_or(Error::BadSource)?)?,
                    format!("{:x}", Sha256::digest(raw)),
                    text.lines().collect::<Vec<_>>(),
                ),
            )
            .is_some()
        {
            return Err(Error::BadSource);
        }
    }
    if let Some(raw) = objects.get(&ObjectId::Name("document-grant/1".into())) {
        let pin = std::str::from_utf8(raw).map_err(|_| Error::BadSource)?;
        let data = *objects
            .get(&ObjectId::Name(pin.into()))
            .ok_or(Error::BadSource)?;
        let manifest: crate::workspace::sync_language::documents::Manifest =
            serde_json::from_slice(data).map_err(|_| Error::BadSource)?;
        for (tag, (revision, blob)) in manifest.revisions {
            let (slot, bytes) = serde_json::from_str::<(Option<String>, Vec<u8>)>(&tag)
                .map_err(|_| Error::BadSource)?;
            let path = String::from_utf8(bytes).map_err(|_| Error::BadSource)?;
            let raw = *objects
                .get(&ObjectId::Name(blob.clone()))
                .ok_or(Error::BadSource)?;
            let text = std::str::from_utf8(raw).map_err(|_| Error::BadSource)?;
            if format!("{:x}", Sha256::digest(raw)) != blob {
                return Err(Error::BadSource);
            }
            files
                .entry((slot, path))
                .or_insert((revision, blob, text.lines().collect()));
        }
    }
    let mut inputs = inputs.unwrap_or_else(|| discovery::discover(sites, &files));
    inputs.sort();
    inputs.dedup();
    let mut tasks = Vec::new();
    let lines = |e: &Endpoint| {
        let (tree, blob, text) = files
            .get(&(e.slot.clone(), e.path.clone()))
            .ok_or(Error::BadSource)?;
        if tree != &e.tree
            || blob != &e.blob
            || e.start == 0
            || e.start > e.end
            || e.end > text.len()
        {
            return Err(Error::BadSource);
        }
        Ok(text)
    };
    let mut rows = Vec::new();
    for p in &inputs {
        let a = lines(&p.from)?;
        let b = lines(&p.to)?;
        if p.from.slot == p.to.slot
            || !matches!(
                p.from.path.rsplit('.').next(),
                Some("md" | "markdown" | "mdx" | "mdown")
            )
        {
            return Err(Error::BadSource);
        }
        let kind = match p.kind.as_str() {
            "约束诊断" => "diagnostic_guard",
            "条款实现" => "clause_implementation",
            "异常处理" => "exception_guard",
            "API 声明" => "api_declaration",
            "编译选项" => "compiler_option",
            _ => return Err(Error::BadSource),
        };
        let verified = p.from.start == p.from.end
            && super::super::clause_witness::verify(
                &p.kind,
                a[p.from.start - 1],
                &b[p.to.end.saturating_sub(24)..p.to.end].join("\n"),
                &p.to.path,
            );
        if !verified && (agent.is_some() || !answers.is_empty()) {
            if let Some(t) = Review::new(p, a, b) {
                tasks.push((rows.len(), t))
            }
        }
        rows.push(Finding {
            from: p.from.blob.clone(),
            line: p.from.start,
            to: Some(p.to.blob.clone()),
            target_line: Some(p.to.end),
            kind: kind.into(),
            status: if verified {
                "static_verified"
            } else {
                "candidate"
            }
            .into(),
            trace: format!(
                "{:x}",
                Sha256::digest(serde_json::to_vec(&(JOINT, p)).map_err(|_| Error::BadSource)?)
            ),
        });
    }
    if let Some(agent) = agent {
        answers = review::freeze(&tasks, agent)
    }
    review::apply(&mut rows, &tasks, &answers)?;
    Ok(Prepared {
        rows,
        inputs,
        answers,
    })
}
impl Prepared {
    pub(super) fn empty(&self) -> bool {
        self.inputs.is_empty()
    }
    pub(super) fn encode(
        self,
        package: &Package,
        sites: &[Site],
        receipts: Vec<clauses::Receipt>,
    ) -> Result<(ObjectId, Vec<u8>), Error> {
        let Prepared {
            mut rows,
            inputs,
            answers,
        } = self;
        let (rest, receipts) = project(PREFIX, sites, receipts, Some(package))?;
        rows.extend(rest);
        let (prefix, data) = if answers.is_empty() {
            (
                JOINT,
                serde_json::to_vec(&(JOINT, &package.release, sites, (rows, (receipts, inputs)))),
            )
        } else {
            (
                REVIEWED,
                serde_json::to_vec(&(
                    REVIEWED,
                    &package.release,
                    sites,
                    (rows, (receipts, inputs, answers)),
                )),
            )
        };
        let data = data.map_err(|_| Error::BadSource)?;
        Ok((
            ObjectId::Name(format!("{prefix}{:x}", Sha256::digest(&data))),
            data,
        ))
    }
}

/// Private host input. It narrows an already authorized build; it cannot
/// grant repository access, set the snapshot, or override release policy.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointPlan {
    catalog: String,
    mounts: BTreeMap<String, (String, String)>,
    files: Vec<(String, String, String)>,
    proposals: Vec<Proposal>,
}
impl JointPlan {
    pub fn apply(
        &self,
        trusted_catalog: &str,
        snapshot: &triai_core::workspace::Snapshot,
        package: &mut Package,
    ) -> Result<(), Error> {
        bind(package, self.checked(trusted_catalog, snapshot)?)
    }
    pub(crate) fn checked(
        &self,
        trusted_catalog: &str,
        snapshot: &triai_core::workspace::Snapshot,
    ) -> Result<Vec<Proposal>, Error> {
        if self.catalog != trusted_catalog
            || self.catalog.len() != 64
            || self.mounts.len() != snapshot.inputs().dependencies.len() + 1
            || !self.mounts.contains_key("app")
            || snapshot.inputs().dependencies.contains_key("app")
        {
            return Err(Error::BadSource);
        }
        for (slot, (commit, tree)) in &self.mounts {
            let rev = if slot == "app" {
                snapshot.root()
            } else {
                snapshot.dependency(slot).ok_or(Error::BadSource)?
            };
            if &rev.commit != commit || &rev.tree != tree || !rev.changes.is_empty() {
                return Err(Error::BadSource);
            }
        }
        let mut files = BTreeSet::new();
        for p in &self.proposals {
            for e in [&p.from, &p.to] {
                let slot = e.slot.as_deref().unwrap_or("app");
                if self.mounts.get(slot).map(|v| &v.1) != Some(&e.tree) {
                    return Err(Error::BadSource);
                }
                files.insert((slot.to_string(), e.path.clone(), e.blob.clone()));
            }
        }
        if files.into_iter().collect::<Vec<_>>() != self.files {
            return Err(Error::BadSource);
        }
        Ok(self.proposals.clone())
    }
}

/// Decode only the provider receipts from previously replayed inventories.
/// Joint answers are separate from the one-per-document-site denominator.
pub(crate) fn receipts(
    id: &ObjectId,
    bytes: &[u8],
) -> Result<(Vec<clauses::Receipt>, Vec<clauses::Receipt>), Error> {
    match version(id) {
        Some(REVIEWED) => {
            let (_, _, _, (_, (regular, _, joint))): (
                Skip,
                Skip,
                Skip,
                (Skip, (Vec<clauses::Receipt>, Skip, Vec<clauses::Receipt>)),
            ) = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
            Ok((regular, joint))
        }
        Some(JOINT) => {
            let (_, _, _, (_, (regular, _))): (
                Skip,
                Skip,
                Skip,
                (Skip, (Vec<clauses::Receipt>, Skip)),
            ) = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
            Ok((regular, vec![]))
        }
        Some(_) => {
            let (_, _, _, (_, regular)): (Skip, Skip, Skip, (Skip, Vec<clauses::Receipt>)) =
                serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
            Ok((regular, vec![]))
        }
        None => Err(Error::BadSource),
    }
}
