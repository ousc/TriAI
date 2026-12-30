//! Static source candidates only. An include route, lexical owner, argument list
//! and declaration must all agree. Neither overload resolution nor dispatch is
//! inferred. Excludes constructors, template calls and implicit receivers.
use super::*;
use crate::production::protocol_path::lex;
type Token<'a> = (&'a str, usize);

#[derive(Default)]
pub(super) struct Index {
    declarations: Map<usize, Map<String, Vec<Decl>>>,
}
struct Decl {
    line: usize,
    scope: Vec<usize>,
    min: usize,
    max: usize,
    end: usize,
}

fn ident(x: &str) -> bool {
    x.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && x.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

// Find a balanced parameter/argument list. Refuse ambiguous angle brackets,
// packs, array or braced parameters and nested declarators.
fn params(t: &[Token], open: usize, formal: bool) -> Option<(usize, usize, usize)> {
    let mut depth = 0usize;
    let mut start = open + 1;
    let (mut min, mut max) = (0, 0);
    for i in start..t.len().min(start + 512) {
        let x = t[i].0;
        match x {
            "(" | "[" | "{" if !formal => depth += 1,
            ")" | "]" | "}" if depth > 0 => depth -= 1,
            "(" | "[" | "{" | "]" | "}" | ";" => return None,
            "<" | ">" if depth == 0 => return None,
            "." if formal => return None,
            "," | ")" if depth == 0 => {
                if i == open + 1 && x == ")" {
                    return Some((0, 0, i));
                }
                if i == start {
                    return None;
                }
                if formal && i == open + 2 && x == ")" && t[start].0 == "void" {
                    return Some((0, 0, i));
                }
                if formal && !t[start..i].iter().any(|z| z.0 == "=") {
                    if min != max {
                        return None;
                    }
                    min += 1;
                }
                max += 1;
                start = i + 1;
                if x == ")" {
                    return Some((min, max, i));
                }
            }
            _ => {}
        }
    }
    None
}
fn header(text: &str) -> Map<String, Vec<Decl>> {
    let t = lex(text, 1);
    let mut names = Map::<String, Vec<Decl>>::new();
    let mut stack: Vec<Option<(&str, usize, bool)>> = Vec::new();
    let mut start = 0;
    for (i, &(x, _)) in t.iter().enumerate() {
        match x {
            "{" => {
                let decl = &t[start..i];
                let owner = match decl {
                    [("namespace", _), (name, n)] if ident(name) => Some((*name, *n, false)),
                    [("class" | "struct", _), (name, n), tail @ ..]
                        if ident(name)
                            && (tail.is_empty() || matches!(tail[0].0, "final" | ":")) =>
                    {
                        Some((*name, *n, true))
                    }
                    _ => None,
                };
                stack.push(owner);
                start = i + 1
            }
            "}" => {
                stack.pop();
                start = i + 1
            }
            ";" => start = i + 1,
            "(" if i > start + 1 && !stack.is_empty() && stack.iter().all(Option::is_some) => {
                let id = t[i - 1].0;
                let prefix = &t[start..i - 1];
                if !ident(id)
                    || prefix.iter().any(|z| {
                        matches!(
                            z.0,
                            "=" | "("
                                | ")"
                                | "template"
                                | "friend"
                                | "typedef"
                                | "using"
                                | "return"
                        )
                    })
                {
                    continue;
                }
                let member = stack.iter().flatten().any(|x| x.2);
                if member && !prefix.iter().any(|z| z.0 == "static") {
                    continue;
                }
                let Some((min, max, end)) = params(&t, i, true) else {
                    continue;
                };
                if !matches!(t.get(end + 1).map(|x| x.0), Some(";" | "{" | "noexcept")) {
                    continue;
                }
                let name = stack
                    .iter()
                    .flatten()
                    .map(|z| z.0)
                    .chain([id])
                    .collect::<Vec<_>>()
                    .join("::");
                names.entry(name).or_default().push(Decl {
                    line: t[i - 1].1,
                    scope: stack.iter().flatten().map(|x| x.1).collect(),
                    min,
                    max,
                    end: t[end].1,
                });
            }
            _ => {}
        }
    }
    names
}

impl Index {
    pub(super) fn scan(
        &mut self,
        blob: &mut File,
        rows: &[Row],
        names: &Map<String, Vec<usize>>,
        headers: &[(&str, Site)],
        s: &str,
        out: &mut Vec<Value>,
    ) -> io::Result<()> {
        let Some((_, site)) = headers.first() else {
            return Ok(());
        };
        let id = site.id;
        if !matches!(
            rows[id].file.path.rsplit('.').next(),
            Some("cpp" | "cc" | "cxx")
        ) || !s.contains("::")
        {
            return Ok(());
        }
        let mut routes = vec![];
        for &(h, inc) in headers {
            let Some((root, _)) = h.split_once('/') else {
                continue;
            };
            if !ident(root) {
                continue;
            }
            let Some(candidates) = names.get(h.rsplit('/').next().unwrap()) else {
                continue;
            };
            for &dest in candidates {
                let path = &rows[dest].file.path;
                if rows[dest].file.repo != rows[id].file.repo
                    && path.rsplit_once("include/").is_some_and(|(lead, suffix)| {
                        (lead.is_empty() || lead.ends_with('/')) && suffix == h
                    })
                {
                    routes.push((root, inc, dest));
                }
            }
        }
        if routes.is_empty() {
            return Ok(());
        }
        let t = lex(s, 1);
        for (i, &(x, _)) in t.iter().enumerate() {
            if x != "(" || i < 4 || !ident(t[i - 1].0) {
                continue;
            }
            let mut j = i - 1;
            while j >= 3 && t[j - 1].0 == ":" && t[j - 2].0 == ":" && ident(t[j - 3].0) {
                j -= 3;
            }
            if j == 0
                || j == i - 1
                || !matches!(
                    t[j - 1].0,
                    "=" | "return" | ";" | "{" | "(" | "," | "!" | "?" | "["
                )
            {
                continue;
            }
            let Some((_, argc, end)) = params(&t, i, false) else {
                continue;
            };
            if !matches!(
                t.get(end + 1).map(|x| x.0),
                Some(";" | ")" | "," | "." | "-" | "]")
            ) {
                continue;
            }
            let qualified = t[j..i].iter().map(|x| x.0).collect::<String>();
            for &(root, inc, dest) in &routes {
                if inc.line >= t[j].1 || !root.eq_ignore_ascii_case(t[j].0) {
                    continue;
                }
                if let std::collections::btree_map::Entry::Vacant(e) = self.declarations.entry(dest)
                {
                    e.insert(header(&read(blob, &rows[dest])?));
                }
                let Some(decls) = self.declarations[&dest].get(&qualified) else {
                    continue;
                };
                for dec in decls.iter().filter(|d| d.min <= argc && argc <= d.max) {
                    let mut evidence = vec![];
                    let target = read(blob, &rows[dest])?;
                    for (idx, body, first, last) in [
                        (id, s, t[j].1, t[end].1),
                        (dest, target.as_str(), dec.line, dec.end),
                        (id, s, inc.line, inc.line),
                    ]
                    .into_iter()
                    .chain(dec.scope.iter().map(|&n| (dest, target.as_str(), n, n)))
                    {
                        let r = &rows[idx];
                        let first_line = body.lines().nth(first - 1).unwrap();
                        let last_line = body.lines().nth(last - 1).unwrap();
                        let start = first_line.as_ptr() as usize - body.as_ptr() as usize;
                        let end =
                            last_line.as_ptr() as usize - body.as_ptr() as usize + last_line.len();
                        evidence.push(json!({"file":{"repo":r.file.repo,"path":r.file.path,"commit":r.file.commit,"config":r.file.config},
                            "start":start,"end":end,"line":first,"text":&body[start..end],"hash":r.hash}));
                    }
                    let a = &rows[id].file;
                    let b = &rows[dest].file;
                    out.push(json!({
                        "source":a.repo,"sourceCommit":a.commit,"from":a.path,"line":t[j].1,"text":s.lines().nth(t[j].1-1).unwrap().trim(),
                        "target":b.repo,"targetCommit":b.commit,"to":b.path,"endLine":dec.line,"targetText":target.lines().nth(dec.line-1).unwrap().trim(),
                        "kind":"call","resource":format!("跨仓调用 · {qualified}"),"status":"candidate","count":1,
                        "binding":"qualified-direct-call-v1","unresolved":["include-search-order","conditional-compilation","overload-resolution"],
                        "callee":qualified,"actualCount":argc,"required":dec.min,"maximum":dec.max,"evidence":evidence,
                        "callOffset":t[j].0.as_ptr() as usize - s.as_ptr() as usize,
                    }));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_routes_preserve_overloads_and_exclude_lookalikes() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("qualified-routes-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let mut catalog = String::new();
        let mut bytes = Vec::new();
        for (repo, path, s) in [
            (
                "api",
                "include/tool/api.h",
                "namespace tool { class Clock { public:\nstatic int read(int n);\nstatic int read(float n, bool flag=true);\nint member(int n);\n}; }",
            ),
            (
                "consumer",
                "run.cpp",
                r#"#include "tool/api.h"
int run() {
  // return tool::Clock::read(2);
  auto s = "tool::Clock::read(3)";
  auto a = tool::Clock::member(3);
  auto b = other::Clock::read(0);
  auto c = tool::Clock::read();
  return tool::Clock::read(f(1,2));
}"#,
            ),
            (
                "wrong",
                "without.cpp",
                "int run() { return tool::Clock::read(2); }\n#include <tool/api.h>",
            ),
        ] {
            let r = json!({"file":{"repo":repo,"path":path,"commit":"rev"},"offset":bytes.len(),"size":s.len(),"hash":format!("{:x}",Sha256::digest(s))});
            catalog.push_str(&format!("{r}\n"));
            bytes.extend_from_slice(s.as_bytes());
        }
        std::fs::write(dir.join("catalog.jsonl"), catalog)?;
        std::fs::write(dir.join("inputs.bin"), bytes)?;
        let calls = discover(&dir)?;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|c| c["kind"] == "call"
            && c["line"] == 8
            && c["source"] == "consumer"
            && c["status"] == "candidate"));
        Ok(())
    }
}
