//! VA1 B, source-only oracle. This target deliberately does not link triai-analysis.
//! References are taken from the frozen source, not from production output.
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};
const REV: &str = "8316ab3bba95b282145d8611dd80c2ec501e0642";
const DOCS: [&str; 2] = [
    "c6536a9badd237cda7fff3b63448eaf7fca04a6ed90be58f61720de91883842d",
    "6a622db822ffb08c9b39d34def39a1c9d87db6ca65e0920124b2edb61e9f2869",
];
// Same source can support distinct obligations. A list of witnesses is
// conjunctive; `subject, action, modality, op, outcome, stage` are ordered.
struct Reference {
    id: &'static str,
    doc: usize,
    anchor: &'static str,
    parts: &'static [(&'static str, &'static [&'static str])],
}
fn references() -> Vec<Reference> {
    let bounds="如果提供的索引大于或等于其长度，在编译期间能够推导出下标的则编译报错，否则在运行时抛出异常";
    let size="`VArray` 的长度必须为 `Int64` 的字面量类型，且必须与提供的字面量 Array 长度一致，否则会编译报错";
    vec![
        Reference{id:"B1.1",doc:0,anchor:"`VArray<T, $N>` 类型的长度是类型的一部分",parts:&[
            ("VArray identity assert bool type unknown",&["declared=长度","action=类型的一部分"])]},
        Reference{id:"B1.2",doc:0,anchor:size,parts:&[
            ("VArray length must is diagnostic compile",&["declared=长度","type=Int64","literal=字面量","modality=必须"])]},
        Reference{id:"B1.3",doc:0,anchor:"当提供的整数字面量为负数时，编译期间进行报错",parts:&[
            ("VArray literal assert < diagnostic compile",&["operator=负数","condition*=整数字面量为负数","outcome=报错","stage=编译期间","context*=长度"])]},
        Reference{id:"B1.4",doc:0,anchor:size,parts:&[
            ("VArray length must == diagnostic compile",&["declared=长度","actual=长度","operator=一致","violation*=否则会编译报错","outcome=报错","stage=编译报错"])]},
        Reference{id:"B1.5",doc:0,anchor:"当类型变元 `T` 被实例化成不同的类型，或 `$N` 标注长度不相等时，会得到不同的 `VArray` 类型",parts:&[
            ("VArray identity assert != type unknown",&["condition*=不同的类型","condition*=长度不相等","disjunction=或","declared=长度","type=T","value=N","result*=不同的 `VArray` 类型"])]},
        Reference{id:"B2.1",doc:0,anchor:"支持通过索引（从 `0` 开始）访问其中的元素",parts:&[
            ("VArray index may bool unknown unknown",&["index=索引","value=0","origin*=从 `0` 开始"])]},
        Reference{id:"B2.2",doc:0,anchor:"是索引值的表达式，它们的类型均为 `Int64`",parts:&[
            ("VArray index must is type unknown",&["type=Int64","quantifier=均","expression*=索引值的表达式","operator=均为"])]},
        Reference{id:"B2.3",doc:0,anchor:bounds,parts:&[
            ("VArray index assert >= diagnostic compile",&["index=索引","limit=长度","operator=大于或等于","condition*=提供的索引大于或等于其长度"])]},
        Reference{id:"B2.4",doc:0,anchor:bounds,parts:&[
            ("VArray index assert >= diagnostic compile",&["index=索引","limit=长度","condition*=能够推导出下标","outcome=报错","stage=编译期间"])]},
        Reference{id:"B2.5",doc:0,anchor:bounds,parts:&[
            ("VArray index assert >= throw runtime",&["index=索引","limit=长度","condition*=能够推导出下标","otherwise*=否则","stage=运行时","outcome=抛出"])]},
        Reference{id:"B3.1",doc:1,anchor:"当 `VArray<T, $N>` 中的元素类型 `T` 满足`CType`约束时， `VArray<T, $N>` 类型也满足 `CType` 约束",parts:&[
            ("VArray constraint assert is type unknown",&["element=元素类型","condition*=元素类型 `T` 满足`CType`","result*=`VArray<T, $N>` 类型也满足 `CType`"])]},
        Reference{id:"B3.2",doc:1,anchor:"`Unit` 类型仅可作为 `CFunc` 中的返回类型和 `CPointer` 的泛型参数",parts:&[
            ("Unit return must bool return unknown",&["modality=仅可","type=CFunc","type=CPointer","return=返回类型","parameter=泛型参数","allowed*=CFunc` 中的返回类型","allowed*=CPointer` 的泛型参数"])]},
        Reference{id:"B3.3",doc:1,anchor:"`VArray` 允许作为 CFunc 签名的参数类型，但不允许为返回类型",parts:&[
            ("VArray parameter may bool type unknown",&["type=CFunc","parameter=参数类型","modality=允许"]),
            ("VArray return forbid bool return unknown",&["return=返回类型","modality=不允许","negation=不","context*=CFunc"])]},
        Reference{id:"B3.4",doc:1,anchor:"如果 CFunc 签名中参数类型被声明为 `VArray<T, $N>` ，对应的实参也只能是被 `inout` 修饰的 `VArray<T, $N>` 类型的表达式",parts:&[
            ("CFunc argument must is type unknown",&["condition*=参数类型被声明为 `VArray<T, $N>`","argument=实参","modifier=inout","modality=只能","result*=`inout` 修饰的 `VArray<T, $N>`"])]},
        Reference{id:"B3.5",doc:1,anchor:"如果 CFunc 签名中参数类型被声明为 `CPointer<T>` ，对应的实参可以是被 `inout` 修饰的 `VArray<T, $N>` 类型的表达式，参数传递时，仍然为 `CPointer<T>` 类型",parts:&[
            ("CFunc argument may bool type unknown",&["condition*=参数类型被声明为 `CPointer<T>`","argument=实参","modifier=inout","modality=可以","result*=`inout` 修饰的 `VArray<T, $N>`"]),
            ("CFunc argument assert bool type unknown",&["condition*=参数类型被声明为 `CPointer<T>`","transfer*=`CPointer<T>`","context*=`inout` 修饰的 `VArray<T, $N>`"])]},
    ]
}

