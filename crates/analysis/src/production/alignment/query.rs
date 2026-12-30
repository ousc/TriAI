//! Offline inspection of a single alignment generation. Postings point into
//! the immutable JSONL files; a pair is returned with its original status,
//! gaps and channel ranks, never interpreted as an established relation.
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    time::UNIX_EPOCH,
};

const INPUTS: [&str; 5] = [
    "duties.jsonl",
    "points.jsonl",
    "pairs.jsonl",
    "slices.jsonl",
    "concepts.json",
];
const MAGIC: &[u8; 8] = b"TRIALN02";
const INDEX: &str = "query.idx";
const RECORD: usize = 40; // SHA-256(kind NUL key), big-endian byte offset
type Posting = [u8; RECORD];
const RUN: usize = 512 * 1024;
const PREVIEW: usize = 3;

fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn stamp(root: &Path) -> io::Result<[u8; 80]> {
    let mut out = [0; 80];
    for (name, buf) in INPUTS.iter().zip(out.chunks_exact_mut(16)) {
        let meta = fs::metadata(root.join(name))?;
        let time = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| bad("invalid input timestamp"))?;
        buf[..8].copy_from_slice(&meta.len().to_le_bytes());
        buf[8..].copy_from_slice(&(time.as_nanos() as u64).to_le_bytes());
    }
    // The engine also publishes search traces. Standalone inventories may
    // lack them; binding their presence avoids confusing missing with empty.
    let tasks = root.join("tasks.jsonl");
    if tasks.try_exists()? {
        let meta = fs::metadata(tasks)?;
        let time = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| bad("invalid task timestamp"))?;
        let digest = Sha256::new()
            .chain_update(out)
            .chain_update(meta.len().to_le_bytes())
            .chain_update(time.as_nanos().to_le_bytes())
            .finalize();
        out[64..].copy_from_slice(&digest[..16]);
    }
    Ok(out)
}
fn key(kind: &str, needle: &str) -> [u8; 32] {
    Sha256::new()
        .chain_update(kind)
        .chain_update([0])
        .chain_update(needle)
        .finalize()
        .into()
}

