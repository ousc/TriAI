//! Structural navigation hints, never proof of implementation or execution.
//! Index only documented declarations and option registrations. An unqualified
//! name with multiple declaration sites cannot bind to an arbitrary receiver.
use super::{BTreeMap, BTreeSet, Endpoint, Proposal};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

pub const GUIDE_RULE: &str = "s14.guide/1";
#[derive(Default)]
pub struct GuideIndex {
    docs: BTreeMap<(&'static str, String), BTreeMap<Endpoint, String>>,
    hits: BTreeMap<(&'static str, String), Option<(Endpoint, String)>>,
}

fn option(s: &str) -> Option<&str> {
    let key = s.split(['=', ' ', '\t']).next()?;
    let name = key.strip_prefix("--")?;
    (name.len() >= 3
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then_some(key)
}

fn signature(text: &str) -> Option<String> {
    let (mods, tail) = text.split_once("func ")?;
    if !mods.split_whitespace().all(|s| {
        matches!(
            s,
            "public"
                | "open"
                | "static"
                | "abstract"
                | "override"
                | "mut"
                | "operator"
                | "unsafe"
                | "const"
                | "protected"
        )
    }) {
        return None;
    }
    let (name, args) = tail.split_once('(')?;
    let (_, result) = args.rsplit_once(')')?;
    if !result.trim_start().starts_with(':')
        || result.trim().len() < 2
        || name.trim().is_empty()
        || !name
            .trim()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    // Keep argument names, types and result. Never erase token boundaries.
    Some(
        tail.trim_end_matches(';')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn anchor(e: &Endpoint, line: usize) -> Endpoint {
    Endpoint {
        start: line,
        end: line,
        ..e.clone()
    }
}

impl GuideIndex {
    pub fn observe_doc(&mut self, e: &Endpoint, text: &str) {
        if !text.contains('`') {
            return;
        }
        let mut links = 0usize;
        let mut offset = 0;
        let mut line = 1;
        for (event, range) in Parser::new(text).into_offset_iter() {
            match event {
                Event::Start(Tag::Link { .. } | Tag::Image { .. }) => links += 1,
                Event::End(TagEnd::Link | TagEnd::Image) => links = links.saturating_sub(1),
                Event::Code(value)
                    if links == 0 && value.len() <= 512 && !text[range.clone()].contains('\n') =>
                {
                    let key = if let Some(key) = option(&value) {
                        ("编译选项", key.to_owned())
                    } else if let Some(key) = signature(&value) {
                        ("API 声明", key)
                    } else {
                        continue;
                    };
                    line += text[offset..range.start]
                        .bytes()
                        .filter(|b| *b == b'\n')
                        .count();
                    offset = range.start;
                    let left = text[..offset].rfind('\n').map_or(0, |i| i + 1);
                    let right = text[offset..].find('\n').map_or(text.len(), |i| i + offset);
                    if right - left <= 4096 {
                        self.docs
                            .entry(key)
                            .or_default()
                            .insert(anchor(e, line), text[left..right].trim_end().to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    pub fn observe_source(&mut self, e: &Endpoint, text: &str) {
        if self.docs.is_empty() {
            return;
        }
        let cj = e.path.ends_with(".cj");
        if !text.contains(if cj { "func " } else { "--" }) {
            return;
        }
        let mut block = false;
        for (n, line) in text.lines().enumerate() {
            let s = line.trim();
            if block {
                block = !s.contains("*/");
                continue;
            }
            if s.starts_with("/*") {
                block = !s.contains("*/");
                continue;
            }
            if s.len() > 4096 || s.starts_with("//") {
                continue;
            }
            let key = if cj {
                let Some(sig) = signature(s.split('{').next().unwrap_or("")) else {
                    continue;
                };
                ("API 声明", sig)
            } else {
                // X-macro option tables: a literal flag followed by an identifier
                // and a registration category, not a diagnostic string.
                let Some((mac, tail)) = s.split_once('(') else {
                    continue;
                };
                if !matches!(
                    mac.trim(),
                    "OPTION" | "FLAG" | "LONG_OPTION" | "DEFINE_OPTION"
                ) {
                    continue;
                }
                let mut fields = tail.split(',').map(str::trim);
                let Some(flag) = fields
                    .next()
                    .and_then(|v| v.strip_prefix('"'))
                    .and_then(|v| v.strip_suffix('"'))
                else {
                    continue;
                };
                if option(flag) != Some(flag)
                    || !fields.next().is_some_and(|v| {
                        !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    })
                    || fields.next().is_none()
                {
                    continue;
                }
                ("编译选项", flag.to_owned())
            };
            if self.docs.contains_key(&key) {
                self.hits
                    .entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| Some((anchor(e, n + 1), line.to_owned())));
            }
        }
    }
    pub fn finish(self) -> Vec<(Proposal, String, String)> {
        // A generic switch such as --help occurs in unrelated tools. Require
        // independent corroboration by the option vocabulary of the same file
        // and registration table. This narrows retrieval, not proof of binding.
        let mut vocab = BTreeMap::new();
        let mut matches = BTreeMap::new();
        let mut locations = BTreeMap::new();
        for (key, rows) in &self.docs {
            if key.0 != "编译选项" {
                continue;
            }
            if let Some(Some((table, _))) = self.hits.get(key) {
                for occurrence in rows.keys() {
                    locations
                        .entry((anchor(occurrence, 1), anchor(table, 1)))
                        .or_insert_with(BTreeSet::new)
                        .insert((occurrence.start, key.1.clone()));
                }
            }
            for doc in rows.keys().map(|v| anchor(v, 1)).collect::<BTreeSet<_>>() {
                *vocab.entry(doc.clone()).or_insert(0usize) += 1;
                if let Some(Some((table, _))) = self.hits.get(key) {
                    let (shared, specific) = matches
                        .entry((doc, anchor(table, 1)))
                        .or_insert((0usize, false));
                    *shared += 1;
                    *specific |= key.1[2..].contains(['-', '_']);
                }
            }
        }
        let mut out = BTreeSet::new();
        for (key, rows) in self.docs {
            let Some(Some((to, target))) = self.hits.get(&key) else {
                continue;
            };
            for (from, source) in rows {
                if key.0 == "编译选项" {
                    let doc = anchor(&from, 1);
                    let n = vocab[&doc];
                    let pair = (doc, anchor(to, 1));
                    let (shared, specific) = matches[&pair];
                    // Two switches in different chapters can describe unrelated
                    // commands. Require both within one reviewable excerpt.
                    if shared == 2
                        && !locations[&pair]
                            .range((from.start.saturating_sub(31), String::new())..)
                            .take_while(|(line, _)| *line <= from.start + 31)
                            .any(|(_, flag)| flag != &key.1)
                    {
                        continue;
                    }
                    if !specific || shared < 2 || shared * 2 < n {
                        continue;
                    }
                }
                if from.slot != to.slot {
                    out.insert((
                        Proposal {
                            from,
                            to: to.clone(),
                            kind: key.0.into(),
                        },
                        source,
                        target.clone(),
                    ));
                }
            }
        }
        out.into_iter().collect()
    }
}
pub fn guide_source(path: &str) -> bool {
    matches!(
        path.rsplit_once('.').map(|(_, e)| e),
        Some("cj" | "inc" | "def" | "h" | "hpp" | "cc" | "cpp" | "cxx")
    )
}

#[test]
fn guide_rejects_links_examples_comments_and_ambiguity() {
    let endpoint = |repo: &str, path: &str| Endpoint {
        slot: Some(repo.into()),
        path: path.into(),
        tree: "rev".into(),
        blob: "hash".into(),
        start: 1,
        end: 1,
    };
    let build = |more: &str| {
        let mut index = GuideIndex::default();
        index.observe_doc(&endpoint("manual","a.md"),"[`--hidden`](url)\n```\n`--hidden`\n```\n## `--limit=N`\n| `func count(n: Int64): Bool` |\n`--limit-depth`\n");
        index.observe_doc(&endpoint("other", "tool.md"), "`--limit`");
        index.observe_doc(
            &endpoint("other", "many.md"),
            &format!("`--limit`{}`--limit-depth`", "\n".repeat(40)),
        );
        index.observe_source(&endpoint("driver","args.inc"),"OPTION(\"--hidden\", HIDDEN, ARG)\n// OPTION(\"--limit\", LIMIT, ARG)\nOPTION(\"--limit\", LIMIT, ARG)\nOPTION(\"--limit-depth\", DEPTH, ARG)");
        index.observe_source(
            &endpoint("lib", "a.cj"),
            "public func count(n: Int64): Bool {",
        );
        index.observe_source(&endpoint("other", "b.cj"), more);
        index.finish()
    };
    let rows = build("");
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .any(|(row, _, _)| (row.from.start, row.to.start) == (5, 3))
    );
    assert!(
        rows.iter()
            .any(|(row, _, _)| (row.from.start, row.to.start) == (6, 1))
    );
    assert_eq!(build("public func count(n: Int64): Bool {").len(), 2);
    assert_eq!(build("public func count(n: Int64): String {").len(), 3);
}
