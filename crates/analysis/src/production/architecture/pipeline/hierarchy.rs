//! Versioned containment projection. Directory ancestry provides navigation,
//! not semantic dependency. Leaves retain the original AR02 identity even for
//! candidate scopes; only declared membership can witness a shared file.
use super::*;
use serde_json::Value;
const SCHEMA: usize = 1;
#[derive(Serialize, Deserialize, Debug)]
struct Node {
    path: String,
    parent: Option<usize>,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Hierarchy {
    schema: usize,
    repo: String,
    commit: String,
    config: String,
    rules: String,
    revision: String,
    nodes: Vec<Node>,
    shared: Vec<(String, Vec<usize>)>,
}
fn tag<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .ok_or_else(|| invalid("missing scope identity"))
}
fn region(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |x| x.0)
}
fn ancestors(dir: &str, visit: &mut impl FnMut(&str)) {
    if dir.is_empty() {
        visit("");
        return;
    }
    for (i, _) in dir.match_indices('/') {
        visit(&dir[..i])
    }
    visit(dir)
}
pub(super) fn derive(
    repo: &str,
    pin: &Value,
    rules: &str,
    facts: &[Fact],
    fallback: &BTreeMap<String, String>,
    revision: String,
) -> Result<Hierarchy> {
    let commit = tag(pin, "commit")?;
    let config = tag(pin, "config")?;
    let mut dirs = BTreeMap::<String, String>::new();
    let mut decl = BTreeMap::new();
    let mut members = BTreeMap::<&str, BTreeSet<String>>::new();
    for fact in facts {
        let evidence = fact
            .evidence
            .first()
            .ok_or_else(|| invalid("missing component witness"))?;
        let file = &evidence.file;
        if file.repo != repo || file.commit != commit || file.config != config {
            return Err(invalid("component scope mismatch"));
        }
        if fact.kind == "component" {
            if decl.insert(fact.subject.as_str(), fact).is_some() {
                return Err(invalid("duplicate component"));
            }
            ancestors(region(&file.path), &mut |dir| {
                dirs.entry(dir.into()).or_insert_with(|| file.path.clone());
            });
            if fact.status == "declared"
                && let Some(paths) = fact.attrs.get("members")
            {
                members
                    .entry(&fact.subject)
                    .or_default()
                    .extend(serde_json::from_str::<Vec<String>>(paths)?)
            }
        } else if fact.kind == "member" && fact.status == "declared" {
            members
                .entry(&fact.subject)
                .or_default()
                .insert(fact.object.clone());
        }
    }
    if dirs.is_empty() {
        dirs.clone_from(fallback);
    }
    let mut nodes = vec![];
    let mut index = BTreeMap::new();
    for (path, sample) in dirs {
        let parent = path.contains('/').then(|| index[region(&path)]);
        index.insert(path.clone(), nodes.len());
        nodes.push(Node {
            path,
            parent,
            kind: if parent.is_some() {
                "group"
            } else {
                "subsystem"
            }
            .into(),
            fact: None,
            sample: Some(sample),
        });
    }
    let mut ownership = BTreeMap::<String, Vec<usize>>::new();
    for (subject, fact) in decl {
        let path = region(&fact.evidence[0].file.path);
        let package = fact.attrs.get("kind").is_some_and(|v| v == "package");
        for member in members.remove(subject).unwrap_or_default() {
            ownership.entry(member).or_default().push(nodes.len())
        }
        nodes.push(Node {
            path: path.into(),
            parent: Some(index[path]),
            kind: if package { "package" } else { "component" }.into(),
            fact: Some(subject.into()),
            sample: None,
        });
    }
    let shared = ownership
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .collect();
    Ok(Hierarchy {
        schema: SCHEMA,
        repo: repo.into(),
        commit: commit.into(),
        config: config.into(),
        rules: rules.into(),
        revision,
        nodes,
        shared,
    })
}
#[derive(Deserialize)]
struct Input {
    schema: usize,
    scope: String,
    snapshot: String,
    catalog: String,
    rules: String,
    facts: Vec<Fact>,
}
pub fn hierarchy_index(input: &Path, out: &Path) -> Result<()> {
    let metadata = fs::read(input.join("snapshot.json"))?;
    let snapshot: Value = serde_json::from_slice(&metadata)?;
    let components = fs::read(out.join("components.json"))?;
    let ar: Input = serde_json::from_slice(&components)?;
    if ar.schema != SCHEMA
        || ar.scope != "AR02"
        || ar.catalog != snapshot["catalog"]
        || ar.snapshot != sha(&metadata)
    {
        return Err(invalid("stale hierarchy source"));
    }
    let rules = digest(&("ar02/hierarchy/1", include_str!("hierarchy.rs"), &ar.rules));
    let mut facts = BTreeMap::<String, Vec<Fact>>::new();
    for f in ar.facts {
        facts.entry(f.repo.clone()).or_default().push(f)
    }
    let known: BTreeSet<_> = facts
        .iter()
        .filter(|(_, fs)| fs.iter().any(|f| f.kind == "component"))
        .map(|(k, _)| k.clone())
        .collect();
    let mut fallback = BTreeMap::<String, BTreeMap<String, String>>::new();
    let mut hash = Sha256::new();
    for raw in BufReader::new(fs::File::open(input.join("catalog.jsonl"))?).split(b'\n') {
        let raw = raw?;
        hash.update(&raw);
        hash.update(b"\n");
        let file = serde_json::from_slice::<Row>(&raw)?.file;
        if !known.contains(&file.repo) && !file.path.starts_with('.') {
            let root = file.path.split_once('/').map_or("", |x| x.0);
            fallback
                .entry(file.repo)
                .or_default()
                .entry(root.into())
                .or_insert(file.path);
        }
    }
    if format!("{:x}", hash.finalize()) != ar.catalog {
        return Err(invalid("hierarchy catalog mismatch"));
    }
    let cache = out.join("hierarchy-cache");
    fs::create_dir_all(&cache)?;
    let mut hit = 0;
    let mut rows = vec![];
    let mut seen = BTreeSet::new();
    for pin in snapshot["repositories"]
        .as_array()
        .ok_or_else(|| invalid("missing repository inventory"))?
    {
        let name = tag(pin, "repo")?;
        if !seen.insert(name) {
            return Err(invalid("duplicate repository"));
        }
        let local = facts.remove(name).unwrap_or_default();
        let roots = fallback.remove(name).unwrap_or_default();
        let revision = digest(&(&rules, pin, &local, &roots));
        let key = format!("{revision}.json");
        let cached = fs::read(cache.join(&key))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<(String, Hierarchy)>(&bytes).ok());
        let row = if let Some((hash, row)) = cached
            && row.revision == revision
            && row.rules == rules
            && row.repo == name
            && row.commit == pin["commit"]
            && row.config == pin["config"]
            && digest(&row) == hash
        {
            hit += 1;
            row
        } else {
            let row = derive(name, pin, &rules, &local, &roots, revision)?;
            save(&cache, &key, &(digest(&row), &row))?;
            row
        };
        rows.push(row);
    }
    if !facts.is_empty() || !fallback.is_empty() {
        return Err(invalid("unlisted hierarchy source"));
    }
    save(
        out,
        "hierarchy.json",
        &json!({"schema":SCHEMA,"catalog":ar.catalog,"snapshot":ar.snapshot,"components":sha(&components),"rules":rules,"rows":rows}),
    )?;
    eprintln!(
        "AR02 hierarchy: {} reused, {} rebuilt",
        hit,
        rows.len() - hit
    );
    Ok(())
}
