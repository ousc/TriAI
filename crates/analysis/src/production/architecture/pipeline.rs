mod collector;
pub mod live;
mod hierarchy;
pub use hierarchy::hierarchy_index;
mod structure;
pub use structure::{components_index, component_tree, component_imports};
use super::graph::{Edge, edges, layout};
use super::*;
use serde_json::json;
use std::{
    fs,
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, Write},
    path::Path,
    time::Instant,
};
mod bindings;
mod examples;
mod guide;
pub fn atlas_index(input: &Path, out: &Path) -> Result<()> {
    contracts_index(input, out)?;
    enrich(input, out)?;
    components_index(input, out)?;
    hierarchy_index(input, out)?;
    component_tree(input, out)?;
    component_imports(input, out)
}
fn enrich(input: &Path, out: &Path) -> Result<()> {
    let mut model: serde_json::Value =
        serde_json::from_reader(BufReader::new(fs::File::open(out.join("contracts.json"))?))?;
    let (mut links, mut open) = examples::discover(input)?;
    links.extend(guide::discover(input)?);
    native_links::partition(native_links::discover(input)?, &mut links, &mut open);
    for edge in &mut links {
        if edge["relation"].is_null() {
            let name = edge["resource"]
                .as_str()
                .unwrap_or_default()
                .split(" · ")
                .next()
                .unwrap_or_default()
                .to_owned();
            edge["relation"] = json!(name);
        }
    }
    links.sort_by_cached_key(serde_json::Value::to_string);
    model["links"] = json!(links);
    model["open"] = json!(open);
    model["scope"] = json!("catalog");
    save(out, "semantic.json", &model)
}
pub use bindings::contracts_index;
type Result<T> = io::Result<T>;
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}
#[derive(Deserialize)]
struct Row {
    file: File,
    offset: Option<u64>,
    size: Option<usize>,
    hash: Option<String>,
    role: String,
}
#[derive(Serialize, Deserialize)]
struct Model {
    release: String,
    rules: String,
    repositories: Vec<serde_json::Value>,
    facts: Vec<Fact>,
    edges: Vec<Edge>,
    levels: BTreeMap<String, usize>,
    scc: Vec<Vec<String>>,
    open: Vec<String>,
}
fn save(path: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let tmp = path.join(format!(".{name}.{}", std::process::id()));
    let mut w = BufWriter::new(fs::File::create(&tmp)?);
    serde_json::to_writer(&mut w, value)?;
    w.flush()?;
    fs::rename(tmp, path.join(name))
}
fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn version() -> String {
    digest(&(
        include_str!("mod.rs"),
        include_str!("pipeline.rs"),
        include_str!("pipeline/bindings.rs"),
        (
            include_str!("native_links.rs"),
            include_str!("native_calls.rs"),
            include_str!("../protocol_path.rs"),
            include_str!("pipeline/examples.rs"),
            include_str!("pipeline/guide.rs"),
            include_str!("../source_inventory/guide.rs"),
        ),
        include_str!("components.rs"),
        include_str!("contracts.rs"),
        include_str!("products.rs"),
        include_str!("roles.rs"),
        include_str!("graph.rs"),
        include_str!("manifests.rs"),
    ))
}
type Index = BTreeMap<String, (u64, usize, String)>;
fn read_cache(cache: &Path) -> Result<(Index, Option<fs::File>)> {
    if !cache.join("current").exists() {
        return Ok((Index::new(), None));
    }
    let id = fs::read_to_string(cache.join("current"))?;
    if id.len() != 64 || !id.bytes().all(|x| x.is_ascii_hexdigit()) {
        return Err(invalid("cache id"));
    }
    let bytes = fs::read(cache.join(format!("{id}.idx")))?;
    if sha(&bytes) != id {
        return Err(invalid("cache manifest"));
    }
    Ok((
        serde_json::from_slice(&bytes)?,
        Some(fs::File::open(cache.join(id))?),
    ))
}
fn scan(file: &File, bytes: &[u8]) -> Vec<Fact> {
    let mut out = vec![];
    if let Ok(s) = std::str::from_utf8(bytes) {
        for adapter in [
            components::scan,
            manifests::scan,
            roles::scan,
            contracts::scan,
            products::scan,
        ] {
            adapter(file, s, &mut out);
        }
    }
    if bytes.get(257..262) == Some(b"ustar") {
        products::scan_tar(file, bytes, &mut out)
    }
    out
}
fn checkpoint(path: &Path, stage: &str, items: &[Fact]) -> Result<()> {
    let mut counts = BTreeMap::new();
    let mut h = Sha256::new();
    for f in items {
        *counts.entry((&f.kind, &f.status)).or_insert(0usize) += 1;
        h.update(serde_json::to_vec(f)?);
    }
    let rows: Vec<_> = counts
        .into_iter()
        .map(|((kind, status), n)| json!([kind, status, n]))
        .collect();
    eprintln!("{stage} {}", items.len());
    save(
        path,
        &format!("{stage}.json"),
        &json!({"stage":stage,"n":items.len(),"distribution":rows,"digest":format!("{:x}",h.finalize())}),
    )
}
fn support_map(model: &Model) -> BTreeMap<String, BTreeSet<String>> {
    let mut m = BTreeMap::<String, BTreeSet<String>>::new();
    for f in &model.facts {
        let k = digest(&(
            &f.stage,
            &f.kind,
            &f.repo,
            &f.subject,
            &f.target_repo,
            &f.object,
            &f.condition,
            &f.status,
        ));
        m.entry(k).or_default().insert(f.id());
    }
    m
}
fn delta(prev: Option<&Path>, model: &Model, out: &Path) -> Result<()> {
    let Some(p) = prev else {
        return save(
            out,
            "delta.json",
            &json!({"base":null,"target":model.release}),
        );
    };
    let previous: Model =
        serde_json::from_reader(BufReader::new(fs::File::open(p.join("architecture.json"))?))?;
    let old = support_map(&previous);
    let new = support_map(model);
    let mut changes = vec![];
    let empty = BTreeSet::new();
    for k in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let a = old.get(k).unwrap_or(&empty);
        let b = new.get(k).unwrap_or(&empty);
        if a != b {
            changes.push(json!({"bucket":k,"added":b.difference(a).collect::<Vec<_>>(),"removed":a.difference(b).collect::<Vec<_>>(),"survives":!b.is_empty()}))
        }
    }
    save(
        out,
        "delta.json",
        &json!({"base":previous.release,"target":model.release,"same_rules":previous.rules==model.rules,"changes":changes}),
    )
}
pub fn run(input: &Path, out: &Path, cache: &Path, prev: Option<&Path>) -> Result<()> {
    let start = Instant::now();
    fs::create_dir_all(out)?;
    fs::create_dir_all(cache)?;
    let rules = version();
    let (index, mut old) = read_cache(cache)?;
    let mut next = Index::new();
    let tmp = cache.join(format!("next.{}", std::process::id()));
    let mut pack = BufWriter::new(fs::File::create(&tmp)?);
    let mut blob = fs::File::open(input.join("inputs.bin"))?;
    let mut entries = Vec::new();
    let mut names = BTreeSet::new();
    let mut pins = BTreeMap::new();
    let mut ranges = BTreeMap::new();
    let mut trace = BufWriter::new(fs::File::create(out.join("reads.jsonl"))?);
    let mut catalog = Sha256::new();
    let mut hits = 0usize;
    let mut misses = 0usize;
    let mut skipped = BTreeMap::new();
    let mut raw = Vec::new();
    let mut configs = Vec::new();
    let mut pos = 0u64;
    for line in BufReader::new(fs::File::open(input.join("catalog.jsonl"))?).lines() {
        let line = line?;
        catalog.update(line.as_bytes());
        catalog.update(b"\n");
        let row: Row = serde_json::from_str(&line)?;
        let f = row.file;
        names.insert(f.repo.clone());
        let pin = (&f.commit, &f.config);
        if let Some(prev) = pins.insert(f.repo.clone(), (f.commit.clone(), f.config.clone())) {
            if (&prev.0, &prev.1) != pin {
                return Err(invalid("mixed revision/config"));
            }
        }
        if ranges.insert(f.clone(), (row.offset, row.size)).is_some() {
            return Err(invalid("duplicate file"));
        }
        entries.push(f.clone());
        let (Some(off), Some(size), Some(hash)) = (row.offset, row.size, row.hash) else {
            *skipped.entry(row.role).or_insert(0usize) += 1;
            continue;
        };
        if size > 64 * 1024 * 1024 {
            blob.seek(io::SeekFrom::Start(off))?;
            let mut hasher = Sha256::new();
            let mut block = [0u8; 65536];
            let mut left = size;
            while left > 0 {
                let n = left.min(block.len());
                blob.read_exact(&mut block[..n])?;
                hasher.update(&block[..n]);
                left -= n;
            }
            if format!("{:x}", hasher.finalize()) != hash {
                return Err(invalid("large content hash"));
            }
            *skipped.entry("size-limit".to_string()).or_insert(0usize) += 1;
            writeln!(trace, "{}", json!([f.repo, f.path, hash, "size-limit"]))?;
            continue;
        }
        let mut buf = vec![0; size];
        blob.seek(io::SeekFrom::Start(off))?;
        blob.read_exact(&mut buf)?;
        if sha(&buf) != hash {
            return Err(invalid("content hash"));
        }
        if f.path == ".pre-commit-config.yaml" {
            if let Ok(body) = std::str::from_utf8(&buf) {
                configs.push((f.clone(), body.to_owned()));
            }
        }
        let key = digest(&(&rules, &f.repo, &f.path, &f.config, &hash, &row.role));
        let mut results: Vec<Fact> = if let Some((at, len, sum)) = index.get(&key) {
            let r = old.as_mut().unwrap();
            r.seek(io::SeekFrom::Start(*at))?;
            let mut b = vec![0; *len];
            r.read_exact(&mut b)?;
            if &sha(&b) != sum {
                return Err(invalid("cache shard"));
            }
            hits += 1;
            serde_json::from_slice(&b)?
        } else {
            misses += 1;
            let mut local = f.clone();
            local.commit.clear();
            if row.role == "binary" || row.role == "encoding" {
                let mut out = vec![];
                if buf.get(257..262) == Some(b"ustar") {
                    products::scan_tar(&local, &buf, &mut out)
                }
                out
            } else {
                scan(&local, &buf)
            }
        };
        let encoded = serde_json::to_vec(&results)?;
        next.insert(key.clone(), (pos, encoded.len(), sha(&encoded)));
        pack.write_all(&encoded)?;
        pos += encoded.len() as u64;
        writeln!(trace, "{}", json!([f.repo, f.path, key, results.len()]))?;
        for fact in &mut results {
            for e in &mut fact.evidence {
                if e.file.repo != f.repo
                    || e.file.path != f.path
                    || e.file.config != f.config
                    || buf.get(e.start..e.end) != Some(e.text.as_bytes())
                {
                    return Err(invalid(&format!(
                        "bad local evidence {} {} {}",
                        fact.kind, f.path, e.line
                    )));
                }
                e.file.commit = f.commit.clone();
            }
        }
        raw.extend(results);
        if entries.len() % 20000 == 0 {
            eprintln!("files {} observations {}", entries.len(), raw.len());
        }
    }
    trace.flush()?;
    pack.flush()?;
    let encoded = serde_json::to_vec(&next)?;
    let id = sha(&encoded);
    fs::rename(tmp, cache.join(&id))?;
    fs::write(cache.join(format!("{id}.idx")), encoded)?;
    let pending = cache.join(format!("current.{}", std::process::id()));
    fs::write(&pending, id)?;
    fs::rename(pending, cache.join("current"))?;
    drop(index);
    drop(next);
    drop(old);
    let scan_ms = start.elapsed().as_millis();
    let mut facts = vec![];
    for stage in [
        "AR02", "AR04", "AR06", "AR05", "AR03", "AR01", "AR07", "AR08", "AR09",
    ] {
        let mut added = Vec::new();
        raw.retain_mut(|r| {
            if r.stage == stage {
                added.push(std::mem::take(r));
                false
            } else {
                true
            }
        });
        let idx = facts.len();
        facts.extend(added);
        let mut more = vec![];
        match stage {
            "AR02" => {
                components::resolve(&facts, &mut more);
                facts.append(&mut more);
                components::inventory(&facts, &entries, &mut more);
            }
            "AR04" => {
                contracts::resolve(&facts, &mut more);
                manifests::resolve(&facts, &mut more);
            }
            "AR06" => {
                products::resolve(&facts, &mut more);
                facts.append(&mut more);
                products::inventory(&facts, &entries, &mut more);
            }
            "AR03" => roles::capabilities(&facts, &mut more),
            "AR01" => roles::roles(&facts, &mut more),
            "AR08" => roles::deviations(&facts, &mut more),
            "AR05" => {
                let e = edges(&facts);
                save(out, "buckets.json", &e)?;
            }
            "AR07" => {
                let e = edges(&facts);
                save(out, "layers.json", &layout(&names, &e))?;
            }
            _ => {}
        }
        facts.extend(more);
        facts[idx..].sort();
        facts.dedup();
        checkpoint(out, stage, &facts[idx..])?;
        save(
            out,
            "progress.json",
            &json!({"stage":stage,"facts":facts.len(),"elapsed_ms":start.elapsed().as_millis()}),
        )?;
    }
    if !raw.is_empty() {
        return Err(invalid("unregistered observation stage"));
    }
    let mut checked = BTreeSet::new();
    for f in &facts {
        if f.status == "verified" && (f.evidence.is_empty() || !f.gap.is_empty()) {
            return Err(invalid("unsupported assertion"));
        }
        for e in &f.evidence {
            if !checked.insert(e) {
                continue;
            }
            let Some((Some(off), Some(size))) = ranges.get(&e.file) else {
                return Err(invalid("missing source"));
            };
            if e.end <= e.start || e.end > *size || e.end - e.start != e.text.len() {
                return Err(invalid(&format!("bad derived span {:?}", e)));
            }
            let mut bytes = vec![0; e.text.len()];
            blob.seek(io::SeekFrom::Start(off + e.start as u64))?;
            blob.read_exact(&mut bytes)?;
            if bytes != e.text.as_bytes() {
                return Err(invalid("derived evidence mismatch"));
            }
        }
    }
    let evidence_count = checked.len();
    drop(checked);
    drop(ranges);
    let repositories = pins
        .into_iter()
        .map(|(repo, (commit, config))| json!({"repo":repo,"commit":commit,"config":config}))
        .collect();
    let edges = edges(&facts);
    let (scc, levels) = layout(&names, &edges);
    let open = names
        .iter()
        .filter(|n| !edges.iter().any(|e| &e.source == *n || &e.target == *n))
        .cloned()
        .collect();
    let catalog = format!("{:x}", catalog.finalize());
    if input.join("snapshot.json").try_exists()? {
        bindings::publish(input, out, &catalog, &configs, &facts)?;
        enrich(input, out)?;
    }
    let release = digest(&(&rules, catalog));
    let model = Model {
        release,
        rules,
        repositories,
        facts,
        edges,
        levels,
        scc,
        open,
    };
    delta(prev, &model, out)?;
    save(out, "architecture.json", &model)?;
    overview(&model, out)?;
    save(
        out,
        "stats.json",
        &json!({"release":model.release,"files":entries.len(),"skipped":skipped,"scan_ms":scan_ms,"elapsed_ms":start.elapsed().as_millis(),"hits":hits,"misses":misses,"model_requests":0,"tokens":0,"evidence":evidence_count,"facts":model.facts.len(),"edges":model.edges.len()}),
    )
}

