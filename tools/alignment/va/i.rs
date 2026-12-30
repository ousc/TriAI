//! Standalone VA1 relocation checker. No producer, cache, or model imports.
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};
type Res<T> = Result<T, Box<dyn std::error::Error>>;
const OLD: &str = "src/Sema/TypeCheckBuiltinExpr.cpp";
const NEW: &str = "src/Sema/Unit_a3c19.cpp";
const DECL: &str = "include/cangjie/Basic/DiagRefactor/DiagnosticSema.def";
const DIAG: &str = "sema_varray_size_match";
const SHIFT: usize = 19;
fn check(ok: bool, msg: &str) -> Res<()> {
    if !ok {
        return Err(msg.into());
    }
    Ok(())
}
fn hash(s: &[u8]) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn digest(v: &V) -> String {
    hash(v.to_string().as_bytes())
}
fn read(path: &Path) -> Res<V> {
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}
fn lines(p: &Path) -> io::Result<impl Iterator<Item = io::Result<String>>> {
    Ok(BufReader::new(File::open(p)?).lines())
}
fn text(v: &V) -> Res<&str> {
    v.as_str().ok_or("missing text".into())
}
fn n(v: &V) -> Res<usize> {
    v.as_u64()
        .map(|i| i as usize)
        .ok_or("missing number".into())
}
fn array(v: &V) -> Res<&Vec<V>> {
    v.as_array().ok_or("missing list".into())
}
fn blob(input: &mut File, record: &V) -> Res<Vec<u8>> {
    let mut bytes = vec![0; n(&record["size"])?];
    input.seek(SeekFrom::Start(n(&record["offset"])? as u64))?;
    input.read_exact(&mut bytes)?;
    check(record["hash"] == hash(&bytes), "archive content mismatch")?;
    Ok(bytes)
}
fn token(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}
fn expected(path: &str, s: &str) -> Res<String> {
    check(
        s.matches(DIAG).count() == 1,
        "diagnostic use or definition not unique",
    )?;
    let alias = format!("q_{}", &hash(b"relocated diagnostic")[..DIAG.len() - 2]);
    let mut changed = s.replace(DIAG, &alias);
    if path == OLD {
        let start = s
            .find("bool TypeChecker::TypeCheckerImpl::ChkArrayLit(")
            .ok_or("missing function")?;
        let stop = start + s[start..].find("\n}").ok_or("function incomplete")?;
        let mut count = 0;
        for (i, _) in s[start..stop].match_indices("vt") {
            let i = start + i;
            if !token(s.as_bytes()[i - 1]) && !token(s.as_bytes()[i + 2]) {
                changed.replace_range(i..i + 2, "qx");
                count += 1;
            }
        }
        check(
            count >= 3
                && changed.contains("auto qx = DynamicCast<VArrayTy*>")
                && changed.contains("qx->size != static_cast<int64_t>(al.children.size())"),
            "local rename incomplete",
        )?;
        changed.insert_str(0, &"\n".repeat(SHIFT));
    } else {
        check(
            changed.contains(&format!("ERROR({alias},")),
            "diagnostic definition missing",
        )?
    }
    Ok(changed)
}
struct Source {
    original: String,
    changed: String,
    evidence: V,
}
fn verify_sources(input: &Path, copy: &Path, a: &V, b: &V) -> Res<Source> {
    let x = read(&input.join("snapshot.json"))?;
    let y = read(&copy.join("snapshot.json"))?;
    check(
        x["repositories"] == y["repositories"]
            && array(&x["repositories"])?.len() == 4
            && x["catalog"] == y["derived_from"],
        "different source pins",
    )?;
    for (dir, manifest, receipt) in [(input, &x, a), (copy, &y, b)] {
        check(
            manifest["catalog"] == hash(&fs::read(dir.join("catalog.jsonl"))?)
                && receipt["inputs"] == digest(manifest),
            "production did not read frozen input",
        )?;
    }
    let mut left = File::open(input.join("inputs.bin"))?;
    let mut right = File::open(copy.join("inputs.bin"))?;
    let mut iter = lines(&copy.join("catalog.jsonl"))?;
    let mut original = String::new();
    let mut changed = String::new();
    let mut edits = vec![];
    let mut total = 0;
    let mut units = 0;
    for line in lines(&input.join("catalog.jsonl"))? {
        let row: V = serde_json::from_str(&line?)?;
        let mut other: V = serde_json::from_str(&iter.next().ok_or("truncated catalog")??)?;
        total += 1;
        if !row["offset"].is_null() {
            units += 1;
            let prev = blob(&mut left, &row)?;
            let curr = blob(&mut right, &other)?;
            let path = text(&row["file"]["path"])?;
            if row["file"]["repo"] == "compiler" && matches!(path, OLD | DECL) {
                let s = String::from_utf8(prev)?;
                let t = String::from_utf8(curr)?;
                check(expected(path, &s)? == t, "unexpected source transformation")?;
                edits.push(json!({"before":row,"after":other}));
                if path == OLD {
                    check(other["file"]["path"] == NEW, "file not moved")?;
                    original = s;
                    changed = t;
                    other["file"]["path"] = json!(OLD);
                }
                for field in ["hash", "oid", "size"] {
                    other[field] = row[field].clone()
                }
            } else {
                check(prev == curr, "unrelated bytes changed")?;
            }
            other["offset"] = row["offset"].clone();
        }
        check(row == other, "catalog row identity mismatch")?;
    }
    check(
        iter.next().is_none() && edits.len() == 2 && !original.is_empty(),
        "invalid relocation footprint",
    )?;
    Ok(Source {
        original,
        changed,
        evidence: json!({"edits":edits,"entries":total,"verified_objects":units,"input":x["catalog"],"derived":y["catalog"]}),
    })
}
fn normalize(span: &mut V, body: &Source, moved: bool) -> Res<()> {
    let source = if moved { &body.changed } else { &body.original };
    let start = n(&span["start"])?;
    let end = n(&span["end"])?;
    let line = n(&span["line"])?;
    check(
        source.get(start..end) == Some(text(&span["text"])?)
            && source.as_bytes()[..start]
                .iter()
                .filter(|&&b| b == 10)
                .count()
                + 1
                == line,
        "relocated source span mismatch",
    )?;
    if moved {
        check(start >= SHIFT && line > SHIFT, "span in inserted prefix")?;
        *span = json!({"start":start-SHIFT,"end":end-SHIFT,"line":line-SHIFT,
    "text":body.original.get(start-SHIFT..end-SHIFT).ok_or("cannot project span back")?});
    }
    Ok(())
}
fn calls(src: &Path, dst: &Path, body: &Source, a: &V, b: &V) -> Res<usize> {
    let mut after = lines(dst)?;
    let mut count = 0;
    let decode = |s: &str| -> Res<V> {
        let row = if s.starts_with("[[") { &s[1..] } else { s };
        Ok(serde_json::from_str(&row[..row.len() - 1])?)
    };
    for line in lines(src)? {
        let left = line?;
        let right = after.next().ok_or("missing edge")??;
        if !left.contains(OLD) {
            check(left == right, "unrelated call changed")?;
            continue;
        }
        let x = decode(&left)?;
        let mut y = decode(&right)?;
        for (caller, name) in [(true, "site"), (false, "definition")] {
            let file = if caller {
                &mut y[0]
            } else {
                &mut y[1]["callee"]
            };
            if file["path"] == NEW {
                file["path"] = json!(OLD);
                normalize(&mut y[1][name], body, true)?;
                count += 1;
            }
        }
        y[1]["id"] = x[1]["id"].clone();
        check(x == y, "relocated call edge mismatch")?;
    }
    check(
        count > 0 && after.next().is_none(),
        "incomplete call relocation",
    )?;
    for (path, r) in [(src, a), (dst, b)] {
        check(
            r["calls"] == hash(&fs::read(path)?),
            "calls not bound to receipt",
        )?;
    }
    Ok(count)
}
#[derive(Default)]
struct Ledger {
    witnesses: BTreeMap<String, V>,
    relocated: BTreeSet<String>,
    touched: usize,
    local: usize,
    diagnostic: usize,
}
fn ledger(run: &Path, body: &Source, moved: bool) -> Res<Ledger> {
    let mut ledger = Ledger::default();
    let mut refs: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut duties = BTreeMap::new();
    for line in lines(&run.join("duties.jsonl"))? {
        let v: V = serde_json::from_str(&line?)?;
        duties.insert(n(&v["id"])?, digest(&json!([v["file"], v["duty"]])));
    }
    for line in lines(&run.join("pairs.jsonl"))? {
        let pair: V = serde_json::from_str(&line?)?;
        if !pair["anchor"].is_null() || pair["pair"]["status"] == "local_support" {
            refs.entry(n(&pair["point"])?).or_default().push(pair);
        }
    }
    // Millions of unselected LLVM points are intentionally not part of a
    // positive relation. Stream them without materializing their JSON trees.
    let target = if moved { NEW } else { OLD };
    let mut stream = BufReader::with_capacity(256 * 1024, File::open(run.join("points.jsonl"))?);
    let mut line = String::new();
    loop {
        line.clear();
        if stream.read_line(&mut line)? == 0 {
            break;
        }
        if let Some(id) = line
            .strip_prefix(r#"{"id":"#)
            .and_then(|s| s.split_once(','))
            .and_then(|(id, _)| id.parse::<usize>().ok())
        {
            if !refs.contains_key(&id) && !line.contains(target) {
                continue;
            }
        }
        let mut row: V = serde_json::from_str(&line)?;
        let pid = n(&row["id"])?;
        let changed = row["file"]["repo"] == "compiler"
            && row["file"]["path"] == if moved { NEW } else { OLD };
        let original = row["file"].clone();
        if changed {
            row["file"]["path"] = json!(OLD);
            for field in ["decl", "guard", "effect"] {
                normalize(&mut row["point"][field], body, moved)?
            }
            for control in row["point"]["controls"]
                .as_array_mut()
                .ok_or("no controls")?
            {
                normalize(control, body, moved)?
            }
        }
        let p = &row["point"];
        let key = json!([
            row["file"],
            p["decl"],
            p["guard"],
            p["effect"],
            p["truth"],
            p["controls"],
            p["op"],
            p["stage"],
            p["outcome"]
        ]);
        if changed {
            ledger.relocated.insert(digest(&key));
            if text(&p["effect"]["text"])?.contains(DIAG) {
                ledger.diagnostic += 1;
            }
        }
        if let Some(pairs) = refs.remove(&pid) {
            for mut pair in pairs {
                let did = n(&pair["duty"])?;
                let duty = duties.get(&did).ok_or("dangling duty")?;
                let raw = pair["anchor"].clone();
                if !raw.is_null() {
                    check(
                        raw["kind"] == "source_location" && array(&raw["witnesses"])?.len() >= 3,
                        "invalid source witness",
                    )?;
                    if changed {
                        for span in pair["anchor"]["witnesses"].as_array_mut().unwrap() {
                            normalize(span, body, moved)?;
                        }
                        ledger.touched += 1;
                    }
                }
                let support = pair["pair"]["status"] == "local_support";
                if support {
                    ledger.local += 1;
                }
                let mapping = if support {
                    &pair["pair"]["mapping"]
                } else {
                    &V::Null
                };
                let id = digest(&json!([duty, key, pair["anchor"], support, mapping]));
                ledger.witnesses.insert(id,json!({"duty":did,"point":pid,"file":original,"anchor":raw,"rank":pair["stages"]["reverse"],"support":support}));
            }
        }
    }
    check(refs.is_empty(), "dangling point")?;
    Ok(ledger)
}
fn run(input: &Path, run: &Path, binary: &Path, out: &Path) -> Res<V> {
    let work = out.with_extension("work");
    let m = read(&work.join("experiment.json"))?;
    let prod = work.join("result");
    let a = read(&run.join("receipt.json"))?;
    let b = read(&prod.join("receipt.json"))?;
    check(
        m["binary"] == hash(&fs::read(binary)?)
            && m["binary"] == hash(&fs::read(work.join("producer"))?),
        "producer changed",
    )?;
    check(
        a["rules"] == b["rules"]
            && a["verifier"] == b["verifier"]
            && a["summary"]["model_requests"] == 0
            && b["summary"]["model_requests"] == 0,
        "different producer rules or non-zero mode",
    )?;
    let body = verify_sources(input, &work.join("input"), &a, &b)?;
    let edges = calls(
        &input.parent().ok_or("missing parent")?.join("calls.json"),
        &work.join("calls.json"),
        &body,
        &a,
        &b,
    )?;
    let x = ledger(run, &body, false)?;
    let y = ledger(&prod, &body, true)?;
    let missing = x
        .witnesses
        .iter()
        .filter(|(k, _)| !y.witnesses.contains_key(*k))
        .map(|(_, r)| r)
        .collect::<Vec<_>>();
    let changed = x.relocated.symmetric_difference(&y.relocated).count();
    let examples = x
        .witnesses
        .iter()
        .filter(|(_, r)| r["file"]["path"] == OLD)
        .filter_map(|(k, r)| y.witnesses.get(k).map(|r2| json!({"before":r,"after":r2})))
        .take(4)
        .collect::<Vec<_>>();
    let (status, reason) = if changed > 0 || !missing.is_empty() {
        ("fail", "重定位后既有判断结构或已支持关系丢失")
    } else if x.touched == 0 || x.diagnostic == 0 || x.relocated.is_empty() {
        (
            "unknown",
            "缺少覆盖被变换代码的有效原始见证，不能用空集证明隔离",
        )
    } else {
        (
            "pass",
            "既有源码见证按结构重定位后均保留。此项只验证位置和结构，不证明语义关系。读取审计由外层另验",
        )
    };
    Ok(
        json!({"isolation":{"status":status,"reason":reason,"observed":{
 "checker":hash(include_bytes!("i.rs")),"experiment":m,"source_check":body.evidence,"call_endpoints":edges,
 "original_release":a["release"],"transformed_release":b["release"],"rules":a["rules"],
 "original_witnesses":x.witnesses.len(),"transformed_witnesses":y.witnesses.len(),"original_local_support":x.local,
 "original_file_anchors":x.touched,"length_diagnostic_points":x.diagnostic,"relocated_operations":x.relocated.len(),
 "operation_differences":changed,"lost_witnesses":missing,"examples":examples,"production_audit":"separate"}}}),
    )
}
fn main() -> Res<()> {
    let a: Vec<_> = env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    check(a.len() == 4, "INPUT_DIR RUN_DIR PROD_BINARY OUT_JSON")?;
    let data=run(&a[0],&a[1],&a[2],&a[3]).unwrap_or_else(|e|json!({"isolation":{"status":"error","reason":e.to_string(),"observed":{"input":a[0],"run":a[1]}}}));
    fs::write(&a[3], serde_json::to_vec_pretty(&data)?)?;
    Ok(())
}