// Bound RAM by a run, not by the number of points. The k-way merge keeps
// only a reader and one record per run and coalesces identical postings.
struct Runs<'a> {
    dir: &'a Path,
    rows: Vec<Posting>,
    count: usize,
}
impl Runs<'_> {
    fn add(&mut self, kind: &str, needle: &str, offset: u64) -> io::Result<()> {
        if self.rows.len() == RUN {
            self.flush()?;
        }
        let mut row = [0; RECORD];
        row[..32].copy_from_slice(&key(kind, needle));
        row[32..].copy_from_slice(&offset.to_be_bytes());
        self.rows.push(row);
        Ok(())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        self.rows.sort_unstable();
        self.rows.dedup();
        fs::write(
            self.dir.join(self.count.to_string()),
            self.rows.as_flattened(),
        )?;
        self.count += 1;
        self.rows.clear();
        Ok(())
    }
    fn merge(mut self, out: &mut impl Write) -> io::Result<()> {
        if self.count == 0 {
            self.rows.sort_unstable();
            self.rows.dedup();
            return out.write_all(self.rows.as_flattened());
        }
        self.flush()?;
        drop(self.rows);
        let mut readers = Vec::new();
        let mut heap = BinaryHeap::new();
        for i in 0..self.count {
            let mut reader = BufReader::new(File::open(self.dir.join(i.to_string()))?);
            let mut row = [0; RECORD];
            reader.read_exact(&mut row)?;
            heap.push(Reverse((row, i)));
            readers.push(reader);
        }
        let mut previous = None;
        while let Some(Reverse((mut row, i))) = heap.pop() {
            if previous != Some(row) {
                out.write_all(&row)?;
                previous = Some(row)
            }
            let input = &mut readers[i];
            if !input.fill_buf()?.is_empty() {
                input.read_exact(&mut row)?;
                heap.push(Reverse((row, i)));
            }
        }
        Ok(())
    }
    fn location(&mut self, kind: &str, file: &Origin, line: usize, offset: u64) -> io::Result<()> {
        let path = &file.path;
        if kind == "source" {
            return self.add(
                "source-line",
                &format!("{}:{path}:{line}", file.repo),
                offset,
            );
        }
        let bare = path.rsplit('/').next().unwrap_or(path);
        self.add(kind, &format!("{path}:{line}"), offset)?;
        if path != bare {
            self.add(kind, &format!("{bare}:{line}"), offset)?
        }
        self.add(kind, &format!("{}:{path}:{line}", file.repo), offset)
    }
    fn spans<'a>(
        &mut self,
        kind: &str,
        file: &Origin,
        spans: impl Iterator<Item = &'a super::Span>,
        offset: u64,
    ) -> io::Result<()> {
        let mut lines = Vec::new();
        for s in spans.filter(|s| s.line != 0) {
            let n = s
                .text
                .trim_end_matches('\n')
                .bytes()
                .filter(|&b| b == 10)
                .count();
            lines.extend(s.line..=s.line.checked_add(n).ok_or_else(|| bad("line overflow"))?);
        }
        lines.sort_unstable();
        lines.dedup();
        for line in lines {
            self.location(kind, file, line, offset)?
        }
        Ok(())
    }
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Origin {
    repo: String,
    path: String,
}
#[derive(Deserialize)]
struct Item<T> {
    id: usize,
    file: Origin,
    #[serde(flatten)]
    body: T,
}
#[derive(Deserialize)]
struct DutyRow {
    statement_for: Option<usize>,
    duty: super::Duty,
}
// Intentionally decode only searchable fields. In particular, do not build
// a Value tree for a million points or retain their terms and unknowns.
#[derive(Deserialize)]
struct PointRow {
    id: usize,
    file: Origin,
    point: PointKeys,
}
#[derive(Deserialize)]
struct PointKeys {
    decl: super::Span,
    guard: super::Span,
    effect: super::Span,
    outcome: String,
    #[serde(default)]
    controls: Vec<super::Span>,
}
#[derive(Deserialize)]
struct Edge {
    duty: usize,
    point: usize,
    pair: Status,
}
#[derive(Deserialize)]
struct Status {
    status: String,
}
#[derive(Deserialize)]
struct SliceKey {
    point: usize,
}

