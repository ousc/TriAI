//! Read model for cross-repository declarations, including pins outside HEAD.
//! Only accept a uniquely bound origin, immutable revision and literal manifest ID.
use super::*;
use serde_json::Value;
const CONFIG: &str = ".pre-commit-config.yaml";

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn field<'a>(v: &'a Value, key: &str, lines: &[&str]) -> Option<(&'a str, usize)> {
    let pair = v.get(key)?.as_array()?;
    let value = pair.first()?.as_str()?;
    let line = usize::try_from(pair.get(1)?.as_u64()?).ok()?;
    let text = lines
        .get(line.checked_sub(1)?)?
        .trim_start()
        .trim_start_matches("- ");
    let raw = text.strip_prefix(key)?.strip_prefix(':')?.trim();
    (!value.trim().is_empty()
        && (raw == value || raw == format!("'{value}'") || raw == format!("\"{value}\"")))
    .then_some((value, line))
}
fn hooks(
    file: &File,
    body: &str,
    tree: &Value,
    pins: &Value,
    archive: &Value,
    links: &mut Vec<Value>,
    open: &mut Vec<Value>,
) {
    let lines = body.lines().collect::<Vec<_>>();
    if tree.is_null() {
        open.push(json!([file.repo, CONFIG, "missing or unsupported YAML"]));
        return;
    }
    for dep in list(&tree["repos"]) {
        let Some((url, start)) = field(dep, "repo", &lines) else {
            continue;
        };
        if !url.starts_with("https://") {
            continue;
        }
        let origins = list(pins)
            .iter()
            .filter(|pin| {
                pin["url"]
                    .as_str()
                    .is_some_and(|s| s.trim_end_matches(".git") == url.trim_end_matches(".git"))
            })
            .collect::<Vec<_>>();
        let missing = |why: &str| json!([file.repo, CONFIG, start, why]);
        let [target] = origins.as_slice() else {
            open.push(missing("origin not uniquely bound"));
            continue;
        };
        if target["repo"] == file.repo {
            continue;
        }
        let Some((rev, at)) = field(dep, "rev", &lines).filter(|(s, _)| {
            matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
        }) else {
            open.push(missing("revision not pinned"));
            continue;
        };
        let manifests = list(&archive["manifests"])
            .iter()
            .filter(|m| m["repo"] == target["repo"] && m["commit"] == rev)
            .collect::<Vec<_>>();
        let [manifest] = manifests.as_slice() else {
            open.push(missing("pinned manifest unavailable"));
            continue;
        };
        let defs = manifest["body"]
            .as_str()
            .unwrap_or_default()
            .lines()
            .collect::<Vec<_>>();
        for request in list(&dep["hooks"]) {
            let Some((id, end)) = field(request, "id", &lines) else {
                open.push(missing("nonliteral request"));
                continue;
            };
            let matched = list(&manifest["fields"])
                .iter()
                .filter(|h| h["id"][0] == id)
                .collect::<Vec<_>>();
            let [hook] = matched.as_slice() else {
                open.push(missing("absent or ambiguous id"));
                continue;
            };
            let (Some((_, line)), Some((_, entry)), Some((_, lang))) = (
                field(hook, "id", &defs),
                field(hook, "entry", &defs),
                field(hook, "language", &defs),
            ) else {
                open.push(missing("incomplete declaration"));
                continue;
            };
            let last = end.max(at);
            if start > at || start > end {
                open.push(missing("noncanonical field order"));
                continue;
            }
            links.push(json!({"source":file.repo,"sourceCommit":file.commit,"from":CONFIG,"line":start,"sourceLastLine":last,"text":lines[start-1..last].join("\n"),
 "target":target["repo"],"targetCommit":rev,"to":".pre-commit-hooks.yaml","endLine":line,"targetText":defs[line-1],"entryLine":entry,"languageLine":lang,
 "kind":"interface","resource":format!("提交检查配置 · {id}"),"status":"verified","count":1}));
        }
    }
}

