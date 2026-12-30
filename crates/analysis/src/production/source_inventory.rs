//! Independent source opportunities, never EDB facts. Bind to the same tree,
//! mount and blob identities as fileIn. Retrieval replays from package bytes.
use super::{boundary_inventory, denominator};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Error, ObjectId, Package};
pub mod context;
pub mod joint;
mod link_target;
mod prose;
const CHECKED: &str = "source-inventory/10/";
const PREFIX: &str = "source-inventory/9/";
const CONTEXT: &str = "source-inventory/8/";
const PROSE: &str = "source-inventory/7/";
const MARKED: &str = "source-inventory/6/";
const PREVIOUS: &str = "source-inventory/5/";
const LEGACY: &str = "source-inventory/4/";
fn extension(kind: &str) -> bool {
    kind == "prose-anchor"
        || kind.starts_with("protocol-")
        || kind.starts_with("lit-")
        || kind.starts_with("grammar-")
        || kind.starts_with("lowering-")
}
fn version(id: &ObjectId) -> Option<&'static str> {
    let ObjectId::Name(name) = id else {
        return None;
    };
    [joint::REVIEWED, joint::JOINT, CHECKED, PREFIX, CONTEXT, PROSE, MARKED, PREVIOUS, LEGACY]
        .into_iter()
        .find(|p| name.starts_with(p))
}
#[derive(Debug, Clone, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Site {
    pub tree: String,
    pub slot: Option<String>,
    pub path: String,
    pub blob: String,
    pub line: usize,
    pub kind: String,
    pub name: String,
    pub occurrence: usize,
    pub rule_text: Option<Id>,
}
// Only group byte-identical, standalone multiline grammar productions.
// Keep every original span. Two different bodies remain ambiguous.
fn rule_text(lines: &[&str], line: usize, name: &str) -> Option<Id> {
    let tail = lines.get(line.checked_sub(1)?..)?;
    if tail.first()?.trim() != name || !tail.get(1)?.trim_start().starts_with(':') {
        return None;
    }
    for (i, row) in tail.iter().enumerate().skip(1) {
        let t = row.trim();
        if t == ";" {
            return Some(fingerprint(&tail[..=i]));
        }
        if t.contains(';')
            || t.starts_with('`')
            || t.starts_with('~')
            || t.contains("/*")
            || t.ends_with('\\')
        {
            return None;
        }
    }
    None
}
fn derive(package: &Package) -> Result<Vec<Site>, Error> {
    let dict: BTreeMap<_, _> = package
        .dictionary
        .iter()
        .map(|(id, k, v)| (id, (k, v)))
        .collect();
    let objects: BTreeMap<_, _> = package.objects.iter().map(|(id, v)| (id, v)).collect();
    let mut sites = vec![];
    for (table, row) in &package.rows {
        if table != "fileIn" {
            continue;
        }
        let [tree, _, path, blob] = row.as_slice() else {
            return Err(Error::BadSource);
        };
        let Some((kind, key)) = dict.get(path) else {
            continue;
        };
        if kind.as_str() != "path" {
            continue;
        }
        let Ok([tag]) = serde_json::from_str::<[String; 1]>(key) else {
            continue;
        };
        let Ok((slot, bytes)) = serde_json::from_str::<(Option<String>, Vec<u8>)>(&tag) else {
            continue;
        };
        let Ok(path) = String::from_utf8(bytes) else {
            continue;
        };
        let Some((_, tree)) = dict.get(tree) else {
            continue;
        };
        let Some(raw) = objects.get(&ObjectId::Number(blob.clone())) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(raw) else {
            continue;
        };
        if text.contains('\0') {
            continue;
        }
        collect(&mut sites, tree, slot, path, text);
    }
    for (id, raw) in &package.objects {
        if !matches!(id,ObjectId::Name(name) if name=="document-grant/1") {
            continue;
        }
        let pin = std::str::from_utf8(raw).map_err(|_| Error::BadSource)?;
        let data = objects
            .get(&ObjectId::Name(pin.into()))
            .ok_or(Error::BadSource)?;
        if format!("{:x}", Sha256::digest(data)) != pin {
            return Err(Error::BadSource);
        }
        let m: crate::workspace::sync_language::documents::Manifest =
            serde_json::from_slice(data).map_err(|_| Error::BadSource)?;
        if m.release != package.release || m.format != "markdown/1" {
            return Err(Error::BadSource);
        }
        for (tag, (revision, digest)) in m.revisions {
            let (slot, bytes) = serde_json::from_str::<(Option<String>, Vec<u8>)>(&tag)
                .map_err(|_| Error::BadSource)?;
            let path = String::from_utf8(bytes).map_err(|_| Error::BadSource)?;
            let content = objects
                .get(&ObjectId::Name(digest.clone()))
                .ok_or(Error::BadSource)?;
            if format!("{:x}", Sha256::digest(content)) != digest {
                return Err(Error::BadSource);
            }
            collect(
                &mut sites,
                &revision,
                slot,
                path,
                std::str::from_utf8(content).map_err(|_| Error::BadSource)?,
            );
        }
    }
    sites.sort();
    Ok(sites)
}
fn pack(
    prefix: &str,
    package: &Package,
    sites: &[Site],
    receipts: Vec<clauses::Receipt>,
) -> Result<(ObjectId, Vec<u8>), Error> {
    let bytes = serde_json::to_vec(&(
        prefix,
        &package.release,
        sites,
        project(
            if prefix == CHECKED { PREFIX } else { prefix },
            sites,
            receipts,
            (prefix == CHECKED).then_some(package),
        )?,
    ))
    .map_err(|_| Error::BadPackage)?;
    Ok((
        ObjectId::Name(format!("{prefix}{:x}", Sha256::digest(&bytes))),
        bytes,
    ))
}
pub(crate) fn indexed(id: &ObjectId) -> bool {
    version(id).is_some()
}
pub(crate) fn attach(package: &mut Package) -> Result<(), Error> {
    produce(package, &mut clauses::Local, &BTreeMap::new()).map(|_| ())
}
pub(crate) fn produce(
    package: &mut Package,
    agent: &mut dyn clauses::Agent,
    prior: &BTreeMap<Id, clauses::Receipt>,
) -> Result<BTreeMap<Id, clauses::Receipt>, Error> {
    produce_joint(package,agent,prior,None)
}
pub(crate) fn produce_joint(
    package:&mut Package,agent:&mut dyn clauses::Agent,prior:&BTreeMap<Id,clauses::Receipt>,
    inputs:Option<Vec<joint::Proposal>>,
)->Result<BTreeMap<Id,clauses::Receipt>,Error>{
    let sites = derive(package)?;
    if package.objects.iter().any(|(id, _)| indexed(id)) {
        return read(package).map(|_| BTreeMap::new());
    }
    let enabled=agent.joint_enabled();
    let prepared=if enabled||inputs.is_some() {
        Some(joint::prepare(package,&sites,inputs,if enabled{Some(&mut *agent)}else{None},vec![])?)
    }else{None};
    let receipts = clauses::Discovery::new(&sites).run(agent, prior)?;
    let cache = receipts.iter().cloned().map(|r| (r.input, r)).collect();
    if prepared.as_ref().is_some_and(|p|!p.empty()) || !sites.is_empty()
        || package
            .objects
            .iter()
            .any(|(id, _)| matches!(id,ObjectId::Name(n) if n=="document-grant/1"))
    {
        package
            .objects
            .push(match prepared.filter(|p|!p.empty()){
                Some(p)=>p.encode(package,&sites,receipts)?,
                None=>pack(CHECKED,package,&sites,receipts)?,
            });
        package.objects.sort_by(|a, b| a.0.cmp(&b.0));
    }
    Ok(cache)
}
pub fn read(package: &Package) -> Result<Vec<Site>, Error> {
    let mut sites = derive(package)?;
    let mut hits = package.objects.iter().filter(|(id, _)| indexed(id));
    match hits.next() {
        None if sites.is_empty() => Ok(sites),
        Some(entry) if hits.next().is_none() => {
            if matches!(version(&entry.0), Some(joint::JOINT|joint::REVIEWED)) {
                if entry != &joint::replay(package, &sites, &entry.1)? {
                    return Err(Error::BadSource);
                }
                return Ok(sites);
            }
            type Skip = serde::de::IgnoredAny;
            let (_, _, _, (_, receipts)): (Skip, Skip, Skip, (Skip, Vec<clauses::Receipt>)) =
                serde_json::from_slice(&entry.1).map_err(|_| Error::BadSource)?;
            let prefix = version(&entry.0).ok_or(Error::BadSource)?;
            if !matches!(prefix, CHECKED | PREFIX) {
                sites.retain(|s| s.kind != "prose-anchor");
            }
            if !matches!(prefix, CHECKED | PREFIX | CONTEXT) {
                sites.retain(|s| !s.kind.starts_with("protocol-"));
            }
            if prefix == LEGACY {
                sites.retain(|s| !extension(&s.kind));
            }
            if entry != &pack(prefix, package, &sites, receipts)? {
                return Err(Error::BadSource);
            }
            Ok(sites)
        }
        _ => Err(Error::BadSource),
    }
}
#[derive(Debug, Default)]
pub struct Residuals {
    pub clusters: BTreeMap<(String, String), Vec<Site>>,
    pub high_impact: Vec<Site>,
}
// No frequency threshold for external contracts or regression obligations.
pub fn residuals(sites: &[Site], explained: &BTreeSet<Site>) -> Residuals {
    let mut r = Residuals::default();
    for s in sites.iter().filter(|s| !explained.contains(s)) {
        let suffix = s.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        r.clusters
            .entry((s.kind.clone(), suffix))
            .or_default()
            .push(s.clone());
        if matches!(
            s.kind.as_str(),
            "external-symbol" | "generation" | "test-obligation"
        ) {
            r.high_impact.push(s.clone())
        }
    }
    r
}

