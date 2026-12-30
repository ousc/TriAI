//! AR02 projection for offline readers. Member lists index source navigation;
//! membership cannot establish ordering, execution or an owner of a call.
use super::*;

pub fn components_index(input: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out)?;
    let metadata = fs::read(input.join("snapshot.json"))?;
    let snapshot: serde_json::Value = serde_json::from_slice(&metadata)?;
    let mut catalog = Sha256::new();
    let mut blob = fs::File::open(input.join("inputs.bin"))?;
    let mut available = BTreeSet::new();
    let mut facts = vec![];
    let mut members: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut scopes = BTreeMap::<String, Fact>::new();
    for raw in BufReader::new(fs::File::open(input.join("catalog.jsonl"))?).split(b'\n') {
        let raw = raw?;
        catalog.update(&raw);
        catalog.update(b"\n");
        let row: Row = serde_json::from_slice(&raw)?;
        let file = &row.file;
        available.insert((file.repo.clone(), file.path.clone()));
        let leaf = file.path.rsplit('/').next().unwrap_or_default();
        let manifest = matches!(leaf, "bundle.json" | "BUILD.gn");
        let build = leaf == "CMakeLists.txt" || leaf.ends_with(".cmake");
        if !manifest
            && !build
            && !matches!(
                leaf.rsplit('.').next().unwrap_or_default(),
                "cj" | "go"
                    | "java"
                    | "kt"
                    | "scala"
                    | "proto"
                    | "cpp"
                    | "cc"
                    | "cxx"
                    | "h"
                    | "hpp"
                    | "cs"
                    | "rs"
            )
        {
            continue;
        }
        let (Some(off), Some(size), Some(hash)) = (row.offset, row.size, row.hash) else {
            continue;
        };
        blob.seek(io::SeekFrom::Start(off))?;
        let mut bytes = vec![0; size];
        blob.read_exact(&mut bytes)?;
        if sha(&bytes) != hash {
            return Err(invalid("component input mismatch"));
        }
        let Ok(source) = String::from_utf8(bytes) else {
            continue;
        };
        let mut local = vec![];
        if manifest {
            manifests::scan(file, &source, &mut local)
        } else {
            components::scan(file, &source, &mut local)
        }
        for mut fact in local {
            if fact.kind == "gn-target" {
                fact.attrs.insert("kind".into(), fact.object.clone());
                fact.object = fact.subject.clone();
                fact.subject = format!("gn:{}", fact.id());
                fact.kind = "component".into();
                fact.stage = "AR02".into();
            }
            if fact.stage != "AR02" {
                continue;
            }
            if fact.kind == "member" && !build {
                members
                    .entry(fact.subject.clone())
                    .or_default()
                    .insert(fact.object.clone());
                scopes
                    .entry(fact.subject.clone())
                    .and_modify(|prev| {
                        if fact < *prev {
                            prev.clone_from(&fact)
                        }
                    })
                    .or_insert(fact);
            } else if fact.status == "declared"
                && matches!(
                    fact.kind.as_str(),
                    "component" | "member" | "order" | "link" | "object-input"
                )
            {
                facts.push(fact);
            }
        }
    }
    let catalog = format!("{:x}", catalog.finalize());
    if snapshot["catalog"] != catalog {
        return Err(invalid("component catalog mismatch"));
    }
    components::resolve(&scopes.into_values().collect::<Vec<_>>(), &mut facts);
    facts.retain(|f| f.kind != "member" || available.contains(&(f.repo.clone(), f.object.clone())));
    for f in &mut facts {
        if f.kind == "component"
            && let Some(paths) = members.get(&f.subject)
        {
            f.attrs
                .insert("members".into(), serde_json::to_string(paths)?);
        }
    }
    facts.sort();
    facts.dedup();
    save(
        out,
        "components.json",
        &json!({"schema":1,"scope":"AR02","catalog":catalog,"snapshot":sha(&metadata),"rules":digest(&(components::VERSION,manifests::VERSION,include_str!("structure.rs"),include_str!("../components.rs"),include_str!("../manifests.rs"))),"facts":facts}),
    )
}

/// Regenerate the same-repository portion separately from cross-repository
/// imports. This uses the same lexical rules and scoped package resolver.
pub fn component_imports(input: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out)?;
    let metadata = fs::read(input.join("snapshot.json"))?;
    let snapshot: serde_json::Value = serde_json::from_slice(&metadata)?;
    let mut hasher = Sha256::new();
    io::copy(
        &mut fs::File::open(input.join("catalog.jsonl"))?,
        &mut hasher,
    )?;
    let catalog = format!("{:x}", hasher.finalize());
    if snapshot["catalog"] != catalog {
        return Err(invalid("imports catalog mismatch"));
    }
    let (mut links, open) = examples::discover_scope(input, true)?;
    for edge in &mut links {
        edge["relation"] = json!("导入声明");
    }
    links.sort_by_cached_key(serde_json::Value::to_string);
    save(
        out,
        "component-imports.json",
        &json!({"schema":1,"scope":"imports","catalog":catalog,"snapshot":sha(&metadata),"rules":digest(&(include_str!("structure.rs"),include_str!("examples.rs"))),"links":links,"open":open}),
    )
}

/// Independently refresh the declared CMake directory graph. Keep even
/// intermediate scripts without targets, since these witness scope reachability.
pub fn component_tree(input: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out)?;
    let metadata = fs::read(input.join("snapshot.json"))?;
    let snapshot: serde_json::Value = serde_json::from_slice(&metadata)?;
    let mut catalog = Sha256::new();
    let mut blob = fs::File::open(input.join("inputs.bin"))?;
    let mut facts = Vec::new();
    for raw in BufReader::new(fs::File::open(input.join("catalog.jsonl"))?).split(b'\n') {
        let raw = raw?;
        catalog.update(&raw);
        catalog.update(b"\n");
        let row: Row = serde_json::from_slice(&raw)?;
        if row.file.path.rsplit('/').next() != Some("CMakeLists.txt") {
            continue;
        }
        let (Some(off), Some(size), Some(hash)) = (row.offset, row.size, row.hash) else {
            continue;
        };
        blob.seek(io::SeekFrom::Start(off))?;
        let mut bytes = vec![0; size];
        blob.read_exact(&mut bytes)?;
        if sha(&bytes) != hash {
            return Err(invalid("directory manifest mismatch"));
        }
        let Ok(source) = String::from_utf8(bytes) else {
            continue;
        };
        let mut local = vec![];
        components::scan(&row.file, &source, &mut local);
        facts.extend(
            local
                .into_iter()
                .filter(|f| f.kind == "subdirectory" && f.status == "declared"),
        );
    }
    let catalog = format!("{:x}", catalog.finalize());
    if snapshot["catalog"] != catalog {
        return Err(invalid("directory catalog mismatch"));
    }
    facts.sort();
    facts.dedup();
    save(
        out,
        "subdirectories.json",
        &json!({"schema":1,"scope":"AR02","catalog":catalog,"snapshot":sha(&metadata),"rules":digest(&(components::VERSION,include_str!("structure.rs"),include_str!("../components.rs"))),"facts":facts}),
    )
}
