//! Coverage of independently enumerated source occurrences, not recall or
//! semantic precision. Inputs must come from the same approved inventory.
//! A chapter is a source file at a specific tree and mount, never a basename.
use super::{
    Finding, Site,
    clauses::{Decision, Receipt},
    fingerprint,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub sites: usize,
    pub inventory_only: usize,
    pub pending: usize,
    pub verified: usize,
    pub candidate: usize,
    pub ambiguous: usize,
    pub unknown: usize,
    pub reasons: BTreeMap<String, usize>,
}

impl Counts {
    fn add(&mut self, status: &str, reason: &str, n: usize) {
        self.sites += n;
        match status {
            "inventory_only" => self.inventory_only += n,
            "verified" => self.verified += n,
            "candidate" => self.candidate += n,
            "ambiguous" => self.ambiguous += n,
            "unknown" => self.unknown += n,
            _ => self.pending += n,
        }
        if !reason.is_empty() {
            *self.reasons.entry(reason.to_owned()).or_default() += n;
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Chapter {
    pub tree: String,
    pub slot: Option<String>,
    pub path: String,
    pub total: Counts,
    pub by_kind: BTreeMap<String, Counts>,
}

#[derive(Debug, Default, Serialize)]
pub struct RuleCounts {
    pub sites: usize,
    pub no_choices: usize,
    pub truncated: usize,
    pub empty_truncated: usize,
    pub channels: BTreeMap<String, usize>,
    pub exclusive_channels: BTreeMap<String, usize>,
    pub selected: usize,
    pub abstained: usize,
    pub unavailable: usize,
    pub invalid: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    /// Only populated by audit after replay against the package source bytes.
    pub rules: BTreeMap<String, RuleCounts>,
    pub total: Counts,
    pub by_kind: BTreeMap<String, Counts>,
    pub by_chapter: Vec<Chapter>,
    /// Each path can yield two query rows. Count a trace once here.
    pub paths_by_status: BTreeMap<String, usize>,
    /// Admission recommendations, independent of model decisions and lookup density.
    pub dispatch: BTreeMap<String, BTreeMap<String, usize>>,
    pub structural_by_status: BTreeMap<String, BTreeMap<String, usize>>,
    pub structural_candidates: BTreeMap<String, usize>,
    pub unmatched_findings: usize,
}

impl Report {
    fn add(&mut self, chapter: usize, kind: &str, status: &str, reason: &str, n: usize) {
        if n == 0 {
            return;
        }
        let target = &mut self.by_chapter[chapter];
        target.total.add(status, reason, n);
        self.total.add(status, reason, n);
        for counts in [&mut target.by_kind, &mut self.by_kind] {
            counts
                .entry(kind.to_owned())
                .or_default()
                .add(status, reason, n);
        }
    }
}

fn classify(f: &Finding, decision: Option<&Decision>) -> (&'static str, &'static str) {
    let target = f.to.is_some() && f.target_line.is_some_and(|l| l > 0);
    let missing = f.to.is_none() && f.target_line.is_none();
    if !target && !missing {
        return ("pending", "incomplete_target");
    }
    match f.status.as_str() {
        "verified" if target => ("verified", ""),
        "candidate" if target => ("candidate", "needs_review"),
        "ambiguous" => ("ambiguous", "multiple_targets"),
        "unknown" if missing => (
            "unknown",
            match f.kind.as_str() {
                "grammar_placeholder" => "grammar_placeholder",
                "reference" => "production_not_found",
                "definition_use" => "definition_not_found",
                "term" => "heading_not_found",
                "condition" | "exception" | "binding" => match decision {
                    Some(Decision::Unavailable) => "agent_unavailable",
                    Some(Decision::Invalid) => "invalid_response",
                    // Empty choice sets are also recorded as Abstain.
                    Some(Decision::Abstain) => "abstained_or_no_choices",
                    _ => "subject_unresolved",
                },
                _ => "unresolved",
            },
        ),
        _ => ("pending", "inconsistent_finding"),
    }
}

/// Reconstruct the denominator from the authorized source bytes, then check
/// frozen decisions and their read traces without contacting a model.
pub fn audit(package: &super::Package) -> Result<Report, super::Error> {
    let sites = super::read(package)?;
    let Some((id, bytes)) = package.objects.iter().find(|(id, _)| super::indexed(id)) else {
        return Ok(Report::default());
    };
    let rows=super::approved_findings(package)?;
    let (receipts,_)=super::joint::receipts(id,bytes)?;
    let version=match super::version(id){
        Some(super::joint::JOINT|super::joint::REVIEWED)=>Some(super::CHECKED),
        v=>v,
    };
    let mut report = summarize_with_receipts(&sites, &rows, &receipts);
    if matches!(
        version,
        Some(super::CHECKED | super::PREFIX | super::CONTEXT | super::PROSE | super::MARKED)
    ) {
        // Count obligations before discovery. Empty lookups also have an
        // Abstain receipt but never consumed a model turn.
        let discovery = super::clauses::Discovery::for_version(
            &sites,
            match version.unwrap() {
                super::CHECKED => super::PREFIX,
                v => v,
            },
        );
        let mut decisions = receipts.iter();
        for s in &sites {
            if !matches!(s.kind.as_str(), "condition" | "exception" | "binding") {
                continue;
            }
            let t = discovery.discover(s)?;
            if version == Some(super::CHECKED) {
                use super::clauses::Disposition::*;
                let review = t.review();
                let group = match review.disposition {
                    Review => "review",
                    Excluded => "excluded",
                    Unknown => "unknown",
                    Navigation => "navigation",
                };
                *report
                    .dispatch
                    .entry(group.into())
                    .or_default()
                    .entry(review.reason.into())
                    .or_default() += 1;
            }
            let r = decisions
                .next()
                .filter(|r| r.input == t.input && r.trace == t.trace)
                .ok_or(super::Error::BadSource)?;
            let counts = report.rules.entry(t.rule.into()).or_default();
            counts.sites += 1;
            if let Some(rank) = &t.ranking {
                counts.truncated += usize::from(rank.truncated);
                counts.empty_truncated += usize::from(rank.truncated && t.choices.is_empty());
                let channels = rank
                    .scores
                    .iter()
                    .take(t.choices.len())
                    .map(|(name, _)| name)
                    .collect::<std::collections::BTreeSet<_>>();
                for name in &channels {
                    *counts.channels.entry((*name).clone()).or_default() += 1;
                    if channels.len() == 1 {
                        *counts
                            .exclusive_channels
                            .entry((*name).clone())
                            .or_default() += 1;
                    }
                }
            }
            match r.decision {
                Decision::Abstain if t.choices.is_empty() => counts.no_choices += 1,
                Decision::Abstain => counts.abstained += 1,
                Decision::Select(_) => counts.selected += 1,
                Decision::Invalid => counts.invalid += 1,
                Decision::Unavailable => counts.unavailable += 1,
            }
        }
        if decisions.next().is_some() {
            return Err(super::Error::BadSource);
        }
    }
    if report.total.sites != sites.len()
        || report
            .by_chapter
            .iter()
            .map(|c| c.total.sites)
            .sum::<usize>()
            != sites.len()
    {
        return Err(super::Error::BadSource);
    }
    Ok(report)
}

pub fn summarize(sites: &[Site], findings: &[Finding]) -> Report {
    summarize_with_receipts(sites, findings, &[])
}

pub fn summarize_with_receipts(
    sites: &[Site],
    findings: &[Finding],
    receipts: &[Receipt],
) -> Report {
    let decisions: BTreeMap<_, _> = receipts
        .iter()
        .map(|r| {
            let digest: String = fingerprint(r).iter().map(|b| format!("{b:02x}")).collect();
            (digest, &r.decision)
        })
        .collect();
    let mut report = Report::default();
    let mut chapters = BTreeMap::new();
    for s in sites {
        chapters.insert((&s.tree, &s.slot, &s.path), 0);
    }
    for ((tree, slot, path), index) in &mut chapters {
        *index = report.by_chapter.len();
        report.by_chapter.push(Chapter {
            tree: (*tree).clone(),
            slot: (*slot).clone(),
            path: (*path).clone(),
            ..Chapter::default()
        });
    }
    // Finding lacks occurrence and mount. Aggregate repeated tokens on one
    // line without a Cartesian join. Never guess which identical file an
    // unmatched row refers to when its bytes occur in multiple chapters.
    let mut groups = BTreeMap::<_, BTreeMap<usize, usize>>::new();
    for s in sites {
        let chapter = chapters[&(&s.tree, &s.slot, &s.path)];
        match s.kind.as_str() {
            "prose-anchor" => continue,
            "term" | "reference" | "condition" | "exception" | "binding" => {
                *groups
                    .entry((s.blob.as_str(), s.line, s.kind.as_str()))
                    .or_default()
                    .entry(chapter)
                    .or_default() += 1;
            }
            "grammar-gap" => report.add(chapter, &s.kind, "pending", "unsupported_grammar", 1),
            _ => report.add(chapter, &s.kind, "inventory_only", "", 1),
        }
    }
    let mut rows = BTreeMap::<_, Vec<_>>::new();
    let mut traces = std::collections::BTreeSet::new();
    for f in findings {
        if matches!(
            f.kind.as_str(),
            "interface_contract"
                | "generated_call"
                | "intrinsic_mapping"
                | "runtime_binding"
                | "diagnostic_guard" | "exception_guard" | "clause_implementation"
                | "api_declaration" | "compiler_option" | "list_context"
        ) {
            if f.kind != "list_context" && traces.insert(&f.trace) {
                *report.paths_by_status.entry(f.status.clone()).or_default() += 1;
            }
            *report
                .structural_by_status
                .entry(f.kind.clone())
                .or_default()
                .entry(f.status.clone())
                .or_default() += 1;
            if f.status != "candidate" {
                continue;
            }
            *report
                .structural_candidates
                .entry(f.kind.clone())
                .or_default() += 1;
            continue;
        }
        let kind = match f.kind.as_str() {
            "definition_use" => "term",
            "grammar_placeholder" => "reference",
            name => name,
        };
        rows.entry((f.from.as_str(), f.line, kind))
            .or_default()
            .push(f);
    }
    for (key, group) in groups {
        let hits = rows.remove(&key).unwrap_or_default();
        let mut outcomes = BTreeMap::<_, usize>::new();
        for f in &hits {
            *outcomes
                .entry(classify(f, decisions.get(&f.trace).copied()))
                .or_default() += 1;
        }
        let expected: usize = group.values().sum();
        let count = hits.len();
        if count > expected
            || (group.len() > 1 && count > 0 && (outcomes.len() != 1 || count != expected))
        {
            report.unmatched_findings += count;
            let reason = if count > expected {
                "excess_findings"
            } else {
                "indistinguishable_sources"
            };
            for (chapter, n) in group {
                report.add(chapter, key.2, "pending", reason, n);
            }
            continue;
        }
        for (chapter, n) in group {
            if count == 0 {
                report.add(chapter, key.2, "pending", "no_finding", n);
            } else if outcomes.len() == 1 && count == expected {
                let (&(status, reason), _) = outcomes.first_key_value().unwrap();
                report.add(chapter, key.2, status, reason, n);
            } else {
                for (&(status, reason), &m) in &outcomes {
                    report.add(chapter, key.2, status, reason, m);
                }
                report.add(chapter, key.2, "pending", "no_finding", n - count);
            }
        }
    }
    report.unmatched_findings += rows.values().map(Vec::len).sum::<usize>();
    report
}

#[cfg(test)]
mod tests {
    use super::super::{
        PREFIX,
        clauses::{Discovery, Local},
        collect, tasks,
    };
    use super::*;

    fn check(c: &Counts) {
        assert_eq!(
            c.sites,
            c.inventory_only + c.pending + c.verified + c.candidate + c.ambiguous + c.unknown
        );
        assert_eq!(
            c.reasons.values().sum::<usize>(),
            c.sites - c.verified - c.inventory_only
        );
    }

    #[test]
    fn repeated_terms_and_missing_results_preserve_denominator() {
        let mut sites = vec![];
        collect(&mut sites, "tree", None, "rules.md".into(), "`a` and `a`.");
        sites.sort(); // Scope::lookup requires the same order as derive().
        assert_eq!(sites.iter().filter(|s| s.kind == "term").count(), 2);
        let (mut rows, _) = tasks(PREFIX, &sites, vec![]).unwrap();
        rows.pop().unwrap();
        let report = summarize(&sites, &rows);
        check(&report.total);
        assert_eq!(report.by_kind["term"].unknown, 1);
        assert_eq!(report.by_kind["term"].pending, 1);
    }

    #[test]
    #[ignore = "Set TRIAI_SPEC_DOCS to a checkout's docs directory"]
    fn real_chapter_coverage() {
        use std::{env, fs};
        let dir = env::var("TRIAI_SPEC_DOCS").expect("TRIAI_SPEC_DOCS");
        let mut sites = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let file = entry.unwrap();
            if !file.file_type().unwrap().is_file() {
                continue;
            }
            let path = file.file_name().into_string().unwrap();
            if !path.ends_with(".md") {
                continue;
            }
            collect(
                &mut sites,
                "corpus",
                None,
                path,
                &fs::read_to_string(file.path()).unwrap(),
            );
        }
        sites.sort();
        assert!(!sites.is_empty());
        let receipts = Discovery::new(&sites)
            .run(&mut Local, &BTreeMap::new())
            .unwrap();
        let (findings, receipts) = tasks(PREFIX, &sites, receipts).unwrap();
        let report = summarize_with_receipts(&sites, &findings, &receipts);
        check(&report.total);
        assert_eq!(report.total.sites, sites.len());
        assert_eq!(report.unmatched_findings, 0);
        assert_eq!(
            report
                .by_chapter
                .iter()
                .map(|c| c.total.sites)
                .sum::<usize>(),
            sites.len()
        );
        for c in &report.by_chapter {
            check(&c.total);
            for kind in c.by_kind.values() {
                check(kind)
            }
        }
        println!("{}", serde_json::to_string(&report).unwrap());
    }
}