fn scan<T: serde::de::DeserializeOwned>(
    path: &Path,
    mut emit: impl FnMut(T, u64) -> io::Result<()>,
) -> io::Result<()> {
    let mut reader = BufReader::with_capacity(256 * 1024, File::open(path)?);
    let mut offset = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        let row = serde_json::from_slice(&line)
            .map_err(|e| bad(&format!("{} byte {offset}: {e}", path.display())))?;
        emit(row, offset)?;
        offset += n as u64;
    }
}
fn branch(index: &mut Runs<'_>, row: &PointRow, offset: u64) -> io::Result<()> {
    let p = &row.point;
    index.add("point", &row.id.to_string(), offset)?;
    index.spans(
        "source",
        &row.file,
        [&p.decl, &p.guard, &p.effect]
            .into_iter()
            .chain(&p.controls),
        offset,
    )?;
    if let Some((head, _)) = p.decl.text.split_once('(')
        && let Some(name) = head.split_whitespace().last()
    {
        index.add("branch", name, offset)?;
        if let Some((_, short)) = name.rsplit_once("::") {
            index.add("branch", short, offset)?;
        }
    }
    if p.outcome.starts_with("diagnostic") {
        // The extractor's lexer discards comments and keeps strings as
        // whole tokens. A word in diagnostic prose is not a diagnostic ID.
        for t in super::points::tokens(&p.effect.text) {
            if t.text
                .starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            {
                index.add("diagnostic", &t.text, offset)?;
            }
        }
    }
    Ok(())
}
fn concepts(path: &Path, runs: &mut Runs<'_>, out: &mut BufWriter<File>) -> io::Result<()> {
    // This inventory is the document vocabulary only. Project it once into
    // independently seekable rows, without re-reading it on every query.
    let mut book: Value = serde_json::from_reader(BufReader::new(File::open(path)?))?;
    let docs: Vec<Origin> = serde_json::from_value(book["docs"].clone())?;
    let mut at = out.stream_position()?;
    let mut buf = Vec::new();
    for kind in ["occurrences", "relations"] {
        let rows = book[kind].take();
        let rows = rows
            .as_array()
            .ok_or_else(|| bad("invalid concept inventory"))?;
        for (id, row) in rows.iter().enumerate() {
            let data = if kind == "occurrences" {
                let doc = number(row, "doc")?;
                let file = docs
                    .get(doc)
                    .ok_or_else(|| bad("unknown concept document"))?;
                let text = row["text"]
                    .as_str()
                    .ok_or_else(|| bad("missing spelling"))?;
                runs.add("concept", &text.to_ascii_lowercase(), at)?;
                runs.location("mentions", file, number(row, "line")?, at)?;
                let mut data = json!({"id":id,"file":book["docs"][doc],"occurrence":row});
                if let Some(n) = row["scope"].as_u64() {
                    data["heading"] = book["headings"][n as usize].clone();
                }
                if let Some(n) = row["definition"].as_u64() {
                    runs.add("definition", &n.to_string(), at)?;
                    let def = &book["definitions"][n as usize];
                    data["definition"] =
                        json!({"id":n,"file":book["docs"][number(def,"doc")?],"span":def});
                }
                data
            } else {
                for field in ["from", "to"] {
                    runs.add("relation", &number(row, field)?.to_string(), at)?
                }
                json!({"id":id,"relation":row})
            };
            buf.clear();
            serde_json::to_writer(&mut buf, &data)?;
            buf.push(b'\n');
            out.write_all(&buf)?;
            at += buf.len() as u64;
        }
    }
    Ok(())
}
fn number(row: &Value, field: &str) -> io::Result<usize> {
    row[field]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| bad(&format!("invalid {field}")))
}

