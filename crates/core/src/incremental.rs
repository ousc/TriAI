//! Table-level invalidation for a single validated parent → child transition.
//! A cache hit preserves membership only. Always attach honey from the child
//! release, even if its facts are identical. The publisher checks lineage,
//! source coverage and approvals separately, before making the child visible.

use crate::package::{Error, Nat, Row, validate_base};
use crate::plan::Plan;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// Input after aggregating contributions from **all** live sources.
/// Losing one of two sources for a row must not generate a removal.
#[derive(Debug)]
pub struct Patch {
    pub ids: Vec<Nat>,
    pub remove: Vec<Row>,
    pub insert: Vec<Row>,
}

/// The finite core projection. No release pointer or archived bytes live here.
#[derive(Debug, PartialEq, Eq)]
pub struct Projection {
    ids: Vec<Nat>,
    rows: Vec<Row>,
}

impl Projection {
    pub fn new(ids: Vec<Nat>, mut rows: Vec<Row>) -> Result<Self, Error> {
        if ids.windows(2).any(|w| w[0] >= w[1]) {
            return Err(Error::InvalidBase);
        }
        rows.sort_unstable();
        rows.dedup();
        validate_base(&ids, &rows)?;
        Ok(Self { ids, rows })
    }

    pub fn ids(&self) -> &[Nat] {
        &self.ids
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Match System.applyPatch on membership. The parent stays untouched on
    /// failure. In particular, validate keys *after* deleting replaced rows.
    pub fn apply(&self, patch: Patch) -> Result<(Self, Changes), Error> {
        // System.dirty includes even no-op deletes and delete + reinsert.
        let dirty = patch
            .remove
            .iter()
            .chain(&patch.insert)
            .map(|(table, _)| table.clone())
            .collect();
        let changes = Changes {
            dirty,
            domain_changed: self.ids != patch.ids,
        };
        let removed: BTreeSet<_> = patch.remove.into_iter().collect();
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .filter(|row| !removed.contains(*row))
            .cloned()
            .collect();
        rows.extend(patch.insert);
        Ok((Self::new(patch.ids, rows)?, changes))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Changes {
    dirty: BTreeSet<String>,
    domain_changed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Recompute,
    ReuseAnswerRefreshHoney,
}

impl Changes {
    pub fn dirty(&self) -> &BTreeSet<String> {
        &self.dirty
    }

    /// Use only for the same canonical query and authorization context.
    /// Pass None to force full evaluation or if the rule fingerprints are unknown.
    pub fn decision(&self, reads: &Footprint, rule_fingerprints: Option<(&str, &str)>) -> Decision {
        if matches!(rule_fingerprints, Some((old, new)) if !old.trim().is_empty() && old == new)
            && !self.domain_changed
            && !reads.0.iter().any(|table| self.dirty.contains(*table))
        {
            Decision::ReuseAnswerRefreshHoney
        } else {
            Decision::Recompute
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Footprint(BTreeSet<&'static str>);

impl Footprint {
    /// Supply every syntactic atom (Question::atoms), never just executed scans.
    /// Both branches contribute even under short circuiting, absent keeps its
    /// operand's reads, and witness changes only arguments, never atom names.
    /// Valid domains contain 0 and 1, so folding each witness body once yields
    /// the same table set as taking the union over all its instantiations.
    pub fn from_atoms<'a>(atoms: impl IntoIterator<Item = &'a str>) -> Result<Self, &'static str> {
        static PLAN: LazyLock<Result<Plan, String>> = LazyLock::new(Plan::embedded);
        let plan = PLAN.as_ref().map_err(|_| "invalid embedded plan")?;
        let mut reads = BTreeSet::new();
        for name in atoms {
            let rule = plan
                .rule(name)
                .filter(|_| name.starts_with('R'))
                .ok_or("unknown public atom")?;
            reads.extend(rule.reads.iter().map(String::as_str));
        }
        if reads.is_empty() {
            return Err("missing atom dependencies");
        }
        Ok(Self(reads))
    }

    pub fn tables(&self) -> &BTreeSet<&'static str> {
        &self.0
    }
}

use crate::package::{EvidenceVerifier, History, Package};
pub mod contributions;
pub mod impact;
pub mod join;
pub mod rederive;
pub mod strata;
use contributions::Contributions;

/// A plan for an unpublished successor. The caller supplies the trusted parent
/// read under the same release lease as the history. This value cannot commit.
#[derive(Debug)]
pub struct CommitPlan {
    next: Package,
    sources: Contributions,
    changes: Changes,
    patch: Patch,
    old_rules: String,
    new_rules: String,
    force_full: bool,
}

impl CommitPlan {
    /// Missing domain, incomplete rows and invalid provenance are errors. Even a
    /// successful preview must be rechecked at the publication boundary.
    pub fn prepare(
        history: &History,
        parent: &Package,
        input: &[u8],
        rules: (&str, &str),
        force_full: bool,
        verifier: &dyn EvidenceVerifier,
    ) -> Result<Self, Error> {
        if history.head() != Some(&parent.release) {
            return Err(Error::StaleParent);
        }
        let next = history.preview(input, Some(verifier))?;
        // A missing optimization fingerprint prevents reuse. The publisher
        // still independently enforces its own release/rule admission policy.
        let (sources, patch) = Contributions::between(parent, &next);
        let changes = Changes {
            dirty: patch
                .remove
                .iter()
                .chain(&patch.insert)
                .map(|r| r.0.clone())
                .collect(),
            domain_changed: parent.ids != next.ids,
        };
        Ok(Self {
            next,
            sources,
            changes,
            patch,
            old_rules: rules.0.into(),
            new_rules: rules.1.into(),
            force_full,
        })
    }

    pub fn contributions(&self) -> &Contributions {
        &self.sources
    }
    pub fn candidate(&self) -> &Package {
        &self.next
    }
    pub fn patch(&self) -> &Patch {
        &self.patch
    }
    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    /// Only for the same canonical query, context and authorization.
    pub fn decision(&self, reads: &Footprint) -> Decision {
        self.changes.decision(
            reads,
            (!self.force_full).then_some((&self.old_rules, &self.new_rules)),
        )
    }
}

pub mod reuse;
