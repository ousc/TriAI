//! Package bindings are source declarations, never evidence of execution.
use super::*;
use serde_json::Value;

#[derive(Clone)]
struct Site {
    file: File,
    line: usize,
    text: String,
}
#[derive(Default)]
pub(super) struct Catalog {
    symbols: BTreeMap<String, Vec<Site>>,
    packages: BTreeMap<String, BTreeMap<String, Site>>,
    requests: Vec<(Site, String, bool)>,
    manuals: BTreeMap<String, Vec<Site>>,
}
fn qualified(s: &str) -> bool {
    s.split('.').all(|id| {
        id.starts_with(|c: char| c == '_' || c.is_alphabetic())
            && id.chars().all(|c| c == '_' || c.is_alphanumeric())
    })
}
fn site(file: &File, i: usize, line: &str) -> Site {
    Site {
        file: file.clone(),
        line: i + 1,
        text: line.trim().into(),
    }
}
impl Catalog {
    pub(super) fn code(&mut self, f: &File, lines: &[&str], base: usize, doc: bool) {
        let mut package = String::new();
        let mut depth = 0i32;
        let mut comment = 0usize;
        let mut triple = None;
        for (i, &line) in lines.iter().enumerate() {
            let mut s = String::new();
            let mut rest = line;
            while !rest.is_empty() {
                if let Some(delim) = triple {
                    if let Some((_, tail)) = rest.split_once(delim) {
                        rest = tail;
                        triple = None;
                    } else {
                        break;
                    }
                } else if rest.starts_with("/*") {
                    comment += 1;
                    rest = &rest[2..];
                    s.push(' ')
                } else if comment > 0 && rest.starts_with("*/") {
                    comment -= 1;
                    rest = &rest[2..]
                } else if comment > 0 {
                    rest = &rest[rest.chars().next().unwrap().len_utf8()..]
                } else if rest.starts_with("//") {
                    break;
                } else if rest.starts_with("\"\"\"") || rest.starts_with("'''") {
                    triple = Some(&rest[..3]);
                    rest = &rest[3..];
                    s.push(' ')
                } else if rest.starts_with(['"', '\'']) {
                    let q = rest.as_bytes()[0];
                    rest = &rest[1..];
                    s.push(' ');
                    let mut esc = false;
                    for (j, b) in rest.bytes().enumerate() {
                        if !esc && b == q {
                            rest = &rest[j + 1..];
                            break;
                        }
                        esc = !esc && b == b'\\';
                        if j + 1 == rest.len() {
                            rest = ""
                        }
                    }
                } else {
                    let c = rest.chars().next().unwrap();
                    s.push(c);
                    rest = &rest[c.len_utf8()..]
                }
            }
            let top = depth == 0;
            depth += s.matches('{').count() as i32 - s.matches('}').count() as i32;
            if !top {
                continue;
            }
            let s = s.trim().trim_end_matches(';').trim();
            let here = || site(f, i + base, line);
            if let Some(p) = s
                .strip_prefix("package ")
                .map(str::trim)
                .filter(|p| qualified(p))
            {
                package = p.into();
                if !doc {
                    self.packages
                        .entry(package.clone())
                        .or_default()
                        .entry(f.repo.clone())
                        .or_insert_with(here);
                }
            } else if let Some(p) = s.strip_prefix("import ") {
                let p = p.split_once(" as ").map_or(p, |x| x.0).trim();
                if p.contains('.') && qualified(p.strip_suffix(".*").unwrap_or(p)) {
                    self.requests
                        .push((here(), p.into(), doc && !f.path.ends_with(".ftl")));
                }
            } else if !doc && !package.is_empty() {
                let mut words = s.split_whitespace();
                if words.next() != Some("public") {
                    continue;
                }
                let mut w = words.next();
                while matches!(
                    w,
                    Some("open" | "abstract" | "sealed" | "unsafe" | "const" | "final")
                ) {
                    w = words.next()
                }
                if matches!(
                    w,
                    Some(
                        "func" | "class" | "enum" | "struct" | "interface" | "type" | "let" | "var"
                    )
                ) {
                    let name = words
                        .next()
                        .unwrap_or("")
                        .split(|c: char| c != '_' && !c.is_alphanumeric())
                        .next()
                        .unwrap();
                    if qualified(name) {
                        self.symbols
                            .entry(format!("{package}.{name}"))
                            .or_default()
                            .push(here());
                    }
                }
            }
        }
    }
    fn document(&mut self, f: &File, lines: &[&str]) {
        let mut fence: Option<(&str, usize, bool)> = None;
        let mut module = None;
        let mut table = false;
        for (i, &line) in lines.iter().enumerate() {
            let s = line.trim();
            if let Some((mark, start, cj)) = fence {
                if s.starts_with(mark) && s.trim_matches(mark.chars().next().unwrap()).is_empty() {
                    if cj {
                        self.code(f, &lines[start..i], start, true)
                    }
                    fence = None;
                }
                continue;
            }
            if s.starts_with("```") || s.starts_with("~~~") {
                let n = s.bytes().take_while(|&c| c == s.as_bytes()[0]).count();
                fence = Some((
                    &s[..n],
                    i + 1,
                    matches!(
                        s[n..]
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_lowercase()
                            .as_str(),
                        "cj" | "cangjie"
                    ),
                ));
                continue;
            }
            if s.starts_with('#') {
                module = None
            }
            if let Some((_, tail)) = s.split_once('`')
                && let Some((m, suffix)) = tail.split_once('`')
                && qualified(m)
                && (suffix.trim_start().starts_with("模块")
                    || suffix.contains("包")
                    || suffix.to_ascii_lowercase().contains("package"))
            {
                module = Some(m)
            }
            if !s.starts_with('|') {
                table = false;
                continue;
            }
            let cell = s.split('|').nth(1).unwrap_or("").trim().trim_matches('`');
            if matches!(cell, "包名" | "Package") {
                table = true;
                continue;
            }
            if table
                && let Some(m) = module
                && qualified(cell)
            {
                self.manuals
                    .entry(format!("{m}.{cell}"))
                    .or_default()
                    .push(site(f, i, line));
            }
        }
    }
    fn resolve(self) -> (Vec<Value>, Vec<Value>) {
        self.resolve_scope(false)
    }
    pub(super) fn resolve_scope(self, local: bool) -> (Vec<Value>, Vec<Value>) {
        let mut links = vec![];
        let mut open = vec![];
        let mut emit = |a: &Site, b: &Site, kind: &str, id: &str, verified: bool| {
            if (a.file.repo == b.file.repo) != local {
                return;
            }
            links.push(json!({"source":a.file.repo,"sourceCommit":a.file.commit,"from":a.file.path,"line":a.line,"text":a.text,
                "target":b.file.repo,"targetCommit":b.file.commit,"to":b.file.path,"endLine":b.line,"targetText":b.text,
                "kind":kind,"resource":id,"status":if verified{"verified"}else{"candidate"},"count":1}));
        };
        for (a, p, doc) in self.requests {
            let wildcard = p.strip_suffix(".*");
            let name = wildcard.unwrap_or_else(|| p.rsplit_once('.').unwrap().0);
            let owners = self.packages.get(name);
            let target = if wildcard.is_some() {
                owners.and_then(|m| m.values().next())
            } else {
                self.symbols.get(&p).and_then(|v| match v.as_slice() {
                    [one] => Some(one),
                    _ => None,
                })
            };
            if let Some(b) = target
                && owners.is_some_and(|m| m.len() == 1)
            {
                emit(
                    &a,
                    b,
                    if doc { "doccode" } else { "interface" },
                    &format!("导入声明 · {p}"),
                    !a.file.path.ends_with(".ftl"),
                );
                if doc && let Some(manuals) = self.manuals.get(name) {
                    for m in manuals {
                        emit(&a, m, "docs", &format!("示例引用的包 · {name}"), false);
                    }
                }
            } else {
                open.push(json!([
                    a.file.repo,
                    a.file.path,
                    a.line,
                    p,
                    "package or declaration missing or ambiguous"
                ]))
            }
        }
        for (name, docs) in self.manuals {
            if let Some(owners) = self.packages.get(&name)
                && owners.len() == 1
            {
                for a in docs {
                    emit(
                        &a,
                        owners.values().next().unwrap(),
                        "doccode",
                        &format!("包说明 · {name}"),
                        false,
                    );
                }
            } else {
                for a in docs {
                    open.push(json!([
                        a.file.repo,
                        a.file.path,
                        a.line,
                        name,
                        "package missing or ambiguous"
                    ]))
                }
            }
        }
        (links, open)
    }
}
pub(super) fn discover(input: &Path) -> Result<(Vec<Value>, Vec<Value>)> {
    discover_scope(input, false)
}
pub(super) fn discover_scope(input: &Path, local: bool) -> Result<(Vec<Value>, Vec<Value>)> {
    let mut catalog = Catalog::default();
    let mut blob = fs::File::open(input.join("inputs.bin"))?;
    for raw in BufReader::new(fs::File::open(input.join("catalog.jsonl"))?).lines() {
        let r: Row = serde_json::from_str(&raw?)?;
        let f = &r.file;
        let path = f.path.to_ascii_lowercase();
        let doc = path.ends_with(".md") || path.ends_with(".markdown");
        if (local && !path.ends_with(".cj"))
            || !(doc || path.ends_with(".cj") || path.ends_with(".cj.ftl"))
        {
            continue;
        }
        let (Some(offset), Some(size)) = (r.offset, r.size) else {
            continue;
        };
        blob.seek(io::SeekFrom::Start(offset))?;
        let mut bytes = vec![0; size];
        blob.read_exact(&mut bytes)?;
        if r.hash.as_deref() != Some(&sha(&bytes)) {
            return Err(invalid("source digest"));
        }
        let Ok(s) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let lines = s.lines().collect::<Vec<_>>();
        if doc {
            catalog.document(f, &lines)
        } else {
            catalog.code(f, &lines, 0, path.ends_with(".ftl"))
        }
    }
    Ok(if local {
        catalog.resolve_scope(true)
    } else {
        catalog.resolve()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(repo: &str, path: &str) -> File {
        File {
            repo: repo.into(),
            path: path.into(),
            ..Default::default()
        }
    }
    #[test]
    fn import_in_example_is_not_a_call() {
        let mut c = Catalog::default();
        c.code(
            &file("lib", "src.cj"),
            &["package kit.io", "public class Handle {}"],
            0,
            false,
        );
        c.document(
            &file("guide", "guide.md"),
            &[
                "import kit.io.Handle",
                "```cj",
                "// import kit.io.Handle",
                "import kit.io.Handle",
                "```",
                "```sh",
                "import kit.io.*",
                "```",
            ],
        );
        let (links, open) = c.resolve();
        assert!(open.is_empty());
        assert_eq!(links.len(), 1);
        assert_eq!(links[0]["kind"], "doccode");
        assert_eq!(links[0]["line"], 4);
        assert_eq!(links[0]["endLine"], 2);
    }
    #[test]
    fn conflicting_provider_retracts_binding() {
        let mut c = Catalog::default();
        for repo in ["first", "second"] {
            c.code(
                &file(repo, "impl.cj"),
                &["package api.net", "public class Service {}"],
                0,
                false,
            );
        }
        c.code(
            &file("client", "app.cj"),
            &["import api.net.Service", "import api.net.*"],
            0,
            false,
        );
        let (links, open) = c.resolve();
        assert!(links.is_empty());
        assert_eq!(open.len(), 2);
    }
}