fn overview(model: &Model, out: &Path) -> Result<()> {
    let mut selected = BTreeSet::new();
    let mut counts = BTreeMap::<String, BTreeMap<String, usize>>::new();
    let mut quota = BTreeMap::new();
    for (i, f) in model.facts.iter().enumerate() {
        *counts
            .entry(f.repo.clone())
            .or_default()
            .entry(f.kind.clone())
            .or_default() += 1;
        let n = quota.entry((&f.repo, &f.kind, &f.status)).or_insert(0usize);
        if *n < 12 {
            selected.insert(i);
        }
        *n += 1;
    }
    for e in &model.edges {
        // File readers need every verified declaration, including multiple
        // occurrences of one contract in separate files of the same repo.
        if e.status == "verified" {
            selected.extend(e.supports.iter().copied());
        } else {
            selected.extend(e.supports.iter().take(4).copied());
        }
    }
    let map: BTreeMap<_, _> = selected
        .iter()
        .copied()
        .enumerate()
        .map(|(a, b)| (b, a))
        .collect();
    let rows: Vec<_> = selected.iter().map(|&i| &model.facts[i]).collect();
    let edges:Vec<_>=model.edges.iter().map(|e|{
 let supports:Vec<_>=e.supports.iter().filter_map(|n|map.get(n)).collect();
 json!({"source":e.source,"target":e.target,"kind":e.kind,"condition":e.condition,"status":e.status,
 "total":e.supports.len(),"hidden":e.supports.len()-supports.len(),"supports":supports})
 }).collect();
    save(
        out,
        "overview.json",
        &json!({"release":model.release,"rules":model.rules,"repositories":model.repositories,"total_facts":model.facts.len(),"counts":counts,"facts":rows,"indices":selected,"edges":edges,"levels":model.levels,"scc":model.scc,"open":model.open}),
    )
}
/// Regenerate the lightweight view offline from a sealed projection.
pub fn project(out: &Path) -> Result<()> {
    let model: Model = serde_json::from_reader(BufReader::new(fs::File::open(
        out.join("architecture.json"),
    )?))?;
    if model.edges != edges(&model.facts) {
        return Err(invalid("invalid drilldown bucket"));
    }
    overview(&model, out)
}