/// Build the offline projection next to its inputs. Nothing becomes visible
/// until all inputs and sorted runs have been read successfully.
pub fn index(root: &Path) -> io::Result<()> {
    let dir = root.join(format!(
        ".query-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    let result = build(root, &dir);
    let _ = fs::remove_dir_all(dir);
    result
}
fn build(root: &Path, dir: &Path) -> io::Result<()> {
    let before = stamp(root)?;
    let mut runs = Runs {
        dir,
        rows: Vec::new(),
        count: 0,
    };
    scan(&root.join(INPUTS[0]), |row: Item<DutyRow>, at| {
        let d = row.body.duty;
        runs.add("duty", &row.id.to_string(), at)?;
        if row.body.statement_for.is_some() {
            // The source index already includes this span through the arm.
            return Ok(());
        }
        runs.spans(
            "spec",
            &row.file,
            std::iter::once(&d.span)
                .chain(&d.conditions)
                .chain(&d.exceptions)
                .chain(d.roles.iter().map(|r| &r.span)),
            at,
        )
    })?;
    // One posting per covered line, regardless of how many spellings the
    // file has. Filename-only lookups expand to every matching origin.
    let mut origins = std::collections::BTreeSet::new();
    scan(&root.join(INPUTS[1]), |row: PointRow, at| {
        branch(&mut runs, &row, at)?;
        if !origins.contains(&row.file) {
            let f = &row.file;
            runs.add("source-file", &f.path, at)?;
            runs.add("source-file", &format!("{}:{}", f.repo, f.path), at)?;
            if let Some((_, bare)) = f.path.rsplit_once('/') {
                runs.add("source-file", bare, at)?;
            }
            origins.insert(row.file);
        }
        Ok(())
    })?;
    drop(origins);
    scan(&root.join(INPUTS[2]), |row: Edge, at| {
        runs.add("duty-pairs", &row.duty.to_string(), at)?;
        if row.pair.status == "local_support" {
            runs.add("support", &row.point.to_string(), at)?;
        }
        runs.add("point-pairs", &row.point.to_string(), at)
    })?;
    scan(&root.join(INPUTS[3]), |row: SliceKey, at| {
        runs.add("slice", &row.point.to_string(), at)
    })?;
    let path = dir.join(INDEX);
    let mut out = BufWriter::with_capacity(256 * 1024, File::create_new(&path)?);
    out.write_all(MAGIC)?;
    out.write_all(&before)?;
    out.write_all(&0u64.to_le_bytes())?;
    concepts(&root.join(INPUTS[4]), &mut runs, &mut out)?;
    let tasks = root.join("tasks.jsonl");
    if tasks.try_exists()? {
        let mut pos = out.stream_position()?;
        scan(&tasks, |mut task: Value, _| {
            runs.add("task", &number(&task, "duty")?.to_string(), pos)?;
            if let Some(obj) = task.as_object_mut() {
                obj.remove("pre");
                obj.remove("keys");
                if let Some(retained) = obj.get("retained").and_then(Value::as_array) {
                    obj.insert("retained".into(), json!(retained.len()));
                }
            }
            let bytes = serde_json::to_vec(&task)?;
            out.write_all(&bytes)?;
            out.write_all(b"\n")?;
            pos += 1 + bytes.len() as u64;
            Ok(())
        })?;
    }
    let base = out.stream_position()?;
    runs.merge(&mut out)?;
    out.seek(SeekFrom::Start(88))?;
    out.write_all(&base.to_le_bytes())?;
    out.flush()?;
    out.get_ref().sync_all()?;
    drop(out);
    if stamp(root)? != before {
        return Err(bad("alignment inputs changed during indexing"));
    }
    fs::rename(path, root.join(INDEX))
}

struct View {
    index: File,
    base: u64,
    count: u64,
    files: Vec<BufReader<File>>,
    before: [u8; 80],
}
fn integer(bytes: &[u8]) -> u64 {
    u64::from_be_bytes(bytes.try_into().expect("fixed-size offset"))
}
impl View {
    fn open(root: &Path) -> io::Result<Self> {
        let mut index = File::open(root.join(INDEX))?;
        let mut header = [0; 96];
        index.read_exact(&mut header)?;
        if &header[..8] != MAGIC {
            return Err(bad("unsupported alignment index"));
        }
        let before = stamp(root)?;
        if before != header[8..88] {
            return Err(bad("stale alignment index"));
        }
        let base = u64::from_le_bytes(header[88..].try_into().unwrap());
        let len = index.metadata()?.len();
        if !(96..=len).contains(&base) || (len - base) % RECORD as u64 != 0 {
            return Err(bad("invalid alignment index size"));
        }
        let mut files = Vec::new();
        for name in INPUTS[..4].iter().chain([&INDEX]) {
            files.push(BufReader::new(File::open(root.join(name))?));
        }
        Ok(Self {
            index,
            base,
            count: (len - base) / RECORD as u64,
            files,
            before,
        })
    }
    fn bound(&mut self, digest: &[u8; 32], mut lo: u64, upper: bool) -> io::Result<u64> {
        let mut hi = self.count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let mut candidate = [0; 32];
            self.index
                .seek(SeekFrom::Start(self.base + mid * RECORD as u64))?;
            self.index.read_exact(&mut candidate)?;
            if &candidate < digest || (upper && &candidate == digest) {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        Ok(lo)
    }
    fn source(
        &mut self,
        needle: &str,
        offset: usize,
        limit: usize,
    ) -> io::Result<(usize, Vec<Value>)> {
        let (path, line) = needle
            .rsplit_once(':')
            .ok_or_else(|| bad("expected path:line"))?;
        let line = line
            .parse::<usize>()
            .map_err(|_| bad("expected path:line"))?;
        let (mut total, mut seen) = (0usize, 0usize);
        let mut items = Vec::new();
        loop {
            let (n, files) = self.lookup("source-file", path, seen, 32)?;
            seen += files.len();
            for file in files {
                let origin: Origin = serde_json::from_value(file["file"].clone())?;
                let loc = format!("{}:{}:{line}", origin.repo, origin.path);
                let (count, rows) = self.lookup(
                    "source-line",
                    &loc,
                    offset.saturating_sub(total),
                    limit - items.len(),
                )?;
                total += count;
                items.extend(rows);
            }
            if seen >= n {
                return Ok((total, items));
            }
        }
    }
    fn lookup(
        &mut self,
        kind: &str,
        needle: &str,
        offset: usize,
        limit: usize,
    ) -> io::Result<(usize, Vec<Value>)> {
        let table = match kind {
            "duty" | "spec" => 0,
            "source" => return self.source(needle, offset, limit),
            "point" | "branch" | "source-file" | "source-line" | "diagnostic" => 1,
            "duty-pairs" | "point-pairs" | "support" => 2,
            "slice" => 3,
            "concept" | "mentions" | "definition" | "relation" | "task" => 4,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unknown alignment query",
                ));
            }
        };
        let digest = key(kind, needle);
        let first = self.bound(&digest, 0, false)?;
        let end = self.bound(&digest, first, true)?;
        let total = usize::try_from(end - first).map_err(|_| bad("posting count overflow"))?;
        let start = first + offset.min(total) as u64;
        self.index
            .seek(SeekFrom::Start(self.base + start * RECORD as u64))?;
        let input = &mut self.files[table];
        let mut result = Vec::new();
        let mut buf = Vec::new();
        for _ in 0..limit.min(total.saturating_sub(offset)) {
            let mut row = [0; RECORD];
            self.index.read_exact(&mut row)?;
            if row[..32] != digest {
                return Err(bad("corrupt posting order"));
            }
            let pos = integer(&row[32..]);
            input.seek(SeekFrom::Start(pos))?;
            buf.clear();
            input.read_until(b'\n', &mut buf)?;
            result.push(serde_json::from_slice(&buf)?);
        }
        Ok((total, result))
    }
    fn single(&mut self, kind: &str, id: usize) -> io::Result<Value> {
        let (count, mut rows) = self.lookup(kind, &id.to_string(), 0, 1)?;
        if count == 0 && matches!(kind, "slice" | "task") {
            return Ok(Value::Null);
        }
        if count != 1 {
            return Err(bad(&format!("missing or ambiguous {kind} {id}")));
        }
        Ok(rows.remove(0))
    }
    fn expand(&mut self, row: &mut Value, kind: &str) -> io::Result<()> {
        match kind {
            "spec" | "duty" | "point" | "source" | "branch" | "diagnostic" => {
                let duty = matches!(kind, "spec" | "duty");
                let id = if duty && row.get("statement_for").is_some() {
                    number(row, "statement_for")?
                } else {
                    number(row, "id")?
                };
                let edges = if duty { "duty-pairs" } else { "point-pairs" };
                if !duty {
                    row["slice"] = self.single("slice", id)?;
                }
                let (total, mut pairs) = self.lookup(edges, &id.to_string(), 0, PREVIEW)?;
                for pair in &mut pairs {
                    self.expand(pair, edges)?;
                }
                if duty {
                    row["task"] = self.single("task", id)?;
                } else {
                    // Exactly the engine's residual rule, derived from the much
                    // smaller selected set instead of reindexing every miss.
                    row["residual"] = if total == 0 {
                        json!("not_selected")
                    } else if self.lookup("support", &id.to_string(), 0, 0)?.0 == 0 {
                        json!("unresolved")
                    } else {
                        Value::Null
                    };
                }
                row["pair_count"] = json!(total);
                if total > pairs.len() {
                    row["next_pairs"] =
                        json!({"kind":edges,"needle":id.to_string(),"offset":pairs.len()});
                }
                row["pairs"] = Value::Array(pairs);
            }
            "duty-pairs" | "point-pairs" => {
                let point = number(row, "point")?;
                row["duty_record"] = self.single("duty", number(row, "duty")?)?;
                row["point_record"] = self.single("point", point)?;
                row["slice"] = self.single("slice", point)?;
            }
            "relation" => {
                for side in ["from", "to"] {
                    let id = number(&row["relation"], side)?;
                    row[side] = self.single("duty", id)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub fn query(root: &Path, kind: &str, needle: &str) -> io::Result<Value> {
    page(root, kind, needle, 0, 20)
}

/// Pages are ordered by source offset. Exact spelling (ASCII-folded) and
/// bound definition IDs are separate result sets, neither subject to Top-K.
/// Follow next_pairs with duty-pairs or point-pairs to exhaust large joins.
pub fn page(
    root: &Path,
    kind: &str,
    needle: &str,
    offset: usize,
    limit: usize,
) -> io::Result<Value> {
    let limit = limit.clamp(1, 100);
    let needle = needle.trim();
    if needle.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty alignment query",
        ));
    }
    let mut view = View::open(root)?;
    let lookup = match kind {
        "branch" if needle.parse::<usize>().is_ok() => "point",
        "branch"
            if needle
                .rsplit_once(':')
                .is_some_and(|(_, n)| n.parse::<usize>().is_ok()) =>
        {
            "source"
        }
        "diag" => "diagnostic",
        "obligation" => "duty",
        _ => kind,
    };
    let normalized = if lookup == "concept" {
        needle.to_ascii_lowercase()
    } else {
        needle.to_owned()
    };
    let (total, mut items) = view.lookup(lookup, &normalized, offset, limit)?;
    for row in &mut items {
        view.expand(row, lookup)?;
    }
    if stamp(root)? != view.before {
        return Err(bad("alignment inputs changed during query"));
    }
    let past = offset.saturating_add(items.len());
    Ok(
        json!({"kind":kind,"needle":needle,"offset":offset,"limit":limit,"total":total,
        "next":(past<total).then_some(past),"items":items}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> io::Result<std::path::PathBuf> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "alignment-query-{}-{}-{}",
            SERIAL.fetch_add(1, Ordering::Relaxed),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p)?;
        Ok(p)
    }
    #[test]
    fn reverse_queries_preserve_missing_edges_spans_and_negative_evidence() -> io::Result<()> {
        let dir = temp()?;
        let root = dir.as_path();
        let file = json!({"repo":"spec","path":"guide/ch.md","commit":"aaa","config":"release"});
        let duty = super::super::Duty {
            span: super::super::Span {
                line: 7,
                text: "a\nb".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        fs::write(
            root.join(INPUTS[0]),
            format!(
                "{}\n{}",
                json!({"file":file,"id":0,"duty":duty}),
                json!({"file":file,"id":1,"statement_for":0,"duty":duty})
            ),
        )?;
        let mut points = File::create(root.join(INPUTS[1]))?;
        let mut pairs = File::create(root.join(INPUTS[2]))?;
        for id in 0..5 {
            let point = super::super::Point {
                decl: super::super::Span {
                    line: 13,
                    text: "void A::check(int x)".into(),
                    ..Default::default()
                },
                guard: super::super::Span {
                    line: 15,
                    text: "x < 0".into(),
                    ..Default::default()
                },
                effect: super::super::Span {
                    line: 16,
                    text: "report(Diag::negative, \"other\"); // comment".into(),
                    ..Default::default()
                },
                outcome: "diagnostic".into(),
                ..Default::default()
            };
            writeln!(
                points,
                "{}",
                json!({"file":{"repo":"compiler","commit":"bbb","path":"src/a.cpp","config":"release"},"id":id,"point":point})
            )?;
            if id != 2 {
                writeln!(
                    pairs,
                    "{}",
                    json!({"duty":0,"point":id,"pair":{"status":"candidate","counter":["unbound"]},"stages":{"calls":null}})
                )?;
            }
        }
        fs::write(
            root.join(INPUTS[3]),
            r#"{"point":1,"slice":{"unknown":["scope"]}}"#,
        )?;
        fs::write(
            root.join(INPUTS[4]),
            json!({"docs":[file],"headings":[null],
            "definitions":[{"doc":0,"text":"Box"}],"relations":[],
            "occurrences":[{"doc":0,"line":7,"text":"Box","definition":0,"duties":[0]},
            {"doc":0,"line":8,"text":"box","definition":null,"status":"unknown"}]})
            .to_string(),
        )?;
        fs::write(
            root.join("tasks.jsonl"),
            r#"{"duty":0,"state":"truncated","retained":[1,2,3,4]}"#,
        )?;
        index(root)?;
        let hit = query(root, "spec", "guide/ch.md:8")?;
        let row = &hit["items"][0];
        assert_eq!(hit["items"].as_array().unwrap().len(), 1);
        let context = query(root, "duty", "1")?;
        assert_eq!(context["items"][0]["pair_count"], 4);
        assert_eq!(context["items"][0]["task"]["duty"], 0);
        assert_eq!(row["pair_count"], 4);
        assert_eq!(row["task"]["state"], "truncated");
        assert_eq!(row["task"]["retained"], 4);
        assert_eq!(row["next_pairs"]["offset"], 3);
        assert_eq!(row["pairs"][1]["slice"]["slice"]["unknown"][0], "scope");
        assert_eq!(page(root, "duty-pairs", "0", 3, 1)?["items"][0]["point"], 4);
        let source = page(root, "source", "compiler:src/a.cpp:15", 1, 2)?;
        assert_eq!(source["total"], 5);
        assert_eq!(source["next"], 3);
        assert_eq!(source["items"][1]["pair_count"], 0);
        assert_eq!(source["items"][1]["residual"], "not_selected");
        assert_eq!(source["items"][0]["residual"], "unresolved");
        assert_eq!(
            source["items"][0]["pairs"][0]["pair"]["counter"][0],
            "unbound"
        );
        for q in ["check", "A::check", "a.cpp:16"] {
            assert_eq!(query(root, "branch", q)?["total"], 5)
        }
        assert_eq!(query(root, "diagnostic", "negative")?["total"], 5);
        for q in ["other", "comment"] {
            assert_eq!(query(root, "diagnostic", q)?["total"], 0)
        }
        let page = page(root, "concept", "BOX", 1, 1)?;
        assert_eq!(page["total"], 2);
        assert_eq!(page["items"][0]["occurrence"]["status"], "unknown");
        assert_eq!(query(root, "definition", "0")?["total"], 1);
        fs::write(root.join(INPUTS[3]), "")?;
        assert!(query(root, "point", "1").is_err());
        index(root)?;
        assert!(query(root, "point", "1")?["items"][0]["slice"].is_null());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn merge_orders_offsets_and_deduplicates_across_run_boundaries() -> io::Result<()> {
        let dir = temp()?;
        let mut runs = Runs {
            dir: &dir,
            count: 0,
            rows: vec![],
        };
        for batch in [[30, 1], [8, 30], [8, 2]] {
            for at in batch {
                runs.add("source", "a:1", at)?;
            }
            runs.flush()?;
        }
        let mut out = vec![];
        runs.merge(&mut out)?;
        assert_eq!(
            out.chunks_exact(RECORD)
                .map(|r| integer(&r[32..]))
                .collect::<Vec<_>>(),
            [1, 2, 8, 30]
        );
        fs::remove_dir_all(dir)
    }
}
