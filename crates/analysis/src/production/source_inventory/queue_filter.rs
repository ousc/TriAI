//! Recommendation for the dispatch queue only. Never used by retrieval,
//! trace hashing, cached decision lookup, or frozen receipt replay.
use super::{Discovery, Error, Site, Task, context};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Unknown,
    Excluded,
    Navigation,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Review {
    pub disposition: Disposition,
    pub reason: &'static str,
}

impl Review {
    fn new(disposition: Disposition, reason: &'static str) -> Self {
        Self {
            disposition,
            reason,
        }
    }
    pub fn reviewable(self) -> bool {
        self.disposition == Disposition::Review
    }
}

fn introduction(text: &str) -> bool {
    // An example introduction on its own is not a governing rule. Keep
    // sentences that state a rule followed by an example in the queue.
    [
        "下面的例子",
        "下面的示例",
        "以下示例",
        "下例",
        "the following example",
        "this example",
        "the example below",
    ]
    .iter()
    .any(|p| text.starts_with(p))
        || (text.starts_with("说明") && text.trim_end_matches([':', '：']).ends_with("示例"))
}

fn link_only(text: &str) -> bool {
    let body = text.trim_start_matches(['-', '*', '+', ' ']);
    body.starts_with('[')
        && body
            .split_once("](")
            .is_some_and(|(_, url)| url.strip_suffix(')').is_some_and(|u| !u.contains(')')))
}

impl Task<'_> {
    /// Admission requires a reason to compare two passages. A source line
    /// that states a complete rule may still have useful navigation links.
    pub fn review(&self) -> Review {
        use Disposition::{Excluded, Navigation, Unknown};
        let text = self.focus.name.trim().to_ascii_lowercase();
        let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
        if link_only(&text) || text.starts_with("![") {
            return Review::new(Excluded, "standalone_link");
        }
        if introduction(&text)
            && !has(&[
                "必须",
                "禁止",
                "不得",
                "不能",
                "不允许",
                "must ",
                "shall ",
                "](",
            ])
        {
            return Review::new(Excluded, "illustration_only");
        }
        let ranked = |channel: &str| {
            self.ranking.as_ref().is_some_and(|r| {
                r.scores
                    .iter()
                    .take(self.choices.len())
                    .any(|(k, _)| k == channel)
            })
        };
        if self.choices.is_empty() {
            return Review::new(
                Unknown,
                if self
                    .ranking
                    .as_ref()
                    .is_some_and(|r| r.truncated || !r.cuts.is_empty())
                {
                    "retrieval_incomplete"
                } else {
                    "no_target"
                },
            );
        }
        // A heading match on the original marked-term path may itself be
        // the linked destination (in which case discover keeps the old id).
        let exact_link = if text.contains("](") {
            let mut titles = BTreeMap::<&str, BTreeMap<usize, Vec<&Site>>>::new();
            for &s in &self.choices {
                if s.kind == "heading" {
                    titles
                        .entry(&s.path)
                        .or_default()
                        .entry(s.line)
                        .or_default()
                        .push(s);
                }
            }
            !super::super::link_target::targets(self.focus, &titles).is_empty()
        } else {
            false
        };
        if self.rule == "s14.link/1" || ranked("link") || exact_link {
            return Review::new(Disposition::Review, "explicit_reference");
        }
        if self
            .ranking
            .as_ref()
            .is_some_and(|r| r.truncated || !r.cuts.is_empty())
        {
            return Review::new(Unknown, "retrieval_incomplete");
        }
        let cross_reference = has(&[
            "根据",
            "见上",
            "参见",
            "详见",
            "按照",
            "取决于",
            "不适用于",
            "除外",
            "例外",
            "与其相反",
            "不同于",
            "不同，",
            "同样适用",
            "unlike ",
            "according to ",
            "as defined",
            "as specified",
            "except ",
            "does not apply",
            "in contrast",
            "subject to ",
            "depends on ",
        ]);
        if ranked("quoted") && cross_reference {
            return Review::new(Disposition::Review, "qualified_quotation");
        }
        if ranked("contrast") && cross_reference {
            return Review::new(Disposition::Review, "explicit_comparison");
        }
        let list = context::list(&text);
        let ellipsis = has(&[
            "上述",
            "以下",
            "该规则",
            "这种情况",
            "这些条件",
            "the above",
            "the following",
            "these rules",
            "such cases",
            "as follows",
        ]);
        if self.choices.iter().enumerate().any(|(i, c)| {
            let bodies = self.definitions.get(i).is_some_and(|d| !d.is_empty());
            let scope = self
                .ranking
                .as_ref()
                .and_then(|r| r.scores.get(i))
                .is_some_and(|(k, _)| k == "list");
            let repeated_subject = list
                && c.kind == "heading"
                && c.name.split_whitespace().count() > 1
                && text.matches(&c.name.to_ascii_lowercase()).take(2).count() == 2;
            (scope || repeated_subject)
                && c.path == self.focus.path
                && c.line < self.focus.line
                && (repeated_subject
                    || list && (bodies || has(&["当且仅当", "if and only if"]))
                    || ellipsis && !has(&["示例", "举例", "例如", "example"]))
        }) {
            return Review::new(Disposition::Review, "structural_scope");
        }
        // Marked identifiers or defined expressions need a *specific*
        // anchor. A one-letter metavariable, generic word in a heading or
        // an unmarked lexical overlap alone never warrants model review.
        let marked = self.choices.iter().enumerate().any(|(i, c)| {
            let name = c.name.trim().to_ascii_lowercase();
            let exact = self.focus.name.contains(&format!("`{}`", c.name))
                || self.focus.name.contains(&format!("**{}**", c.name));
            let defined =
                c.kind == "defined_term" && self.definitions.get(i).is_some_and(|d| !d.is_empty());
            name.chars().count() >= 2
                && ((defined && (exact || cross_reference))
                    || (exact
                        && (list || has(&["if ", "unless ", "when ", "若", "如果"]))
                        && c.kind == "heading"
                        && c.path == self.focus.path
                        && c.line < self.focus.line))
        });
        if marked {
            return Review::new(Disposition::Review, "scoped_marked_subject");
        }
        Review::new(
            Navigation,
            if ranked("contrast") {
                "similar_passage"
            } else if ranked("list") {
                "section_only"
            } else {
                "lexical_overlap"
            },
        )
    }
}

