//! Source-only S14 projection. All writes land in a fresh directory, and the
//! completion receipt is the last write. Never attach candidates to v1 facts.
use super::*;
#[path = "native_index.rs"]
mod native_index;
#[path = "slice_cache.rs"]
mod slice_cache;
use crate::production::{
    denominator,
    observation::Read,
    read_trace::{FrozenTrace, Member, Outcome, Query, ToolRead},
};
pub use native_index::Grant;
use retrieval::{Index, Search};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File as Fs},
    io::{self, BufRead, BufReader, BufWriter, Read as _, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Instant,
};
type Result<T> = io::Result<T>;
fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest(data: &impl Serialize) -> String {
    hex(&serde_json::to_vec(data).unwrap())
}
fn write_json(path: PathBuf, item: &impl Serialize) -> Result<()> {
    let mut w = BufWriter::new(Fs::create(path)?);
    serde_json::to_writer(&mut w, item)?;
    w.flush()
}
struct Lines {
    w: BufWriter<Fs>,
    pos: u64,
}
impl Lines {
    fn new(root: &Path, name: &str) -> Result<Self> {
        Ok(Self {
            w: BufWriter::new(Fs::create(root.join(format!("{name}.jsonl")))?),
            pos: 0,
        })
    }
    fn add(&mut self, item: &impl Serialize) -> Result<u64> {
        let pos = self.pos;
        let data = serde_json::to_vec(item)?;
        self.w.write_all(&data)?;
        self.w.write_all(b"\n")?;
        self.pos += 1 + data.len() as u64;
        Ok(pos)
    }
    fn flush(&mut self) -> Result<()> {
        self.w.flush()
    }
}
#[derive(Deserialize)]
struct Input {
    file: File,
    role: String,
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    size: usize,
    #[serde(default)]
    hash: String,
}
struct Corpus {
    snapshot_hash: String,
    catalog_hash: String,
    units: Vec<Input>,
    by_name: HashMap<(String, String), usize>,
    data: RefCell<Fs>,
    id: String,
}
impl Corpus {
    fn open(dir: &Path) -> Result<Self> {
        let snapshot = fs::read(dir.join("snapshot.json"))?;
        let snap: Value = serde_json::from_slice(&snapshot)?;
        let cat = fs::read(dir.join("catalog.jsonl"))?;
        if snap["catalog"] != hex(&cat) {
            return Err(bad("catalog digest"));
        }
        let mut units = vec![];
        let mut by_name = HashMap::new();
        for line in cat.split(|&x| x == 10).filter(|x| !x.is_empty()) {
            let row: Input = serde_json::from_slice(line)?;
            if !matches!(row.role.as_str(), "source" | "document") {
                continue;
            }
            if by_name
                .insert((row.file.repo.clone(), row.file.path.clone()), units.len())
                .is_some()
            {
                return Err(bad("duplicate file"));
            }
            units.push(row);
        }
        Ok(Self {
            units,
            by_name,
            data: RefCell::new(Fs::open(dir.join("inputs.bin"))?),
            id: digest(&snap),
            snapshot_hash: hex(&snapshot),
            catalog_hash: hex(&cat),
        })
    }
    fn read(&self, i: usize) -> Result<String> {
        let u = &self.units[i];
        let mut f = self.data.borrow_mut();
        f.seek(SeekFrom::Start(u.offset))?;
        let mut v = vec![0; u.size];
        f.read_exact(&mut v)?;
        if hex(&v) != u.hash {
            return Err(bad("unit digest"));
        }
        String::from_utf8(v).map_err(|_| bad("source encoding"))
    }
    fn locate(&self, f: &File) -> Option<usize> {
        let &id = self.by_name.get(&(f.repo.clone(), f.path.clone()))?;
        (self.units[id].file.commit == f.commit).then_some(id)
    }
}
#[derive(Serialize)]
struct Site<'a> {
    id: usize,
    file: &'a File,
    point: &'a Point,
}
#[derive(Deserialize)]
struct Stored {
    point: Point,
}
struct Reader {
    f: BufReader<Fs>,
    buf: Vec<u8>,
}
impl Reader {
    fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            f: BufReader::new(Fs::open(root.join("points.jsonl"))?),
            buf: vec![],
        })
    }
    fn at(&mut self, at: u64) -> Result<Point> {
        self.f.seek(SeekFrom::Start(at))?;
        self.buf.clear();
        self.f.read_until(10, &mut self.buf)?;
        Ok(serde_json::from_slice::<Stored>(&self.buf)?.point)
    }
}
fn rules() -> String {
    digest(&(
        include_str!("mod.rs"),
        include_str!("location.rs"),
        include_str!("verify.rs"),
        include_str!("query.rs"),
        include_str!("../grammar_rules.rs"),
        include_str!("engine.rs"),
        include_str!("prose.rs"),
        include_str!("concepts.rs"),
        include_str!("points.rs"),
        (
            include_str!("slice.rs"),
            include_str!("static_archive.rs"),
            include_str!("ast_bindings.rs"),
            include_str!("summary.rs"),
            include_str!("native_index.rs"),
            include_str!("slice_cache.rs"),
            include_str!("predicate.rs"),
        ),
        include_str!("pairing.rs"),
        include_str!("retrieval.rs"),
        include_str!("proposals.rs"),
        include_str!("../denominator.rs"),
        include_str!("../read_trace.rs"),
    ))
}
fn docs(c: &Corpus, root: &Path) -> Result<Vec<(File, Duty)>> {
    let mut docs = vec![];
    let mut duties = vec![];
    // Keep whole statements independently searchable alongside the arms.
    // Each interpretation is paired using its own text, conditions and roles.
    let mut contexts = vec![];
    let mut dfile = Lines::new(root, "duties")?;
    let mut denominator = Lines::new(root, "observations")?;
    for (i, u) in c
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| u.role == "document")
    {
        let text = c.read(i)?;
        for (n, row) in denominator::inventory(&u.file.path, &text)
            .iter()
            .enumerate()
        {
            denominator.add(
                &json!({"file":u.file,"ordinal":n,"kind":row.kind,"name":row.name,"line":row.line}),
            )?;
        }
        let parsed = prose::extract(&u.file, &text);
        let mut begin = 0;
        for (i,d) in parsed.iter().enumerate() {
            if parsed[begin].span != d.span {
                begin = i;
            }
            let mut d = d.clone();
            let siblings = parsed[begin..].split(|s| s.span != d.span).next().unwrap();
            if let Some(span) = prose::arm_span(&d, siblings) {
                contexts.push((duties.len(), docs.len(), d.clone()));
                d.roles.push(Role {
                    kind: "statement".into(),
                    span: std::mem::replace(&mut d.span, span),
                    ..Role::default()
                });
            }
            if text.get(d.span.start..d.span.end) != Some(&d.span.text) {
                return Err(bad("unaligned prose"));
            }
            dfile.add(
                &json!({"file":u.file,"id":duties.len(),"key":digest(&(&u.file,&d)),"duty":d}),
            )?;
            duties.push((docs.len(), d));
        }
        docs.push((u.file.clone(), text));
    }
    // Appending the contexts leaves existing task ordinals intact. The
    // parent link avoids double-counting an alternative as two obligations.
    for (arm,doc,d) in contexts {
        let file=&docs[doc].0;
        dfile.add(&json!({"file":file,"id":duties.len(),"key":digest(&(file,&d)),
            "arm_id":arm,"duty":d}))?;
        duties.push((doc,d));
    }
    dfile.flush()?;
    denominator.flush()?;
    write_json(root.join("concepts.json"), &concepts::build(&docs, &duties))?;
    Ok(duties
        .into_iter()
        .map(|(i, d)| (docs[i].0.clone(), d))
        .collect())
}
fn scan(c: &Corpus, root: &Path, cache: &Path, index: &mut Index) -> Result<usize> {
    let version = hex(include_bytes!("points.rs"));
    let mut out = Lines::new(root, "points")?;
    let mut ledger = Lines::new(root, "units")?;
    let mut reused = 0;
    let mut current = "";
    for (i, u) in c
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| u.role == "source")
    {
        if current != u.file.repo || i % 5000 == 0 {
            current = &u.file.repo;
            eprintln!(
                "scan {current} {i}/{} points={}",
                c.units.len(),
                index.len()
            )
        }
        let text = c.read(i)?;
        let key = digest(&(
            &version,
            &u.file.config,
            &u.file.repo,
            &u.file.path,
            &u.hash,
        ));
        let file = cache.join(&key[..2]).join(&key);
        let rows: Vec<Point> = if file.exists() {
            let (signature, rows): (String, Vec<Point>) =
                serde_json::from_reader(BufReader::new(Fs::open(&file)?))?;
            if signature != digest(&(&key, &rows)) {
                return Err(bad("invalid point cache"));
            }
            reused += 1;
            rows
        } else {
            let rows = points::extract(&u.file, &text);
            fs::create_dir_all(file.parent().unwrap())?;
            let tmp = file.with_extension(std::process::id().to_string());
            write_json(tmp.clone(), &(digest(&(&key, &rows)), &rows))?;
            fs::rename(tmp, &file)?;
            rows
        };
        ledger.add(
            &json!({"file":u.file,"blob":u.hash,"key":key,"points":rows.len(),"start":index.len()}),
        )?;
        for p in &rows {
            for at in [&p.guard, &p.decl, &p.effect] {
                if text.get(at.start..at.end) != Some(&at.text) {
                    return Err(bad("point source mismatch"));
                }
            }
            let offset = out.add(&Site {
                id: index.len(),
                file: &u.file,
                point: p,
            })?;
            index.add(i, offset, p);
        }
    }
    ledger.flush()?;
    out.flush()?;
    Ok(reused)
}
type Edges = HashMap<usize, Vec<Call>>;
fn existing(c: &Corpus, path: &Path) -> Result<(Edges, String)> {
    let raw = fs::read(path)?;
    let id = hex(&raw);
    let rows: Vec<(File, Call)> = serde_json::from_slice(&raw)?;
    drop(raw);
    let mut map = Edges::new();
    for (file, mut edge) in rows {
        let Some(unit) = c.locate(&file) else {
            continue;
        };
        let Some(dest) = c.locate(&edge.callee) else {
            continue;
        };
        // Imported navigation is not an approved SourceIndex. Never trust a caller's
        // 'confirmed' bit. A native caller supplies closed S02 bindings separately.
        edge.confirmed = false;
        edge.callee.config.clone_from(&c.units[dest].file.config);
        map.entry(unit).or_default().push(edge);
    }
    for calls in map.values_mut() {
        calls.sort_by(|a, b| (a.site.start, &a.id).cmp(&(b.site.start, &b.id)));
        calls.dedup()
    }
    Ok((map, id))
}
fn rank(order: &[usize], id: usize) -> Option<usize> {
    order.iter().position(|&j| j == id).map(|x| x + 1)
}
fn trace(
    log: &mut Lines,
    query: &Search,
    hits: &retrieval::Hits,
    domain: [u8; 32],
    tool: [u8; 32],
) -> Result<String> {
    let dependencies = hits
        .trace
        .iter()
        .map(|(k, _, digest)| Member {
            key: Sha256::digest(k).into(),
            digest: *digest,
        })
        .collect();
    let members = hits
        .order
        .iter()
        .map(|id| Member {
            key: Sha256::digest((*id as u64).to_le_bytes()).into(),
            digest: Sha256::digest(serde_json::to_vec(&hits.channels[id]).unwrap()).into(),
        })
        .collect::<Vec<_>>();
    let record = ToolRead {
        query: Query {
            tool,
            arguments: serde_json::to_vec(&(
                &query.terms,
                &query.owners,
                &query.actions,
                &query.op,
                &query.stage,
            ))?,
        },
        domain,
        read: Read::Range {
            namespace: "alignment".into(),
            receiver: "source".into(),
            pattern: "ranked-union".into(),
            search: vec![],
            conditions: vec![],
            hits: members.len() as u64,
        },
        outcome: if members.is_empty() {
            Outcome::Empty
        } else {
            Outcome::Collection
        },
        dependencies,
        members,
        response: Sha256::digest(serde_json::to_vec(&(&hits.order, &hits.cuts))?).into(),
    };
    let frozen = FrozenTrace::freeze(vec![record]).map_err(|_| bad("read trace"))?;
    let bytes = frozen.encode().map_err(|_| bad("trace encode"))?;
    let id = hex(&bytes);
    log.add(&json!({"id":id,"bytes":bytes}))?;
    Ok(id)
}
fn migrate(root: &Path, baseline: &Path, duties: &[(File, Duty)], counts: &[usize]) -> Result<()> {
    let rows: Vec<Value> = serde_json::from_reader(Fs::open(baseline)?)?;
    let mut log = Lines::new(root, "migration")?;
    let mut by_line = BTreeMap::new();
    for (id, (file, d)) in duties.iter().enumerate() {
        for n in d.span.line..=d.span.line + d.span.text.matches('\n').count() {
            by_line
                .entry((file.path.as_str(), n))
                .or_insert_with(Vec::new)
                .push(id);
        }
    }
    for row in rows {
        let path = row["path"].as_str().ok_or_else(|| bad("baseline path"))?;
        let n = row["line"].as_u64().ok_or_else(|| bad("baseline line"))? as usize;
        let ids = by_line.get(&(path, n)).cloned().unwrap_or_default();
        let state = if !duties.iter().any(|(f, _)| f.path == path) {
            "outside_body"
        } else if ids.is_empty() {
            "intent_unknown"
        } else if ids.iter().all(|&id| counts[id] == 0) {
            "no_retrieval"
        } else {
            "candidates"
        };
        log.add(&json!({"observation":row["id"],"baseline":row["baseline"],"before":row["status"],"path":path,"line":n,"tasks":ids,"state":state,"basis":"source line overlap; not semantic identity"}))?;
    }
    log.flush()
}
fn score(pair: &Pair) -> i64 {
    match pair.status.as_str() {
        "rejected" => -400000,
        "local_support" => 400000,
        _ => pair.score.min(8192) * 2,
    }
}
#[derive(Serialize)]
struct Stages {
    lexical: Option<usize>,
    typed: Option<usize>,
    slice: Option<usize>,
    calls: Option<usize>,
    reverse: Option<usize>,
}
fn ranked(scores: &[(usize, [i64; 3])], stage: usize) -> Vec<usize> {
    let mut v = scores.to_vec();
    v.sort_by_key(|(id, a)| (std::cmp::Reverse(a[stage]), *id));
    v.iter().take(20).map(|x| x.0).collect()
}
fn expand_local(
    index: &Index,
    input: &mut Reader,
    hits: &mut retrieval::Hits,
    d: &Duty,
) -> Result<BTreeMap<usize, (usize, &'static str)>> {
    let mut added = BTreeMap::new();
    if !matches!(
        d.action.as_str(),
        "length" | "index" | "return" | "parameter" | "constraint"
    ) {
        return Ok(added);
    }
    let key = d.subject.to_ascii_lowercase();
    if key.len() < 3 || !key.is_ascii() {
        return Ok(added);
    }
    let mut inspected = vec![];
    if d.action == "return" && d.terms.len() > 1 {
        let typed = index
            .checked_returns
            .get(&key)
            .map_or(&[][..], Vec::as_slice);
        hits.trace.push((
            "negative_predicate".into(),
            typed.len(),
            Sha256::digest(serde_json::to_vec(typed)?).into(),
        ));
        for &id in typed.iter().take(16) {
            let p = input.at(index.sites[id].1)?;
            if p.guard.text.contains('<') || p.guard.text.starts_with("Is") {
                added.insert(id, (id, "negative_type_position"));
            }
        }
        if typed.len() > 16 {
            hits.cuts
                .push(("negative_predicate".into(), typed.len(), 16))
        }
    }
    for &id in &hits.ranked {
        let p = input.at(index.sites[id].1)?;
        if !(p.outcome.starts_with("diagnostic") || p.outcome == "value") {
            continue;
        }
        if ![&p.decl, &p.guard, &p.effect]
            .into_iter()
            .chain(&p.controls)
            .any(|w| w.text.to_ascii_lowercase().contains(&key))
            && !p.terms.iter().any(|t| {
                t.eq_ignore_ascii_case(&key)
                    || t.strip_suffix("Ty")
                        .is_some_and(|name| name.eq_ignore_ascii_case(&key))
            })
        {
            continue;
        }
        for j in index.neighbors(id) {
            inspected.push((id, j));
            let other = input.at(index.sites[j].1)?;
            if let Some(kind) = location::local_context(&p, &other) {
                let prior = added.entry(j).or_insert((id, kind));
                if p.op != "bool" && prior.1 == kind {
                    *prior = (id, kind);
                }
            }
        }
    }
    hits.trace.push((
        "declaration_flow".into(),
        inspected.len(),
        Sha256::digest(serde_json::to_vec(&inspected)?).into(),
    ));
    let mut selected = vec![];
    for (&id, &(_, kind)) in &added {
        let row = hits.channels.entry(id).or_insert_with(|| {
            hits.order.push(id);
            (0, vec![])
        });
        row.0 += 105000;
        row.1.push(kind.into());
        selected.push((id, selected.len() + 1));
    }
    if !selected.is_empty() {
        hits.routes
            .insert("declaration_flow", (inspected.len(), selected));
    }
    Ok(added)
}
// One bounded navigation step after local retrieval. The read includes
// unselected and rejected destinations; no edge is fed into pairing::verify.
fn projected_sites(
    c: &Corpus,
    idx: &Index,
    input: &mut Reader,
    hits: &mut retrieval::Hits,
    d: &Duty,
) -> Result<BTreeMap<usize, Value>> {
    let mut anchors = BTreeMap::new();
    if d.stage != "runtime" && d.stage != "generation" {
        return Ok(anchors);
    }
    let mut attempts = 0;
    for &source in &hits.order {
        let Some(routes) = idx.forward.get(&source) else {
            continue;
        };
        hits.trace.push((
            format!("projection:{source}"),
            routes.len(),
            Sha256::digest(serde_json::to_vec(routes)?).into(),
        ));
        // Ambiguous navigation alone must never choose among destinations.
        if routes.len() != 1 {
            continue;
        }
        let (edge, destinations) = &routes[0];
        let (unit, off) = idx.sites[source];
        let caller = input.at(off)?;
        if location::anchor(d, &caller, &Slice::default()).is_none() {
            continue;
        }
        let text = c.read(unit)?;
        for &target in destinations {
            attempts += 1;
            if attempts > 32 {
                continue;
            }
            let point = input.at(idx.sites[target].1)?;
            let target_text=c.read(idx.sites[target].0)?;
            if let Some(a) = location::projected_site(d, &caller, &point, edge, &text, &target_text) {
                anchors.entry(target).or_insert(a);
            }
        }
    }
    if attempts > 32 {
        hits.cuts.push(("projection".into(), attempts, 32))
    }
    let mut added = Vec::new();
    for &id in anchors.keys() {
        let row = hits.channels.entry(id).or_insert_with(|| {
            hits.order.push(id);
            (0, vec![])
        });
        row.0 += 115000;
        row.1.push("projected_navigation".into());
        added.push((id, added.len() + 1));
    }
    if !added.is_empty() {
        hits.routes
            .insert("projected_navigation", (attempts, added));
    }
    Ok(anchors)
}
// Negative examples retain their exact source witnesses for inspection,
// but cannot serve as positive locations for the obligation.
fn evidence_locations(site: Option<Value>) -> (Option<Value>, Option<Value>) {
    match site {
        Some(v) if v["kind"] == "contrast_location" => (None, Some(v)),
        other => (other, None),
    }
}