use super::{
    observation::{Id, Read},
    read_trace::{Member, Outcome, Query, ToolRead},
};

fn fingerprint(value: impl Serialize) -> Id {
    Sha256::digest(serde_json::to_vec(&value).expect("inventory values are JSON")).into()
}

/// Retrieval only. A unique heading is a navigation candidate, not evidence
/// of a semantic claim. Never widen an unresolved scope across a mount.
pub struct Scope<'a> {
    sites: &'a [Site],
    entries: BTreeMap<(&'a str, Option<&'a str>, &'a str, &'a str, &'a str), Vec<&'a Site>>,
    domain: Id,
    strict_grammar: bool,
}
fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |v| v.0)
}
impl<'a> Scope<'a> {
    pub fn new(sites: &'a [Site]) -> Self {
        let mut scope = Self {
            sites,
            strict_grammar: true,
            entries: BTreeMap::new(),
            // The added observations are not searchable by scoped-lookup/1.
            domain: fingerprint((
                LEGACY,
                sites
                    .iter()
                    .filter(|s| !extension(&s.kind))
                    .collect::<Vec<_>>(),
            )),
        };
        for s in sites {
            if matches!(s.kind.as_str(), "heading" | "production" | "defined_term") {
                scope
                    .entries
                    .entry((
                        &s.tree,
                        s.slot.as_deref(),
                        directory(&s.path),
                        &s.kind,
                        &s.name,
                    ))
                    .or_default()
                    .push(s);
            }
        }
        scope
    }
    pub fn lookup(&self, site: &Site) -> Option<(Vec<&'a Site>, ToolRead)> {
        let target = match site.kind.as_str() {
            "term"
                if self.entries.contains_key(&(
                    site.tree.as_str(),
                    site.slot.as_deref(),
                    directory(&site.path),
                    "defined_term",
                    site.name.as_str(),
                )) =>
            {
                "defined_term"
            }
            "reference" => "production",
            "term" => "heading",
            _ => return None,
        };
        if self.sites.binary_search(site).is_err() {
            return None;
        }
        let key = (
            site.tree.as_str(),
            site.slot.as_deref(),
            directory(&site.path),
            target,
            site.name.as_str(),
        );
        let all = self
            .entries
            .get(&key)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let all = all
            .iter()
            .copied()
            .filter(|d| target == "production" || d.path != site.path || d.line != site.line)
            .collect::<Vec<_>>();
        let local = all
            .iter()
            .copied()
            .filter(|d| d.path == site.path)
            .collect::<Vec<_>>();
        let strict = target == "production" && self.strict_grammar;
        let result = if local.is_empty() || strict {
            all.to_vec()
        } else {
            local
        };
        let member = |s: &Site| Member {
            key: fingerprint((&s.tree, &s.slot, &s.path, s.occurrence)),
            digest: fingerprint(s),
        };
        let trace = ToolRead {
            query: Query {
                tool: if strict {
                    fingerprint((PREVIOUS, "grammar-scope/2"))
                } else {
                    fingerprint((LEGACY, "scoped-lookup/1"))
                },
                arguments: serde_json::to_vec(site).ok()?,
            },
            domain: self.domain,
            read: Read::Range {
                namespace: target.into(),
                receiver: format!("{:x}", Sha256::digest(&site.path)),
                pattern: site.name.clone(),
                search: vec!["file".into(), "directory".into()],
                conditions: vec![],
                hits: result.len() as u64,
            },
            dependencies: vec![member(site)],
            outcome: match result.len() {
                0 => Outcome::Empty,
                1 => Outcome::Unique,
                _ if result[0].rule_text.is_some()
                    && result.iter().all(|s| s.rule_text == result[0].rule_text) =>
                {
                    Outcome::Collection
                }
                _ => Outcome::Ambiguous,
            },
            members: result.iter().map(|s| member(s)).collect(),
            response: fingerprint(&result),
        };
        Some((result, trace))
    }
    pub fn replay(&self, q: &Query) -> Option<ToolRead> {
        let site = serde_json::from_slice(&q.arguments).ok()?;
        let (_, read) = self.lookup(&site)?;
        (q == &read.query).then_some(read)
    }
}

