//! Source-only interface observations. No observation asserts a link-time target.
#[path = "native_calls.rs"]
mod native_calls;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap as Map,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

#[derive(Deserialize)]
struct Origin {
    repo: String,
    path: String,
    commit: String,
    #[serde(default)]
    config: String,
}
#[derive(Deserialize)]
struct Row {
    file: Origin,
    offset: Option<u64>,
    size: Option<usize>,
    hash: Option<String>,
}
#[derive(Clone, Copy)]
struct Site {
    id: usize,
    line: usize,
}
fn read(blob: &mut File, r: &Row) -> io::Result<String> {
    blob.seek(SeekFrom::Start(r.offset.unwrap()))?;
    let mut buf = vec![0; r.size.unwrap()];
    blob.read_exact(&mut buf)?;
    if format!("{:x}", Sha256::digest(&buf)) != r.hash.as_deref().unwrap() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native source content mismatch",
        ));
    }
    Ok(String::from_utf8(buf).unwrap_or_default())
}
fn include(line: &str) -> Option<&str> {
    let tail = line
        .strip_prefix('#')?
        .trim_start()
        .strip_prefix("include")?
        .trim_start();
    let end = match tail.as_bytes().first()? {
        b'"' => '"',
        b'<' => '>',
        _ => return None,
    };
    let (name, rest) = tail[1..].split_once(end)?;
    (rest.trim().is_empty() && !name.is_empty()).then_some(name)
}
// Mask comments and quoted text. Keep literal preprocessor includes.
fn code<'a>(line: &'a str, block: &mut bool) -> &'a str {
    let mut l = line.trim();
    loop {
        if *block {
            let Some((_, tail)) = l.split_once("*/") else {
                return "";
            };
            *block = false;
            l = tail.trim_start();
            continue;
        }
        if l.starts_with("/*") {
            *block = true;
            continue;
        }
        let front = l.split_once("//").map_or(l, |(s, _)| s).trim_end();
        if let Some((s, tail)) = front.split_once("/*") {
            *block = !tail.contains("*/");
            return s.trim_end();
        }
        return if include(front).is_some() {
            front
        } else {
            front.split(['"', '\'']).next().unwrap_or("")
        };
    }
}
fn signature(line: &str, decl: bool) -> Option<(String, usize)> {
    let (pre, args) = line.split_once('(')?;
    let args = args.strip_suffix(");")?;
    if args.contains(['(', ')', '[', ']', '<', '>', '{', '}']) || args.contains("...") {
        return None;
    }
    let head = if decl {
        if !pre
            .split_whitespace()
            .any(|w| w.ends_with("_EXPORT") || w.ends_with("_API"))
            || pre.contains('=')
        {
            return None;
        }
        pre.split_whitespace().last()?
    } else {
        pre.rsplit_once('=')?.1.trim()
    };
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    Some((
        head.into(),
        if matches!(args.trim(), "" | "void") {
            0
        } else {
            args.split(',').count()
        },
    ))
}

