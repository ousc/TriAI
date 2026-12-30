//! Scoped, unmarked prose retrieval. Never resolves a semantic edge.
use super::*;
type Domain<'a> = (&'a str, Option<&'a str>, &'a str);
fn domain(s: &Site) -> Domain<'_> {
    (&s.tree, s.slot.as_deref(), directory(&s.path))
}
fn han(c: char) -> bool {
    matches!(c, '㐀'..='鿿')
}
fn word(c: char) -> bool {
    !han(c) && (c.is_alphanumeric() || c == '_')
}
fn compound(s: &str) -> bool {
    let parts = s.split('-');
    s.contains('-')
        && parts
            .into_iter()
            .all(|p| p.len() >= 3 && p.bytes().all(|c| c.is_ascii_alphabetic()))
}
fn phrase(text: &str) -> Option<String> {
    let key = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let chinese = key.chars().all(han);
    if key.len() > 160
        || !(chinese && key.chars().count() >= 3
            || compound(&key)
            || key.contains(' ')
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | '-'))
                && key.split_whitespace().filter(|s| s.len() >= 3).count() >= 2)
    {
        return None;
    }
    Some(key)
}
#[derive(Default)]
pub(super) struct Lexicon<'a> {
    scopes: BTreeMap<Domain<'a>, BTreeMap<char, BTreeMap<String, Vec<&'a Site>>>>,
}
impl<'a> Lexicon<'a> {
    pub fn new(sites: &'a [Site]) -> Self {
        let mut out = Self::default();
        for s in sites
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "heading" | "defined_term"))
        {
            if let Some(name) = phrase(&s.name) {
                out.scopes
                    .entry(domain(s))
                    .or_default()
                    .entry(name.chars().next().unwrap())
                    .or_default()
                    .entry(name)
                    .or_default()
                    .push(s);
            }
        }
        out
    }
    pub fn search(&self, focus: &Site, mentions: &[&Site]) -> BTreeSet<&'a Site> {
        let mut hits = BTreeSet::new();
        let Some(dict) = self.scopes.get(&domain(focus)) else {
            return hits;
        };
        let raw = focus.name.trim_start();
        if raw.starts_with('|') || raw.starts_with("![") || raw.starts_with("<!--") {
            return hits;
        }
        // Normalize only complete marked compounds. Do not case-fold
        // identifiers, and retain separate locations for homonyms.
        for term in mentions.iter().filter(|s| compound(&s.name)) {
            let key = term.name.to_ascii_lowercase();
            if let Some(entries) = dict
                .get(&key.chars().next().unwrap())
                .and_then(|b| b.get(&key))
            {
                hits.extend(entries.iter().copied().filter(|s| {
                    s.kind == "heading" && (s.path != focus.path || s.line != focus.line)
                }));
            }
        }
        // Never join fragments separated by a code span or a Markdown link.
        let mut masked = String::new();
        let mut quote = None;
        for c in raw.chars() {
            if let Some(end) = quote {
                if c == end {
                    quote = None
                }
                continue;
            }
            quote = match c {
                '\x60' => Some('\x60'),
                '[' => Some(']'),
                '<' => Some('>'),
                '(' if masked.ends_with('|') => Some(')'),
                _ => None,
            };
            masked.push(if quote.is_some() { '|' } else { c });
        }
        let text = masked
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let mut until = 0;
        for (i, c) in text.char_indices() {
            if i < until || (word(c) && text[..i].chars().next_back().is_some_and(word)) {
                continue;
            }
            let Some(bucket) = dict.get(&c) else { continue };
            // Keep all destinations of the longest phrase. Locality alone does not
            // disambiguate competing headings in the same document collection.
            let Some((key, targets)) = bucket
                .iter()
                .filter(|(key, _)| {
                    let Some(rest) = text[i..].strip_prefix(key.as_str()) else {
                        return false;
                    };
                    if han(c) && key.chars().count() == 3 {
                        return i == 0
                            && ["语法", "是", "必须", "只能", "不能", "允许", "规则"]
                                .iter()
                                .any(|t| rest.starts_with(t));
                    }
                    han(c) || !rest.chars().next().is_some_and(word)
                })
                .max_by_key(|(key, _)| key.len())
            else {
                continue;
            };
            until = i + key.len();
            hits.extend(
                targets
                    .iter()
                    .copied()
                    .filter(|s| s.path != focus.path || s.line != focus.line),
            );
        }
        // Bilingual Markdown can repeat an identical heading at one span.
        let mut locations = BTreeSet::new();
        hits.retain(|s| locations.insert((&s.path, s.line, &s.kind, &s.name)));
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clauses::{Agent, Decision, Discovery, Local};
    #[test]
    fn prose_preserves_ambiguity_boundaries_and_old_receipts() {
        let mut sites = vec![];
        for (path, txt) in [
            ("docs/rule.md", "If a deferred action fails, it must stop."),
            ("docs/a.md", "## Deferred Action"),
            ("docs/b.md", "## Deferred Action"),
            ("other/c.md", "## Deferred Action"),
        ] {
            collect(&mut sites, "t", None, path.to_owned(), txt)
        }
        sites.sort();
        let f = sites.iter().find(|s| s.kind == "condition").unwrap();
        let old = Discovery::for_version(&sites, MARKED).discover(f).unwrap();
        assert!(old.choices.is_empty());
        let now = Discovery::new(&sites).discover(f).unwrap();
        assert_eq!(now.choices.len(), 2);
        assert_ne!(old.input, now.input);
        let mut only = sites.clone();
        only.retain(|s| s.path != "docs/b.md");
        let f = only.iter().find(|s| s.kind == "condition").unwrap();
        let one = Discovery::new(&only).discover(f).unwrap();
        assert_eq!(one.choices.len(), 1);
        assert_ne!(one.input, now.input);
        assert_eq!(Local.decide(&one), Decision::Abstain);
        let index = Lexicon::new(&only);
        for name in [
            "If deferred actions fail",
            "If undeferred action fails",
            "If [link](deferred action)",
            "| deferred action |",
        ] {
            let mut negative = f.clone();
            negative.name = name.into();
            assert!(index.search(&negative, &[]).is_empty());
        }
        let mut other = f.clone();
        other.slot = Some("dependency".into());
        assert!(index.search(&other, &[]).is_empty());
    }
}
