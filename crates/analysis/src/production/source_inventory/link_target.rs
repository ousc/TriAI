//! Resolve explicit heading references inside the caller's pinned directory.
//! Preserve the label language. Translations at one physical line are aliases,
//! whereas two distinct locations must never be settled by inventory order.
use super::Site;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, BTreeSet};

type Titles<'a> = BTreeMap<&'a str, BTreeMap<usize, Vec<&'a Site>>>;

fn decode(s: &str) -> Option<String> {
    let mut raw = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        raw.push(if b == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            (16 * hi + lo) as u8
        } else {
            b
        });
    }
    let text = String::from_utf8(raw).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

fn visible(markdown: &str) -> String {
    let mut label = String::new();
    for event in Parser::new(markdown) {
        if let Event::Text(s) | Event::Code(s) = event {
            label.push_str(&s);
        }
    }
    label
}

fn anchor_matches(title: &str, fragment: &str) -> bool {
    if let Some((_, id)) = title.strip_suffix('}').and_then(|t| t.rsplit_once(" {#")) {
        return id == fragment;
    }
    let rendered = visible(title);
    if fragment == rendered {
        return true;
    }
    let slug: String = rendered
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(*c, '-' | '_' | ' '))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect();
    slug == fragment
}

fn resolve<'a>(focus: &Site, titles: &Titles<'a>, dest: &str, label: &str) -> Option<&'a Site> {
    let (file, fragment) = if dest == "~" {
        ("~", "~")
    } else {
        dest.split_once('#')?
    };
    let fragment = decode(fragment)?;
    if fragment.is_empty() || fragment.contains('#') {
        return None;
    }
    let title_lookup = fragment == "~";
    if title_lookup && label.is_empty() {
        return None;
    }
    let mut found = None;
    let paths: Vec<_> = if dest == "~" {
        titles.values().collect()
    } else if file.is_empty() {
        vec![titles.get(focus.path.as_str())?]
    } else {
        let file = decode(file.strip_prefix("./").unwrap_or(file))?;
        if file.contains(['/', '\\', ':', '?', '#']) || matches!(file.as_str(), "" | "." | "..") {
            return None;
        }
        let pattern = file.strip_prefix('*').and_then(|s| s.strip_suffix('*'));
        if pattern.is_some_and(|p| p.is_empty() || p.contains('*')) {
            return None;
        }
        let mut hits = titles.iter().filter(|(path, _)| {
            let name = path.rsplit('/').next().unwrap_or_default();
            pattern.map_or(name == file, |part| name.contains(part))
        });
        let (_, headings) = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
        vec![headings]
    };
    for headings in paths {
        for aliases in headings.values() {
            let hit = aliases.iter().copied().find(|s| {
                if title_lookup {
                    let title = s.name.trim();
                    title == label || (title.contains(['`', '*', '_']) && visible(title) == label)
                } else {
                    anchor_matches(&s.name, &fragment)
                }
            });
            if let Some(site) = hit {
                if found.is_some() {
                    return None;
                }
                found = Some(site);
            }
        }
    }
    found.filter(|s| s.path != focus.path || s.line != focus.line)
}

pub(super) fn targets<'a>(f: &Site, titles: &Titles<'a>) -> Vec<&'a Site> {
    if !f.name.contains('[') {
        return vec![];
    }
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    let mut link = None;
    let mut label = String::new();
    let mut image = false;
    for event in Parser::new(&f.name) {
        match event {
            Event::Start(Tag::Image { .. }) => {
                image = true;
                link = None;
            }
            Event::End(TagEnd::Image) => image = false,
            Event::Start(Tag::Link { dest_url, .. }) if !image => {
                label.clear();
                link = Some(dest_url);
            }
            Event::Text(t) | Event::Code(t) if link.is_some() => label.push_str(&t),
            Event::End(TagEnd::Link) => {
                if let Some(site) = link
                    .take()
                    .and_then(|url| resolve(f, titles, &url, label.trim()))
                {
                    if seen.insert((&site.path, site.line)) {
                        result.push(site)
                    }
                }
            }
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn site(path: &str, line: usize, name: &str) -> Site {
        Site {
            tree: "t".into(),
            slot: None,
            path: path.into(),
            blob: "b".into(),
            line,
            kind: "heading".into(),
            name: name.into(),
            occurrence: 0,
            rule_text: None,
        }
    }
    #[test]
    fn patterns_anchors_and_bilingual_aliases() {
        let a = site("docs/part_17_notes.md", 7, "存储策略");
        let b = site(&a.path, 7, "Storage Policy");
        let c = site("docs/other.md", 2, "Storage Policy");
        let titles = Titles::from([
            (a.path.as_str(), BTreeMap::from([(7, vec![&a, &b])])),
            (c.path.as_str(), BTreeMap::from([(2, vec![&c])])),
        ]);
        let focus = site(
            "docs/start.md",
            1,
            "[Storage Policy](*17*#~) [存储策略](~) [read](other.md#storage-policy)",
        );
        assert_eq!(targets(&focus, &titles), vec![&b, &c]);
        let ambiguous = site(
            &focus.path,
            1,
            "[Storage Policy](~) [Storage Policy](*missing*#~) `[skip](other.md#storage-policy)` ![image](other.md#storage-policy)",
        );
        assert!(targets(&ambiguous, &titles).is_empty());
    }
}