impl<'a> Discovery<'a> {
    /// Unlike pending(), includes rows with no candidate. The original
    /// occurrence key and a machine-readable reason make exclusions auditable.
    pub fn reviews(&self) -> impl Iterator<Item = Result<(&'a Site, Review), Error>> + '_ {
        self.scope
            .sites
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "condition" | "binding" | "exception"))
            .map(|s| self.discover(s).map(|t| (s, t.review())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn site(kind: &str, line: usize, name: &str) -> Site {
        Site {
            tree: "one".into(),
            slot: None,
            path: "protocol.md".into(),
            blob: "digest".into(),
            line,
            kind: kind.into(),
            name: name.into(),
            occurrence: line,
            rule_text: None,
        }
    }

    #[test]
    fn exclusions_are_not_negative_facts_and_missing_evidence_is_unknown() {
        let mut sites = vec![
            site("binding", 1, "- [Names](#names)"),
            site("binding", 2, "下面的例子展示了两个声明的可见性。"),
            site("condition", 3, "If something is absent, stop."),
        ];
        sites.sort();
        let d = Discovery::new(&sites);
        let outcomes = d
            .reviews()
            .map(|v| v.unwrap().1.disposition)
            .collect::<Vec<_>>();
        assert_eq!(
            outcomes,
            [
                Disposition::Excluded,
                Disposition::Excluded,
                Disposition::Unknown
            ]
        );
    }

    #[test]
    fn bare_heading_survives_for_navigation_without_changing_identity() {
        let mut sites = vec![
            site("heading", 1, "Buffer"),
            site("term", 2, "Buffer"),
            site("condition", 2, "A `Buffer` stores immutable bytes."),
            site("term", 3, "Buffer"),
            site("condition", 3, "If `Buffer` is absent, fail."),
        ];
        sites.sort();
        let d = Discovery::new(&sites);
        let mut requests = d.pending().map(Result::unwrap);
        let nav = requests.next().unwrap();
        assert_eq!(nav.review.disposition, Disposition::Navigation);
        assert!(!nav.reviewable);
        assert_eq!(nav.choices[0].line, 1);
        let original = d.discover(nav.focus).unwrap();
        assert_eq!(super::super::hex(original.input), nav.input);
        assert_eq!(super::super::hex(original.decision_key()), nav.decision_key);
        assert!(serde_json::to_value(&nav).unwrap().get("review").is_none());
        assert!(requests.next().unwrap().reviewable);
    }

    #[test]
    fn similarity_needs_a_real_dependency_and_truncation_remains_unknown() {
        let mut sites = vec![site(
            "condition",
            2,
            "When resolution fails an error is reported.",
        )];
        sites.sort();
        let d = Discovery::new(&sites);
        let other = site(
            "condition",
            1,
            "When resolution fails a warning is reported.",
        );
        let mut task = d.discover(&sites[0]).unwrap();
        task.choices = vec![&other];
        task.definitions = vec![vec![]];
        task.ranking = Some(context::Ranking {
            scores: vec![("contrast".into(), 25)],
            ..Default::default()
        });
        assert_eq!(task.review().disposition, Disposition::Navigation);
        let qualified = site(
            "condition",
            3,
            "Unlike the prior check, this check also rejects an empty key.",
        );
        task.focus = &qualified;
        assert!(task.review().reviewable());
        task.ranking.as_mut().unwrap().truncated = true;
        assert_eq!(task.review().disposition, Disposition::Unknown);
    }
}
