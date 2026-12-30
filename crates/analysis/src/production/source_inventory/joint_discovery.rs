//! In-package counterpart to the offline scoped diagnostic retrieval. These
//! are retrieval hints only. Never add a fact based on a diagnostic's name.
use super::*;
fn words(s: &str) -> BTreeSet<String> {
    s.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| s.len() >= 4)
        .map(|s| s.to_ascii_lowercase().trim_end_matches('s').to_owned())
        .collect()
}
fn guarded(s: &str) -> BTreeSet<String> {
    let mut prev = false;
    let mut text = String::new();
    for c in s.chars() {
        if prev && c.is_ascii_uppercase() {
            text.push(' ')
        }
        text.push(c);
        prev = c.is_ascii_lowercase()
    }
    words(&text)
}
fn diagnostic(line: &str) -> Option<&str> {
    let s = line
        .trim_start()
        .strip_prefix("diag.Diagnose(")
        .or_else(|| line.trim_start().strip_prefix("ParseDiagnoseRefactor("))?;
    let head = s.split(';').next()?;
    let (_, suffix) = head
        .split_once("DiagKind::")
        .or_else(|| head.split_once("DiagKindRefactor::"))?;
    let (id, _) = suffix.split_once(',')?;
    let id = id.trim();
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')).then_some(id)
}
pub(super) fn discover(sites: &[Site], files: &Files<'_>) -> Vec<Proposal> {
    let mut terms = BTreeMap::<Endpoint, (BTreeSet<String>, BTreeSet<String>)>::new();
    for s in sites.iter().filter(|s| s.kind == "term") {
        let Some((tree, blob, lines)) = files.get(&(s.slot.clone(), s.path.clone())) else {
            continue;
        };
        let Some(line) = lines.get(s.line.saturating_sub(1)) else {
            continue;
        };
        if s.line == 0
            || !matches!(
                s.path.rsplit('.').next(),
                Some("md" | "markdown" | "mdx" | "mdown")
            )
        {
            continue;
        }
        let t = s.name.trim_matches('@').to_ascii_lowercase();
        if t.len() < 4 || !t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let doc = line.to_lowercase();
        if !doc.split(|c: char| !c.is_alphanumeric()).any(|w| {
            matches!(
                w,
                "cannot" | "must" | "only" | "shall" | "forbidden" | "illegal" | "error"
            )
        }) && !["不得", "必须", "禁止", "错误"]
            .iter()
            .any(|w| doc.contains(w))
        {
            continue;
        }
        let from = Endpoint {
            slot: s.slot.clone(),
            tree: tree.clone(),
            path: s.path.clone(),
            blob: blob.clone(),
            start: s.line,
            end: s.line,
        };
        terms
            .entry(from)
            .or_insert_with(|| (words(line), BTreeSet::new()))
            .1
            .insert(t);
    }
    let mut guides = GuideIndex::default();
    for docs in [true, false] {
        for ((slot, path), (tree, blob, lines)) in files {
            if !(if docs {
                matches!(
                    path.rsplit('.').next(),
                    Some("md" | "markdown" | "mdx" | "mdown")
                )
            } else {
                guide_source(path)
            }) {
                continue;
            }
            let e = Endpoint {
                slot: slot.clone(),
                path: path.clone(),
                tree: tree.clone(),
                blob: blob.clone(),
                start: 1,
                end: 1,
            };
            if docs {
                guides.observe_doc(&e, &lines.join("\n"))
            } else {
                guides.observe_source(&e, &lines.join("\n"))
            }
        }
    }
    let mut out: BTreeSet<_> = guides.finish().into_iter().map(|(p, _, _)| p).collect();
    if terms.is_empty() {
        return out.into_iter().collect();
    }
    for ((slot, path), (tree, blob, lines)) in files {
        if !matches!(
            path.rsplit('.').next(),
            Some("cpp" | "h" | "hpp" | "cc" | "cxx" | "hxx")
        ) {
            continue;
        }
        for (i, line) in lines.iter().enumerate() {
            let Some(id) = diagnostic(line) else { continue };
            let mut tokens = words(id);
            tokens.retain(|w| {
                !matches!(
                    w.as_str(),
                    "sema" | "parse" | "must" | "cannot" | "error" | "should" | "with" | "have"
                )
            });
            let guard = guarded(&lines[i.saturating_sub(3)..i].join(" "));
            for (a, (doc, keys)) in &terms {
                if &a.slot == slot {
                    continue;
                }
                let direct = !tokens.is_disjoint(keys) || !guard.is_disjoint(keys);
                let scoped = guard.intersection(&tokens).any(|w| doc.contains(w));
                if (!direct && !scoped)
                    || doc.intersection(&tokens).take(3).count() < (if direct { 2 } else { 3 })
                {
                    continue;
                }
                out.insert(Proposal {
                    from: a.clone(),
                    to: Endpoint {
                        slot: slot.clone(),
                        tree: tree.clone(),
                        path: path.clone(),
                        blob: blob.clone(),
                        start: i + 1,
                        end: i + 1,
                    },
                    kind: "约束诊断".into(),
                });
            }
        }
    }
    out.into_iter().collect()
}