type Check<T> = Result<T, Box<dyn std::error::Error>>;
fn hash(s: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn read(path: &Path, name: &str) -> Check<V> {
    Ok(serde_json::from_slice(&fs::read(path.join(name))?)?)
}
fn digest(s: &V) -> String {
    hash(serde_json::to_vec(s).unwrap())
}
struct Doc {
    file: V,
    text: String,
}
fn sources(input: &Path) -> Check<([Doc; 2], String)> {
    let snapshot = read(input, "snapshot.json")?;
    let catalog = fs::read(input.join("catalog.jsonl"))?;
    if snapshot["catalog"] != hash(&catalog) {
        return Err("input catalog digest".into());
    }
    let mut data = File::open(input.join("inputs.bin"))?;
    let mut docs = [None, None];
    for line in std::str::from_utf8(&catalog)?
        .lines()
        .filter(|s| s.contains("\"document\""))
    {
        let row: V = serde_json::from_str(line)?;
        if row["role"] != "document" || row["file"]["commit"] != REV {
            continue;
        }
        let Some(i) = DOCS.iter().position(|&id| row["hash"] == id) else {
            continue;
        };
        if docs[i].is_some() {
            return Err("ambiguous source document".into());
        }
        data.seek(SeekFrom::Start(row["offset"].as_u64().ok_or("offset")?))?;
        let mut bytes = vec![0; usize::try_from(row["size"].as_u64().ok_or("size")?)?.min(1 << 22)];
        data.read_exact(&mut bytes)?;
        if hash(&bytes) != DOCS[i] {
            return Err("incorrect document digest".into());
        }
        docs[i] = Some(Doc {
            file: row["file"].clone(),
            text: String::from_utf8(bytes)?,
        });
    }
    let [Some(types), Some(interop)] = docs else {
        return Err("missing reference source".into());
    };
    Ok(([types, interop], digest(&snapshot)))
}
fn expected(docs: &[Doc; 2]) -> Check<V> {
    let mut frozen = BTreeMap::new();
    for r in references() {
        let doc = &docs[r.doc];
        let start_scope = if r.id.starts_with("B2.") {
            doc.text
                .find("### VArray 类型:en{VArray Type}:")
                .ok_or("missing heading")?
        } else {
            0
        };
        let mut hits = doc
            .text
            .match_indices(r.anchor)
            .filter(|(i, _)| *i >= start_scope);
        let (start, _) = hits.next().ok_or("missing reference proposition")?;
        if hits.next().is_some() {
            return Err(format!("ambiguous reference proposition {}", r.id).into());
        }
        let line = 1 + doc.text[..start].matches('\n').count();
        frozen.insert(r.id,json!({"file":doc.file,"sha256":DOCS[r.doc],"text":r.anchor,"start":start,"end":start+r.anchor.len(),"line":line,"obligations":r.parts,
            "forbidden":"opposite polarity, merged distinct obligations, or any ungrounded source slot"}));
    }
    Ok(json!(frozen))
}
fn span_ok(s: &V, text: &str) -> bool {
    let (Some(a), Some(b), Some(raw)) =
        (s["start"].as_u64(), s["end"].as_u64(), s["text"].as_str())
    else {
        return false;
    };
    a < b
        && text.get(a as usize..b as usize) == Some(raw)
        && s["line"] == 1 + text[..a as usize].matches('\n').count()
}
// Rebuild the evidence identity from the public export field order, not the
// map order of JSON values parsed in this independent process.
fn ordered(v: &V) -> String {
    if let Some(xs) = v.as_array() {
        return format!("[{}]", xs.iter().map(ordered).collect::<Vec<_>>().join(","));
    }
    if !v.is_object() {
        return v.to_string();
    }
    let keys = if v.get("repo").is_some() {
        "repo commit path config"
    } else if v.get("roles").is_some() {
        "span subject action op stage modality outcome roles conditions exceptions terms unknown"
    } else if v.get("kind").is_some() {
        "kind span owner unit"
    } else {
        "start end line text"
    };
    format!(
        "{{{}}}",
        keys.split_whitespace()
            .map(|k| format!("\"{k}\":{}", ordered(&v[k])))
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn valid(row: &V, text: &str) -> bool {
    let d = &row["duty"];
    let slots = entries(&d["roles"]);
    span_ok(&d["span"], text)
        && !slots.is_empty()
        && slots.iter().all(|r| span_ok(&r["span"], text))
        && ["conditions", "exceptions"]
            .iter()
            .all(|k| entries(&d[*k]).iter().all(|p| span_ok(p, text)))
        && row["key"] == hash(format!("[{},{}]", ordered(&row["file"]), ordered(d)))
}
fn entries(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn attributes(d: &V) -> String {
    ["subject", "action", "modality", "op", "outcome", "stage"]
        .iter()
        .map(|k| d[*k].as_str().unwrap_or("?"))
        .collect::<Vec<_>>()
        .join(" ")
}
fn has(d: &V, pattern: &str) -> bool {
    let (slot, expected) = pattern.split_once('=').unwrap();
    let kind = slot.trim_end_matches('*');
    let matches = |v: &V| {
        let text = v["text"].as_str().unwrap_or("");
        let inside = d["span"]["start"].as_u64() <= v["start"].as_u64()
            && d["span"]["end"].as_u64() >= v["end"].as_u64();
        (inside || matches!(kind, "subject" | "context"))
            && (if slot.ends_with('*') {
                text.contains(expected)
            } else {
                text == expected
            })
    };
    if kind == "condition" {
        return entries(&d["conditions"]).iter().any(matches);
    }
    entries(&d["roles"])
        .iter()
        .any(|r| r["kind"] == kind && matches(&r["span"]))
}
fn role<'a>(d: &'a V, k: &str) -> Option<&'a V> {
    entries(&d["roles"]).iter().find(|r| r["kind"] == k)
}
fn evaluate(r: &Reference, source: &V, doc: &Doc, rows: &[V], receipt: &V) -> V {
    let mut errors = Vec::new();
    let mut proofs = vec![];
    let relevant: Vec<_> = rows
        .iter()
        .filter(|x| {
            let s = &x["duty"]["span"];
            x["file"] == doc.file
                && s["start"].as_u64() <= source["start"].as_u64()
                && s["end"].as_u64() >= source["end"].as_u64()
        })
        .collect();
    let mut used = std::collections::BTreeSet::new();
    for &(attr, slots) in r.parts {
        let mut found = false;
        let mut misses = vec![];
        let mut forbidden = vec![];
        for &row in &relevant {
            let d = &row["duty"];
            let id = row["id"].as_u64().unwrap_or(u64::MAX);
            let observed = attributes(d);
            let same_object_action = attr
                .split_whitespace()
                .take(2)
                .eq(observed.split_whitespace().take(2));
            if !same_object_action {
                continue;
            }
            let modal = attr.split_whitespace().nth(2).unwrap();
            if (modal == "forbid" && d["modality"] == "may")
                || (modal == "may" && d["modality"] == "forbid")
            {
                forbidden.push(id);
            }
            if observed != attr {
                misses.push(format!("duty {id}: {observed}"));
                continue;
            }
            if !valid(row, &doc.text)
                || !has(d, &format!("subject={}", d["subject"].as_str().unwrap()))
                || role(d, "action").is_none()
            {
                misses.push(format!("duty {id}: invalid key, source or role provenance"));
                continue;
            }
            let missing: Vec<_> = slots.iter().filter(|s| !has(d, s)).collect();
            if !missing.is_empty() {
                misses.push(format!("duty {id}: missing {missing:?}"));
                continue;
            }
            if r.id == "B1.4" {
                let a = role(d, "actual").unwrap();
                let b = role(d, "declared").unwrap();
                if a["span"] == b["span"]
                    || a["unit"] != "count"
                    || b["unit"] != "count"
                    || b["owner"] != "VArray"
                    || !a["owner"].as_str().unwrap_or("").contains("字面量")
                {
                    misses.push(format!("duty {id}: length owner/slot conflation"));
                    continue;
                }
            }
            if (r.id == "B2.4" && role(d, "otherwise").is_some())
                || (r.id == "B2.5" && role(d, "otherwise").is_none())
                || (r.id == "B2.3" && d["op"] != ">=")
            {
                forbidden.push(id);
                continue;
            }
            if !found && used.insert(id) {
                proofs.push(row);
                found = true;
            }
        }
        if !found {
            errors.push(format!("missing {attr} {misses:?}"))
        }
        if !forbidden.is_empty() {
            errors.push(format!("conflicting obligations {forbidden:?}"))
        }
    }
    let status = if errors.is_empty() { "pass" } else { "fail" };
    let why = if errors.is_empty() {
        "All reference obligations have distinct byte-checked witnesses.".into()
    } else {
        errors.join("; ")
    };
    json!({"status":status,"reason":why,"observed":{"expected":source,"release":receipt["release"],"rules":receipt["rules"],"proofs":proofs,
      "at_anchor":relevant.iter().map(|row|json!({"id":row["id"],"key":row["key"],"observed":attributes(&row["duty"])})).collect::<Vec<_>>()}})
}
fn run(input: &Path, run: &Path) -> Check<V> {
    let (docs, snapshot) = sources(input)?;
    let reference = expected(&docs)?;
    let receipt = read(run, "receipt.json")?;
    if receipt["inputs"] != snapshot {
        return Err("snapshot mismatch".into());
    }
    let mut rows = vec![];
    for (id, line) in BufReader::new(File::open(run.join("duties.jsonl"))?)
        .lines()
        .enumerate()
    {
        let row: V = serde_json::from_str(&line?)?;
        if row["id"] != id {
            return Err("unstable duty index".into());
        }
        if docs.iter().any(|d| d.file == row["file"]) {
            rows.push(row)
        }
    }
    let mut results = BTreeMap::new();
    for r in references() {
        let record = evaluate(&r, &reference[r.id], &docs[r.doc], &rows, &receipt);
        results.insert(r.id, record);
    }
    Ok(json!(results))
}
fn main() -> Check<()> {
    let args: Vec<String> = env::args().collect();
    if args.len() == 4 && args[1] == "freeze" {
        let (docs, _) = sources(Path::new(&args[2]))?;
        fs::write(&args[3], serde_json::to_vec_pretty(&expected(&docs)?)?)?;
        return Ok(());
    }
    if args.len() != 5 {
        return Err("expected INPUT_DIR RUN_DIR PROD_BINARY OUT_JSON".into());
    }
    let report = run(Path::new(&args[1]), Path::new(&args[2])).unwrap_or_else(|e| {
        let mut rows = BTreeMap::new();
        for r in references() {
            rows.insert(
                r.id,
                json!({"status":"error","reason":e.to_string(),"observed":{"error":e.to_string()}}),
            );
        }
        json!(rows)
    });
    fs::write(&args[4], serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
