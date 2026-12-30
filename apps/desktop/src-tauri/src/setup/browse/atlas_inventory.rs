//! The desktop has no compiler/toolchain dependencies. Share the pure AR04 and
//! call resolvers with production, feeding them only authorized immutable data.
use super::{Catalog, Link, Reply, Tree};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    process::Stdio,
};
use triai_core::package::{Nat, ObjectId, Package};
#[path = "../../../../../../crates/analysis/src/production/architecture/records.rs"]
mod records;
use records::*;
#[path = "../../../../../../crates/analysis/src/production/architecture/manifests.rs"]
mod manifests;
#[path = "atlas_structure.rs"]
mod structure;
pub(super) use structure::architecture;
#[path = "../../../../../../crates/analysis/src/production/s02/pipeline/source_semantics.rs"]
mod source_semantics;
mod source_types {
    use triai_core::package::Nat;
    #[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
    pub struct File {
        pub slot: Option<String>,
        pub path: Vec<u8>,
    }
    #[derive(Debug)]
    pub enum Failure {
        Invalid,
        Cancelled,
    }
    #[derive(Eq, PartialEq)]
    pub enum SymbolRole {
        Declaration,
        UnresolvedCall { site: Nat, start: usize, end: usize },
    }
    pub struct Symbol {
        pub file: Nat,
        pub occurrence: Nat,
        pub spelling: String,
        pub start: usize,
        pub end: usize,
        pub role: SymbolRole,
    }
}
#[cfg(installed_bootstrap)]
pub(super) fn checked_bytes(object: &mut std::fs::File, expected: &str) -> Reply<Vec<u8>> {
    const MAX: u64 = 160 << 20;
    if object.metadata().map_err(|_| "STALE")?.len() > MAX {
        return Err("LIMIT");
    }
    let mut buf = Vec::new();
    object
        .take(MAX + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "STALE")?;
    if buf.len() as u64 > MAX || sha(&buf) != expected {
        return Err("STALE");
    }
    Ok(buf)
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn build_files(t: &Tree, out: &mut Vec<Fact>) -> Reply<()> {
    let files = t
        .blobs
        .iter()
        .filter(|(p, _)| p.ends_with(".gn") || p.rsplit('/').next() == Some("bundle.json"))
        .collect::<Vec<_>>();
    batch(
        t,
        files,
        |path, text| {
            manifests::scan(
                &File {
                    repo: t.name.clone(),
                    commit: t.commit.clone(),
                    path: path.to_owned(),
                    config: "source-only".into(),
                },
                text,
                out,
            );
            Ok(())
        },
        true,
    )
}

fn batch(
    t: &Tree,
    files: Vec<(&String, &String)>,
    mut visit: impl FnMut(&str, &str) -> std::io::Result<()>,
    strict: bool,
) -> Reply<()> {
    if files.is_empty() {
        return Ok(());
    }
    // One cat-file process per pin. Interleave writes and reads so pipe capacity
    // does not bound the selected tree or require a second worker.
    let mut child = crate::setup::import::fetch::command(&t.root.path)?
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "UNAVAILABLE")?;
    let result = (|| -> std::io::Result<()> {
        let mut input = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        for (path, oid) in files {
            writeln!(input, "{oid}")?;
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let len = line
                .trim_end()
                .strip_prefix(&format!("{oid} blob "))
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&n| n <= 8 * 1024 * 1024)
                .ok_or(std::io::ErrorKind::InvalidData)?;
            let mut raw = vec![0; len + 1];
            reader.read_exact(&mut raw)?;
            if raw.pop() != Some(10) {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            match std::str::from_utf8(&raw) {
                Ok(text) if strict || !text.contains('\0') => visit(path, text)?,
                _ if strict => return Err(std::io::ErrorKind::InvalidData.into()),
                _ => continue,
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let success = child.wait().map_err(|_| "UNAVAILABLE")?.success();
    if !success || result.is_err() {
        return Err("STALE");
    }
    Ok(())
}

pub(super) fn build_links(view: &mut Catalog) -> Reply<()> {
    let mut facts = vec![];
    for t in &view.trees {
        if build_files(t, &mut facts).is_err() {
            // A missing provider may disambiguate another. Never certify a partial join.
            view.warnings.push("构建文件读取不完整，本次未显示构建依赖");
            return Ok(());
        }
    }
    let mut edges = vec![];
    manifests::resolve(&facts, &mut edges);
    for e in edges {
        if e.repo == e.target_repo
            || e.target_repo.is_empty()
            || e.status != "verified"
            || !e.gap.is_empty()
        {
            continue;
        }
        let Some(a) = e.evidence.iter().find(|x| x.file.repo == e.repo) else {
            continue;
        };
        let Some(b) = e
            .evidence
            .iter()
            .rev()
            .find(|x| x.file.repo == e.target_repo)
        else {
            continue;
        };
        view.links.push(Link {
            source: e.repo,
            from: a.file.path.clone(),
            source_commit: a.file.commit.clone(),
            line: a.line,
            text: a.text.clone(),
            target: e.target_repo,
            to: b.file.path.clone(),
            target_commit: b.file.commit.clone(),
            end_line: b.line,
            target_text: b.text.clone(),
            kind: "gn-external".into(),
            resource: [
                if e.attrs
                    .get("binding")
                    .is_some_and(|v| v == "component-manifest")
                {
                    "组件清单依赖"
                } else {
                    "构建依赖声明"
                },
                e.attrs.get("consumer_target").map_or("", String::as_str),
                e.attrs["resource"].as_str(),
                e.condition.as_str(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
            status: "verified".into(),
            count: 1,
        });
    }
    Ok(())
}

#[derive(Deserialize)]
struct Documents {
    release: String,
    revisions: BTreeMap<String, (String, String)>,
}
#[derive(Deserialize)]
struct Finding {
    from: String,
    line: usize,
    to: Option<String>,
    target_line: Option<usize>,
    kind: String,
    status: String,
}
struct Source<'a> {
    repo: usize,
    path: source_types::File,
    body: &'a str,
    lines: Vec<usize>,
}
impl<'a> Source<'a> {
    fn line(&self, n: usize) -> Option<&str> {
        let offset = *self.lines.get(n.checked_sub(1)?)?;
        self.body.get(offset..)?.lines().next()
    }
    fn name(&self) -> &str {
        std::str::from_utf8(&self.path.path).unwrap()
    }
}
fn file<'a>(
    view: &mut Catalog,
    tag: &str,
    data: &'a [u8],
    hash: &str,
    revision: Option<&str>,
) -> Option<Source<'a>> {
    let (slot, path): (Option<String>, Vec<u8>) = serde_json::from_str(tag).ok()?;
    let repo = match slot.as_deref() {
        None => 0,
        Some("api") => 1,
        Some(v) => {
            let n = v.strip_prefix("api")?.parse::<usize>().ok()?;
            if n < 2 || v != format!("api{n}") {
                return None;
            }
            n
        }
    };
    let target = view.trees.get(repo)?;
    let name = std::str::from_utf8(&path).ok()?;
    if !target.blobs.contains_key(name)
        || revision.is_some_and(|r| r != target.commit)
        || sha(data) != hash
    {
        return None;
    }
    let body = std::str::from_utf8(data).ok()?;
    view.digests[repo].insert(name.into(), hash.into());
    Some(Source {
        repo,
        path: source_types::File { slot, path },
        body,
        lines: std::iter::once(0)
            .chain(body.match_indices('\n').map(|(i, _)| i + 1))
            .collect(),
    })
}
fn record(
    view: &mut Catalog,
    a: &Source,
    line: usize,
    b: &Source,
    end: usize,
    kind: &str,
    resource: &str,
    verified: bool,
) {
    let (Some(text), Some(target_text)) = (a.line(line), b.line(end)) else {
        return;
    };
    if text.trim().is_empty() || target_text.trim().is_empty() {
        return;
    }
    let src = &view.trees[a.repo];
    let dst = &view.trees[b.repo];
    view.links.push(Link {
        source: src.name.clone(),
        from: a.name().into(),
        source_commit: src.commit.clone(),
        line,
        text: text.into(),
        target: dst.name.clone(),
        to: b.name().into(),
        target_commit: dst.commit.clone(),
        end_line: end,
        target_text: target_text.into(),
        kind: kind.into(),
        resource: resource.into(),
        status: if verified { "verified" } else { "candidate" }.into(),
        count: 1,
    });
}

#[path = "atlas_local.rs"]
mod local;
fn syntax(view: &mut Catalog, p: &Package, files: &BTreeMap<Nat, Source>) -> Option<()> {
    use source_types::{Symbol, SymbolRole};
    let mut positions = BTreeMap::new();
    let mut sites = BTreeMap::new();
    let mut declarations = BTreeSet::new();
    for (id, kind, key) in &p.dictionary {
        if kind != "occurrence" {
            continue;
        }
        let [_, _, local]: [String; 3] = serde_json::from_str(key).ok()?;
        let role: [String; 5] = serde_json::from_str(&local).ok()?;
        if role[3] == "decl" {
            declarations.insert(id);
        }
    }
    for (name, args) in &p.rows {
        match (name.as_str(), args.as_slice()) {
            ("rangeAt", [id, file, lo, hi]) => {
                positions.insert(
                    id,
                    (
                        file,
                        usize::try_from(&lo.0).ok()?,
                        usize::try_from(&hi.0).ok()?,
                    ),
                );
            }
            ("calleeName", [site, id]) => {
                sites.insert(id, site);
            }
            _ => {}
        }
    }
    let mut symbols = vec![];
    for (&id, &(file, start, end)) in &positions {
        let Some(source) = files.get(file) else {
            continue;
        };
        let role = if let Some(site) = sites.get(id) {
            let &(owner, lo, hi) = positions.get(site)?;
            if owner != file {
                return None;
            }
            SymbolRole::UnresolvedCall {
                site: (*site).clone(),
                start: lo,
                end: hi,
            }
        } else if declarations.contains(id) {
            SymbolRole::Declaration
        } else {
            continue;
        };
        symbols.push(Symbol {
            file: file.clone(),
            occurrence: id.clone(),
            spelling: source.body.get(start..end)?.into(),
            start,
            end,
            role,
        });
    }
    let inputs = files
        .iter()
        .map(|(id, f)| (id.clone(), (&f.path, f.body.as_bytes())))
        .collect();
    let index = source_semantics::resolve(&inputs, &symbols, &|| false).ok()?;
    let mut unsupported = BTreeSet::new();
    for call in index.calls.values() {
        if call.reason.as_deref() == Some("unsupported-scope") {
            unsupported.insert(&call.reference);
        }
        let &(file, start, end) = positions.get(&call.reference)?;
        let a = files.get(file)?;
        if let Some(target) = &call.target {
            let &(dest, offset, _) = positions.get(target)?;
            let b = files.get(dest)?;
            record(
                view,
                a,
                a.lines.partition_point(|&v| v <= start),
                b,
                b.lines.partition_point(|&v| v <= offset),
                "call",
                a.body.get(start..end)?,
                true,
            );
        }
    }
    if !unsupported.is_empty() {
        for (site, target) in local::local(files, &symbols) {
            if !unsupported.contains(&site) {
                continue;
            }
            let &(file, start, end) = positions.get(&site)?;
            let &(dest, offset, _) = positions.get(&target)?;
            let a = files.get(file)?;
            if dest != file {
                return None;
            }
            record(
                view,
                a,
                a.lines.partition_point(|&v| v <= start),
                a,
                a.lines.partition_point(|&v| v <= offset),
                "call",
                &format!(
                    "{} · 同一作用域，参数数量相符，类型待核对",
                    a.body.get(start..end)?
                ),
                false,
            );
        }
        view.warnings
            .push("部分调用尚未确定目标，待核对的引用仅供导航");
    }
    Some(())
}

pub(super) fn project(bytes: &[u8], view: &mut Catalog) -> Reply<()> {
    let package = Package::parse(bytes).map_err(|_| "BAD_PACKAGE")?;
    if package.schema != "triai/1" || package.release != "first" {
        return Err("STALE");
    }
    let dict: BTreeMap<_, _> = package
        .dictionary
        .iter()
        .map(|(id, _, key)| (id, key.as_str()))
        .collect();
    let objects: BTreeMap<_, _> = package
        .objects
        .iter()
        .map(|(id, data)| (id, data.as_slice()))
        .collect();
    let mut files = BTreeMap::new();
    let mut docs = BTreeMap::new();
    let mut complete = true;
    for (table, args) in &package.rows {
        if table != "fileIn" {
            continue;
        }
        let [_, id, path, blob] = args.as_slice() else {
            return Err("BAD_PACKAGE");
        };
        let decode = |k: &Nat| {
            serde_json::from_str::<[String; 1]>(dict.get(k).ok_or("BAD_PACKAGE")?)
                .map_err(|_| "BAD_PACKAGE")
        };
        let [tag] = decode(path)?;
        let [hash] = decode(blob)?;
        let raw = objects
            .get(&ObjectId::Number(blob.clone()))
            .ok_or("BAD_PACKAGE")?;
        if let Some(f) = file(view, &tag, raw, &hash, None) {
            files.insert(id.clone(), f);
        } else {
            complete = false
        }
    }
    if !complete || syntax(view, &package, &files).is_none() {
        view.links.clear();
        view.warnings
            .push("部分源码未能与索引对齐，暂不显示调用关系")
    }
    if let Some(grant) = objects.get(&ObjectId::Name("document-grant/1".into())) {
        let id = std::str::from_utf8(grant).map_err(|_| "BAD_PACKAGE")?;
        let raw = objects
            .get(&ObjectId::Name(id.into()))
            .ok_or("BAD_PACKAGE")?;
        let manifest: Documents = serde_json::from_slice(raw).map_err(|_| "BAD_PACKAGE")?;
        if sha(raw) != id || manifest.release != package.release {
            return Err("STALE");
        }
        for (tag, (revision, hash)) in manifest.revisions {
            let data = objects
                .get(&ObjectId::Name(hash.clone()))
                .ok_or("BAD_PACKAGE")?;
            if let Some(f) = file(view, &tag, data, &hash, Some(&revision)) {
                docs.insert(tag, f);
            }
        }
    }
    let mut by_hash = BTreeMap::new();
    for f in files.values().chain(docs.values()) {
        let hash = &view.digests[f.repo][f.name()];
        let entry = by_hash.entry(hash.clone()).or_insert(Some(f));
        if entry.is_some_and(|v| v.path != f.path) {
            *entry = None
        }
    }
    let mut skipped = 0;
    let mut found = false;
    for (key, raw) in &package.objects {
        let ObjectId::Name(id) = key else { continue };
        if !id.starts_with("source-inventory/") {
            continue;
        }
        if found || !(4..=12).any(|n| id.starts_with(&format!("source-inventory/{n}/"))) {
            return Err("BAD_PACKAGE");
        }
        found = true;
        type Skip = serde::de::IgnoredAny;
        let (version, release, _, (rows, _)): (String, String, Skip, (Vec<Finding>, Skip)) =
            serde_json::from_slice(raw).map_err(|_| "BAD_PACKAGE")?;
        if !version.ends_with('/')
            || id != &format!("{version}{}", sha(raw))
            || release != package.release
        {
            return Err("STALE");
        }
        for row in rows {
            let (Some(to), Some(end)) = (row.to, row.target_line) else {
                continue;
            };
            if matches!(
                row.status.as_str(),
                "excluded" | "agent_disputed" | "unknown"
            ) {
                continue;
            }
            let (Some(Some(a)), Some(Some(b))) =
                (by_hash.get(row.from.as_str()), by_hash.get(to.as_str()))
            else {
                skipped += 1;
                continue;
            };
            let md = |f: &Source| {
                matches!(
                    f.name().rsplit('.').next(),
                    Some("md" | "mdx" | "markdown" | "mdown")
                )
            };
            let kind = match (md(a), md(b)) {
                (true, true) => "docs",
                (true, false) | (false, true) => "doccode",
                _ if row.kind == "generated_call" => "call",
                _ => "interface",
            };
            let resource = match row.kind.as_str() {
                "diagnostic_guard" => "诊断条件",
                "clause_implementation" => "对应实现",
                "interface_contract" => "接口约定",
                "exception_guard" => "异常处理",
                "generated_call" => "生成的调用",
                "intrinsic_mapping" => "编译映射",
                "definition_use" => "定义与使用",
                "runtime_binding" => "运行时绑定",
                "list_context" => "列表上下文",
                "api_declaration" => "API 声明",
                "compiler_option" => "编译选项",
                "term" => "术语",
                "reference" => "语法引用",
                "grammar_placeholder" => "语法占位符",
                "binding" => "名称绑定",
                "condition" => "适用条件",
                "exception" => "例外",
                other => other,
            };
            record(
                view,
                a,
                row.line,
                b,
                end,
                kind,
                resource,
                matches!(row.status.as_str(), "verified" | "static_verified"),
            );
        }
    }
    if skipped > 0 {
        view.warnings.push("部分来源无法唯一定位，未显示相应连线")
    }
    Ok(())
}