/// A directed, version-bound claim. Reference labels must come from an
/// independently adjudicated set, never the output of the producer under test.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Claim(pub Site, pub String, pub Site);

#[derive(Debug, PartialEq, Eq)]
pub struct Coverage {
    /// Numerator and denominator. None means insufficient labels or no trials.
    pub candidate_recall: Option<(usize, usize)>,
    pub verification_precision: Option<(usize, usize)>,
    pub final_recall: Option<(usize, usize)>,
    pub endpoints: (usize, usize),
    pub unreviewed: usize,
    pub pending: usize,
}
pub fn evaluate(
    universe: &BTreeSet<Site>,
    candidates: &BTreeSet<Claim>,
    accepted: &BTreeSet<Claim>,
    rejected: &BTreeSet<Claim>,
    labels: &BTreeMap<Claim, bool>,
) -> Option<Coverage> {
    if !accepted.is_subset(candidates)
        || !rejected.is_subset(candidates)
        || !accepted.is_disjoint(rejected)
        || candidates
            .iter()
            .chain(labels.keys())
            .any(|c| !universe.contains(&c.0) || !universe.contains(&c.2) || c.1.trim().is_empty())
    {
        return None;
    }
    let positives = labels.values().filter(|v| **v).count();
    let correct =
        |set: &BTreeSet<Claim>| set.iter().filter(|c| labels.get(*c) == Some(&true)).count();
    let endpoints = accepted
        .iter()
        .flat_map(|c| [&c.0, &c.2])
        .collect::<BTreeSet<_>>();
    let unreviewed = accepted.iter().filter(|c| !labels.contains_key(*c)).count();
    Some(Coverage {
        candidate_recall: (positives > 0).then(|| (correct(candidates), positives)),
        verification_precision: (unreviewed == 0 && !accepted.is_empty())
            .then(|| (correct(accepted), accepted.len())),
        final_recall: (positives > 0).then(|| (correct(accepted), positives)),
        endpoints: (endpoints.len(), universe.len()),
        unreviewed,
        pending: candidates.len() - accepted.len() - rejected.len(),
    })
}
#[test]
fn unlabeled_results_are_not_precision() {
    let site = |line| Site {
        tree: "t".into(),
        slot: None,
        path: "a.md".into(),
        blob: "b".into(),
        line,
        kind: "term".into(),
        name: "x".into(),
        occurrence: line,
        rule_text: None,
    };
    let all = [site(1), site(2), site(3)].into();
    let c = Claim(site(1), "uses".into(), site(2));
    let other = Claim(site(3), "uses".into(), site(2));
    let hits = [c.clone()].into();
    let empty = BTreeSet::new();
    let r = evaluate(&all, &hits, &hits, &empty, &BTreeMap::new()).unwrap();
    assert_eq!(
        (r.verification_precision, r.final_recall, r.endpoints),
        (None, None, (2, 3))
    );
    let labels = [(c, true), (other, true)].into();
    let r = evaluate(&all, &hits, &hits, &empty, &labels).unwrap();
    assert_eq!(
        (r.candidate_recall, r.verification_precision, r.final_recall),
        (Some((1, 2)), Some((1, 1)), Some((1, 2)))
    );
}