/// A bundled third-party copy is not evidence that this repository provides
/// the consumer's dependency. Preserve both spans for later build resolution.
pub(super) fn partition(rows: Vec<Value>, links: &mut Vec<Value>, open: &mut Vec<Value>) {
    for mut row in rows {
        let bundled = row["to"].as_str().is_some_and(|p| {
            p.split('/').any(|name| {
                matches!(
                    name.to_ascii_lowercase().as_str(),
                    "vendor"
                        | "vendored"
                        | "third-party"
                        | "third_party"
                        | "thirdparty"
                        | "external"
                        | "deps"
                )
            })
        });
        if row["kind"] == "call" && bundled {
            row["reason"] = json!("bundled-header-owner-unresolved");
            row["repo"] = row["source"].clone();
            open.push(row);
        } else {
            links.push(row);
        }
    }
}
pub fn discover(input: &Path) -> io::Result<Vec<Value>> {
    let mut rows = vec![];
    let mut names: Map<String, Vec<usize>> = Map::new();
    let mut identical: Map<(String, String), Vec<usize>> = Map::new();
    let mut paths = Map::new();
    let mut mounts = Map::new();
    let mut refs: Map<String, Vec<(String, Site)>> = Map::new();
    let mut blob = File::open(input.join("inputs.bin"))?;
    for line in BufReader::new(File::open(input.join("catalog.jsonl"))?).split(b'\n') {
        let r: Row = serde_json::from_slice(&line?)?;
        let p = &r.file.path;
        let ext = p.rsplit('.').next().unwrap_or("");
        if !(matches!(ext, "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" | "gn" | "gni")
            || p == "bundle.json")
        {
            continue;
        }
        let (Some(_), Some(size), Some(hash)) = (r.offset, r.size, &r.hash) else {
            continue;
        };
        if size > 8 * 1024 * 1024 {
            continue;
        }
        let id = rows.len();
        if matches!(ext, "h" | "hpp") {
            let base = p.rsplit('/').next().unwrap().to_string();
            names.entry(base.clone()).or_default().push(id);
            identical.entry((base, hash.clone())).or_default().push(id);
            paths.insert((r.file.repo.clone(), p.clone()), id);
        } else if p == "bundle.json" {
            let s = read(&mut blob, &r)?;
            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                if let Some(root) = v.pointer("/segment/destPath").and_then(Value::as_str) {
                    if let Some(line) = s
                        .lines()
                        .position(|l| l.contains("\"destPath\"") && l.contains(root))
                    {
                        mounts
                            .entry(root.trim_matches('/').to_string())
                            .or_insert_with(Vec::new)
                            .push(Site { id, line: line + 1 });
                    }
                }
            }
        } else if matches!(ext, "gn" | "gni") {
            let s = read(&mut blob, &r)?;
            for (i, l) in s.lines().enumerate() {
                let s = l.split('#').next().unwrap_or("");
                for item in s.split('"').skip(1).step_by(2) {
                    if let Some(path) = item.strip_prefix("//") {
                        refs.entry(r.file.repo.clone())
                            .or_default()
                            .push((path.into(), Site { id, line: i + 1 }));
                    }
                }
            }
        }
        rows.push(r)
    }
    let mut roots: Map<String, Vec<(String, String, Site, Site)>> = Map::new();
    for (repo, items) in refs {
        for (path, site) in items {
            let mut dir = path.as_str();
            loop {
                if let Some(m) = mounts.get(dir) {
                    if let [dest] = m.as_slice() {
                        let target = &rows[dest.id].file.repo;
                        if target != &repo {
                            let suffix = path[dir.len()..].trim_start_matches('/');
                            let prefix = if suffix.is_empty() { "include" } else { suffix };
                            roots.entry(repo.clone()).or_default().push((
                                target.clone(),
                                prefix.into(),
                                site,
                                *dest,
                            ));
                        }
                    }
                    break;
                }
                let Some((parent, _)) = dir.rsplit_once('/') else {
                    break;
                };
                dir = parent;
            }
        }
    }
    let mut matches = vec![];
    for ids in identical.values() {
        if let [a, b] = ids.as_slice() {
            if rows[*a].file.repo == rows[*b].file.repo {
                continue;
            }
            let s = read(&mut blob, &rows[*a])?;
            if s.is_empty() || s != read(&mut blob, &rows[*b])? {
                continue;
            }
            let mut block = false;
            if let Some(i) = s
                .lines()
                .position(|l| code(l, &mut block).starts_with("typedef "))
            {
                matches.push((
                    Site {
                        id: *a,
                        line: i + 1,
                    },
                    Site {
                        id: *b,
                        line: i + 1,
                    },
                    "identical-header",
                    "相同接口头文件".to_string(),
                    vec![],
                ))
            }
        }
    }
    let mut call_index = native_calls::Index::default();
    let mut out = vec![];
    let mut exports = Map::new();
    let mut versions: Map<(String, String), Map<(String, bool), (Site, Site)>> = Map::new();
    let mut declared = Map::new();
    for (id, r) in rows.iter().enumerate() {
        let p = &r.file.path;
        if p == "bundle.json" || p.ends_with(".gn") || p.ends_with(".gni") {
            continue;
        }
        let s = read(&mut blob, r)?;
        if !s.contains("include") {
            continue;
        }
        let repo = &r.file.repo;
        let mut block = false;
        let mut headers = vec![];
        let mut api = vec![];
        let mut calls = Map::new();
        for (i, line) in s.lines().enumerate() {
            let site = Site { id, line: i + 1 };
            let l = code(line, &mut block);
            if let Some(h) = include(l) {
                if h.contains('/') {
                    if let Some(dirs) = roots.get(repo) {
                        let mut targets = Map::new();
                        for (to, prefix, gn, mount) in dirs {
                            if let Some(t) = paths.get(&(to.clone(), format!("{prefix}/{h}"))) {
                                targets.entry(*t).or_insert((*gn, *mount));
                            }
                        }
                        if targets.len() == 1 {
                            let (t, (gn, mount)) = targets.into_iter().next().unwrap();
                            if let std::collections::btree_map::Entry::Vacant(e) = declared.entry(t)
                            {
                                let body = read(&mut blob, &rows[t])?;
                                let mut comment = false;
                                e.insert(body.lines().position(|l| {
                                    let c = code(l, &mut comment);
                                    c.starts_with("#define ") || c.starts_with("typedef ")
                                }));
                            }
                            if let Some(n) = declared[&t] {
                                matches.push((
                                    site,
                                    Site { id: t, line: n + 1 },
                                    "manifest-include",
                                    format!("头文件引用与构建路径匹配 · {h}"),
                                    vec![gn, mount],
                                ));
                            }
                        }
                    }
                    headers.push((h, site))
                } else if let Some([t]) = names.get(h).map(Vec::as_slice) {
                    if &rows[*t].file.repo != repo {
                        if !exports.contains_key(t) {
                            let mut block = false;
                            let body = read(&mut blob, &rows[*t])?;
                            let mut funcs = Map::new();
                            for (i, l) in body.lines().enumerate() {
                                if let Some(k) = signature(code(l, &mut block), true) {
                                    funcs.entry(k).or_insert_with(Vec::new).push(Site {
                                        id: *t,
                                        line: i + 1,
                                    })
                                }
                            }
                            exports.insert(*t, funcs);
                        }
                        if exports[t].len() >= 2 {
                            api.push((*t, site))
                        }
                    }
                }
                continue;
            }
            if !api.is_empty() {
                if let Some(k) = signature(l, false) {
                    calls.entry(k).or_insert(site);
                }
            }
            if !headers.is_empty()
                && l.contains("::")
                && (l.contains(": public ") || l.contains('<'))
            {
                for ty in l.split(|c: char| c != ':' && c != '_' && !c.is_ascii_alphanumeric()) {
                    let parts: Vec<_> = ty.split("::").collect();
                    if parts.len() < 4 || !parts.last().unwrap().starts_with('I') {
                        continue;
                    }
                    let v = parts[parts.len() - 2].to_ascii_lowercase();
                    if !v.starts_with('v')
                        || !v[1..].contains('_')
                        || !v[1..].bytes().all(|b| b.is_ascii_digit() || b == b'_')
                    {
                        continue;
                    }
                    for &(h, inc) in &headers {
                        if h.split('/').next() != Some(v.as_str()) {
                            continue;
                        }
                        let base = l.contains(": public ");
                        if !base && !l.contains(&format!("<{ty}>")) {
                            continue;
                        }
                        versions
                            .entry((h.to_owned(), ty.to_owned()))
                            .or_default()
                            .entry((repo.clone(), base))
                            .or_insert((site, inc));
                    }
                }
            }
        }
        call_index.scan(&mut blob, &rows, &names, &headers, &s, &mut out)?;
        for (t, inc) in api {
            let mut common = vec![];
            for (k, src) in &calls {
                if let Some([dst]) = exports[&t].get(k).map(Vec::as_slice) {
                    common.push((k, *src, *dst))
                }
            }
            if common.len() >= 2 {
                for (k, a, b) in &common {
                    let mut proof = vec![inc];
                    for (_, x, y) in &common {
                        if x.line != a.line {
                            proof.extend([*x, *y]);
                            break;
                        }
                    }
                    matches.push((
                        *a,
                        *b,
                        "exported-api-shape",
                        format!(
                            "接口名称和参数数量吻合 · {} / {} 参数 · 链接目标未确定",
                            k.0, k.1
                        ),
                        proof,
                    ))
                }
            }
        }
    }
    for ((_, ty), uses) in versions {
        for ((src, base), &(a, inc_a)) in &uses {
            for ((dst, other), &(b, inc_b)) in &uses {
                if *base && !other && src != dst {
                    matches.push((
                        a,
                        b,
                        "shared-versioned-interface",
                        format!("共享版本接口 · {ty}"),
                        vec![inc_a, inc_b],
                    ))
                }
            }
        }
    }
    for (a, b, binding, resource, extra) in matches {
        let mut ev = vec![];
        for loc in [a, b].into_iter().chain(extra) {
            let r = &rows[loc.id];
            let source = read(&mut blob, r)?;
            let text = source.lines().nth(loc.line - 1).unwrap().trim();
            let start = text.as_ptr() as usize - source.as_ptr() as usize;
            ev.push(json!({
                "file":{"repo":r.file.repo,"path":r.file.path,"commit":r.file.commit,"config":r.file.config},
                "start":start,"end":start+text.len(),"line":loc.line,"text":text,"hash":r.hash
            }));
        }
        let x = &rows[a.id].file;
        let y = &rows[b.id].file;
        out.push(json!({"source":x.repo,"sourceCommit":x.commit,"from":x.path,"line":a.line,"text":ev[0]["text"],"target":y.repo,"targetCommit":y.commit,"to":y.path,"endLine":b.line,"targetText":ev[1]["text"],"kind":"interface","status":"verified","count":1,"resource":resource,"binding":binding,"evidence":ev}));
    }
    out.sort_by_cached_key(Value::to_string);
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_contracts_require_more_than_a_basename() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("native-links-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let mut catalog = String::new();
        let mut sources = Vec::new();
        for (repo, path, source) in [
            (
                "server",
                "a.h",
                "#include <v3_2/r.h>\nclass A : public S::N::V3_2::IReader {};",
            ),
            (
                "client",
                "b.h",
                "#include <v3_2/r.h>\nptr<S::N::V3_2::IReader> b;",
            ),
            (
                "other",
                "c.h",
                "#include <v3_1/r.h>\nptr<S::N::V3_2::IReader> c;",
            ),
            (
                "server",
                "api.h",
                "H_EXPORT int first(int a);\nH_EXPORT int second(int b);",
            ),
            (
                "client",
                "good.c",
                "#include <api.h>\nx = first(a);\ny = second(b);",
            ),
            (
                "other",
                "bad.c",
                "#include <api.h>\nx = first(a);\n/* y = second(b); */\ny = second(a,b);",
            ),
            ("other", "unrelated.c", "x = first(a);\ny = second(b);"),
        ] {
            let row = json!({"file":{"repo":repo,"path":path,"commit":"rev"},"offset":sources.len(),"size":source.len(),"hash":format!("{:x}",Sha256::digest(source))});
            catalog.push_str(&format!("{row}\n"));
            sources.extend_from_slice(source.as_bytes());
        }
        std::fs::write(root.join("catalog.jsonl"), catalog)?;
        std::fs::write(root.join("inputs.bin"), &sources)?;
        let links = discover(&root)?;
        assert_eq!(links.len(), 3);
        assert!(
            links
                .iter()
                .all(|x| x["source"] != "other" && x["target"] != "other")
        );
        sources[0] ^= 1;
        std::fs::write(root.join("inputs.bin"), &sources)?;
        assert_eq!(
            discover(&root).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        std::fs::remove_dir_all(root)
    }
}