#[test]
fn contrast_is_separate_from_positive_evidence() {
    let site = json!({"kind":"source_location","witnesses":[{"text":"value"}]});
    let contrast = json!({"kind":"contrast_location","witnesses":[{"text":"other"}]});
    assert_eq!(evidence_locations(Some(site.clone())), (Some(site), None));
    assert_eq!(evidence_locations(Some(contrast.clone())), (None, Some(contrast)));
    assert_eq!(evidence_locations(None), (None, None));
}

fn align(
    c: &Corpus,
    root: &Path,
    baseline: &Path,
    idx: &Index,
    edges: &Edges,
    duties: &[(File, Duty)],
    tasks: &[Search],
    release: &str,
    cache: &mut slice_cache::Local,
) -> Result<Value> {
    let mut input = Reader::open(root)?;
    let mut log = Lines::new(root, "reads")?;
    let mut points = BTreeMap::<usize, (Point, Slice)>::new();
    let mut out = Lines::new(root, "pairs")?;
    let mut slices = Lines::new(root, "slices")?;
    let mut tasks_out = Lines::new(root, "tasks")?;
    let mut rows = vec![];
    let mut coverage = BTreeMap::new();
    let mut counts = vec![];
    let mut touched = vec![false; idx.len()];
    let mut supported = vec![false; idx.len()];
    let mut visited = 0;
    let mut limited = 0;
    let mut text_cache = HashMap::new();
    let mut bytes = 0;
    let domain = Sha256::digest(release).into();
    let tool = Sha256::digest(rules()).into();
    for (did, ((_, d), task)) in duties.iter().zip(tasks).enumerate() {
        if did % 500 == 0 {
            eprintln!("align {did}/{} slices={}", tasks.len(), points.len())
        }
        if d.action == "grammar" {
            tasks_out.add(&json!({"duty":did,"state":"grammar_production","gap":"requires grammar binding","retained":0}))?;
            counts.push(0);
            continue;
        }
        let mut hits = idx.lookup(task);
        let related = expand_local(idx, &mut input, &mut hits, d)?;
        let projected = projected_sites(c, idx, &mut input, &mut hits, d)?;
        let read = trace(&mut log, task, &hits, domain, tool)?;
        if !hits.cuts.is_empty() {
            limited += 1
        }
        let mut scoring = vec![];
        let mut pairs = vec![];
        for &id in &hits.order {
            let (unit, offset) = idx.sites[id];
            if let std::collections::btree_map::Entry::Vacant(slot) = points.entry(id) {
                let point = input.at(offset)?;
                if bytes > 48 * 1024 * 1024 {
                    text_cache.clear();
                    bytes = 0
                }
                if let std::collections::hash_map::Entry::Vacant(v) = text_cache.entry(unit) {
                    let text = c.read(unit)?;
                    bytes += text.len();
                    v.insert(text);
                }
                let calls = edges.get(&unit).map_or(&[][..], |v| v.as_slice());
                let begin = calls.partition_point(|e| e.site.start < point.decl.start);
                let end =
                    calls.partition_point(|e| e.site.start < point.effect.end.max(point.guard.end));
                let interval = &calls[begin.min(end)..end];
                let mut s = cache.get(
                    &c.units[unit].file,
                    &c.units[unit].hash,
                    &point,
                    interval,
                    || {
                        slice::trace_with_edges(
                            &c.units[unit].file,
                            &text_cache[&unit],
                            &point,
                            interval,
                            &|f| c.read(c.locate(f)?).ok(),
                            &|f| {
                                c.locate(f)
                                    .and_then(|i| edges.get(&i))
                                    .map_or(&[][..], Vec::as_slice)
                            },
                        )
                    },
                )?;
                for other in idx.context(id) {
                    if s.sources.len() >= 64 {
                        s.unknown
                            .push(format!("context-budget:{}", idx.sites[other].1));
                        break;
                    }
                    let prev = input.at(idx.sites[other].1)?;
                    if prev.decl == point.decl
                        && prev.guard.end <= point.guard.start
                        && !s.sources.iter().any(|r| r.span == prev.guard)
                    {
                        s.sources.push(Role {
                            kind: "context:type".into(),
                            span: prev.guard,
                            ..Default::default()
                        });
                    }
                }
                visited += s.calls.len();
                slices.add(&json!({"point":id,"slice":s,"frontier":slice::frontier(&point,&s)}))?;
                slot.insert((point, s));
            }
            let (p, s) = &points[&id];
            let mut pair = pairing::verify(d, p, s);
            pair.channels = hits.channels[&id].1.clone();
            let base = hits.channels[&id].0;
            let local_base = base
                - if projected.contains_key(&id) {
                    115000
                } else {
                    0
                };
            let mut local = local_base + score(&pair);
            if s.calls.iter().any(|r| r.confirmed) {
                let mut isolated = s.clone();
                isolated.calls.clear();
                isolated
                    .sources
                    .retain(|r| !r.kind.starts_with("argument:") && !r.kind.starts_with("return:"));
                local = local_base + score(&pairing::verify(d, p, &isolated));
            }
            let calls = base + score(&pair);
            let reverse = if p.terms.is_empty() {
                false
            } else {
                let keys = pairing::keys(&p.terms.join(" "));
                task.owners.iter().any(|k| keys.contains(k))
                    && task
                        .actions
                        .iter()
                        .any(|k| !task.owners.contains(k) && keys.contains(k))
            };
            if reverse {
                pair.channels.push("reverse_object_action".into())
            }
            scoring.push((id, [local, calls, calls + if reverse { 8000 } else { 0 }]));
            pairs.push((id, pair));
        }
        let predicates = pairing::propagate(d,&points, &mut pairs, |id| &c.units[idx.sites[id].0].file);
        let sliced = ranked(&scoring, 0);
        let called = ranked(&scoring, 1);
        let final_order = ranked(&scoring, 2);
        counts.push(final_order.len());
        let state = if final_order.is_empty() {
            "empty"
        } else if hits.cuts.is_empty() {
            "candidates"
        } else {
            "truncated"
        };
        tasks_out.add(&json!({"duty":did,"state":state,"read":read,"keys":hits.trace,"visited":hits.pool,"routes":hits.routes,"union":hits.order.len(),"next_pair_offset":(hits.order.len()>20).then_some(20),"cuts":hits.cuts,"pre":hits.order,"retained":final_order}))?;
        pairs.sort_by_key(|(id, _)| rank(&final_order, *id).unwrap_or(usize::MAX));
        for (id, mut pair) in pairs {
            let stages = Stages {
                lexical: rank(&hits.lex, id),
                typed: rank(&hits.ranked, id),
                slice: rank(&sliced, id),
                calls: rank(&called, id),
                reverse: rank(&final_order, id),
            };
            pair.rank = stages.reverse.unwrap_or(0);
            touched[id] = true;
            if pair.status == "local_support" {
                supported[id] = true
            }
            *coverage.entry(pair.status.clone()).or_insert(0usize) += 1;
            let audit = (!pair.mapping.is_empty())
                .then(|| pairing::audit(d, &points[&id].0, &points[&id].1, &pair));
            let context = related.get(&id).and_then(|&(parent, kind)| {
                let (seed, seed_slice) = &points[&parent];
                let child = &points[&id].0;
                if kind == "negative_type_position" {
                    if !location::negative_type_tests(child)
                        .contains(&d.subject.to_ascii_lowercase())
                    {
                        return None;
                    }
                } else {
                    location::anchor(d, seed, seed_slice)?;
                }
                Some(location::related_anchor(d, seed, child, kind))
            });
            let (anchor, contrast) = evidence_locations(
                location::anchor(d, &points[&id].0, &points[&id].1)
                    .or_else(|| projected.get(&id).cloned())
                    .or(context),
            );
            out.add(&json!({
                "duty": did, "point": id, "pair": pair,
                "predicate_candidate": predicates.get(&id), "audit": audit,
                "anchor": anchor, "contrast": contrast, "stages": stages,
                "scope": "source-local only", "trace": read
            }))?;
            rows.push((did, id, pair));
        }
    }
    log.flush()?;
    tasks_out.flush()?;
    slices.flush()?;
    out.flush()?;
    migrate(root, baseline, duties, &counts)?;
    let plan = proposals::plan_for(
        &rows
            .iter()
            .map(|(di, id, pair)| (&duties[*di].1, &points[id].0, &points[id].1, pair))
            .collect::<Vec<_>>(),
        release,
    );
    write_json(root.join("proposals.json"), &plan)?;
    let mut residual = Lines::new(root, "residual")?;
    for (point, yes) in supported.iter().enumerate() {
        if !yes {
            residual.add(&json!({"point":point,"status":if touched[point]{"unresolved"}else{"not_selected"}}))?;
        }
    }
    residual.flush()?;
    Ok(
        json!({"statuses":coverage,"points":idx.len(),"duties":duties.len(),"paired_duties":counts.iter().filter(|&&x|x>0).count(),"slices":points.len(),"pairs":rows.len(),"limited":limited,"call_edges_read":visited,"model_requests":0,"input_tokens":0,"output_tokens":0}),
    )
}
pub fn run(
    input: &Path,
    baseline: &Path,
    calls: &Path,
    cache: &Path,
    root: &Path,
) -> Result<Value> {
    run_with_index(input, baseline, calls, cache, root, None)
}