fn collect(sites: &mut Vec<Site>, tree: &str, slot: Option<String>, path: String, text: &str) {
    let (doc, anchors) = denominator::with_context(&path, text);
    let lines = if doc.iter().any(|o| o.kind == "production") {
        text.lines().collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let observations = doc
        .into_iter()
        .chain(boundary_inventory::inventory(&path, text))
        .chain(super::lit_evidence::inspect(&path, text))
        .chain(super::lowering_evidence::inspect(&path, text))
        .chain(
            (!lines.is_empty())
                .then(|| super::grammar_rules::inspect(text))
                .into_iter()
                .flat_map(|report| {
                    report
                        .rules
                        .into_iter()
                        .flat_map(|rule| {
                            let mut items = vec![denominator::Observation {
                                line: rule.line,
                                kind: "grammar-rule".into(),
                                name: serde_json::to_string(&rule).expect("grammar evidence"),
                            }];
                            for r in rule.references {
                                if r.status == "placeholder" {
                                    for line in r.glossary_lines {
                                        items.push(denominator::Observation {
                                            line,
                                            kind: "grammar-placeholder".into(),
                                            name: serde_json::to_string(&(r.line, &r.name))
                                                .expect("placeholder"),
                                        });
                                    }
                                }
                            }
                            items
                        })
                        .chain(report.incomplete_lines.into_iter().map(|line| {
                            denominator::Observation {
                                line,
                                kind: "grammar-gap".into(),
                                name: "unsupported syntax".into(),
                            }
                        }))
                }),
        )
        .chain(super::protocol_path::inspect(&path, text))
        .chain(anchors);
    let blob = format!("{:x}", Sha256::digest(text.as_bytes()));
    for (occurrence, o) in observations.enumerate() {
        sites.push(Site {
            tree: tree.to_owned(),
            slot: slot.clone(),
            path: path.clone(),
            blob: blob.clone(),
            line: o.line,
            rule_text: if o.kind == "production" {
                rule_text(&lines, o.line, &o.name)
            } else {
                None
            },
            kind: o.kind,
            name: o.name,
            occurrence,
        })
    }
}

/// Frozen host findings. The complete member list can be replayed from the
/// pinned inventory; the digest covers misses as well as ambiguous answers.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub from: String,
    pub line: usize,
    pub to: Option<String>,
    pub target_line: Option<usize>,
    pub kind: String,
    pub status: String,
    pub trace: String,
}
fn candidate(a: &Site, b: &Site, kind: &str, trace: Id) -> Finding {
    Finding {
        from: a.blob.clone(),
        line: a.line,
        to: Some(b.blob.clone()),
        target_line: Some(b.line),
        kind: kind.into(),
        status: "candidate".into(),
        trace: trace.iter().map(|v| format!("{v:02x}")).collect(),
    }
}
fn structural(sites: &[Site], package: Option<&Package>) -> Vec<Finding> {
    let mut rows = Vec::new();
    let paths = super::protocol_path::retrieve(sites);
    let ops = super::operation_path::retrieve(sites, Default::default());
    // Only the package-owned, re-derived sites can request literal source replay.
    let mut wanted = BTreeSet::new();
    for p in &paths.paths {
        wanted.insert(p.generator.blob.as_str());
    }
    for p in &ops.paths {
        for site in [
            p.generated_call,
            Some(p.tablegen),
            Some(p.lowering),
            Some(p.runtime_binding),
            p.target,
        ]
        .into_iter()
        .flatten()
        {
            wanted.insert(site.blob.as_str());
        }
    }
    let mut raw = BTreeMap::new();
    if let Some(package) = package {
        for (key, data) in &package.objects {
            if indexed(key) || wanted.is_empty() {
                continue;
            }
            let digest = format!("{:x}", Sha256::digest(data));
            if wanted.remove(digest.as_str()) {
                if let Ok(text) = std::str::from_utf8(data) {
                    raw.insert(digest, text);
                }
            }
        }
    }
    let trace = fingerprint(("protocol/1", &paths));
    for p in paths.paths {
        let (id, status) = if package.is_some() {
            let result = raw
                .get(&p.generator.blob)
                .and_then(|src| super::protocol_path::verify(&p, src));
            (
                fingerprint(("static-protocol/1", trace, &p, &result)),
                if result.is_some() {
                    "static_verified"
                } else {
                    "candidate"
                },
            )
        } else {
            (fingerprint((trace, &p)), "candidate")
        };
        for (site, kind) in [
            (p.definition, "interface_contract"),
            (p.generator, "generated_call"),
        ] {
            let mut row = candidate(p.spec, site, kind, id);
            row.status = status.into();
            rows.push(row);
        }
    }
    let trace = fingerprint(("operation/1", &ops));
    for p in ops.paths {
        let (id, status) = if package.is_some() {
            use super::path_verify::{Status, verify};
            let result = verify(&p, |s| raw.get(&s.blob).copied());
            let status = match result.status {
                Status::StaticMapping => "static_verified",
                Status::Candidate => "candidate",
                Status::Excluded => "excluded",
                Status::Unknown => "unknown",
            };
            (
                fingerprint(("static-operation/1", trace, &p, result)),
                status,
            )
        } else {
            (fingerprint((trace, &p)), "candidate")
        };
        let start = rows.len();
        rows.push(candidate(
            p.generated_call.unwrap_or(p.tablegen),
            p.lowering,
            "intrinsic_mapping",
            id,
        ));
        rows.push(candidate(
            p.lowering,
            p.runtime_binding,
            "runtime_binding",
            id,
        ));
        for row in &mut rows[start..] {
            row.status = status.into();
        }
    }
    rows
}
pub mod clauses;
#[cfg(test)]
fn tasks(
    prefix: &str,
    sites: &[Site],
    receipts: Vec<clauses::Receipt>,
) -> Result<(Vec<Finding>, Vec<clauses::Receipt>), Error> {
    project(prefix, sites, receipts, None)
}
fn project(
    prefix: &str,
    sites: &[Site],
    receipts: Vec<clauses::Receipt>,
    package: Option<&Package>,
) -> Result<(Vec<Finding>, Vec<clauses::Receipt>), Error> {
    use super::read_trace::FrozenTrace;
    let mut index = Scope::new(sites);
    index.strict_grammar = prefix != LEGACY;
    let discovery = clauses::Discovery::for_version(sites, prefix);

    let mut holes = BTreeMap::<_, Vec<_>>::new();
    for h in sites.iter().filter(|s| s.kind == "grammar-placeholder") {
        let (line, name): (usize, String) =
            serde_json::from_str(&h.name).map_err(|_| Error::BadSource)?;
        holes.entry((&h.blob, line, name)).or_default().push(h);
    }
    let mut frozen = receipts.iter();
    let mut rows = Vec::new();
    for site in sites {
        let mut kind = site.kind.as_str();
        let hole = (kind == "reference")
            .then(|| holes.get(&(&site.blob, site.line, site.name.clone())))
            .flatten();
        let (target, status, digest) = if let Some(spans) = hole {
            kind = "grammar_placeholder";
            (None, "unknown", fingerprint((prefix, site, spans)))
        } else if let Some((results, r)) = index.lookup(site) {
            if matches!(&r.read,Read::Range{namespace,..} if namespace=="defined_term") {
                kind = "definition_use";
            }
            let (dest, status) = match r.outcome {
                Outcome::Unique
                    if kind == "reference"
                        && (prefix == LEGACY || results[0].path == site.path) =>
                {
                    (Some(results[0]), "verified")
                }
                Outcome::Unique => (Some(results[0]), "candidate"),
                Outcome::Collection | Outcome::Ambiguous => (None, "ambiguous"),
                _ => (None, "unknown"),
            };
            let trace = FrozenTrace::freeze(vec![r]).map_err(|_| Error::BadSource)?;
            (dest, status, trace.digest())
        } else if matches!(kind, "condition" | "exception")
            || (kind == "binding" && matches!(prefix, PREFIX | CONTEXT | PROSE | MARKED))
        {
            {
                let receipt = frozen.next().ok_or(Error::BadSource)?;
                let (dest, status) = discovery.check(site, receipt)?;
                (dest, status, fingerprint(receipt))
            }
        } else {
            continue;
        };
        rows.push(Finding {
            from: site.blob.clone(),
            line: site.line,
            to: target.map(|s| s.blob.clone()),
            target_line: target.map(|s| s.line),
            kind: kind.into(),
            status: status.into(),
            trace: digest.iter().map(|v| format!("{v:02x}")).collect(),
        });
    }
    if frozen.next().is_some() {
        return Err(Error::BadSource);
    }
    // Surface reviewed clauses before raw occurrence inventory. Preserve
    // source order within both groups for deterministic, release-bound cursors.
    rows.sort_by_key(|r| {
        !(matches!(r.kind.as_str(), "condition" | "exception" | "binding") && r.to.is_some())
    });
    if matches!(prefix, PREFIX | CONTEXT) {
        let mut extra = structural(sites, package);
        for site in sites
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "condition" | "binding" | "exception"))
        {
            if let Some((dest, trace)) = discovery.context.as_ref().and_then(|c| c.section(site)) {
                extra.push(candidate(site, dest, "list_context", trace));
            }
        }
        rows.splice(0..0, extra);
    }
    Ok((rows, receipts))
}
/// Require an independently approved package digest before calling this
/// compact projection. Full evidence replay is performed by read().
pub fn approved_findings(package: &Package) -> Result<Vec<Finding>, Error> {
    let mut objects = package.objects.iter().filter(|(id, _)| indexed(id));
    let Some((id, data)) = objects.next() else {
        return Err(Error::BadSource);
    };
    let prefix = version(id).ok_or(Error::BadSource)?;
    if objects.next().is_some()
        || *id != ObjectId::Name(format!("{prefix}{:x}", Sha256::digest(data)))
    {
        return Err(Error::BadSource);
    }
    let (format, release, _, (rows, _)): (
        String,
        String,
        serde::de::IgnoredAny,
        (Vec<Finding>, serde::de::IgnoredAny),
    ) = serde_json::from_slice(data).map_err(|_| Error::BadSource)?;
    if format != prefix || release != package.release {
        return Err(Error::BadSource);
    }
    Ok(rows)
}