pub(super) fn publish(
    input: &Path,
    out: &Path,
    catalog: &str,
    configs: &[(File, String)],
    facts: &[Fact],
) -> Result<()> {
    let snapshot = fs::read(input.join("snapshot.json"))?;
    let pins: Value = serde_json::from_slice(&snapshot)?;
    if pins["catalog"] != catalog {
        return Err(invalid("catalog mismatch"));
    }
    let mut links = vec![];
    let mut open = vec![];
    let path = input.join("hook-inputs.json");
    let bytes = if path.try_exists()? {
        fs::read(path)?
    } else {
        vec![]
    };
    let archive: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)?
    };
    if !archive.is_null() && archive["schema"] != 1 {
        return Err(invalid("hook input schema"));
    }
    let repos = &pins["repositories"];
    let bound = |f: &File| {
        list(repos)
            .iter()
            .any(|p| p["repo"] == f.repo && p["commit"] == f.commit)
    };
    for (file, body) in configs {
        if !bound(file) {
            return Err(invalid("config revision"));
        }
        hooks(
            file,
            body,
            &archive["configs"][sha(body.as_bytes())],
            repos,
            &archive,
            &mut links,
            &mut open,
        );
    }
    for x in facts.iter().filter(|x| {
        x.kind == "contract"
            && x.attrs
                .get("resource_kind")
                .is_some_and(|s| s == "gn-external")
            && x.repo != x.target_repo
    }) {
        if x.status != "verified" || !x.gap.is_empty() {
            open.push(json!([x.repo, x.subject, x.object, x.gap]));
            continue;
        }
        if !x.evidence.iter().all(|e| bound(&e.file)) {
            return Err(invalid("GN revision"));
        }
        let a = x
            .evidence
            .iter()
            .find(|e| e.file.repo == x.repo)
            .ok_or_else(|| invalid("missing origin"))?;
        let b = x
            .evidence
            .iter()
            .rev()
            .find(|e| e.file.repo == x.target_repo)
            .ok_or_else(|| invalid("missing provider"))?;
        let label = if x.attrs.get("binding").is_some_and(|s|s=="component-manifest") {
            "组件清单依赖"
        } else {
            "构建依赖声明"
        };
        let context = if x.condition.is_empty() {
            String::new()
        } else {
            format!(" · {}", x.condition)
        };
        links.push(json!({"source":x.repo,"sourceCommit":a.file.commit,"from":a.file.path,"line":a.line,"text":a.text,
 "target":x.target_repo,"targetCommit":b.file.commit,"to":b.file.path,"endLine":b.line,"targetText":b.text,
 "kind":"gn-external","resource":format!("{label} · {} · {}{}",x.attrs["consumer_target"],x.attrs["resource"],context),
 "status":"verified","count":1,"binding":x.attrs.get("binding"),"evidence":x.evidence}));
    }
    links.sort_by_cached_key(Value::to_string);
    open.sort_by_cached_key(Value::to_string);
    save(
        out,
        "contracts.json",
        &json!({"schema":1,"catalog":catalog,"snapshot":sha(&snapshot),"inputs":sha(&bytes),"rules":version(),"links":links,"open":open}),
    )
}

pub fn contracts_index(input: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out)?;
    let mut blob = fs::File::open(input.join("inputs.bin"))?;
    let mut catalog = Sha256::new();
    let mut facts = vec![];
    let mut configs = vec![];
    for raw in BufReader::new(fs::File::open(input.join("catalog.jsonl"))?).split(b'\n') {
        let raw = raw?;
        catalog.update(&raw);
        catalog.update(b"\n");
        let row: Row = serde_json::from_slice(&raw)?;
        let path = &row.file.path;
        if !(path == CONFIG
            || path.ends_with(".gn")
            || path.rsplit('/').next() == Some("bundle.json"))
        {
            continue;
        }
        let (Some(off), Some(size), Some(hash)) = (row.offset, row.size, row.hash) else {
            continue;
        };
        if size > 64 * 1024 * 1024 {
            continue;
        }
        blob.seek(io::SeekFrom::Start(off))?;
        let mut buf = vec![0; size];
        blob.read_exact(&mut buf)?;
        if sha(&buf) != hash {
            return Err(invalid("manifest content mismatch"));
        }
        let Ok(body) = String::from_utf8(buf) else {
            continue;
        };
        if path == CONFIG {
            configs.push((row.file, body))
        } else {
            manifests::scan(&row.file, &body, &mut facts)
        }
    }
    let mut resolved = vec![];
    manifests::resolve(&facts, &mut resolved);
    publish(
        input,
        out,
        &format!("{:x}", catalog.finalize()),
        &configs,
        &resolved,
    )
}