/// Host-only entry. Hold the approved package read lease through publication.
/// CLI navigation files never grant authority. The caller must discard incomplete
/// output on cancellation, and may only expose the completed receipt.
pub fn run_with_index(
    input: &Path,
    baseline: &Path,
    calls: &Path,
    cache: &Path,
    root: &Path,
    grant: Option<&Grant<'_>>,
) -> Result<Value> {
    if let Some(g) = grant {
        g.check()?;
    }
    let timer = Instant::now();
    let c = Corpus::open(input)?;
    let archive = slice::StaticArchive::pinned(input, &c.snapshot_hash, &c.catalog_hash, |f| {
        let i = c.locate(f)?;
        let u = &c.units[i];
        if u.role != "source" || &u.file != f {
            return None;
        }
        c.read(i).ok()?;
        Some(u.hash.clone())
    })?;
    fs::create_dir(root)?;
    let duties = docs(&c, root)?;
    let tasks = duties
        .iter()
        .map(|(_, d)| Search::new(d))
        .collect::<Vec<_>>();
    let mut idx = Index::new(&tasks);
    let reused = scan(&c, root, cache, &mut idx)?;
    idx.seal();
    let scan_ms = timer.elapsed().as_millis();
    let (mut edges, call_id) = match grant {
        Some(g) => native_index::existing(&c, calls, g)?,
        None => existing(&c, calls)?,
    };
    if let Some(a)=&archive{
        for (f,e) in a.navigation(|f|c.read(c.locate(f)?).ok())?{
            let unit=c.locate(&f).ok_or_else(||bad("missing compiler input"))?;
            let calls=edges.entry(unit).or_default();
            if !calls.iter().any(|v|v.site==e.site&&v.callee==e.callee&&v.definition==e.definition) {
                calls.push(e);
            }
        }
        for calls in edges.values_mut(){
            calls.sort_by(|a,b|(a.site.start,&a.id).cmp(&(b.site.start,&b.id)));
        }
    }
    idx.navigation(&edges, |file| c.locate(file).filter(|&i| &c.units[i].file==file));
    let version = rules();
    let cache_version = archive
        .as_ref()
        .map(|a| digest(&(&version, &call_id, &a.receipt)));
    let release = digest(&(
        &c.id,
        cache_version.as_ref().unwrap_or(&version),
        &call_id,
        hex(&fs::read(baseline)?),
    ));
    let mut local = slice_cache::Local {
        root: cache,
        version: cache_version.as_ref().unwrap_or(&version),
        hits: 0,
        misses: 0,
    };
    let summary = align(
        &c, root, baseline, &idx, &edges, &duties, &tasks, &release, &mut local,
    )?;
    eprintln!(
        "local slices reused={} computed={}",
        local.hits, local.misses
    );
    drop(edges);
    drop(idx);
    let align_ms = timer.elapsed().as_millis() - scan_ms;
    eprintln!("index offline inspection");
    query::index(root)?;
    let mut result = json!({"format":"s14/constraint-alignment/1","release":release,"inputs":c.id,"calls":call_id,"rules":version,"verifier":pairing::VERSION,"summary":summary,"reused":reused,"scan_ms":scan_ms,"align_ms":align_ms,"total_ms":timer.elapsed().as_millis()});
    if let Some(g) = grant {
        g.check()?;
    }
    if let Some(a) = &archive {
        result["compiler_evidence"] = a.receipt.clone();
    }
    write_json(root.join("receipt.json"), &result)?;
    Ok(result)
}