#[test]
fn pinned_lowering_observations() {
    let Ok(dir) = std::env::var("TRIAI_BOUNDARY_ROOT") else {
        return;
    };
    let mut sites = vec![];
    for path in [
        "CommonAlias.h",
        "MacAlias.h",
        "CJBarrierLowering.cpp",
        "Intrinsics.td",
        "CMakeLists.txt",
        "atomic.ll",
    ] {
        let input = std::fs::read_to_string(std::path::Path::new(&dir).join(path)).unwrap();
        collect(&mut sites, "fixture", None, path.to_string(), &input);
    }
    for (path, needle) in [
        ("CommonAlias.h", "CJ_MCC_AtomicCompareAndSwapReference ->"),
        ("MacAlias.h", "_CJ_MCC_AtomicCompareAndSwapReference ->"),
        (
            "CJBarrierLowering.cpp",
            "CJ_MCC_AtomicCompareAndSwapReference",
        ),
        ("Intrinsics.td", "int_cj_atomic_compare_swap"),
        ("CMakeLists.txt", "Intrinsics.td"),
        ("atomic.ll", "CJ_MCC_CompareAndSwapReference@PLT"),
    ] {
        let hit = sites
            .iter()
            .find(|s| s.path == path && extension(&s.kind) && s.name.contains(needle))
            .unwrap_or_else(|| panic!("missing {path} {needle}"));
        eprintln!("observed {}:{} {} {}", path, hit.line, hit.kind, hit.name);
    }
    assert!(
        sites
            .iter()
            .any(|s| s.kind == "lit-xfail-condition" && s.name == "*")
    );
    assert!(!sites.iter().any(|s| s.kind == "lit-reported-result"));
}
pub mod coverage;
